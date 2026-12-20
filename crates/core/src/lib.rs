//! Shared core types and helpers for twyla.
//!
//! Keeps heavy processor dependencies out of the shared foundation so asset
//! processors, rendering, serving, and conversion crates can depend on one
//! common layer:
//!
//! - [`project`] — project configuration, content discovery and output paths.
//! - [`fs`] — filesystem observations, watch sets and changed paths.
//! - [`ledger`] — recording and revalidating filesystem dependencies.
//! - [`redirect`] — validated [`redirect::Redirect`] target and
//!   [`redirect::RedirectStatus`] types.
//! - [`emit`] — [`emit::Emit`] output payloads and atomic temp-file writing
//!   helpers shared by builds, serving, and the on-disk cache.
//! - [`asset`] — shared asset primitives ([`asset::AssetInput`],
//!   [`asset::AssetSource`], [`asset::Built`], [`asset::Companion`]),
//!   serialization helpers, and lightweight `file`/`raw` specs and builds.
//! - [`mime`] — extension-to-MIME lookup shared by serving and JS inline
//!   imports.
//! - [`packages`] — recorded Typst package lookup and recording sub-world
//!   shared by site rendering and asset builds.
//! - [`slug`] — ASCII and Hugo/goldmark slugification helpers.

pub mod asset;
pub mod emit;
pub mod fs;
pub mod ledger;
pub mod mime;
pub mod packages;
pub mod project;
pub mod redirect;
pub mod slug;
pub mod template;

pub use project::{ContentScan, StaticFile, TwylaContext};
pub use template::FileRoots;
