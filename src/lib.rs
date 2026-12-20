//! Build a Typst site with [`render_site`] or keep a [`RenderSession`] across edits.
//!
//! [`TwylaContext`] defines the project layout and URL policy. A successful
//! render returns [`Outputs`], the same files used by [`build`] and [`serve`].
//! The [`convert`] crate provides Markdown import and migration tools.

pub mod build;

pub use twyla_convert as convert;
pub use twyla_core as core;
pub use twyla_core::TwylaContext;
pub use twyla_html as html;
pub use twyla_render as render;
pub use twyla_render::{Output, Outputs, RenderError, RenderSession, render_site};
pub use twyla_serve as serve;
pub use twyla_watch as watch;

#[cfg(test)]
mod invariants;
