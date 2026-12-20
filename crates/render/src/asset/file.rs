//! `asset.file` — Typst element binding and show rule for verbatim project
//! files.

use super::{AssetSpec, OutputReq, emit_or_request, resolve_path};
use typst_library::diag::HintedStrResult;
use typst_library::foundations::{Packed, PathOrStr, ShowFn, StyleChain, elem, func, scope};
use typst_library::loading::Encoding;

pub(crate) use twyla_core::asset::file::{FileSpec, build};

/// Pulls in a file verbatim as an asset.
///
/// ```typ
/// #context html.elem("img", attrs: (src: asset.file("logo.svg").url()))
/// ```
#[elem(scope, name = "file")]
pub struct FileAsset {
    /// Path to the file, relative to the calling file.
    #[required]
    pub path: PathOrStr,

    /// Bundle-relative output path policy.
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

/// Default show: a bare `asset.file(..)` emits and renders nothing.
pub const SHOW_RULE: ShowFn<FileAsset> = |elem, engine, styles| {
    emit_or_request(
        engine,
        spec(elem, styles),
        elem.span(),
        output(elem, styles),
    )
};
