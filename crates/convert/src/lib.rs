//! Markdown site porting harness and draft importer for twyla.
//!
//! - [`run`] — discover Zola/Hugo markdown sites, draft missing `.typ`
//!   files, compile via [`twyla_render`], diff against ground truth, and audit
//!   links.
//! - [`import`] — Markdown + frontmatter + shortcode frontend targeting the
//!   shared [`ir`] tree.

mod convert;
pub use convert::*;
pub mod import;
