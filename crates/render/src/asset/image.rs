//! `asset.image` — Typst element binding and show rule for raster/vector image
//! assets.

use super::{AssetInput, AssetSource, AssetSpec, OutputReq, emit_or_request, resolve_input};
use typst_library::diag::HintedStrResult;
use typst_library::foundations::{Packed, ShowFn, StyleChain, elem, func, scope};

#[cfg(test)]
pub(crate) use twyla_asset_image::OutputFormat;
pub(crate) use twyla_asset_image::{Filter, Fit, Format, build};

/// Pulls in an image file as an asset.
///
/// ```typ
/// #context html.elem("img", attrs: (
///   src: asset.image("photo.jpg", width: 600, format: "webp").url(),
/// ))
/// ```
///
/// By default, the image file is copied verbatim (same as #link("#file")[file]).
/// If `format` is provided, the image will be transcoded. If `width`/`height` are
/// provided, the image will be resized.
///
/// An SVG or PDF source is rasterized (a PDF's first page), which requires an
/// explicit `format` and at least one of `width`/`height`:
/// `asset.image("diagram.svg", width: 800, format: "png")`.
///
/// All parameters are settable, so `#set asset.image(format: "webp")` applies to
/// any image asset in the scope.
#[elem(scope, name = "image")]
pub struct ImageAsset {
    /// A source image path (relative to the calling file), or image data as
    /// bytes.
    #[required]
    pub path: AssetInput,

    /// Target width in pixels. With only one of `width`/`height` set the other
    /// is computed to preserve the aspect ratio; with neither, the image is not
    /// resized.
    #[default(None)]
    pub width: Option<i64>,

    /// Target height in pixels. See [`width`](Self::width).
    #[default(None)]
    pub height: Option<i64>,

    /// How the image is fit into `width`×`height` when both are given:
    /// `"contain"` scales to fit inside the box (aspect preserved), `"cover"`
    /// scales and crops to fill it (aspect preserved), `"stretch"` forces the
    /// exact dimensions (aspect distorted). `cover`/`stretch` require both
    /// dimensions.
    #[default(Fit::Contain)]
    pub fit: Fit,

    /// The resampling filter used when scaling. `"lanczos"` (the default) gives
    /// the best downscaling quality; cheaper options trade quality for speed.
    /// Ignored for SVG/PDF sources, which render directly at the target size.
    #[default(Filter::Lanczos)]
    pub filter: Filter,

    /// Output format. `{auto}` (the default) preserves the detected source
    /// format; otherwise the image is transcoded to the named format.
    #[default(Format::Auto)]
    pub format: Format,

    /// Encoder quality, 1–100, for lossy formats (JPEG, WebP, AVIF). Ignored by
    /// PNG and GIF.
    #[default(75)]
    pub quality: u8,

    /// Bundle-relative output path policy.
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
    Ok(AssetSpec::Image {
        source,
        width: twyla_asset_image::validate_dim(width)?,
        height: twyla_asset_image::validate_dim(height)?,
        fit,
        filter,
        format,
        quality,
    })
}

/// Default show: a bare `asset.image(..)` emits and renders nothing.
pub const SHOW_RULE: ShowFn<ImageAsset> = |elem, engine, styles| {
    emit_or_request(
        engine,
        spec(elem, styles),
        elem.span(),
        output(elem, styles),
    )
};
