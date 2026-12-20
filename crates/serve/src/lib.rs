//! Zero-flag dev server and persistent rebuild session for twyla.
//!
//! - [`serve`] — HTTP dev server, SSE live reload, and watcher loop.
//! - [`session`] — persistent [`session::DevSession`] rebuild step and watch
//!   set collection.

pub mod serve;
pub mod session;
