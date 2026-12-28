//! Render typst content to HTML via the bundle export feature.
//!
//! [`RenderWorld`] is the persistent compile state — typst-kit's
//! [`FileStore`] backs the file/source caches, dependency tracking, and
//! the stale-source-reuse optimization. Long-lived instances (used by
//! `twyla serve`) keep their comemo cache across compiles; one-shot
//! callers (`build`, `check`, `render`) just construct a fresh world,
//! compile once, and drop it.

use crate::output::{OutputAsset, OutputCompanion, OutputGenerated};

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::{fmt, fs, io};

use comemo::Track;
use iddqd::IdHashMap;
use indicatif::MultiProgress;

use typst::diag::{FileError, FileResult, SourceDiagnostic, Warned};
use typst::foundations::{
    Binding, Bytes, Datetime, Dict, Duration, IntoValue, Module, Scope, Value, Version,
};
use typst::syntax::{FileId, RootedPath, Source, Span, VirtualPath, VirtualRoot};
use typst::text::{Font, FontBook};
use typst::utils::LazyHash;
use typst::{Library, LibraryExt, World};
use typst_bundle::{BundleDocument, BundleFile};
use typst_kit::diagnostics::termcolor::{Buffer, ColorChoice, StandardStream};
use typst_kit::diagnostics::{self, DiagnosticFormat, DiagnosticWorld};
use typst_kit::files::{FileLoader, FileStore};
use typst_kit::fonts::FontStore;
use typst_kit::packages::SystemPackages;
use typst_library::Feature;
use typst_library::engine::{Route, Sink, Traced};

use twyla_core::fs::{ChangedPaths, Stamp};
use twyla_core::ledger::{self, Dep};
use twyla_core::template::{
    FileRoots, external_template_entry_id, implicit_template_entry_id, strip_template_prefix,
};

use crate::compile::CompiledBundle;
use crate::progress;
use crate::resolver::Resolver;
use twyla_core::project::{ContentScan, TwylaContext};

pub use crate::output::{Output, OutputDoc, Outputs};
pub use twyla_core::emit::Emit;
pub(crate) use twyla_core::packages::locate_package;

pub(crate) fn system_packages(ctx: &TwylaContext) -> SystemPackages {
    twyla_core::packages::system_packages(ctx.package_dir.as_deref())
}

/// A pre-rendered render/compile failure.
///
/// Compile failures are formatted through typst-kit's diagnostic emitter
/// (the same one `typst-cli` uses): colored source snippets, carets, and
/// hints. Because the emitter borrows the [`World`] to look up source files,
/// the rendering happens *here*, at the failure site, while the world is
/// still alive — the dev server, which holds the error long after the world
/// is dropped, can't render it lazily.
///
/// [`std::fmt::Display`] prints the terminal diagnostic. [`Self::html`] returns
/// the corresponding markup for the dev server's error page.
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
    /// The compile panicked. Caught by the dev server's `RenderSession` so a twyla
    /// bug shows up in the browser instead of killing hot reload.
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

/// Compile every page under `<root>/content/` into the full set of
/// [`Outputs`] (pages, assets, static files).
///
/// One-shot wrapper: builds a fresh [`RenderWorld`], compiles, drops.
/// `twyla serve` skips this and reuses a long-lived world directly so
/// the comemo cache survives between requests.
pub fn render_site(ctx: &TwylaContext) -> Result<Outputs, RenderError> {
    let world = RenderWorld::new(ctx)?;
    world.render()
}

/// Render a site and also return the captured [`FeedLintInfo`](crate::lint::FeedLintInfo)
/// and feed lint diagnostics (for integration tests).
#[cfg(feature = "test-support")]
#[doc(hidden)]
pub fn render_site_with_feed_lints(
    ctx: &TwylaContext,
) -> Result<
    (
        Outputs,
        Vec<crate::lint::FeedLintInfo>,
        Vec<SourceDiagnostic>,
    ),
    RenderError,
> {
    let world = RenderWorld::new(ctx)?;
    let mut resolver = Resolver::new(&world.ctx);
    world.compile_bundle_detailed(&world.ctx.scan_content(), &mut resolver)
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
/// reset). For `twyla serve`, one instance lives in a `RenderSession` so the
/// comemo cache survives between compiles. For one-shot
/// CLI commands, we just build one, compile, drop.
pub struct RenderWorld {
    pub(crate) ctx: TwylaContext,
    pub(crate) main_id: FileId,
    /// Base Twyla stdlib (without the `template` module), used to evaluate the
    /// template entry point so it can never bootstrap itself recursively.
    pub(crate) library: LazyHash<Library>,
    /// Cached content library with the evaluated `template` module bound in
    /// global scope, reused across watch rebuilds while the module is unchanged.
    content_library_cache: Mutex<Option<(Module, Arc<LazyHash<Library>>)>>,
    pub(crate) fonts: FontStore,
    pub(crate) files: FileStore<TwylaLoader>,
    /// Where to draw a progress line during compiles: hidden by default; the
    /// CLI sets [`progress::stderr`].
    pub(crate) progress: MultiProgress,
}

impl RenderWorld {
    /// Render with a fresh asset resolver. Use [`crate::RenderSession`] for repeated builds.
    pub fn render(&self) -> Result<Outputs, RenderError> {
        self.compile_bundle(&mut Resolver::new(&self.ctx))
    }

    /// Select where compilation progress is displayed.
    pub fn set_progress(&mut self, progress: MultiProgress) {
        self.progress = progress;
    }

    /// Load fonts and packages for a project. [`Self::render`] scans the
    /// content directory when the build starts.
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
            template_root: ctx.template.clone(),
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
            content_library_cache: Mutex::new(None),
            progress: progress::hidden(),
            fonts,
            files: FileStore::new(loader),
        })
    }

    /// Evaluate the active template's `lib.typ` against the base Twyla library
    /// (without `template` in scope, avoiding recursive bootstrap) and return
    /// its exports as an actual Typst module named `template`.
    ///
    /// - Explicit `--template <dir>`: loads `/__twyla_template__/lib.typ` and
    ///   errors if missing, unreadable, or invalid.
    /// - Implicit mode (`ctx.template` is `None`): probes
    ///   `<root>/templates/lib.typ` (recording the probe so watch mode notices
    ///   appearance/removal) and returns an empty `template` module when absent.
    fn evaluate_template(&self) -> Result<Module, RenderError> {
        let entry_id = match &self.ctx.template {
            Some(dir) => {
                let id = external_template_entry_id();
                match self.source(id) {
                    Ok(_) => Some(id),
                    Err(FileError::NotFound(_)) => {
                        return Err(setup_err(format!(
                            "template `{}` is missing `lib.typ`",
                            dir.display()
                        )));
                    }
                    Err(err) => {
                        return Err(setup_err(format!(
                            "cannot load template `{}`: {err}",
                            dir.display()
                        )));
                    }
                }
            }
            None => {
                let lib_path = self.ctx.templates_dir().join("lib.typ");
                let (dep, meta) = ledger::observe_probe(&lib_path);
                self.files.loader().record(dep);
                if meta.is_some_and(|m| m.is_file()) {
                    Some(implicit_template_entry_id())
                } else {
                    None
                }
            }
        };

        let Some(entry_id) = entry_id else {
            return Ok(Module::new("template", Scope::new()));
        };

        let source = self.source(entry_id).map_err(|err| {
            setup_err(format!(
                "cannot load template `{}`: {err}",
                self.name(entry_id)
            ))
        })?;
        let traced = Traced::default();
        let mut sink = Sink::new();
        let evaluated = typst_eval::eval(
            (self as &dyn World).track(),
            &self.library,
            traced.track(),
            sink.track_mut(),
            Route::default().track(),
            &source,
        );
        let warnings = sink.warnings();
        self.progress.suspend(|| emit_warnings(self, &warnings));
        let module = evaluated.map_err(|errors| compile_err(self, &errors))?;
        Ok(Module::new("template", module.scope().clone()))
    }

    /// Return the content library with `template` bound to `template_module`,
    /// reusing the cached `LazyHash<Library>` when the module is unchanged.
    fn content_library(&self, template_module: &Module) -> Arc<LazyHash<Library>> {
        let mut cache = self.content_library_cache.lock().unwrap();
        if let Some((cached_mod, cached_lib)) = cache.as_ref()
            && cached_mod == template_module
        {
            return Arc::clone(cached_lib);
        }
        let mut library = (*self.library).clone();
        library.global.scope_mut().bind(
            "template".into(),
            Binding::detached(Value::Module(template_module.clone())),
        );
        let library = Arc::new(LazyHash::new(library));
        *cache = Some((template_module.clone(), Arc::clone(&library)));
        library
    }

    /// Every file load (project or package, successful or not) since the
    /// last call, as ledger [`Dep`]s stamped at load time. After
    /// `files.reset()`, every file the next compile depends on — including
    /// ones comemo answers from cache, which it re-validates by asking for
    /// the file again — is loaded once more, so calling this after a compile
    /// yields exactly that compile's typst dependencies.
    pub(crate) fn take_loads(&self) -> Vec<Dep> {
        std::mem::take(&mut *self.files.loader().observed.lock().unwrap())
    }

    /// Stop reusing earlier reads of the files the watcher reported changed
    /// (all of them, if it lost events), so the next compile reads them
    /// again even if their [`Stamp`] didn't change: where a stamp is only
    /// mtime + length (no ctime/inode off unix), a same-length rewrite that
    /// keeps the mtime would otherwise be served from the cache.
    pub(crate) fn forget_reads(&self, changed: &ChangedPaths) {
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
    pub(crate) fn compile_bundle(&self, resolver: &mut Resolver) -> Result<Outputs, RenderError> {
        self.compile_bundle_with(&self.ctx.scan_content(), resolver)
    }

    #[cfg(test)]
    pub(crate) fn compile_bundle_raw(
        &self,
        resolver: &mut Resolver,
    ) -> Result<CompiledBundle, RenderError> {
        let scan = self.ctx.scan_content();
        if let Some(err) = &scan.error {
            return Err(setup_err(err.clone()));
        }
        let template_module = self.evaluate_template()?;
        let content_world = ContentWorld {
            world: self,
            library: self.content_library(&template_module),
        };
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
        let Warned { output, .. } = crate::compile::compile_bundle(
            &self.ctx,
            &content_world,
            &template_module,
            &fileids,
            resolver,
            &self.progress,
        );
        let diag_world = DiagWorld {
            world: self,
            sources: resolver.diag_sources(),
        };
        output.map_err(|errors| compile_err(&diag_world, &errors))
    }

    /// [`compile_bundle`](Self::compile_bundle) against a [`ContentScan`] the
    /// caller already took. The dev server scans once and uses the same scan
    /// for this compile and for its watch set, so a page created mid-compile
    /// can't be missing from the bundle yet present in what's watched (or vice
    /// versa).
    pub(crate) fn compile_bundle_with(
        &self,
        scan: &ContentScan,
        resolver: &mut Resolver,
    ) -> Result<Outputs, RenderError> {
        self.compile_bundle_detailed(scan, resolver)
            .map(|(outputs, _, _)| outputs)
    }

    fn compile_bundle_detailed(
        &self,
        scan: &ContentScan,
        resolver: &mut Resolver,
    ) -> Result<
        (
            Outputs,
            Vec<crate::lint::FeedLintInfo>,
            Vec<SourceDiagnostic>,
        ),
        RenderError,
    > {
        // Reads through `FileStore`, so repeated calls hit the comemo
        // cache. Between compiles, call `files.reset()` and
        // `comemo::evict(..)` to invalidate.

        if let Some(err) = &scan.error {
            return Err(setup_err(err.clone()));
        }

        let template_module = self.evaluate_template()?;
        let content_world = ContentWorld {
            world: self,
            library: self.content_library(&template_module),
        };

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
        let Warned { output, warnings } = crate::compile::compile_bundle(
            &self.ctx,
            &content_world,
            &template_module,
            &fileids,
            resolver,
            &self.progress,
        );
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
            #[cfg(test)]
                iterations: _,
            feeds,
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
                html: raw,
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
            out.meta = Some(doc);
        }

        // Lint every page's final HTML and every built feed. Warnings only: a
        // lint never fails the build. A page warning's span is only looked up
        // once a lint fires.
        let mut lint_warnings: Vec<SourceDiagnostic> = all
            .iter()
            .filter_map(|out| match out {
                Output::Doc(d) => d.meta.as_ref().map(|meta| (d, meta)),
                _ => None,
            })
            .flat_map(|(d, meta)| {
                let page = crate::lint::Page::new(
                    &d.output_path,
                    &d.html,
                    meta,
                    self.ctx.base_url.as_deref(),
                );
                crate::lint::lint_page(&page, || crate::lint::page_span(&diag_world, meta))
            })
            .collect();
        let mut feed_lint_warnings = Vec::new();
        for feed in &feeds {
            feed_lint_warnings.extend(crate::lint::lint_feed(feed, self.ctx.base_url.as_deref()));
        }
        lint_warnings.extend(feed_lint_warnings.iter().cloned());
        self.progress
            .suspend(|| emit_warnings(&diag_world, &lint_warnings));

        for (path, asset) in assets {
            let companions = asset.built.companions.clone();
            insert_built(&mut all, Output::Asset(OutputAsset { path, asset }))?;
            for companion in companions {
                insert_built(
                    &mut all,
                    Output::Companion(OutputCompanion {
                        path: companion.path,
                        emit: companion.emit,
                        sha256: companion.sha256,
                    }),
                )?;
            }
        }

        for companion in companions {
            insert_built(
                &mut all,
                Output::Companion(OutputCompanion {
                    path: companion.path,
                    emit: companion.emit,
                    sha256: companion.sha256,
                }),
            )?;
        }

        for out in scan
            .static_files
            .iter()
            .filter_map(|path| self.ctx.static_output(path))
            .map(Output::from)
        {
            if let Err(err) = all.insert_unique(out) {
                return Err(duplication_error(err).0);
            }
        }

        add_redirects_file(&mut all, &diag_world)?;

        if all.is_empty() {
            return Err(plain_err(
                "bundle produced no outputs",
                RenderErrorKind::Bundle,
            ));
        }

        Ok((Outputs::from(all), feeds, feed_lint_warnings))
    }
}

/// Collect every redirecting page into one
/// [`REDIRECTS_PATH`](crate::redirect::REDIRECTS_PATH) output (see
/// [`crate::redirect::file_text`]). A `static/_redirects` is kept, verbatim
/// and first, with twyla's rules appended after it: Cloudflare Pages applies
/// the first matching rule, so hand-written rules win. With no redirecting
/// page, a static `_redirects` ships untouched.
fn add_redirects_file(all: &mut IdHashMap<Output>, world: &DiagWorld) -> Result<(), RenderError> {
    use crate::redirect::{REDIRECTS_PATH, file_text, rules};

    let mut lines = Vec::new();
    let mut errors = Vec::new();
    for out in all.iter() {
        let Output::Doc(d) = out else { continue };
        let Some(meta) = &d.meta else { continue };
        let Some(target) = &meta.redirect else {
            continue;
        };
        match rules(&d.output_path, target, meta.redirect_status) {
            Ok(rules) => lines.extend(rules),
            Err(msg) => errors.push(
                SourceDiagnostic::error(
                    crate::lint::page_span(world, meta),
                    format!("can't write a `_redirects` rule for this page: {msg}"),
                )
                .with_hint("give the page an `output:` path without these characters"),
            ),
        }
    }
    if !errors.is_empty() {
        return Err(compile_err(world, &errors));
    }
    if lines.is_empty() {
        return Ok(());
    }
    lines.sort();

    let existing = match all.remove(REDIRECTS_PATH) {
        Some(Output::Static(twyla_core::StaticFile { path: src, .. })) => {
            Some(fs::read_to_string(&src).map_err(|e| {
                setup_err(format!("reading {} to merge redirects: {e}", src.display()))
            })?)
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
        None => None,
    };
    all.insert_unique(Output::Generated(OutputGenerated {
        path: REDIRECTS_PATH.to_string(),
        bytes: Bytes::new(file_text(existing.as_deref(), &lines).into_bytes()),
    }))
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
        Output::Asset(OutputAsset { asset, .. }) => format_args!("asset {:?}", asset.spec),
        Output::Companion(OutputCompanion { path, .. }) => {
            format_args!("asset.js chunk \"{}\"", *path)
        }
        Output::Static(twyla_core::StaticFile { path: p, .. }) => {
            format_args!("static file \"{}\"", p.display())
        }
        Output::Generated(OutputGenerated { path, .. }) => {
            format_args!("generated file \"{}\"", *path)
        }
    };
    let dup_text = match &duplicates[0] {
        Output::Doc(_d) => format_args!("a document"), // TODO: source location?
        Output::Asset(OutputAsset { asset, .. }) => format_args!("an asset {:?}", asset.spec),
        Output::Companion(OutputCompanion { path, .. }) => {
            format_args!("an asset.js chunk \"{}\"", *path)
        }
        Output::Static(twyla_core::StaticFile { path: p, .. }) => {
            format_args!("static file \"{}\"", p.display())
        }
        Output::Generated(OutputGenerated { path, .. }) => {
            format_args!("generated file \"{}\"", *path)
        }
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
pub(crate) fn install_stdlib(library: &mut Library, reflect: bool, test_examples: bool) {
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
#[cfg(not(any(test, feature = "test-support")))]
fn load_fonts() -> FontStore {
    let mut fonts = FontStore::new();
    fonts.extend(typst_kit::fonts::embedded());
    fonts.extend(typst_kit::fonts::system());
    fonts
}

/// Test builds: the same fonts in the same order, but the system scan (and
/// parsing the embedded fonts) happens once per test process instead of once
/// per world — it takes seconds in a debug build, and the end-to-end tests
/// build hundreds of cold worlds.
#[cfg(any(test, feature = "test-support"))]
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

/// FileLoader for [`FileStore`]: serves project files from the on-disk
/// project root and package files from the package dirs, recording every
/// load into the ledger as it happens.
pub(crate) struct TwylaLoader {
    root: PathBuf,
    template_root: Option<PathBuf>,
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
            VirtualRoot::Project => {
                let rec = ledger::DepRecorder::new();
                FileRoots::new(&self.root, self.template_root.as_deref())
                    .resolve_tracked(id, &rec)
                    .inspect_err(|_| {
                        for dep in rec.take() {
                            self.record(dep);
                        }
                    })?
            }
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

/// World view used while compiling content pages: delegates all files, fonts,
/// and dates to the parent [`RenderWorld`], while exposing the content library
/// that carries the evaluated `template` module.
struct ContentWorld<'a> {
    world: &'a RenderWorld,
    library: Arc<LazyHash<Library>>,
}

impl World for ContentWorld<'_> {
    fn library(&self) -> &LazyHash<Library> {
        &self.library
    }
    fn book(&self) -> &LazyHash<FontBook> {
        self.world.book()
    }
    fn main(&self) -> FileId {
        self.world.main()
    }
    fn source(&self, id: FileId) -> FileResult<Source> {
        self.world.source(id)
    }
    fn file(&self, id: FileId) -> FileResult<Bytes> {
        self.world.file(id)
    }
    fn font(&self, index: usize) -> Option<Font> {
        self.world.font(index)
    }
    fn today(&self, offset: Option<Duration>) -> Option<Datetime> {
        self.world.today(offset)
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
            VirtualRoot::Project => {
                if self.ctx.template.is_some()
                    && let Some(sub) = strip_template_prefix(vpath)
                {
                    format!("<template>/{sub}")
                } else {
                    vpath.to_string()
                }
            }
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
