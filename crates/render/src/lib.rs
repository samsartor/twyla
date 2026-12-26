//! Render Typst projects into a set of site outputs.
//!
//! Use [`render_site`] for a single build. For incremental builds, keep a
//! [`RenderSession`] and pass filesystem changes to [`RenderSession::render_after`].
//! Each [`Rebuild`] includes the paths to watch, even when compilation fails.

pub mod asset;
pub mod cache;
pub mod output;
pub mod progress;
pub mod redirect;
pub mod session;

mod compile;
mod content;
mod document;
mod examples;
mod lint;
mod reflect;
mod render;
mod resolver;
mod rules;

pub use document::{DeclSpan, ResolvedDocument};
pub use output::{Output, OutputDoc, Outputs};
pub use render::{RenderError, RenderErrorKind, RenderWorld, render_site};
pub use session::{Rebuild, RenderSession};

#[cfg(feature = "test-support")]
#[doc(hidden)]
pub mod test_support {
    pub use crate::lint::{FeedEntryLintInfo, FeedLintInfo, Page, lint_feed, lint_page};
    pub use crate::render::render_site_with_feed_lints;
}
