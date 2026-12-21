//! `asset.raw` — Typst element binding and show rule for verbatim in-memory
//! text or bytes.

use super::{AssetSpec, OutputReq, show_asset};
use ecow::EcoString;
use typst_library::diag::HintedStrResult;
use typst_library::foundations::{Bytes, Packed, ShowFn, Str, StyleChain, cast, elem, func, scope};

pub(crate) use twyla_core::asset::raw::{RawSpec, build};

/// Emits in-memory text or bytes verbatim as an asset.
///
/// `asset.raw` never touches the filesystem; it is ideal for generated files
/// such as RSS feeds, JSON indexes, or synthesized stylesheets. Use
/// #link(<asset-file>)[`asset.file`] for files on disk that should be read and
/// watched for changes. Like `asset.file`, placing `#asset.raw(..)` directly in
/// content emits the file only and renders no HTML markup. `.read()` defaults
/// to `encoding: none` (raw `bytes`).
///
/// ```example
/// // Emit an Atom feed at a fixed root path without rendering any HTML:
/// #asset.raw(
///   "<?xml version=\"1.0\" encoding=\"utf-8\"?><feed/>",
///   extension: "xml",
///   output: "/atom.xml",
/// )
///
/// // Or link to generated JSON with a fingerprinted URL:
/// #context html.a(
///   href: asset.raw("{\"ok\":true}", extension: "json").url(),
/// )[Download data]
/// ```
#[elem(scope, name = "raw")]
pub struct RawAsset {
    /// Inline text (`str`, UTF-8 encoded) or binary data (`bytes`) to emit
    /// verbatim.
    #[required]
    pub data: RawData,

    /// Output file extension without a leading dot (e.g. `"json"`, `"xml"`,
    /// `"css"`). Used in the default fingerprinted filename and to infer the
    /// dev server's `Content-Type` header.
    #[default(EcoString::from("bin"))]
    pub extension: EcoString,

    /// Output path policy: `auto`, an explicit bundle path, or a
    /// `(hash, ext, stem) => str` function. See
    /// #link(<asset-output>)[Output paths].
    #[default(OutputReq::Auto)]
    pub output: OutputReq,
}

asset_methods!(RawAsset, spec, output, None);

fn spec(elem: &Packed<RawAsset>, styles: StyleChain) -> HintedStrResult<AssetSpec> {
    Ok(AssetSpec::Raw(RawSpec {
        bytes: elem.data.clone().into_bytes(),
        ext: Some(elem.extension.get_cloned(styles)),
    }))
}

fn output(elem: &Packed<RawAsset>, styles: StyleChain) -> HintedStrResult<OutputReq> {
    Ok(elem.output.get_cloned(styles))
}

/// Default show: a bare `asset.raw(..)` emits the file and renders nothing.
pub const SHOW_RULE: ShowFn<RawAsset> = |elem, engine, styles| {
    show_asset(
        engine,
        styles,
        spec(elem, styles),
        elem.span(),
        output(elem, styles),
    )
};

/// Inline verbatim data. Unlike processing constructors, strings here are
/// data, not paths: the `raw` constructor makes that intent explicit.
#[derive(Clone, Debug, PartialEq, Hash)]
pub enum RawData {
    Str(Str),
    Bytes(Bytes),
}

impl RawData {
    pub fn into_bytes(self) -> Bytes {
        match self {
            Self::Str(value) => Bytes::new(value.as_str().as_bytes().to_vec()),
            Self::Bytes(value) => value,
        }
    }
}

cast! {
    RawData,
    self => match self {
        Self::Str(v) => v.into_value(),
        Self::Bytes(v) => v.into_value(),
    },
    v: Str => Self::Str(v),
    v: Bytes => Self::Bytes(v),
}
