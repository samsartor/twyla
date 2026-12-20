//! `asset.svg` — Typst element binding and show rule for SVG assets.

use super::{AssetInput, AssetSource, AssetSpec, OutputReq, emit_or_request, resolve_input};
use typst_library::diag::HintedStrResult;
use typst_library::foundations::{Packed, ShowFn, StyleChain, elem, func, scope};
use typst_library::loading::Encoding;

pub(crate) use twyla_asset_svg::{SvgId, SvgSpec, build};

/// Minify an SVG asset and optionally set an `id` on its root element.
///
/// ```typ
/// #context {
///   let icon = asset.svg("icon.svg", id: auto)
///   raw-html("<use href=\"" + icon.url() + "#" + icon.elem-id() + "\"/>")
/// }
/// ```
#[elem(scope, name = "svg")]
pub struct SvgAsset {
    /// A source SVG path (relative to the calling file), or SVG data as bytes.
    #[required]
    pub path: AssetInput,

    /// Minify the output with svgm's default pass set (an svgo port). Part of
    /// the asset key, so minified and verbatim builds of one file are distinct
    /// assets. A source svgm can't parse passes through verbatim with a
    /// warning.
    #[default(true)]
    pub minify: bool,

    /// An `id` attribute for the root `<svg>` element, so `<use href="…#id">`
    /// can reference the whole graphic cross-document. `{none}` (the default)
    /// leaves the root untouched; `{auto}` derives a stable id from the source
    /// content hash; a string is used verbatim. Read the resolved id back with
    /// #link("#elem-id")[`.elem-id()`].
    #[default(SvgId::None)]
    pub id: SvgId,

    /// Bundle-relative output path policy.
    #[default(OutputReq::Auto)]
    pub output: OutputReq,
}

asset_methods!(SvgAsset, spec, output, Some(Encoding::Utf8), extra {
    /// The `id` injected on the root `<svg>` element — for building
    /// `<use href="url#id">` references. Errors when the asset was declared
    /// with `id: none`. Contextual — call it inside `#context`.
    #[func(contextual)]
    fn elem_id(
        engine: &mut ::typst_library::engine::Engine,
        context: ::comemo::Tracked<::typst_library::foundations::Context>,
        this: ::typst_library::foundations::Content,
    ) -> ::typst_library::diag::HintedStrResult<::typst_library::foundations::Str> {
        let elem = this.into_packed::<SvgAsset>().unwrap();
        let styles = context.styles()?;
        let spec = spec(&elem, styles)?;
        if matches!(&spec, AssetSpec::Svg(SvgSpec { id: SvgId::None, .. })) {
            return Err(::ecow::eco_format!(
                "this svg asset has no root id; declare it with `id: auto` or `id: \"..\"`"
            )
            .into());
        }
        // `Read` marks the asset as needed without forcing emission — whether
        // the file is written is decided by the `.url()`/bare usages.
        match crate::asset::introspect_asset(
            engine,
            spec,
            elem.span(),
            vec![OutputReq::Read],
        ) {
            Some(asset) => Ok(::typst_library::foundations::Str::from(
                asset.built.elem_id.clone().unwrap_or_default(),
            )),
            None => Ok(::typst_library::foundations::Str::from(ELEM_ID_PENDING)),
        }
    }
});

/// Placeholder id returned before the asset resolves; like
/// [`ASSET_PENDING`](super::ASSET_PENDING) it never survives convergence.
const ELEM_ID_PENDING: &str = "__twyla-svg-id-pending__";

/// Build an `asset.svg` element's [`AssetSpec`] from its (style-resolved)
/// fields.
fn spec(elem: &Packed<SvgAsset>, styles: StyleChain) -> HintedStrResult<AssetSpec> {
    Ok(AssetSpec::Svg(SvgSpec {
        source: resolve_input(&elem.path, elem.span())?,
        minify: elem.minify.get(styles),
        id: elem.id.get_cloned(styles),
    }))
}

fn output(elem: &Packed<SvgAsset>, styles: StyleChain) -> HintedStrResult<OutputReq> {
    Ok(elem.output.get_cloned(styles))
}

/// Build an SVG [`AssetSpec`] for the native image rule: the parameters come
/// entirely from `#set asset.svg(..)` on the style chain, so a markdown
/// `![](icon.svg)` minifies under the same set rules.
pub fn spec_from_styles(source: AssetSource, styles: StyleChain) -> AssetSpec {
    AssetSpec::Svg(SvgSpec {
        source,
        minify: styles.get(SvgAsset::minify),
        id: styles.get_cloned(SvgAsset::id),
    })
}

/// Default show: a bare `asset.svg(..)` emits and renders nothing.
pub const SHOW_RULE: ShowFn<SvgAsset> = |elem, engine, styles| {
    emit_or_request(
        engine,
        spec(elem, styles),
        elem.span(),
        output(elem, styles),
    )
};
