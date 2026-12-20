//! Markdown site porting harness and draft importer for twyla.
//!
//! - [`convert`] — discover Zola/Hugo markdown sites, draft missing `.typ`
//!   files, compile via [`twyla_render`], diff against ground truth, and audit
//!   links.
//! - [`import`] — Markdown + frontmatter + shortcode frontend targeting the
//!   shared [`convert::ir`] tree.

pub mod convert;
pub mod import;
