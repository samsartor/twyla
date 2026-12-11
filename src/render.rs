//! Render typst content to HTML via the bundle export feature.
//!
//! [`RenderWorld`] is the persistent compile state — typst-kit's
//! [`FileStore`] backs the file/source caches, dependency tracking, and
//! the stale-source-reuse optimization. Long-lived instances (used by
//! `twyla serve`) keep their comemo cache across compiles; one-shot
//! callers (`build`, `check`, `render`) just construct a fresh world,
//! compile once, and drop it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::{fmt, fs, io};

use iddqd::{IdHashItem, IdHashMap, id_upcast};
use indicatif::MultiProgress;

use typst::diag::{FileError, FileResult, PackageError, PackageResult, SourceDiagnostic, Warned};
use typst::foundations::{
    Binding, Bytes, Datetime, Dict, Duration, IntoValue, Module, Scope, Value, Version,
};
use typst::syntax::package::PackageSpec;
use typst::syntax::{FileId, RootedPath, Source, Span, VirtualPath, VirtualRoot};
use typst::text::{Font, FontBook};
use typst::utils::LazyHash;
use typst::{Library, LibraryExt, World};
use typst_bundle::{BundleDocument, BundleFile};
use typst_kit::diagnostics::termcolor::{Buffer, ColorChoice, StandardStream};
use typst_kit::diagnostics::{self, DiagnosticFormat, DiagnosticWorld};
use typst_kit::downloader::SystemDownloader;
use typst_kit::files::FsRoot;
use typst_kit::files::{FileLoader, FileStore};
use typst_kit::fonts::FontStore;
use typst_kit::packages::{FsPackages, SystemPackages, UniversePackages};
use typst_library::Feature;

use crate::asset::ResolvedAsset;
use crate::compile::CompiledBundle;
use crate::document::ResolvedDocument;
use crate::ledger::{self, Dep};
use crate::progress;
use crate::project::{ContentScan, TwylaContext};
use crate::resolver::Resolver;
use crate::watch::{ChangedPaths, Stamp};

/// The `type` attribute marking a raw-HTML carrier `<script>`. The builtin
/// [`crate::content::raw_html`] produces an element with this type; the
/// resolution pass below strips the wrapper and inlines the body. Shared so
/// producer and consumer agree on the sentinel.
pub const RAW_HTML_SCRIPT_TYPE: &str = "x-twyla-raw-html";

/// A pre-rendered render/compile failure.
///
/// Compile failures are formatted through typst-kit's diagnostic emitter
/// (the same one `typst-cli` uses): colored source snippets, carets, and
/// hints. Because the emitter borrows the [`World`] to look up source files,
/// the rendering happens *here*, at the failure site, while the world is
/// still alive — the dev server, which holds the error long after the world
/// is dropped, can't render it lazily.
///
/// Two renderings are kept: [`term`](Self::term) (what [`Display`] yields, so
/// any caller that prints the error gets the rich block, colored when stderr
/// is a tty) and [`html`](Self::html) (for the dev server's error page).
#[derive(Debug)]
pub struct RenderError {
    /// Terminal-ready block returned by [`Display`]. Colored when appropriate.
    term: String,
    /// Browser-ready HTML block for the dev server's error page.
    html: String,
    pub kind: RenderErrorKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderErrorKind {
    /// World setup, project layout, or path resolution failed.
    Setup,
    /// Typst compilation failed.
    Compile,
    /// The bundle didn't contain the expected HTML documents.
    Bundle,
    /// The compile panicked. Caught by the dev server's
    /// [`DevSession`](crate::session::DevSession) so a twyla bug shows up in
    /// the browser instead of killing hot reload.
    Panic,
}

impl RenderError {
    /// The error rendered as an HTML block, for the dev server error page.
    pub fn html(&self) -> &str {
        &self.html
    }
}

impl fmt::Display for RenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.term.trim_end())
    }
}

impl std::error::Error for RenderError {}

/// One routed page emerging from the bundle compile.
#[derive(Debug, Clone)]
pub struct OutputDoc {
    pub output_path: String,
    pub html: String,
    /// The page's twyla `document` metadata. Only `None` if the user produced a
    /// raw Typst document without going through twyla somehow.
    pub meta: Option<ResolvedDocument>,
}

/// Some data which can be emitted to the output directory.
///
/// TODO(on-disk cache): `Copy` re-opens the live source path for `.read()`,
/// output writing and HTTP serving, but the asset's fingerprint was hashed
/// from an earlier read. A source replaced in between publishes new bytes
/// under the old fingerprint (serve can hit this even after a successful
/// build, while the next rebuild is pending). The planned content-addressed
/// cache fixes it: builds stream into an immutable snapshot while hashing,
/// and every consumer reads the snapshot. (`Bytes` residency in the warm
/// resolver goes away with it too.)
#[derive(Clone, Debug, PartialEq)]
pub enum Emit {
    Bytes(Bytes),
    Copy(PathBuf),
}

impl Emit {
    /// Write this output to `dest` — `fs::write` for in-memory bytes, a
    /// stream `fs::copy` for the path-backed variants.
    pub(crate) fn write_to(&self, dest: &Path) -> io::Result<()> {
        match self {
            Emit::Bytes(bytes) => fs::write(dest, bytes),
            Emit::Copy(src) => fs::copy(src, dest).map(drop),
        }
    }

    /// The output bytes — the in-memory buffer, or a fresh read of the
    /// path-backed source. Backs `asset.*().read()`; once a content-addressed
    /// cache lands this reads the cache file uniformly. Not held in RAM for the
    /// `Copy` case, so reading a large asset is pay-as-you-go.
    pub(crate) fn read(&self) -> io::Result<Bytes> {
        match self {
            Emit::Bytes(bytes) => Ok(bytes.clone()),
            Emit::Copy(src) => Ok(Bytes::new(fs::read(src)?)),
        }
    }
}

#[derive(Debug)]
pub enum Output {
    Doc(OutputDoc),
    Asset {
        path: String,
        asset: Arc<ResolvedAsset>,
    },
    /// A file emitted alongside an asset ([`Companion`](crate::asset::Companion)):
    /// an `asset.js` chunk or sourcemap. Several entries can share one (a
    /// common chunk); it's still one output.
    Companion {
        path: String,
        emit: Emit,
        sha256: [u8; 32],
    },
    Static(String, PathBuf),
    /// A file twyla generates from the whole site rather than from one page or
    /// asset — today only `_redirects` (see [`REDIRECTS_PATH`]).
    Generated {
        path: String,
        bytes: Bytes,
    },
}

impl Output {
    /// The root-relative `/`-separated output path — this output's key in
    /// [`Outputs`] and its destination under the build dir.
    pub fn key(&self) -> &str {
        match self {
            Output::Doc(d) => d.output_path.as_str(),
            Output::Asset { path, .. } => path,
            Output::Companion { path, .. } => path,
            Output::Static(f, _) => f,
            Output::Generated { path, .. } => path,
        }
    }

    /// SHA-256 of a built output's bytes (an asset or companion). What
    /// [`insert_built`] compares to tell a harmless duplicate from a conflict.
    fn digest(&self) -> Option<[u8; 32]> {
        match self {
            Output::Asset { asset, .. } => Some(asset.built.sha256),
            Output::Companion { sha256, .. } => Some(*sha256),
            Output::Doc(_) | Output::Static(..) | Output::Generated { .. } => None,
        }
    }

    /// Write this output to `dest`: page HTML and transformed asset bytes go
    /// through `fs::write`; path-backed assets and static files stream-copy.
    pub fn write_to(&self, dest: &Path) -> io::Result<()> {
        match self {
            Output::Doc(d) => fs::write(dest, &d.html),
            Output::Asset { asset, .. } => asset.built.emit.write_to(dest),
            Output::Companion { emit, .. } => emit.write_to(dest),
            Output::Static(_, src) => fs::copy(src, dest).map(drop),
            Output::Generated { bytes, .. } => fs::write(dest, bytes),
        }
    }
}

impl IdHashItem for Output {
    type Key<'a> = &'a str;

    fn key(&self) -> &str {
        Output::key(self)
    }

    id_upcast!();
}

/// Everything one compile produces, keyed by output path: compiled pages
/// (with their harvested metadata), processed assets, and static files. The
/// single object `build` writes, the manifest enumerates, and `serve` answers
/// requests from — so they can't disagree about what the site contains.
pub struct Outputs {
    pub all: IdHashMap<Output>,
}

impl Outputs {
    /// Look up an output by its root-relative key (e.g. `guis-1/index.html`).
    pub fn get(&self, key: &str) -> Option<&Output> {
        self.all.get(key)
    }

    /// Every output, in unspecified order.
    pub fn iter(&self) -> impl Iterator<Item = &Output> {
        self.all.iter()
    }

    /// Just the compiled pages (with their harvested metadata).
    pub fn docs(&self) -> impl Iterator<Item = &OutputDoc> {
        self.all.iter().filter_map(|o| match o {
            Output::Doc(d) => Some(d),
            _ => None,
        })
    }

    /// Just the processed assets.
    pub fn assets(&self) -> impl Iterator<Item = &ResolvedAsset> {
        self.all.iter().filter_map(|o| match o {
            Output::Asset { asset, .. } => Some(Arc::as_ref(asset)),
            _ => None,
        })
    }

    /// Write every output under `dir`, creating `dir` and each parent directory
    /// as needed. IO errors are annotated with the offending path. This is the
    /// whole of `twyla build`'s disk work.
    pub fn emit_to_fs(&self, dir: &Path) -> io::Result<()> {
        fs::create_dir_all(dir)
            .map_err(|e| io::Error::new(e.kind(), format!("creating {}: {e}", dir.display())))?;
        for output in self.iter() {
            let dest = dir.join(output.key());
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent).map_err(|e| {
                    io::Error::new(e.kind(), format!("creating {}: {e}", parent.display()))
                })?;
            }
            output.write_to(&dest).map_err(|e| {
                io::Error::new(e.kind(), format!("writing {}: {e}", dest.display()))
            })?;
        }
        Ok(())
    }
}

/// Compile every page under `<root>/content/` into the full set of
/// [`Outputs`] (pages, assets, static files).
///
/// One-shot wrapper: builds a fresh [`RenderWorld`], compiles, drops.
/// `twyla serve` skips this and reuses a long-lived world directly so
/// the comemo cache survives between requests.
pub fn render_site(ctx: &TwylaContext) -> Result<Outputs, RenderError> {
    let world = RenderWorld::new(ctx)?;
    world.compile_bundle(&mut Resolver::new(ctx))
}

/// Replace every `<script type="x-twyla-raw-html">..</script>` with its
/// inner body. The workaround for typst's lack of a first-class
/// `html.raw` — see `doc/index.typ` § Resolution pass.
pub fn resolve_raw_html_placeholders(input: &str) -> String {
    let marker = format!(r#"<script type="{RAW_HTML_SCRIPT_TYPE}">"#);
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0;
    while let Some(start) = input[cursor..].find(&marker) {
        let abs = cursor + start;
        let body_start = abs + marker.len();
        let Some(rel_end) = input[body_start..].find("</script>") else {
            // Unterminated — bail by emitting the rest unchanged. Shouldn't
            // happen in practice unless typst's serializer changes.
            break;
        };
        let body_end = body_start + rel_end;
        out.push_str(&input[cursor..abs]);
        out.push_str(&input[body_start..body_end]);
        cursor = body_end + "</script>".len();
    }
    out.push_str(&input[cursor..]);
    out
}

/// A render failure with no source span (setup/layout/bundle problems). The
/// message is shown verbatim — there's no snippet to draw.
pub(crate) fn plain_err(msg: impl Into<String>, kind: RenderErrorKind) -> RenderError {
    let msg = msg.into();
    let html = to_html(&msg);
    RenderError {
        term: format!("error: {msg}"),
        html,
        kind,
    }
}

fn setup_err(msg: impl Into<String>) -> RenderError {
    plain_err(msg, RenderErrorKind::Setup)
}

/// Whether to colorize terminal diagnostics: only when stderr is a tty and
/// `NO_COLOR` is unset (matches `twyla convert`'s color rule).
pub(crate) fn terminal_color() -> bool {
    use std::io::IsTerminal;
    std::io::stderr().is_terminal() && std::env::var_os("NO_COLOR").is_none()
}

/// Render diagnostics to a string via typst-kit's emitter. With `color`, the
/// string carries ANSI escapes; otherwise it's plain text. Emitting into an
/// in-memory buffer only fails on encoding errors, which we don't expect.
pub(crate) fn emit_to_string(
    world: &dyn DiagnosticWorld,
    diags: &[SourceDiagnostic],
    color: bool,
) -> String {
    let mut buf = if color {
        Buffer::ansi()
    } else {
        Buffer::no_color()
    };
    let _ = diagnostics::emit(&mut buf, world, diags, DiagnosticFormat::Human);
    String::from_utf8_lossy(&buf.into_inner()).into_owned()
}

/// Convert an ANSI (or plain) string to an HTML block for the dev server. The
/// crate escapes HTML entities; on the rare conversion failure, fall back to
/// the raw text (browsers render unknown escapes harmlessly).
fn to_html(s: &str) -> String {
    ansi_to_html::convert(s).unwrap_or_else(|_| s.to_string())
}

/// Build a [`RenderError`] from typst compile diagnostics, rendering the rich
/// (colored) block now while the `world` is still alive — see [`RenderError`].
fn compile_err(world: &dyn DiagnosticWorld, errors: &[SourceDiagnostic]) -> RenderError {
    let ansi = emit_to_string(world, errors, true);
    let term = if terminal_color() {
        ansi.clone()
    } else {
        emit_to_string(world, errors, false)
    };
    RenderError {
        html: to_html(&ansi),
        term,
        kind: RenderErrorKind::Compile,
    }
}

/// Emit compile warnings to stderr through the same pretty emitter. Warnings
/// don't block rendering, so they only go to the terminal (not the browser).
fn emit_warnings(world: &dyn DiagnosticWorld, warnings: &[SourceDiagnostic]) {
    if warnings.is_empty() {
        return;
    }
    let choice = if terminal_color() {
        ColorChoice::Always
    } else {
        ColorChoice::Never
    };
    let mut stream = StandardStream::stderr(choice);
    let _ = diagnostics::emit(&mut stream, world, warnings, DiagnosticFormat::Human);
}

/// Long-lived typst compile state.
///
/// Wraps a [`FileStore`] (which handles source/byte caching, dependency
/// tracking via slot-access flags, and in-place stale-source reuse on
/// reset). For `twyla serve`, one instance lives in a
/// [`DevSession`](crate::session::DevSession) so the comemo cache survives
/// between compiles. For one-shot
/// CLI commands, we just build one, compile, drop.
pub struct RenderWorld {
    pub ctx: TwylaContext,
    pub main_id: FileId,
    pub library: LazyHash<Library>,
    pub fonts: FontStore,
    pub files: FileStore<TwylaLoader>,
    /// Where to draw a progress line during compiles: hidden by default; the
    /// CLI sets [`progress::stderr`].
    pub progress: MultiProgress,
}

impl RenderWorld {
    /// Set up a world from a [`TwylaContext`]. The context's `root` is
    /// the typst project root; the virtual main is initialized by
    /// scanning `<root>/content/` through the context.
    ///
    /// Call [`refresh_main`](Self::refresh_main) after files are added
    /// or removed under content/ to regenerate the main; the next
    /// [`compile_bundle`](Self::compile_bundle) picks it up.
    pub fn new(ctx: &TwylaContext) -> Result<Self, RenderError> {
        let ctx = ctx.clone();

        let fonts = load_fonts();

        // Static `FileId` allocated to act as the site "main".
        let main_id = FileId::unique(RootedPath::new(
            VirtualRoot::Project,
            VirtualPath::new("<website>").unwrap(),
        ));

        let loader = TwylaLoader {
            root: ctx.root.clone(),
            observed: Mutex::new(Vec::new()),
            unchanged: Mutex::new(HashMap::new()),
            packages: system_packages(&ctx),
        };

        let mut inputs = Dict::new();
        inputs.insert(
            "base_url".into(),
            ctx.base_url.as_deref().unwrap_or("").into_value(),
        );

        // Build the stdlib, then splice twyla's native builtins into the
        // global scope before freezing it in a LazyHash. This is the
        // supported customization path (the library is `build()`-then-
        // mutate; `global` is a `pub Module` with `scope_mut()`), not a
        // typst fork. See `crate::prelude`.
        let mut library = Library::builder()
            .with_features([Feature::Html, Feature::Bundle].into_iter().collect())
            .with_inputs(inputs)
            .build();
        install_stdlib(&mut library, ctx.reflect, ctx.test_examples);

        Ok(Self {
            ctx,
            main_id,
            library: LazyHash::new(library),
            progress: progress::hidden(),
            fonts,
            files: FileStore::new(loader),
        })
    }

    /// Every file load (project or package, successful or not) since the
    /// last call, as ledger [`Dep`]s stamped at load time. After
    /// `files.reset()`, every file the next compile depends on — including
    /// ones comemo answers from cache, which it re-validates by asking for
    /// the file again — is loaded once more, so calling this after a compile
    /// yields exactly that compile's typst dependencies.
    pub fn take_loads(&self) -> Vec<Dep> {
        std::mem::take(&mut *self.files.loader().observed.lock().unwrap())
    }

    /// Stop reusing earlier reads of the files the watcher reported changed
    /// (all of them, if it lost events), so the next compile reads them
    /// again even if their [`Stamp`] didn't change: where a stamp is only
    /// mtime + length (no ctime/inode off unix), a same-length rewrite that
    /// keeps the mtime would otherwise be served from the cache.
    pub fn forget_reads(&self, changed: &ChangedPaths) {
        let mut unchanged = self.files.loader().unchanged.lock().unwrap();
        if changed.unknown {
            unchanged.clear();
            return;
        }
        for path in &changed.paths {
            let path = std::path::absolute(path).unwrap_or_else(|_| path.clone());
            unchanged.remove(&path);
        }
    }

    /// Swap the cached bytes of an earlier read of `path`, leaving its stamp:
    /// what a stamp-preserving edit looks like to [`TwylaLoader::reuse`].
    #[cfg(test)]
    pub(crate) fn tamper_cached_read(&self, path: &Path, bytes: &[u8]) {
        let mut unchanged = self.files.loader().unchanged.lock().unwrap();
        let entry = unchanged.get_mut(path).expect("path was read and cached");
        entry.1 = Bytes::new(bytes.to_vec());
    }

    /// Compile every routed page in the bundle.
    ///
    /// The `resolver` is caller-owned (not stored in the world): a one-shot
    /// caller passes a fresh one; `serve` reuses one across recompiles so its
    /// store persists. Passing it in keeps these methods `&self` — a field
    /// would force interior mutability, since `self` is also handed to typst as
    /// `&dyn World` for the duration of the compile.
    pub fn compile_bundle(&self, resolver: &mut Resolver) -> Result<Outputs, RenderError> {
        self.compile_bundle_with(&self.ctx.scan_content(), resolver)
    }

    /// [`compile_bundle`](Self::compile_bundle) against a [`ContentScan`] the
    /// caller already took. The dev server scans once and uses the same scan
    /// for this compile and for its watch set, so a page created mid-compile
    /// can't be missing from the bundle yet present in what's watched (or vice
    /// versa).
    pub fn compile_bundle_with(
        &self,
        scan: &ContentScan,
        resolver: &mut Resolver,
    ) -> Result<Outputs, RenderError> {
        // Reads through `FileStore`, so repeated calls hit the comemo
        // cache. Between compiles, call `files.reset()` and
        // `comemo::evict(..)` to invalidate.

        if let Some(err) = &scan.error {
            return Err(setup_err(err.clone()));
        }
        let fileids: Vec<_> = scan
            .pages
            .iter()
            .map(|path| {
                FileId::new(RootedPath::new(
                    VirtualRoot::Project,
                    VirtualPath::virtualize(&self.ctx.root, path)
                        .expect("all paths should be within the root"),
                ))
            })
            .collect();
        let Warned { output, warnings } =
            crate::compile::compile_bundle(&self.ctx, self, &fileids, resolver, &self.progress);
        // Diagnostics can point into files only an asset build loaded (an
        // `asset.typst` sub-document): render those from the build's sources.
        let diag_world = DiagWorld {
            world: self,
            sources: resolver.diag_sources(),
        };
        self.progress
            .suspend(|| emit_warnings(&diag_world, &warnings));

        let CompiledBundle {
            bundle,
            pages,
            assets,
            companions,
        } = output.map_err(|errors| compile_err(&diag_world, &errors))?;

        let mut all = IdHashMap::new();
        let bar = progress::phase(&self.progress, "html", Some(bundle.files.len()));
        let scope = typst_timing::TimingScope::new("serialize html");
        for (path, file) in bundle.files.iter() {
            bar.inc(1);
            let doc = match file {
                BundleFile::Document(BundleDocument::Html(doc)) => doc,
                _ => continue,
            };
            // Typst 0.15 defaults to compact HTML; keep Twyla's existing formatting.
            let raw = typst_html::html(doc, &typst_html::HtmlOptions { pretty: true })
                .map_err(|errors| compile_err(&diag_world, &errors))?;
            // The fixed-point loop must never converge on an unresolved asset
            // URL; if one slips through anyway, say so rather than silently
            // ship a broken link. A warning, not an error: a page may also
            // just quote the placeholder (e.g. documentation about it).
            if raw.contains(crate::asset::ASSET_PENDING) {
                let warning = SourceDiagnostic::warning(
                    Span::detached(),
                    format!(
                        "`/{}` contains `{}`, the URL of an asset that was never resolved",
                        path.get_without_slash(),
                        crate::asset::ASSET_PENDING,
                    ),
                )
                .with_hint("unless the page quotes it on purpose, this is a twyla bug");
                self.progress
                    .suspend(|| emit_warnings(&diag_world, &[warning]));
            }
            if let Err(err) = all.insert_unique(Output::Doc(OutputDoc {
                html: resolve_raw_html_placeholders(&raw),
                output_path: path.get_without_slash().to_owned(),
                meta: None,
            })) {
                return Err(duplication_error(err).0);
            }
        }
        drop((bar, scope));

        for doc in pages {
            let mut out = all.get_mut(doc.output.as_str());
            let Some(Output::Doc(out)) = out.as_deref_mut() else {
                panic!("missing document in bundle with path {}", &doc.output);
            };
            // A redirecting page ships a redirect stub, not its rendered
            // template: the body may still have rendered (it's compiled with
            // the rest of the bundle), but nobody should land on it.
            if let Some(target) = &doc.redirect {
                out.html = redirect_stub(&target.0, doc.title.as_ref());
            }
            out.meta = Some(doc);
        }

        for (path, asset) in assets {
            let companions = asset.built.companions.clone();
            insert_built(&mut all, Output::Asset { path, asset })?;
            for companion in companions {
                insert_built(
                    &mut all,
                    Output::Companion {
                        path: companion.path,
                        emit: companion.emit,
                        sha256: companion.sha256,
                    },
                )?;
            }
        }

        for companion in companions {
            insert_built(
                &mut all,
                Output::Companion {
                    path: companion.path,
                    emit: companion.emit,
                    sha256: companion.sha256,
                },
            )?;
        }

        for out in scan
            .static_files
            .iter()
            .filter_map(|path| self.ctx.static_output(path))
        {
            if let Err(err) = all.insert_unique(out) {
                return Err(duplication_error(err).0);
            }
        }

        add_redirects_file(&mut all)?;

        if all.is_empty() {
            return Err(plain_err(
                "bundle produced no outputs",
                RenderErrorKind::Bundle,
            ));
        }

        Ok(Outputs { all })
    }
}

/// The output-root file collecting every page's
/// [`redirect`](crate::document::TwylaDocument::redirect), in the
/// `/from to status` format Cloudflare Pages and Netlify read.
pub const REDIRECTS_PATH: &str = "_redirects";

/// The page written in place of a redirecting document's rendered body: an
/// instant `<meta http-equiv="refresh">`, a canonical link for crawlers, and a
/// plain link for anyone whose browser doesn't follow the refresh.
pub fn redirect_stub(target: &str, title: Option<&typst::foundations::Content>) -> String {
    let url = escape_attr(target);
    let title = match title {
        Some(title) => escape_attr(&title.plain_text()),
        None => format!("Redirecting to {url}"),
    };
    format!(
        "<!DOCTYPE html>\n\
         <html>\n\
         <head>\n\
         <meta charset=\"utf-8\">\n\
         <title>{title}</title>\n\
         <meta name=\"robots\" content=\"noindex\">\n\
         <link rel=\"canonical\" href=\"{url}\">\n\
         <meta http-equiv=\"refresh\" content=\"0; url={url}\">\n\
         </head>\n\
         <body>\n\
         <p>This page has moved to <a href=\"{url}\">{url}</a>.</p>\n\
         </body>\n\
         </html>\n"
    )
}

/// Escape text for an HTML attribute value (double-quoted) or text node.
fn escape_attr(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// The URL paths a page at bundle `output` is reachable at, for `_redirects`:
/// `blog/post/index.html` → `/blog/post/` and `/blog/post`; `index.html` → `/`;
/// any other file → itself.
pub fn redirect_sources(output: &str) -> Vec<String> {
    if output == "index.html" {
        return vec!["/".to_string()];
    }
    match output.strip_suffix("/index.html") {
        Some(dir) => vec![format!("/{dir}/"), format!("/{dir}")],
        None => vec![format!("/{output}")],
    }
}

/// Collect every redirecting page into one [`REDIRECTS_PATH`] output. A
/// `static/_redirects` is kept, verbatim and first, with twyla's rules
/// appended after it: hosts apply the first matching rule, so hand-written
/// rules win. With no redirecting page, a static `_redirects` ships untouched.
fn add_redirects_file(all: &mut IdHashMap<Output>) -> Result<(), RenderError> {
    let mut rules: Vec<String> = all
        .iter()
        .filter_map(|out| match out {
            Output::Doc(d) => d.meta.as_ref().map(|meta| (&d.output_path, meta)),
            _ => None,
        })
        .filter_map(|(output, meta)| Some((output, meta.redirect.as_ref()?, meta.redirect_status)))
        .flat_map(|(output, target, status)| {
            redirect_sources(output)
                .into_iter()
                .map(move |from| format!("{from} {} {}", target.0, status.0))
        })
        .collect();
    if rules.is_empty() {
        return Ok(());
    }
    rules.sort();

    let mut text = String::new();
    match all.remove(REDIRECTS_PATH) {
        Some(Output::Static(_, src)) => {
            let existing = fs::read_to_string(&src).map_err(|e| {
                setup_err(format!("reading {} to merge redirects: {e}", src.display()))
            })?;
            text.push_str(&existing);
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n');
            }
        }
        Some(other) => {
            let path = other.key().to_string();
            all.insert_unique(other).ok();
            return Err(plain_err(
                format!(
                    "`/{path}` is already an output, so twyla can't write its \
                     redirect rules there"
                ),
                RenderErrorKind::Bundle,
            ));
        }
        None => {}
    }
    text.push_str("# Generated by twyla from `document(redirect: ..)`.\n");
    for rule in rules {
        text.push_str(&rule);
        text.push('\n');
    }
    all.insert_unique(Output::Generated {
        path: REDIRECTS_PATH.to_string(),
        bytes: Bytes::new(text.into_bytes()),
    })
    .ok();
    Ok(())
}

/// Insert an asset or companion output. The same bytes at the same path is
/// one output, not a conflict: two `asset.js` entries sharing a chunk, or two
/// specs that build identical bytes under one name.
fn insert_built(all: &mut IdHashMap<Output>, out: Output) -> Result<(), RenderError> {
    let existing = all.get(out.key()).and_then(Output::digest);
    if existing.is_some() && existing == out.digest() {
        return Ok(());
    }
    all.insert_unique(out)
        .map_err(|err| duplication_error(err).0)
}

/// The error shown when two outputs conflict
fn duplication_error(err: iddqd::errors::DuplicateItem<Output, &Output>) -> (RenderError, Output) {
    let (new, duplicates) = err.into_parts();
    let new_text = match &new {
        Output::Doc(_d) => format_args!("document"), // TODO: source location?
        Output::Asset { asset, .. } => format_args!("asset {:?}", asset.spec),
        Output::Companion { path, .. } => format_args!("asset.js chunk \"{}\"", *path),
        Output::Static(_, p) => format_args!("static file \"{}\"", p.display()),
        Output::Generated { path, .. } => format_args!("generated file \"{}\"", *path),
    };
    let dup_text = match &duplicates[0] {
        Output::Doc(_d) => format_args!("a document"), // TODO: source location?
        Output::Asset { asset, .. } => format_args!("an asset {:?}", asset.spec),
        Output::Companion { path, .. } => format_args!("an asset.js chunk \"{}\"", *path),
        Output::Static(_, p) => format_args!("static file \"{}\"", p.display()),
        Output::Generated { path, .. } => format_args!("generated file \"{}\"", *path),
    };
    (
        plain_err(
            format!("{new_text} conflicts with {dup_text}"),
            RenderErrorKind::Bundle,
        ),
        new,
    )
}

/// Install twyla's native customizations into a freshly built library.
///
/// `reflect` (`--reflect`) splices in the `twyla-reflect` module so twyla's own
/// reference site can introspect its builtins; `test_examples`
/// (`--test-examples`) splices in `twyla-examples` so a docs page can compile +
/// highlight its ` ```example ` blocks. Both are off for normal site builds.
pub fn install_stdlib(library: &mut Library, reflect: bool, test_examples: bool) {
    crate::rules::install(&mut library.rules);
    let global = library.global.scope_mut();
    install_sys(global);
    crate::document::install(global);
    crate::asset::install(global);
    crate::content::install(global);
    if reflect {
        crate::reflect::install(global);
    }
    if test_examples {
        crate::examples::install(global);
    }
}

/// Add Twyla-specific metadata to Typst's existing `sys` module.
fn install_sys(global: &mut Scope) {
    let version = Version::from_iter([
        env!("CARGO_PKG_VERSION_MAJOR").parse::<u32>().unwrap(),
        env!("CARGO_PKG_VERSION_MINOR").parse::<u32>().unwrap(),
        env!("CARGO_PKG_VERSION_PATCH").parse::<u32>().unwrap(),
    ]);

    let mut sys = match global.get("sys").map(|binding| binding.read()) {
        Some(Value::Module(module)) => module.clone(),
        _ => Module::new("sys", Scope::new()),
    };
    sys.scope_mut().define("twyla-version", version);
    global.bind("sys".into(), Binding::detached(sys));
}

/// The embedded fonts, then the system's.
#[cfg(not(test))]
fn load_fonts() -> FontStore {
    let mut fonts = FontStore::new();
    fonts.extend(typst_kit::fonts::embedded());
    fonts.extend(typst_kit::fonts::system());
    fonts
}

/// Test builds: the same fonts in the same order, but the system scan (and
/// parsing the embedded fonts) happens once per test process instead of once
/// per world — it takes seconds in a debug build, and the end-to-end tests
/// (`crate::invariants`) build hundreds of cold worlds.
#[cfg(test)]
fn load_fonts() -> FontStore {
    use std::sync::OnceLock;
    use typst::text::FontInfo;
    use typst_kit::fonts::FontPath;
    type Cached = (Vec<(Font, FontInfo)>, Vec<(PathBuf, u32, FontInfo)>);
    static CACHE: OnceLock<Cached> = OnceLock::new();
    let (embedded, system) = CACHE.get_or_init(|| {
        let embedded = typst_kit::fonts::embedded().collect();
        let system = typst_kit::fonts::system()
            .map(|(font, info)| (font.path, font.index, info))
            .collect();
        (embedded, system)
    });
    let mut fonts = FontStore::new();
    fonts.extend(embedded.iter().cloned());
    fonts.extend(system.iter().map(|(path, index, info)| {
        let font = FontPath {
            path: path.clone(),
            index: *index,
        };
        (font, info.clone())
    }));
    fonts
}

/// The package sources every compile of `ctx` uses — the outer world's
/// loader and each `asset.typst` sub-world alike: local packages from
/// [`TwylaContext::package_dir`] (or the system data dir), downloads cached in
/// the system cache dir, fetched from Typst Universe on a miss.
pub(crate) fn system_packages(ctx: &TwylaContext) -> SystemPackages {
    let data = match &ctx.package_dir {
        Some(dir) => Some(FsPackages::new(dir)),
        None => FsPackages::system_data(),
    };
    SystemPackages::from_parts(
        data,
        FsPackages::system_cache(),
        UniversePackages::new(SystemDownloader::new(concat!(
            "twyla/",
            env!("CARGO_PKG_VERSION"),
        ))),
    )
}

/// Find `spec`'s root directory, recording the lookup as a ledger probe
/// through `record`: the local candidate `<data>/<ns>/<name>/<version>`,
/// whose existence decides the lookup — a missing `@local` package fails
/// until it's installed there, and a local copy overrides a cached download.
/// The answer is derived from that same probe, so it can't disagree with the
/// record. (Downloads land in the cache dir, which only the compile itself
/// writes, so it isn't recorded.)
pub(crate) fn locate_package(
    packages: &SystemPackages,
    spec: &PackageSpec,
    record: &mut dyn FnMut(Dep),
) -> PackageResult<FsRoot> {
    if let Some(data) = packages.data() {
        let dir = data
            .path()
            .join(format!("{}/{}/{}", spec.namespace, spec.name, spec.version));
        let (dep, meta) = ledger::observe_probe(&dir);
        record(dep);
        if meta.is_some() {
            return Ok(FsRoot::new(dir));
        }
    }
    // Not installed locally (as recorded). Go straight to the download cache
    // and Universe — the same steps as `SystemPackages::obtain` after its own
    // local lookup, which isn't repeated: a package installed between the
    // recorded miss and a second lookup would load while the ledger says
    // `Missing`, and the first watch update would rebuild for nothing.
    let Some(cache) = packages.cache() else {
        return Err(PackageError::NotFound(spec.clone()));
    };
    if let Some(root) = cache.obtain(spec) {
        return Ok(root);
    }
    if spec.namespace == UniversePackages::NAMESPACE {
        let mut archive = packages.universe().package(spec)?;
        cache.store(spec, |tempdir| {
            archive
                .unpack(tempdir)
                .map_err(|err| PackageError::MalformedArchive(Some(ecow::eco_format!("{err}"))))
        })?;
        if let Some(root) = cache.obtain(spec) {
            return Ok(root);
        }
    }
    Err(PackageError::NotFound(spec.clone()))
}

/// FileLoader for [`FileStore`]: serves project files from the on-disk
/// project root and package files from the package dirs, recording every
/// load into the ledger as it happens.
pub struct TwylaLoader {
    root: PathBuf,
    /// Every load since the last [`RenderWorld::take_loads`], stamped (and
    /// hashed — the file is in memory anyway) at load time, including failed
    /// ones (so a missing import is polled until it appears). The dev server
    /// builds the typst part of its watch set from these, instead of
    /// stat'ing dependencies after the compile (which can't see a file that
    /// changed in between).
    observed: Mutex<Vec<Dep>>,
    /// Every file read so far that can be reused while unchanged: its read's
    /// [`Dep`] and the bytes. [`FileStore::reset`] makes every file load
    /// again on the next compile; a file whose stamp still matches (and
    /// whose read wasn't [racy](Dep::is_racy)) is served from here instead —
    /// the same trust [`ledger::revalidate`] gives an asset's deps — so a dev
    /// server rebuild doesn't re-read and re-hash (SHA-256 for the ledger,
    /// then typst's own hash of the new `Bytes`) every image and data file
    /// the site's typst code loads. The returned `Bytes` is the same
    /// allocation as before, so typst's cached hash of it carries over too.
    unchanged: Mutex<HashMap<PathBuf, (Dep, Bytes)>>,
    /// See [`system_packages`].
    packages: SystemPackages,
}

impl FileLoader for TwylaLoader {
    fn load(&self, id: FileId) -> FileResult<Bytes> {
        let path = match id.root() {
            VirtualRoot::Project => self.root.join(id.vpath().get_without_slash()),
            VirtualRoot::Package(spec) => {
                locate_package(&self.packages, spec, &mut |dep| self.record(dep))?
                    .resolve(id.vpath())?
            }
        };
        let path = std::path::absolute(&path).unwrap_or(path);
        if let Some(bytes) = self.reuse(&path) {
            return Ok(bytes);
        }
        let (dep, result) = ledger::observe_read(&path);
        let result = result.map(Bytes::new);
        self.remember(&dep, &result);
        // `read` on a directory: typst's own loader reports this specially
        // (`FsRoot::load`); match it. Decided from the recorded observation,
        // not a second lookup.
        let is_dir = matches!(dep.stamp, Stamp::Dir { .. } | Stamp::Unreadable);
        self.record(dep);
        result.map_err(|err| {
            if is_dir {
                FileError::IsDirectory
            } else {
                FileError::from_io(err, &path)
            }
        })
    }
}

impl TwylaLoader {
    fn record(&self, dep: Dep) {
        self.observed.lock().unwrap().push(dep);
    }

    /// The bytes of an earlier read of `path`, if the file is provably
    /// unchanged since (see `unchanged`). Records the earlier read's dep:
    /// its stamp was just re-verified.
    fn reuse(&self, path: &Path) -> Option<Bytes> {
        let unchanged = self.unchanged.lock().unwrap();
        let (dep, bytes) = unchanged.get(path)?;
        if dep.is_racy() || Stamp::now(path) != dep.stamp {
            return None;
        }
        let (dep, bytes) = (dep.clone(), bytes.clone());
        drop(unchanged);
        self.record(dep);
        Some(bytes)
    }

    /// Keep a successful, stable read for [`reuse`](Self::reuse); forget
    /// anything else about the path.
    fn remember(&self, dep: &Dep, result: &io::Result<Bytes>) {
        let mut unchanged = self.unchanged.lock().unwrap();
        match result {
            Ok(bytes) if dep.sha256.is_some() && dep.stamp != Stamp::Unknown && !dep.is_racy() => {
                unchanged.insert(dep.path.clone(), (dep.clone(), bytes.clone()));
            }
            _ => {
                unchanged.remove(&dep.path);
            }
        }
    }
}

/// The world diagnostics are rendered against: the live [`RenderWorld`],
/// except for the files asset builds loaded themselves
/// ([`Resolver::diag_sources`]), which are served from the sources captured
/// by the build. Asking the live world for those would load them into its
/// persistent `FileStore` just to draw a snippet — and could show different
/// bytes than the build saw.
struct DiagWorld<'a> {
    world: &'a RenderWorld,
    sources: std::collections::HashMap<FileId, Source>,
}

impl DiagnosticWorld for DiagWorld<'_> {
    fn name(&self, id: FileId) -> String {
        self.world.name(id)
    }
}

impl World for DiagWorld<'_> {
    fn library(&self) -> &LazyHash<Library> {
        self.world.library()
    }
    fn book(&self) -> &LazyHash<FontBook> {
        self.world.book()
    }
    fn main(&self) -> FileId {
        self.world.main()
    }
    fn source(&self, id: FileId) -> FileResult<Source> {
        match self.sources.get(&id) {
            Some(source) => Ok(source.clone()),
            None => self.world.source(id),
        }
    }
    fn file(&self, id: FileId) -> FileResult<Bytes> {
        match self.sources.get(&id) {
            Some(source) => Ok(Bytes::from_string(source.text().to_owned())),
            None => self.world.file(id),
        }
    }
    fn font(&self, index: usize) -> Option<Font> {
        self.world.font(index)
    }
    fn today(&self, offset: Option<Duration>) -> Option<Datetime> {
        self.world.today(offset)
    }
}

/// Names files for diagnostic snippets. Project files show as their root-
/// relative path; package files are prefixed with the package spec.
impl DiagnosticWorld for RenderWorld {
    fn name(&self, id: FileId) -> String {
        let vpath = id.vpath().get_without_slash();
        match id.root() {
            VirtualRoot::Project => vpath.to_string(),
            VirtualRoot::Package(spec) => format!("{spec}/{vpath}"),
        }
    }
}

impl World for RenderWorld {
    fn library(&self) -> &LazyHash<Library> {
        &self.library
    }
    fn book(&self) -> &LazyHash<FontBook> {
        self.fonts.book()
    }
    fn main(&self) -> FileId {
        self.main_id
    }
    fn source(&self, id: FileId) -> FileResult<Source> {
        self.files.source(id)
    }
    fn file(&self, id: FileId) -> FileResult<Bytes> {
        self.files.file(id)
    }
    fn font(&self, index: usize) -> Option<Font> {
        self.fonts.font(index)
    }
    fn today(&self, _offset: Option<Duration>) -> Option<Datetime> {
        // Stable across runs so AST equivalence diffs aren't perturbed by
        // the wall clock. Bump if we ever start exercising date-dependent
        // logic that needs realistic values.
        Datetime::from_ymd(2026, 5, 17)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_single_placeholder() {
        let s = r#"<div><script type="x-twyla-raw-html"><svg/></script></div>"#;
        assert_eq!(resolve_raw_html_placeholders(s), "<div><svg/></div>");
    }

    #[test]
    fn resolve_multiple_placeholders() {
        let s = r#"a<script type="x-twyla-raw-html">X</script>b<script type="x-twyla-raw-html">Y</script>c"#;
        assert_eq!(resolve_raw_html_placeholders(s), "aXbYc");
    }

    #[test]
    fn resolve_leaves_other_scripts_alone() {
        let s = r#"<script>alert(1)</script><script type="x-twyla-raw-html">RAW</script>"#;
        assert_eq!(
            resolve_raw_html_placeholders(s),
            "<script>alert(1)</script>RAW"
        );
    }

    #[test]
    fn resolve_preserves_internal_newlines() {
        let s = "<script type=\"x-twyla-raw-html\"><svg>\n  <path/>\n</svg></script>";
        assert_eq!(resolve_raw_html_placeholders(s), "<svg>\n  <path/>\n</svg>");
    }

    /// Exercises the multi-document case end-to-end: scan content/,
    /// compile every page in one bundle, verify each routed doc lands
    /// at the expected path AND that intra-doc anchor links are
    /// fragment-only (typst-html resolves `link(<label>)` natively per
    /// document — no slug-aware show rule, no cross-doc URL leak).
    ///
    /// Opt-in via `cargo test -- --ignored` because it depends on the
    /// site repo being present at `$SITE_ROOT` / `~/Src/site`.
    #[test]
    #[ignore]
    fn render_site_smoke() {
        let site = std::env::var_os("TWYLA_ROOT")
            .or_else(|| std::env::var_os("SITE_ROOT"))
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|h| {
                    let mut p = PathBuf::from(h);
                    p.push("Src/site");
                    p
                })
            })
            .expect("TWYLA_ROOT, SITE_ROOT, or HOME");
        let ctx = TwylaContext::new(&site, None).expect("TwylaContext");
        let outputs = render_site(&ctx).expect("render_site");
        let paths: Vec<String> = outputs.docs().map(|d| d.output_path.clone()).collect();
        assert!(
            paths.iter().any(|p| p == "guis-1/index.html"),
            "missing guis-1 in {paths:?}",
        );
        assert!(
            paths.iter().any(|p| p == "guis-2/index.html"),
            "missing guis-2 in {paths:?}",
        );
        assert!(
            paths.iter().any(|p| p == "guis-3/index.html"),
            "missing guis-3 in {paths:?}",
        );
        // Per-doc anchor links: guis-1 has an intra-doc link to
        // <hybrid-mode>, guis-3 has two intra-doc links to <streams>
        // and <stream-based-reactivity>. The label-based form resolves
        // to a fragment-only href via typst-html's introspector — no
        // absolutization, and crucially no cross-doc leak (a prior
        // `query(<twyla-page>).first()` design always returned the
        // first slug, so all anchor links pointed at guis-1).
        let intra_doc_expectations: &[(&str, &[&str])] = &[
            ("guis-1/index.html", &["href=\"#hybrid-mode\""]),
            (
                "guis-3/index.html",
                &["href=\"#streams\"", "href=\"#stream-based-reactivity\""],
            ),
        ];
        for (path, expected_anchors) in intra_doc_expectations {
            let doc = outputs
                .docs()
                .find(|d| d.output_path == *path)
                .unwrap_or_else(|| panic!("missing {path}"));
            for anchor in *expected_anchors {
                assert!(
                    doc.html.contains(anchor),
                    "{path} missing expected intra-doc anchor {anchor:?}",
                );
            }
            // Anchor-only links must not appear in absolutized form
            // (that was the latent bug — show-rule absolutization
            // against the wrong slug).
            assert!(
                !doc.html.contains("samsartor.com/guis-1/#"),
                "{path} contains absolutized anchor — label scope leak",
            );
            assert!(
                !doc.html.contains("samsartor.com/guis-3/#"),
                "{path} contains absolutized anchor — label scope leak",
            );
        }
    }
}
