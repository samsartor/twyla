//! Normalized HTML AST and structural diff utilities for twyla.
//!
//! - [`parse_html`] — HTML5 parsing via `html5ever`, normalization, serialization,
//!   subtree selection, and link extraction/resolution.
//! - [`diff`] — structural HTML AST comparison with opt-in relaxation rules
//!   and diff/patch formatting.

pub mod diff;
mod html;
pub use html::*;
