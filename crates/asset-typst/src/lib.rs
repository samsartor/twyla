//! `asset.typst` — compile a typst document and emit it as a fingerprinted
//! asset in a chosen format (`svg` / `png` / `pdf` / `html`).
//!
//! The source is either a project `.typ` file (a path) or an inline `content`
//! value:
//!
//! ```typ
//! // A standalone document compiled to PDF (e.g. a résumé):
//! #context html.elem("a", attrs: (href: asset.typst("/resume/cv.typ", format: "pdf").url()))[CV]
//!
//! // Inline content rendered to a vector icon, inlined via raw-html:
//! #context raw-html(asset.typst(circle(fill: blue), format: "svg").read())
//! ```
//!
//! **Assets compile as plain, stock typst** — a stock [`Library`] *without*
//! twyla's builtins (`document` / `asset` / `content` / the native HTML rules).
//! A typst asset can't cross-link into the site or read `#document`; it's a
//! self-contained artifact whose output is a pure function of its source +
//! format. That purity is what lets it ride the same asset cache key as
//! every other asset (proven by the two jj-workspace spikes: a stock-library
//! compile is byte-deterministic, and inheriting the site library instead
//! silently leaks unresolved-asset placeholders). The compile still runs *in
//! the same process*, delegating file/font/package loading to the live world —
//! so `#import`s, `@preview` packages, real diagnostics, and hot-reload all
//! work.
//!
//! Mechanism: a path source compiles the real project file as `main`; an inline
//! content value is already evaluated, so it skips eval and goes straight into
//! typst's relayout loop (`compile_content`). Every build shares one stock
//! library (`stock_library`), so comemo can reuse work across builds.
//! `svg`/`png`/`pdf` compile to a [`PagedDocument`] and serialize via
//! `typst_svg` / `typst_render` / `typst_pdf`; `html` compiles to an
//! [`HtmlDocument`] like the rest of the site. Project files the sub-compile
//! loads (the document, its imports, images it embeds) are read *by the
//! sub-world itself*, through the resolver's [`DepRecorder`] — not through the
//! live world's `FileStore` — so each lands in the asset's ledger deps with the
//! stamp and hash of exactly the bytes the compile used (the typst-native
//! analogue of sass's `RecordingFs`), and nothing stays resident once the build
//! is done. Editing the document or any of its imports re-triggers a rebuild.
//! Package files are read the same way, after a recorded package lookup, so
//! installing a missing `@local` package (or editing one) invalidates the asset
//! too.
//!
//! The sub-compile's warnings are kept with the cached entry, and the sources
//! its diagnostics point into are captured from the build and kept alongside
//! (`diag_sources`), so rendering a snippet never loads a sub-document file
//! into the live world's persistent `FileStore`.

use std::path::Path;
use std::sync::{Arc, LazyLock};

use comemo::{Track, Tracked};
use ecow::{EcoString, eco_format, eco_vec};
use twyla_core::asset::{ASSET_PENDING, Built, StableFileId, sha256};
use twyla_core::emit::Emit;
use twyla_core::ledger::DepRecorder;
use twyla_core::packages::RecordingWorld;
use twyla_core::template::FileRoots;
use typst::{Library, LibraryExt, World};
use typst_html::HtmlDocument;
use typst_kit::packages::SystemPackages;
use typst_layout::PagedDocument;
use typst_library::Feature;
use typst_library::diag::{SourceDiagnostic, SourceResult, Warned};
use typst_library::engine::{Engine, Route, Sink, Traced};
use typst_library::foundations::{
    Bytes, Cast, Content, Output, PathOrStr, StyleChain, Target, TargetElem, cast,
};
use typst_library::introspection::{EmptyIntrospector, Introspector, MAX_ITERS, analyze};
use typst_library::layout::Abs;
use typst_pdf::PdfOptions;
use typst_syntax::{FileId, RootedPath, Source, Span, VirtualPath, VirtualRoot};
use typst_utils::{LazyHash, Protected};

/// The `source` field's value: a path to a project `.typ` file, or an inline
/// `content` value. A string casts to [`Path`](Self::Path) (a path, *not* text
/// content); any other content casts to [`Content`](Self::Content).
#[derive(Debug, Clone, PartialEq, Hash)]
pub enum TypstSource {
    /// A path to a `.typ` file, resolved relative to the calling file.
    Path(PathOrStr),
    /// An inline content value.
    Content(Content),
}

cast! {
    TypstSource,
    self => match self {
        Self::Path(v) => v.into_value(),
        Self::Content(v) => v.into_value(),
    },
    // `PathOrStr` captures strings/paths first, so a string argument is a path
    // (not auto-coerced to text content); everything else content-y is content.
    v: PathOrStr => Self::Path(v),
    v: Content => Self::Content(v),
}

/// The resolved document source carried in [`TypstSpec`]: a project file id,
/// or a captured content value (content-addressed, like raw bytes).
#[derive(Debug, Clone, Hash)]
pub enum TypstInput {
    /// A project `.typ` file, compiled as `main` (read + watched).
    File(FileId),
    /// An inline content value, compiled through a synthetic `main`.
    Content(Content),
}

/// Content-addressed: two inline contents are the same input iff their
/// typst hashes are equal. Typst's own `Content` equality is much looser than
/// its `Hash` (it skips each element's location, label and span, among
/// others), so a derived `PartialEq` would let two specs that hash apart
/// compare equal. That breaks every map keyed by a spec: a lookup could land
/// on an *equal* entry for a different spec (a bucket-tag collision is
/// enough), skip the build, and leave the spec unresolved in the hash-keyed
/// introspector — shipping a pending URL.
impl PartialEq for TypstInput {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::File(a), Self::File(b)) => a == b,
            (Self::Content(a), Self::Content(b)) => {
                typst_utils::hash128(a) == typst_utils::hash128(b)
            }
            _ => false,
        }
    }
}

impl Eq for TypstInput {}

/// A file serializes as its stable id. Inline content has no stable
/// serialization (its typst hash covers vtable addresses and interned
/// spans), so it serializes as an explicit placeholder carrying that
/// process-local hash: enough to keep distinct contents' cache entries apart
/// within one run, never meaningful in another. Such a spec is
/// [unstable](TypstSpec::is_stable), and the cache never loads one back.
impl serde::Serialize for TypstInput {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut map = s.serialize_map(Some(1))?;
        match self {
            Self::File(id) => map.serialize_entry("file", &StableFileId(*id))?,
            Self::Content(content) => map.serialize_entry(
                "content",
                &serde_json::json!({
                    "unstable-hash": format!("{:032x}", typst_utils::hash128(content)),
                }),
            )?,
        }
        map.end()
    }
}

/// Output format for a compiled typst asset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Cast, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Format {
    /// Scalable vector graphics (pages laid out, merged into one SVG).
    Svg,
    /// Raster PNG (rendered at `ppi` pixels per inch, pages stacked).
    Png,
    /// PDF document.
    Pdf,
    /// HTML document, compiled like the site's own pages.
    Html,
}

impl Format {
    /// The output file extension (also the static server's Content-Type key).
    pub fn ext(self) -> &'static str {
        match self {
            Format::Svg => "svg",
            Format::Png => "png",
            Format::Pdf => "pdf",
            Format::Html => "html",
        }
    }
}

/// Concrete specification for a compiled Typst document asset (`asset.typst`).
#[derive(Clone, PartialEq, Eq, Hash, Debug, serde::Serialize)]
pub struct TypstSpec {
    pub input: TypstInput,
    pub format: Format,
    /// `png` resolution in pixels per inch. Normalized to `0` for the other
    /// formats, so it never fragments their output.
    pub ppi: i64,
    /// Minify `svg` output. Normalized to `false` for the other formats.
    pub minify: bool,
}

impl TypstSpec {
    /// Construct a [`TypstSpec`], normalizing format-specific fields so unused
    /// options never fragment the cache key.
    pub fn new(input: TypstInput, format: Format, ppi: i64, minify: bool) -> Self {
        Self {
            input,
            format,
            ppi: match format {
                Format::Png => ppi,
                _ => 0,
            },
            minify: match format {
                Format::Svg => minify,
                _ => false,
            },
        }
    }

    /// Whether this spec's serialized form means the same thing in every
    /// process, so a cache entry written for it can be loaded back by a later
    /// run. Inline content serializes as a process-local placeholder.
    pub fn is_stable(&self) -> bool {
        !matches!(self.input, TypstInput::Content(_))
    }
}

/// Compile a typst document and serialize it to `spec.format`.
///
/// Runs in-process against a **stock** [`Library`] (no twyla builtins), with
/// fonts and the date delegated to the live `world`. A path source compiles
/// the real project file as `main`; an inline content value is bound into the
/// stock global scope and compiled through a one-line synthetic `main`. Every
/// project and package file the sub-compile reads goes through `rec`.
///
/// The sub-compile's warnings go to `warnings`. The sources the build's
/// diagnostics (warnings, or the returned errors) point into are pushed to
/// `diag_sources`, for rendering them later without the live world.
#[allow(clippy::too_many_arguments)]
pub fn build(
    world: Tracked<dyn World + '_>,
    spec: &TypstSpec,
    roots: FileRoots<'_>,
    packages: &SystemPackages,
    span: Span,
    rec: &DepRecorder,
    warnings: &mut Vec<SourceDiagnostic>,
    diag_sources: &mut Vec<Source>,
) -> SourceResult<Built> {
    let TypstSpec {
        input,
        format,
        ppi,
        minify,
    } = spec;
    let (format, ppi, minify) = (*format, *ppi, *minify);
    let (main_id, main_src, stem, content) = match input {
        TypstInput::File(file) => {
            // Compile the real project file as `main`; the sub-world reads it
            // (and its imports) through the recorder.
            let stem = Path::new(file.vpath().get_without_slash())
                .file_stem()
                .and_then(|s| s.to_str())
                .map(str::to_owned);
            (*file, None, stem, None)
        }
        TypstInput::Content(content) => {
            // Already-evaluated content is laid out directly (see
            // `compile_content`); the empty main is never evaluated, it just
            // gives the world a `main`. No file stem → hash-only output name.
            let id = FileId::new(RootedPath::new(
                VirtualRoot::Project,
                VirtualPath::new("__twyla_inline__.typ").unwrap(),
            ));
            let src = Source::new(id, EcoString::new().into());
            (id, Some(src), None, Some(content))
        }
    };

    let subworld = RecordingWorld::new(
        world,
        stock_library(),
        main_id,
        main_src,
        roots,
        packages,
        rec,
    );

    let mut sub_warnings = Vec::new();
    let result = serialize(
        &subworld,
        content,
        format,
        ppi,
        minify,
        span,
        &mut sub_warnings,
    );
    // Capture the sources of everything the sub-compile has to say, while
    // the sub-world still holds them.
    let errors = result.as_ref().err().map(|e| e.as_slice()).unwrap_or(&[]);
    subworld.capture_sources(errors.iter().chain(&sub_warnings), diag_sources);
    warnings.extend(sub_warnings);
    let bytes = result?;

    // A pending placeholder must never ship: the subcompile can't resolve
    // it, so it's an error (in any text format it could appear in).
    if bytes
        .windows(ASSET_PENDING.len())
        .any(|window| window == ASSET_PENDING.as_bytes())
    {
        return Err(eco_vec![
            SourceDiagnostic::error(
                span,
                "a Twyla asset inside this `asset.typst` document could not be resolved",
            )
            .with_hint(
                "`asset.typst` compiles with stock Typst; content constructed outside it can \
                 carry Twyla calls into the subcompile, but nested asset requests are not part \
                 of the surrounding site's discovery loop",
            )
            .with_hint("use an inline `document(..)` when the generated HTML needs Twyla assets")
        ]);
    }

    let bytes = Bytes::new(bytes);
    Ok(Built {
        sha256: sha256(&bytes),
        emit: Emit::Bytes(bytes),
        ext: Some(format.ext().to_owned()),
        stem,
        dimensions: None,
        elem_id: None,
        output_path: None,
        companions: Vec::new(),
        preload: Vec::new(),
    })
}

/// Compile the sub-document and serialize it to `format`. The sub-compile's
/// warnings go to `warnings`.
fn serialize(
    world: &RecordingWorld,
    content: Option<&Content>,
    format: Format,
    ppi: i64,
    minify: bool,
    span: Span,
    warnings: &mut Vec<SourceDiagnostic>,
) -> SourceResult<Vec<u8>> {
    Ok(match format {
        Format::Html => {
            let Warned {
                output,
                warnings: w,
            } = compile::<HtmlDocument>(world, content);
            warnings.extend(w);
            typst_html::html(&output?, &typst_html::HtmlOptions { pretty: true })?.into_bytes()
        }
        Format::Svg | Format::Png | Format::Pdf => {
            let Warned {
                output,
                warnings: w,
            } = compile::<PagedDocument>(world, content);
            warnings.extend(w);
            let doc = output?;
            match format {
                Format::Svg => {
                    let options = typst_svg::SvgOptions {
                        pretty: true,
                        ..Default::default()
                    };
                    let svg = typst_svg::svg_merged(&doc, &options, Abs::zero());
                    if minify {
                        twyla_asset_svg::minify_str(svg, span, warnings).into_bytes()
                    } else {
                        svg.into_bytes()
                    }
                }
                Format::Pdf => typst_pdf::pdf(&doc, &PdfOptions::default())?,
                Format::Png => {
                    let options = typst_render::RenderOptions {
                        pixel_per_pt: (ppi as f64 / 72.0).into(),
                        render_bleed: false,
                    };
                    // Each page paints its own fill (white unless `fill: none`), so leave the
                    // canvas transparent: a transparent page stays transparent.
                    let pixmap = typst_render::render_merged(&doc, &options, Abs::zero(), None);
                    pixmap
                        .encode_png()
                        .map_err(|err| err_at(span, eco_format!("PNG encode failed: {err}")))?
                }
                Format::Html => unreachable!("html handled above"),
            }
        }
    })
}

/// The stock library every `asset.typst` sub-compile runs against: the
/// standard typst stdlib (with the HTML feature, needed for `format: "html"`
/// and harmless otherwise) but NONE of twyla's `install_stdlib` splices — no
/// custom rules, no `document`/`asset`/`content`.
///
/// One instance for the whole process, not one per build: the library is
/// part of nearly every memoized call's key, so a shared one (hashed once)
/// lets comemo reuse work across sub-compiles — figures sharing a package,
/// styles, or subcontent — and across the dev server's rebuilds. Inline
/// content is therefore never injected into the library's scope (which would
/// make every build's library distinct); see `compile_content`.
fn stock_library() -> Arc<LazyHash<Library>> {
    static STOCK: LazyLock<Arc<LazyHash<Library>>> = LazyLock::new(|| {
        Arc::new(LazyHash::new(
            Library::builder()
                .with_features([Feature::Html].into_iter().collect())
                .build(),
        ))
    });
    STOCK.clone()
}

/// Compile the sub-document: the world's `main`, or already-evaluated
/// `content`.
fn compile<T: Output>(
    world: &RecordingWorld,
    content: Option<&Content>,
) -> Warned<SourceResult<T>> {
    match content {
        Some(content) => compile_content(world, content),
        None => typst::compile::<T>(world),
    }
}

/// `typst::compile` for content that's already evaluated: typst's relayout
/// loop (`compile_impl`) minus the eval of `main`.
fn compile_content<T: Output>(world: &dyn World, content: &Content) -> Warned<SourceResult<T>> {
    let world = world.track();
    let traced = Traced::default();
    let traced = traced.track();
    let mut sink = Sink::new();
    let output = (|| {
        let library = world.library();
        if T::target() == Target::Html {
            // What `typst::compile` says for HTML output, for parity.
            sink.warn(
                SourceDiagnostic::warning(
                    Span::detached(),
                    "html export is under active development and incomplete",
                )
                .with_hint("its behaviour may change at any time")
                .with_hint("do not rely on this feature for production use cases")
                .with_hint("see https://github.com/typst/typst/issues/5512 for more information"),
            );
        }
        let base = StyleChain::new(&library.styles);
        let target = TargetElem::target.set(T::target()).wrap();
        let styles = base.chain(&target);
        let empty = EmptyIntrospector;
        let mut history: Vec<T> = Vec::new();
        let mut document: T;
        loop {
            let introspector = history
                .last()
                .map(|doc| doc.introspector())
                .unwrap_or(&empty);
            let constraint = comemo::Constraint::new();
            let mut subsink = Sink::new();
            let mut engine = Engine {
                library,
                world,
                introspector: Protected::new(introspector.track_with(&constraint)),
                traced,
                sink: subsink.track_mut(),
                route: Route::default(),
            };
            document = T::create(&mut engine, content, styles)?;
            if constraint.validate(document.introspector()) {
                sink.extend_from_sink(subsink);
                break;
            }
            if history.len() == MAX_ITERS - 1 {
                let mut introspectors = [&empty as &dyn Introspector; MAX_ITERS + 1];
                for i in 1..MAX_ITERS {
                    introspectors[i] = history[i - 1].introspector();
                }
                introspectors[MAX_ITERS] = document.introspector();
                let warnings = analyze(world, introspectors, subsink.introspections());
                sink.extend_from_sink(subsink);
                for warning in warnings {
                    sink.warn(warning);
                }
                break;
            }
            history.push(document);
        }
        let delayed = sink.delayed();
        if !delayed.is_empty() {
            return Err(delayed);
        }
        Ok(document)
    })()
    .map_err(|mut diags| {
        let mut seen = std::collections::HashSet::new();
        diags.retain(|d| seen.insert(typst_utils::hash128(&(&d.span, &d.message))));
        diags
    });
    Warned {
        output,
        warnings: sink.warnings(),
    }
}

/// A spanned error from any `Display` payload.
fn err_at(span: Span, msg: impl std::fmt::Display) -> ecow::EcoVec<SourceDiagnostic> {
    eco_vec![SourceDiagnostic::error(
        span,
        EcoString::from(msg.to_string())
    )]
}

#[cfg(test)]
mod tests {
    use super::*;
    use typst_library::diag::{FileError, FileResult};
    use typst_library::foundations::Datetime;
    use typst_library::text::{Font, FontBook, TextElem};

    struct DummyWorld {
        library: LazyHash<Library>,
        book: LazyHash<FontBook>,
        main: FileId,
    }

    impl DummyWorld {
        fn new() -> Self {
            Self {
                library: LazyHash::new(Library::default()),
                book: LazyHash::new(FontBook::new()),
                main: FileId::new(RootedPath::new(
                    VirtualRoot::Project,
                    VirtualPath::new("dummy.typ").unwrap(),
                )),
            }
        }
    }

    impl World for DummyWorld {
        fn library(&self) -> &LazyHash<Library> {
            &self.library
        }
        fn book(&self) -> &LazyHash<FontBook> {
            &self.book
        }
        fn main(&self) -> FileId {
            self.main
        }
        fn source(&self, id: FileId) -> FileResult<Source> {
            Err(FileError::NotFound(id.vpath().get_without_slash().into()))
        }
        fn file(&self, id: FileId) -> FileResult<Bytes> {
            Err(FileError::NotFound(id.vpath().get_without_slash().into()))
        }
        fn font(&self, _index: usize) -> Option<Font> {
            None
        }
        fn today(&self, _offset: Option<typst_library::foundations::Duration>) -> Option<Datetime> {
            None
        }
    }

    fn project(files: &[(&str, &str)]) -> (std::path::PathBuf, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("content")).unwrap();
        for (rel, contents) in files {
            let path = dir.path().join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, contents).unwrap();
        }
        let root = dir.path().canonicalize().unwrap();
        (root, dir)
    }

    #[test]
    fn compiles_file_to_svg_and_minifies_via_asset_svg() {
        let (root, _dir) = project(&[(
            "figures/dot.typ",
            "#set page(width: auto, height: auto, margin: 0pt)\n#circle(radius: 10pt, fill: blue)\n",
        )]);
        let world = DummyWorld::new();
        let packages = twyla_core::packages::system_packages(None);
        let id = FileId::new(RootedPath::new(
            VirtualRoot::Project,
            VirtualPath::new("figures/dot.typ").unwrap(),
        ));

        let rec = DepRecorder::new();
        let mut warnings = Vec::new();
        let mut sources = Vec::new();
        let raw = build(
            (&world as &dyn World).track(),
            &TypstSpec::new(TypstInput::File(id), Format::Svg, 0, false),
            FileRoots::project_only(&root),
            &packages,
            Span::detached(),
            &rec,
            &mut warnings,
            &mut sources,
        )
        .unwrap();
        assert_eq!(raw.ext.as_deref(), Some("svg"));
        assert_eq!(raw.stem.as_deref(), Some("dot"));
        let raw_bytes = raw.emit.read().unwrap();
        assert!(std::str::from_utf8(&raw_bytes).unwrap().contains("<svg"));
        assert!(
            rec.take()
                .iter()
                .any(|d| d.path.ends_with("figures/dot.typ"))
        );

        let rec = DepRecorder::new();
        let minified = build(
            (&world as &dyn World).track(),
            &TypstSpec::new(TypstInput::File(id), Format::Svg, 0, true),
            FileRoots::project_only(&root),
            &packages,
            Span::detached(),
            &rec,
            &mut warnings,
            &mut sources,
        )
        .unwrap();
        let min_bytes = minified.emit.read().unwrap();
        assert!(min_bytes.len() < raw_bytes.len());
    }

    #[test]
    fn rejects_leaked_asset_pending_placeholder() {
        let (root, _dir) = project(&[]);
        let world = DummyWorld::new();
        let packages = twyla_core::packages::system_packages(None);
        let rec = DepRecorder::new();
        let mut warnings = Vec::new();
        let mut sources = Vec::new();
        let content: Content = TextElem::packed(ASSET_PENDING);

        let err = build(
            (&world as &dyn World).track(),
            &TypstSpec::new(TypstInput::Content(content), Format::Html, 0, false),
            FileRoots::project_only(&root),
            &packages,
            Span::detached(),
            &rec,
            &mut warnings,
            &mut sources,
        )
        .unwrap_err();
        assert!(err[0].message.contains("could not be resolved"));
    }

    /// Typst's `Content` equality ignores spans (and locations, labels…) but
    /// its hash doesn't: inline-content inputs must follow the hash, or the
    /// asset maps' `Eq`/`Hash` disagree.
    #[test]
    fn inline_content_inputs_compare_by_hash() {
        let source = Source::detached("x");
        let s1 = source.root().span();
        let s2 = source.root().children().next().unwrap().span();
        assert_ne!(s1, s2);
        let a: Content = TextElem::packed("x").spanned(s1);
        let b: Content = TextElem::packed("x").spanned(s2);
        assert_eq!(a, b, "typst's own equality is span-blind");
        assert_ne!(TypstInput::Content(a.clone()), TypstInput::Content(b));
        assert_eq!(TypstInput::Content(a.clone()), TypstInput::Content(a));
    }
}
