//! `asset.raw` — Typst element binding and show rule for verbatim in-memory
//! text or bytes.

use super::{AssetSpec, OutputReq, emit_or_request};
use ecow::EcoString;
use typst_library::diag::HintedStrResult;
use typst_library::foundations::{Bytes, Packed, ShowFn, Str, StyleChain, cast, elem, func, scope};

pub(crate) use twyla_core::asset::raw::{RawSpec, build};

/// Emit inline data verbatim as an asset.
///
/// Use [`asset.file`](super::file::FileAsset) for a path that should be read
/// and watched; `asset.raw` never touches the filesystem.
#[elem(scope, name = "raw")]
pub struct RawAsset {
    /// Text or bytes to emit verbatim.
    #[required]
    pub data: RawData,

    /// Output extension, without a leading dot. This drives the generated
    /// filename and static-server content type.
    #[default(EcoString::from("bin"))]
    pub extension: EcoString,

    /// Bundle-relative output path policy.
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

/// Default show: a bare `asset.raw(..)` emits and renders nothing.
pub const SHOW_RULE: ShowFn<RawAsset> = |elem, engine, styles| {
    emit_or_request(
        engine,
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
