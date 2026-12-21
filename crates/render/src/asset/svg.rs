//! `asset.svg` — Typst element binding and show rule for SVG assets.

use super::{AssetInput, AssetSource, AssetSpec, OutputReq, resolve_input, show_asset};
use typst_library::diag::HintedStrResult;
use typst_library::foundations::{Packed, ShowFn, StyleChain, elem, func, scope};
use typst_library::loading::Encoding;

pub(crate) use twyla_asset_svg::{SvgId, SvgSpec, build};

/// Minifies an SVG asset and optionally injects a root `id` attribute for
/// cross-document `<use>` references.
///
/// Minification uses `svgm` (a Rust SVGO port) and is best-effort when
/// `id: none` (unparsable input warns and passes through verbatim); requesting
/// an `id` requires valid SVG and errors on parse failure. All optional fields
/// are settable with `#set asset.svg(..)`, which also applies to plain
/// `#image(..)` calls for SVG files.
///
/// Placing `#asset.svg(..)` directly in content emits the SVG file and renders
/// `<img src="..">` (with `width` and `height` attributes when intrinsic
/// dimensions are available). Use `.read()` with #link(<raw-html>)[`raw-html`]
/// to inline `<svg>` markup or `.url()` for custom attributes or external `<use>`
/// sprites.
///
/// ```example
/// // Emit and render <img src=".."> directly:
/// #asset.svg("icon.svg")
///
/// // Or reference an external SVG sprite via <use href="url#id">:
/// #context {
///   let icon = asset.svg("icon.svg", id: auto)
///   raw-html(
///     "<svg><use href=\"" + icon.url() + "#" + icon.elem-id() + "\"/></svg>"
///   )
/// }
/// ```
#[elem(scope, name = "svg")]
pub struct SvgAsset {
    /// Source SVG: a project path (leading `/` from the project root, otherwise
    /// relative to the calling file), or UTF-8 SVG `bytes`.
    #[required]
    pub path: AssetInput,

    /// Minify the SVG with `svgm`'s default optimization passes. Part of the
    /// asset key, so minified and unminified builds of the same file are
    /// distinct assets.
    #[default(true)]
    pub minify: bool,

    /// Sets or replaces the `id` attribute on the root `<svg>` element so
    /// `<use href="url#id">` can target the graphic across documents.
    ///
    /// - `none` (default): leaves the root `<svg>` untouched.
    /// - `auto`: derives a stable `svg-<hash>` ID from the source bytes.
    /// - A string: uses that literal ID.
    ///
    /// Read the resolved ID back with
    /// #link(<asset-svg-elem-id>)[`.elem-id()`].
    #[default(SvgId::None)]
    pub id: SvgId,

    /// Output path policy: `auto`, an explicit bundle path, or a
    /// `(hash, ext, stem) => str` function. See
    /// #link(<asset-output>)[Output paths].
    #[default(OutputReq::Auto)]
    pub output: OutputReq,
}

asset_methods!(SvgAsset, spec, output, Some(Encoding::Utf8), extra {
    /// Returns the `id` injected on the root `<svg>` element, for constructing
    /// `<use href="url#id">` references.
    ///
    /// Requires `#context`. Raises an error if the asset was declared with
    /// `id: none`. Calling `.elem-id()` alone does not force file emission
    /// (pair it with `.url()` to emit the SVG).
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

/// Default show: a bare `asset.svg(..)` emits the SVG and renders
/// `<img src="..">` (with `width`/`height` when available) on HTML targets.
pub const SHOW_RULE: ShowFn<SvgAsset> = |elem, engine, styles| {
    show_asset(
        engine,
        styles,
        spec(elem, styles),
        elem.span(),
        output(elem, styles),
    )
};
