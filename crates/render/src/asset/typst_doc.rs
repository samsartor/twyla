//! `asset.typst` — Typst element binding and show rule for compiled Typst
//! document assets.

use super::{AssetSpec, OutputReq, emit_or_request};
use typst_library::diag::HintedStrResult;
use typst_library::foundations::{Packed, ShowFn, StyleChain, elem, func, scope};
use typst_library::loading::Encoding;

pub(crate) use twyla_asset_typst::{Format, TypstInput, TypstSource, build};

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
