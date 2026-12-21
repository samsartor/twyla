//! `asset.image` — Typst element binding and show rule for raster/vector image
//! assets.

use super::{AssetInput, AssetSource, AssetSpec, OutputReq, resolve_input, show_asset};
use typst_library::diag::HintedStrResult;
use typst_library::foundations::{Packed, ShowFn, StyleChain, elem, func, scope};

#[cfg(test)]
pub(crate) use twyla_asset_image::OutputFormat;
pub(crate) use twyla_asset_image::{Filter, Fit, Format, ImageSpec, build};

/// Decodes, resizes, and transcodes raster images, or rasterizes SVG and PDF
/// sources, into fingerprinted image assets.
///
/// By default (`format: auto`, no `width`/`height`), raster images keep their
/// original dimensions and detected format. SVG and PDF sources (a PDF's first
/// page) are rasterized directly at the target pixel size and therefore require
/// an explicit raster `format` and at least one of `width` or `height`
/// (`filter` is ignored).
///
/// All optional fields are settable with `#set asset.image(..)`, which also
/// applies to plain `#image(..)` calls for raster images. Placing
/// `#asset.image(..)` directly in content emits the processed file and renders
/// `<img src=".." width=".." height="..">` with its output pixel dimensions.
/// Use `.url()` inside `#context` for custom attributes (such as `alt`).
/// `.read()` defaults to `encoding: none` (raw `bytes`).
///
/// ```example
/// // Emit and render <img src=".." width=".." height=".."> directly:
/// #asset.image("audrey.jpg", width: 600, format: "webp", quality: 80)
///
/// // Or rasterize an SVG to PNG and pass custom <img> attributes via .url():
/// #context html.img(
///   src: asset.image("icon.svg", width: 800, format: "png").url(),
///   alt: "Diagram",
/// )
/// ```
#[elem(scope, name = "image")]
pub struct ImageAsset {
    /// Source image: a project path (leading `/` from the project root,
    /// otherwise relative to the calling file), or raw image `bytes`.
    #[required]
    pub path: AssetInput,

    /// Target width in pixels (positive integer). When only one of `width` or
    /// `height` is given, the other is computed to preserve aspect ratio; when
    /// neither is given, raster images keep their original dimensions.
    #[default(None)]
    pub width: Option<i64>,

    /// Target height in pixels (positive integer). See `width` above for
    /// single-axis and default sizing behavior.
    #[default(None)]
    pub height: Option<i64>,

    /// How the image fits into `width` × `height` when resizing:
    ///
    /// - `"contain"` (default): scales to fit inside the box without cropping,
    ///   preserving aspect ratio. Works with one or both dimensions.
    /// - `"cover"`: scales and center-crops to fill the box, preserving aspect
    ///   ratio. Requires both `width` and `height`.
    /// - `"stretch"`: scales to the exact dimensions, ignoring aspect ratio.
    ///   Requires both `width` and `height`.
    #[default(Fit::Contain)]
    pub fit: Fit,

    /// Resampling filter used when resizing raster images: `"lanczos"`
    /// (default, best downscaling quality), `"gaussian"`, `"catmull-rom"`,
    /// `"triangle"`, or `"nearest"`. Ignored for SVG and PDF sources, which are
    /// rendered directly at the target size.
    #[default(Filter::Lanczos)]
    pub filter: Filter,

    /// Output image format: `"png"`, `"jpeg"`, `"gif"`, `"webp"`, `"avif"`, or
    /// `auto`.
    ///
    /// With `auto` (default), raster inputs preserve their detected format
    /// (erroring if the format cannot be re-encoded). SVG and PDF sources
    /// require an explicit raster format.
    #[default(Format::Auto)]
    pub format: Format,

    /// Encoder quality from `1` to `100` for lossy formats (`"jpeg"`, `"webp"`,
    /// `"avif"`). Ignored by `"png"` and `"gif"`.
    #[default(75)]
    pub quality: u8,

    /// Output path policy: `auto`, an explicit bundle path, or a
    /// `(hash, ext, stem) => str` function. See
    /// #link(<asset-output>)[Output paths].
    #[default(OutputReq::Auto)]
    pub output: OutputReq,
}

// Image bytes are binary, so `.read()` defaults to raw bytes (`None`) rather
// than the UTF-8 default the text-ish assets use.
asset_methods!(ImageAsset, spec, output, None);

/// Build an `asset.image` element's [`AssetSpec`] from its (style-resolved)
/// fields. The element is always file-backed; per-call args override the
/// `#set asset.image(..)` defaults the field accessors fold in.
fn spec(elem: &Packed<ImageAsset>, styles: StyleChain) -> HintedStrResult<AssetSpec> {
    let source = resolve_input(&elem.path, elem.span())?;
    image_spec(
        source,
        elem.width.get(styles),
        elem.height.get(styles),
        elem.fit.get(styles),
        elem.filter.get(styles),
        elem.format.get(styles),
        elem.quality.get(styles),
    )
}

fn output(elem: &Packed<ImageAsset>, styles: StyleChain) -> HintedStrResult<OutputReq> {
    Ok(elem.output.get_cloned(styles))
}

/// Build an image [`AssetSpec`] for the native image rule: the processing
/// parameters come *entirely* from `#set asset.image(..)` on the style chain,
/// so a plain `![](photo.png)` behaves like `asset.image("photo.png")` under
/// the same set rules. `source` is whatever the rule resolved the image to
/// (path- or bytes-backed).
pub fn spec_from_styles(source: AssetSource, styles: StyleChain) -> HintedStrResult<AssetSpec> {
    image_spec(
        source,
        styles.get(ImageAsset::width),
        styles.get(ImageAsset::height),
        styles.get(ImageAsset::fit),
        styles.get(ImageAsset::filter),
        styles.get(ImageAsset::format),
        styles.get(ImageAsset::quality),
    )
}

/// Assemble an [`AssetSpec::Image`] from resolved parameters, validating the
/// dimensions. Shared by [`spec`] (element) and [`spec_from_styles`] (native
/// rule) so the two stay in lock-step.
#[allow(clippy::too_many_arguments)]
fn image_spec(
    source: AssetSource,
    width: Option<i64>,
    height: Option<i64>,
    fit: Fit,
    filter: Filter,
    format: Format,
    quality: u8,
) -> HintedStrResult<AssetSpec> {
    Ok(AssetSpec::Image(ImageSpec::new(
        source, width, height, fit, filter, format, quality,
    )?))
}

/// Default show: a bare `asset.image(..)` emits the image and renders
/// `<img src=".." width=".." height="..">` on HTML targets.
pub const SHOW_RULE: ShowFn<ImageAsset> = |elem, engine, styles| {
    show_asset(
        engine,
        styles,
        spec(elem, styles),
        elem.span(),
        output(elem, styles),
    )
};
