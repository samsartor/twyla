//! `asset.raw` — build an in-memory verbatim asset.

use ecow::EcoString;
use typst_library::foundations::Bytes;

use super::{Built, ser_bytes, sha256};
use crate::emit::Emit;

/// Spec for an in-memory verbatim asset (`asset.raw`).
#[derive(Clone, PartialEq, Eq, Hash, Debug, serde::Serialize)]
pub struct RawSpec {
    #[serde(serialize_with = "ser_bytes")]
    pub bytes: Bytes,
    /// Output extension (drives the static server's Content-Type), sniffed
    /// by the caller; `None` → `bin`.
    pub ext: Option<EcoString>,
}

/// Wrap already-loaded bytes as a verbatim asset. No deps: the bytes are
/// inline in (or derived from) the source, which the typst `World` already
/// tracks, and the spec is keyed by the bytes' content, so any change yields a
/// different spec rather than needing revalidation.
pub fn build(spec: &RawSpec) -> Built {
    Built {
        sha256: sha256(&spec.bytes),
        ext: spec.ext.as_ref().map(|e| e.to_string()),
        stem: None,
        emit: Emit::Bytes(spec.bytes.clone()),
        dimensions: None,
        elem_id: None,
        output_path: None,
        companions: Vec::new(),
        preload: Vec::new(),
    }
}
