//! `asset.raw` — build an in-memory verbatim asset.

use ecow::EcoString;
use typst_library::foundations::Bytes;

use super::{Built, sha256};
use crate::emit::Emit;

/// Wrap already-loaded bytes as a verbatim asset. No deps: the bytes are
/// inline in (or derived from) the source, which the typst `World` already
/// tracks, and the spec is keyed by the bytes' content, so any change yields a
/// different spec rather than needing revalidation.
pub fn build(bytes: Bytes, ext: Option<EcoString>) -> Built {
    Built {
        sha256: sha256(&bytes),
        ext: ext.map(|e| e.to_string()),
        stem: None,
        emit: Emit::Bytes(bytes),
        dimensions: None,
        elem_id: None,
        output_path: None,
        companions: Vec::new(),
        preload: Vec::new(),
    }
}
