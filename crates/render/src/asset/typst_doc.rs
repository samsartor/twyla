//! `asset.typst` — Typst element binding and show rule for compiled Typst
//! document assets.

use super::{AssetSpec, OutputReq, show_asset};
use typst_library::diag::HintedStrResult;
use typst_library::foundations::{Packed, ShowFn, StyleChain, elem, func, scope};
use typst_library::loading::Encoding;

pub(crate) use twyla_asset_typst::{Format, TypstInput, TypstSource, TypstSpec, build};

/// Compiles a Typst file or inline `content` value into a standalone SVG, PNG,
/// PDF, or HTML asset.
///
/// Sub-documents compile in-process against *stock Typst* (without Twyla's
/// `document`, `asset`, or `raw-html` builtins), while still sharing project
/// imports, `@preview`/`@local` packages, fonts, and hot-reload dependency
/// tracking. Keeping sub-documents self-contained ensures their output is a
/// pure function of their inputs. When you want to emit an HTML page that uses
/// Twyla builtins or templates, use an inline #link(<document>)[`document(..)`]
/// instead.
///
/// Multi-page documents merge vertically with zero gap for `"svg"` and `"png"`,
/// and produce standard multi-page output for `"pdf"`. All optional fields are
/// settable with `#set asset.typst(..)`.
///
/// Placing `#asset.typst(..)` directly in content always emits the compiled
/// file: `"svg"` and `"png"` also render `<img src="..">` (with `width` and
/// `height` attributes when intrinsic dimensions are available), whereas
/// `"pdf"` and `"html"` emit only and render no HTML markup. Use `.url()` inside
/// `#context` for links or custom attributes. Use `.read()` with
/// #link(<raw-html>)[`raw-html`] to splice compiled SVG inline without emitting
/// a file.
///
/// ```example
/// // Emit and render compiled Typst content as <img src="..">:
/// #asset.typst([
///   #set page(width: auto, height: auto, margin: 2mm)
///   #circle(radius: 10pt, fill: blue)
/// ])
///
/// // Compile a project .typ file to a downloadable PDF:
/// #context html.a(
///   href: asset.typst("_diagram.typ", format: "pdf").url(),
/// )[Download PDF]
///
/// // Or splice compiled SVG markup inline without emitting a file:
/// #context raw-html(asset.typst("_diagram.typ", format: "svg", minify: true).read())
/// ```
#[elem(scope, name = "typst")]
pub struct TypstAsset {
    /// Document to compile: a path string/value pointing to a project `.typ`
    /// file (leading `/` from the project root, otherwise relative to the
    /// calling file), or an inline `content` value. Strings are always treated
    /// as file paths rather than text content; wrap inline markup in `[..]`.
    #[required]
    pub source: TypstSource,

    /// Output format: `"svg"` (default), `"png"`, `"pdf"`, or `"html"`.
    /// `"svg"`, `"png"`, and `"pdf"` compile with Typst's paged target;
    /// `"html"` compiles with Typst's stock HTML target.
    #[default(Format::Svg)]
    pub format: Format,

    /// Resolution in pixels per inch for `format: "png"`. Ignored (and excluded
    /// from the cache key) for other formats.
    #[default(144)]
    pub ppi: i64,

    /// Minify `format: "svg"` output with `svgm` (best-effort; unparsable
    /// output warns and passes through). Ignored (and excluded from the cache
    /// key) for other formats. Off by default so output stays byte-identical to
    /// `typst compile`.
    #[default(false)]
    pub minify: bool,

    /// Output path policy: `auto`, an explicit bundle path, or a
    /// `(hash, ext, stem) => str` function. See
    /// #link(<asset-output>)[Output paths].
    #[default(OutputReq::Auto)]
    pub output: OutputReq,
}

asset_methods!(TypstAsset, spec, output, Some(Encoding::Utf8));

/// Build a `asset.typst` element's [`AssetSpec`] from its (style-resolved)
/// fields. A path source is resolved to its [`FileId`](typst_syntax::FileId);
/// an inline content value is captured verbatim (content-addressed). `ppi` only
/// enters the key for the `png` format.
fn spec(elem: &Packed<TypstAsset>, styles: StyleChain) -> HintedStrResult<AssetSpec> {
    let format = elem.format.get(styles);
    let input = match &elem.source {
        TypstSource::Path(path) => {
            TypstInput::File(path.resolve_if_some(elem.span().id())?.intern())
        }
        TypstSource::Content(content) => TypstInput::Content(content.clone()),
    };
    Ok(AssetSpec::Typst(TypstSpec::new(
        input,
        format,
        elem.ppi.get(styles),
        elem.minify.get(styles),
    )))
}

fn output(elem: &Packed<TypstAsset>, styles: StyleChain) -> HintedStrResult<OutputReq> {
    Ok(elem.output.get_cloned(styles))
}

/// Default show: a bare `asset.typst(..)` emits the compiled output, rendering
/// `<img src="..">` (with `width`/`height` when available) for `svg`/`png` and
/// nothing for `pdf`/`html`.
pub const SHOW_RULE: ShowFn<TypstAsset> = |elem, engine, styles| {
    show_asset(
        engine,
        styles,
        spec(elem, styles),
        elem.span(),
        output(elem, styles),
    )
};
