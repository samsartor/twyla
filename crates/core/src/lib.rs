//! Shared core types and helpers for twyla.
//!
//! Keeps heavy processor dependencies out of the shared foundation so asset
//! processors, rendering, serving, and conversion crates can depend on one
//! common layer:
//!
//! - [`project`] — project layout, configuration, URL/output path rules, and
//!   content tree scanning.
//! - [`document`] — shared [`document::ResolvedDocument`] and
//!   [`document::DeclSpan`] metadata types.
//! - [`redirect`] — validated [`redirect::Redirect`] target and
//!   [`redirect::RedirectStatus`] types.
//! - [`output`] — shared [`output::Output`] and [`output::OutputDoc`] site
//!   output items.
//! - [`emit`] — [`emit::Emit`] output payloads and atomic temp-file writing
//!   helpers shared by builds, serving, and the on-disk cache.
//! - [`asset`] — concrete [`asset::AssetSpec`] and per-processor option types,
//!   [`asset::Built`]/[`asset::Companion`]/[`asset::ResolvedAsset`] results,
//!   shared introspection/request/read/resolve helpers, [`asset_methods!`], and
//!   lightweight `file`/`raw` assets.
//! - [`mime`] — extension-to-MIME lookup shared by serving and JS inline
//!   imports.
//! - [`packages`] — recorded Typst package lookup and recording sub-world
//!   shared by site rendering and asset builds.
//! - [`slug`] — ASCII and Hugo/goldmark slugification helpers.

pub mod asset;
pub mod document;
pub mod emit;
pub mod mime;
pub mod output;
pub mod packages;
pub mod project;
pub mod redirect;
pub mod slug;
