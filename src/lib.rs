//! twyla — a typst-based static site generator.
//!
//! Modules used by the `twyla` CLI:
//!
//! - [`render`] — compile typst content to HTML through the bundle
//!   export feature. Single-slug and full-site entry points.
//! - [`diff`] — structural HTML AST diff with opt-in relaxations. Used
//!   by the porting workflow to verify zola ↔ typst equivalence.
//! - [`import`] — generate a typst draft from a zola markdown post.
//!   Output is scaffolding, not a maintained md↔typ sync.
//! - [`serve`] — zero-flag dev server.
//! - [`session`] — the dev server's persistent rebuild step + watch set.
//! - [`watch`] — the dev server's file watcher (path-aware, race-checked).
//! - [`ledger`] — what each build read from disk, recorded at access time.
//! - [`cache`] — the on-disk asset cache under `.twyla/cache`.

pub mod build;

pub use twyla_convert as convert;
pub use twyla_convert::import;
pub use twyla_core::ledger;
pub use twyla_core::{TwylaContext, project, slug};
pub use twyla_html as html;
pub use twyla_html::diff;
pub use twyla_render::{RenderSession, session};
pub use twyla_render::{
    asset, cache, compile, content, document, examples, lint, progress, redirect, reflect, render,
    resolver, rules,
};
pub use twyla_serve as serve;
pub use twyla_watch as watch;

#[cfg(test)]
mod invariants;
