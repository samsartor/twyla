//! `asset.sass` — Typst element binding and show rule for Sass/SCSS assets.

use super::{AssetInput, AssetSpec, OutputReq, emit_or_request, resolve_input};
use typst_library::diag::HintedStrResult;
use typst_library::foundations::{Packed, ShowFn, StyleChain, elem, func, scope};
use typst_library::loading::Encoding;

pub(crate) use twyla_asset_sass::{Format, SassSpec, build};

/// Compiles a Sass or SCSS stylesheet to CSS with
/// #link("https://github.com/connorskees/grass")[grass].
///
/// Every `@use` and `@import` partial (and every candidate path probed during
/// resolution) is tracked for hot-reload invalidation and confined to the
/// project root (or to the external template directory when compiled from an
/// external template). For file sources, imports resolve relative to the entry
/// file's directory; for byte sources, imports resolve from the project root.
///
/// All optional fields are settable, so `#set asset.sass(minify: false)`
/// switches an entire scope to expanded CSS output.
///
/// ```example
/// // Link a compiled stylesheet:
/// #context html.link(
///   rel: "stylesheet",
///   href: asset.sass("/sass/main.sass").url(),
/// )
///
/// // Or compile inline SCSS bytes and inline the CSS:
/// #context html.style(
///   asset.sass(bytes("$accent: #0a7ea4; a { color: $accent; }"), format: "scss").read()
/// )
/// ```
#[elem(scope, name = "sass")]
pub struct SassAsset {
    /// A `.sass`/`.scss` project path (leading `/` from the project root,
    /// otherwise relative to the calling file), or UTF-8 stylesheet source as
    /// `bytes`.
    #[required]
    pub path: AssetInput,

    /// Input stylesheet syntax: `"sass"` (indented syntax), `"scss"`, or
    /// `auto`.
    ///
    /// For file sources, `auto` (default) chooses `"sass"` for `.sass`
    /// extensions and `"scss"` otherwise. Byte sources have no filename
    /// extension and require an explicit `"sass"` or `"scss"`.
    #[default(Format::Auto)]
    pub format: Format,

    /// Minify CSS output using grass's compressed style. Part of the asset key,
    /// so minified and expanded builds of the same file are distinct assets.
    #[default(true)]
    pub minify: bool,

    /// Output path policy: `auto`, an explicit bundle path, or a
    /// `(hash, ext, stem) => str` function. See
    /// #link(<asset-output>)[Output paths].
    #[default(OutputReq::Auto)]
    pub output: OutputReq,
}

asset_methods!(SassAsset, spec, output, Some(Encoding::Utf8));

/// Build a `asset.sass` element's [`AssetSpec`] from its (style-resolved)
/// fields: the source path plus the `minify` flag (so the minified and expanded
/// builds of one file are distinct assets).
fn spec(elem: &Packed<SassAsset>, styles: StyleChain) -> HintedStrResult<AssetSpec> {
    Ok(AssetSpec::Sass(SassSpec {
        source: resolve_input(&elem.path, elem.span())?,
        format: elem.format.get(styles),
        minify: elem.minify.get(styles),
    }))
}

fn output(elem: &Packed<SassAsset>, styles: StyleChain) -> HintedStrResult<OutputReq> {
    Ok(elem.output.get_cloned(styles))
}

/// Default show: a bare `asset.sass(..)` emits and renders nothing.
pub const SHOW_RULE: ShowFn<SassAsset> = |elem, engine, styles| {
    emit_or_request(
        engine,
        spec(elem, styles),
        elem.span(),
        output(elem, styles),
    )
};
