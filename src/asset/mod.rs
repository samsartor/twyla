//! Asset system facade and Typst `asset` module registration.
//!
//! Shared concrete asset data types, specs, option types, results, the
//! introspection/request protocol, [`twyla_core::asset_methods!`], and the
//! lightweight `file`/`raw` assets live in [`twyla_core::asset`]. Each
//! heavyweight processor (`sass`, `svg`, `image`, `typst_doc`, `js`) lives in
//! its own crate (`twyla-asset-*`) and is re-exported here to preserve
//! existing paths.

pub(crate) use twyla_asset_image as image;
pub(crate) use twyla_asset_js as js;
pub(crate) use twyla_asset_sass as sass;
pub(crate) use twyla_asset_svg as svg;
pub(crate) use twyla_asset_typst as typst_doc;
pub(crate) use twyla_core::asset::{file, raw};

pub use twyla_core::asset::{
    ASSET_PENDING, AssetInput, AssetReq, AssetReqIntrospect, AssetSource, AssetSpec, Built,
    Companion, CompanionKind, OutputReq, Resolution, ResolvedAsset, ResolvedImage, StableFileId,
    decode, decode_empty, emit_or_request, hash_spec, introspect_asset, read_or_request,
    resolve_image_or_request, resolve_input, resolve_or_request, resolve_path, sha256,
};

use typst::foundations::{Binding, Module, Scope, Value};

/// Build the `asset` module (`asset.file`, `asset.sass`, …) for the global
/// scope. Each name binds an *element* so `#set asset.sass(..)` works.
pub fn module() -> Module {
    let mut scope = Scope::new();
    scope.define_elem::<file::FileAsset>();
    scope.define_elem::<sass::SassAsset>();
    scope.define_elem::<svg::SvgAsset>();
    scope.define_elem::<image::ImageAsset>();
    scope.define_elem::<raw::RawAsset>();
    scope.define_elem::<typst_doc::TypstAsset>();
    scope.define_elem::<js::JsAsset>();
    Module::new("asset", scope)
}

/// Bind the `asset` module into a global scope. Called from
/// [`crate::render::install_stdlib`].
pub fn install(global: &mut Scope) {
    global.bind("asset".into(), Binding::detached(Value::Module(module())));
}

#[cfg(test)]
mod js_tests;
#[cfg(test)]
mod tests;
