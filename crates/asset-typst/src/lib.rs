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
//! format. That purity is what lets it ride the same [`AssetSpec`] cache key as
//! every other asset (proven by the two jj-workspace spikes: a stock-library
//! compile is byte-deterministic, and inheriting the site library instead
//! silently leaks unresolved-asset placeholders). The compile still runs *in
//! the same process*, delegating file/font/package loading to the live world —
//! so `#import`s, `@preview` packages, real diagnostics, and hot-reload all
//! work.
//!
//! Mechanism: a path source compiles the real project file as `main`; an inline
//! content value is already evaluated, so it skips eval and goes straight into
//! typst's relayout loop ([`compile_content`]). Every build shares one stock
//! library ([`stock_library`]), so comemo can reuse work across builds.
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
pub use twyla_core::asset::typst_doc::{Format, TypstInput, TypstSource};
use twyla_core::asset::{ASSET_PENDING, AssetSpec, Built, OutputReq, emit_or_request, sha256};
use twyla_core::asset_methods;
use twyla_core::emit::Emit;
use twyla_core::packages::RecordingWorld;
use twyla_core::project::TwylaContext;
use twyla_watch::ledger::DepRecorder;
use typst::{Library, LibraryExt, World};
use typst_html::HtmlDocument;
use typst_kit::packages::SystemPackages;
use typst_layout::PagedDocument;
use typst_library::Feature;
use typst_library::diag::{HintedStrResult, SourceDiagnostic, SourceResult, Warned};
use typst_library::engine::{Engine, Route, Sink, Traced};
use typst_library::foundations::{
    Bytes, Content, Output, Packed, ShowFn, StyleChain, Target, TargetElem, elem, func, scope,
};
use typst_library::introspection::{EmptyIntrospector, Introspector, MAX_ITERS, analyze};
use typst_library::layout::Abs;
use typst_library::loading::Encoding;
use typst_pdf::PdfOptions;
use typst_syntax::{FileId, RootedPath, Source, Span, VirtualPath, VirtualRoot};
use typst_utils::{LazyHash, Protected};

/// Compile a typst document (content or a project `.typ` file) to a
/// fingerprinted asset.
///
/// `format` (default `svg`) and `ppi` are settable, so
/// `#set asset.typst(format: "pdf")` configures a whole scope.
///
/// ```typ
/// #context html.elem("a", attrs: (
///   href: asset.typst("/resume/cv.typ", format: "pdf").url(),
/// ))[Download my CV]
/// ```
#[elem(scope, name = "typst")]
pub struct TypstAsset {
    /// The document to compile: an inline `content` value, or a path string to
    /// a project `.typ` file (resolved relative to the calling file).
    #[required]
    pub source: TypstSource,

    /// Output format: `"svg"` (the default), `"png"`, `"pdf"`, or `"html"`.
    /// `svg`/`png`/`pdf` lay the document out as pages; `html` compiles it the
    /// same way the site's pages are compiled.
    #[default(Format::Svg)]
    pub format: Format,

    /// Pixels per inch for the `png` format. Ignored by the other formats (and
    /// excluded from the cache key for them, so it never fragments their
    /// output).
    #[default(144)]
    pub ppi: i64,

    /// Minify `svg` output with svgm (best-effort — unparsable output warns
    /// and passes through). Ignored by the other formats (and excluded from
    /// their cache key). Off by default so raw compiles stay byte-identical to
    /// `typst compile`.
    #[default(false)]
    pub minify: bool,

    /// Bundle-relative output path policy.
    #[default(OutputReq::Auto)]
    pub output: OutputReq,
}

asset_methods!(TypstAsset, spec, output, Some(Encoding::Utf8));

/// Build a `asset.typst` element's [`AssetSpec`] from its (style-resolved)
/// fields. A path source is resolved to its [`FileId`]; an inline content value
/// is captured verbatim (content-addressed). `ppi` only enters the key for the
/// `png` format.
fn spec(elem: &Packed<TypstAsset>, styles: StyleChain) -> HintedStrResult<AssetSpec> {
    let format = elem.format.get(styles);
    let input = match &elem.source {
        TypstSource::Path(path) => {
            TypstInput::File(path.resolve_if_some(elem.span().id())?.intern())
        }
        TypstSource::Content(content) => TypstInput::Content(content.clone()),
    };
    let ppi = match format {
        Format::Png => elem.ppi.get(styles),
        _ => 0,
    };
    let minify = match format {
        Format::Svg => elem.minify.get(styles),
        _ => false,
    };
    Ok(AssetSpec::Typst {
        input,
        format,
        ppi,
        minify,
    })
}

fn output(elem: &Packed<TypstAsset>, styles: StyleChain) -> HintedStrResult<OutputReq> {
    Ok(elem.output.get_cloned(styles))
}

/// Default show: a bare `asset.typst(..)` emits and renders nothing.
pub const SHOW_RULE: ShowFn<TypstAsset> = |elem, engine, styles| {
    emit_or_request(
        engine,
        spec(elem, styles),
        elem.span(),
        output(elem, styles),
    )
};

/// Compile a typst document and serialize it to `format`.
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
    input: &TypstInput,
    format: Format,
    ppi: i64,
    minify: bool,
    ctx: &TwylaContext,
    packages: &SystemPackages,
    span: Span,
    rec: &DepRecorder,
    warnings: &mut Vec<SourceDiagnostic>,
    diag_sources: &mut Vec<Source>,
) -> SourceResult<Built> {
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
            // [`compile_content`]); the empty main is never evaluated, it just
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
        &ctx.root,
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
/// make every build's library distinct); see [`compile_content`].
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

    fn project(files: &[(&str, &str)]) -> (TwylaContext, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("content")).unwrap();
        for (rel, contents) in files {
            let path = dir.path().join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, contents).unwrap();
        }
        let ctx = TwylaContext::new(dir.path(), None).unwrap();
        (ctx, dir)
    }

    #[test]
    fn compiles_file_to_svg_and_minifies_via_asset_svg() {
        let (ctx, _dir) = project(&[(
            "figures/dot.typ",
            "#set page(width: auto, height: auto, margin: 0pt)\n#circle(radius: 10pt, fill: blue)\n",
        )]);
        let world = DummyWorld::new();
        let packages = twyla_core::packages::system_packages(&ctx);
        let id = FileId::new(RootedPath::new(
            VirtualRoot::Project,
            VirtualPath::new("figures/dot.typ").unwrap(),
        ));

        let rec = DepRecorder::new();
        let mut warnings = Vec::new();
        let mut sources = Vec::new();
        let raw = build(
            (&world as &dyn World).track(),
            &TypstInput::File(id),
            Format::Svg,
            0,
            false,
            &ctx,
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
            &TypstInput::File(id),
            Format::Svg,
            0,
            true,
            &ctx,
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
        let (ctx, _dir) = project(&[]);
        let world = DummyWorld::new();
        let packages = twyla_core::packages::system_packages(&ctx);
        let rec = DepRecorder::new();
        let mut warnings = Vec::new();
        let mut sources = Vec::new();
        let content: Content = TextElem::packed(ASSET_PENDING);

        let err = build(
            (&world as &dyn World).track(),
            &TypstInput::Content(content),
            Format::Html,
            0,
            false,
            &ctx,
            &packages,
            Span::detached(),
            &rec,
            &mut warnings,
            &mut sources,
        )
        .unwrap_err();
        assert!(err[0].message.contains("could not be resolved"));
    }
}
