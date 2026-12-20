//! Normalized HTML AST and structural diff utilities for twyla.
//!
//! - [`html`] — HTML5 parsing via `html5ever`, normalization, serialization,
//!   subtree selection, and link extraction/resolution.
//! - [`diff`] — structural HTML AST comparison with opt-in relaxation rules
//!   and diff/patch formatting.

pub mod diff;
pub mod html;
