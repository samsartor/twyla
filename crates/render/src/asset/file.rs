//! `asset.file` — Typst element binding and show rule for verbatim project
//! files.

use super::{AssetSpec, OutputReq, resolve_path, show_asset};
use typst_library::diag::HintedStrResult;
use typst_library::foundations::{Packed, PathOrStr, ShowFn, StyleChain, elem, func, scope};
use typst_library::loading::Encoding;

pub(crate) use twyla_core::asset::file::{FileSpec, build};

/// Copies a project file verbatim into the asset pipeline.
///
/// The file's bytes are content-fingerprinted without transformation and
/// tracked for hot-reload invalidation. Use #link(<asset-raw>)[`asset.raw`]
/// instead when emitting in-memory text or bytes that do not come from a file
/// on disk. Because an arbitrary file has no single HTML representation,
/// placing `#asset.file(..)` directly in content emits the file only and
/// renders no HTML markup. `output` is settable with `#set asset.file(..)`.
///
/// ```example
/// // Link to a fingerprinted copy:
/// #context html.img(src: asset.file("icon.svg").url(), alt: "Icon")
///
/// // Or emit at a fixed root path without rendering any HTML:
/// #asset.file("icon.svg", output: "/favicon.svg")
/// ```
#[elem(scope, name = "file")]
pub struct FileAsset {
    /// Path to the file. A leading `/` resolves from the project root;
    /// otherwise the path resolves relative to the calling `.typ` file.
    #[required]
    pub path: PathOrStr,

    /// Output path policy: `auto`, an explicit bundle path, or a
    /// `(hash, ext, stem) => str` function. See
    /// #link(<asset-output>)[Output paths].
    #[default(OutputReq::Auto)]
    pub output: OutputReq,
}

asset_methods!(FileAsset, spec, output, Some(Encoding::Utf8));

/// Build a `asset.file` element's [`AssetSpec`]. A file asset is a verbatim copy
/// keyed only by its path, so the style chain is unused (`_styles`); it takes
/// one solely to share the [`asset_methods`] shape with the other elements.
fn spec(elem: &Packed<FileAsset>, _styles: StyleChain) -> HintedStrResult<AssetSpec> {
    Ok(AssetSpec::File(FileSpec {
        file: resolve_path(&elem.path, elem.span())?,
    }))
}

fn output(elem: &Packed<FileAsset>, styles: StyleChain) -> HintedStrResult<OutputReq> {
    Ok(elem.output.get_cloned(styles))
}

/// Default show: a bare `asset.file(..)` emits the file and renders nothing.
pub const SHOW_RULE: ShowFn<FileAsset> = |elem, engine, styles| {
    show_asset(
        engine,
        styles,
        spec(elem, styles),
        elem.span(),
        output(elem, styles),
    )
};
