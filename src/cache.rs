//! The on-disk asset cache, under `.twyla/cache` in the project root.
//!
//! Assets are keyed by their [`SpecKey`]: the SHA-256 of the spec's
//! serialized form. `Hash` can't be used for this — it isn't stable across
//! processes (see [`AssetSpec`]).

use sha2::{Digest, Sha256};

use crate::asset::AssetSpec;

/// An [`AssetSpec`]'s on-disk identity: its serialized form, and the hash
/// of that which names its cache entry. A cache hit compares the stored
/// `json` with the requested spec's, so a key collision is a miss, never
/// a wrong asset.
#[derive(Debug, Clone, PartialEq)]
pub struct SpecKey {
    pub json: serde_json::Value,
    /// Lowercase hex, 32 digits (128 bits) of the SHA-256 of `json`'s
    /// compact encoding.
    pub hex: String,
}

impl SpecKey {
    pub fn new(spec: &AssetSpec) -> Self {
        let json = serde_json::to_value(spec).expect("asset specs always serialize");
        let bytes = serde_json::to_vec(&json).expect("json values always serialize");
        let hex = hex::encode(&Sha256::digest(&bytes)[..16]);
        Self { json, hex }
    }
}

#[cfg(test)]
mod tests;
