//! The on-disk asset cache, under `.twyla/cache` in the project root.
//!
//! Asset outputs live in an [`ObjectStore`]: content-addressed by their
//! SHA-256, written once and never modified, so the dev server can serve
//! them and `twyla build` can hard-link them into the output dir without
//! either seeing a half-written or later-rewritten file. Outputs are filed
//! there as soon as they're built, and the in-memory asset records keep just
//! the path ([`Emit::Object`]) — no build's output stays resident.
//!
//! Assets are keyed by their [`SpecKey`]: the SHA-256 of the spec's
//! serialized form. `Hash` can't be used for this — it isn't stable across
//! processes (see [`AssetSpec`]).

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use sha2::{Digest, Sha256};

use crate::asset::{AssetSpec, Built};
use crate::render::Emit;

/// Immutable, content-addressed files under `<cache>/objects/`, named by
/// the SHA-256 of their contents: `objects/ab/ab12…ef`.
///
/// Objects are written to a temporary name and renamed into place, so a
/// reader (another thread, or a second twyla process sharing the cache)
/// sees a whole object or none. They're made read-only: `twyla build`
/// hard-links them into the output dir, and a hard link shares permissions,
/// so an accidental in-place edit of an output fails instead of corrupting
/// the cache. (Most tools replace files by renaming, which is harmless.)
#[derive(Debug)]
pub struct ObjectStore {
    /// The cache root, `<root>/.twyla/cache`.
    dir: PathBuf,
    /// Set once the cache dir (and `.twyla/.gitignore`) exist.
    ready: OnceLock<()>,
}

impl ObjectStore {
    pub fn new(cache_dir: PathBuf) -> Self {
        Self {
            dir: cache_dir,
            ready: OnceLock::new(),
        }
    }

    /// Where the object with this digest lives (whether or not it exists).
    pub fn path(&self, sha256: &[u8; 32]) -> PathBuf {
        let hex = hex::encode(sha256);
        self.dir.join("objects").join(&hex[..2]).join(hex)
    }

    /// File `bytes`, whose SHA-256 is `sha256`, and return its path. A no-op
    /// if the object already exists: same digest, same bytes.
    pub fn put(&self, bytes: &[u8], sha256: &[u8; 32]) -> io::Result<PathBuf> {
        let path = self.path(sha256);
        if path.exists() {
            return Ok(path);
        }
        self.ensure_dir()?;
        let parent = path.parent().expect("objects have a parent");
        fs::create_dir_all(parent)?;
        let tmp = temp_path(parent);
        let written = (|| {
            let mut file = fs::File::create(&tmp)?;
            file.write_all(bytes)?;
            let mut perms = file.metadata()?.permissions();
            perms.set_readonly(true);
            file.set_permissions(perms)?;
            drop(file);
            fs::rename(&tmp, &path)
        })();
        if written.is_err() {
            let _ = fs::remove_file(&tmp);
            // Lost a race with another writer of the same object: fine.
            if path.exists() {
                return Ok(path);
            }
        }
        written.map(|()| path)
    }

    /// Move a fresh build's in-memory outputs ([`Emit::Bytes`], the asset's
    /// own and its companions') into the store, leaving [`Emit::Object`]s
    /// behind, so the bytes are dropped. If the store can't be written (a
    /// read-only checkout, a full disk) the bytes stay in memory: the cache
    /// is an optimization, never a reason to fail a build.
    pub fn absorb(&self, built: &mut Built) {
        self.absorb_emit(&mut built.emit, &built.sha256);
        for companion in &mut built.companions {
            self.absorb_emit(&mut companion.emit, &companion.sha256);
        }
    }

    fn absorb_emit(&self, emit: &mut Emit, sha256: &[u8; 32]) {
        if let Emit::Bytes(bytes) = emit
            && let Ok(path) = self.put(bytes, sha256)
        {
            *emit = Emit::Object(path);
        }
    }

    /// Create the cache dir on first use, with a `.gitignore` covering all
    /// of `.twyla/` (like `.pytest_cache` or `.ruff_cache` do), so the cache
    /// never shows up as untracked files.
    fn ensure_dir(&self) -> io::Result<()> {
        if self.ready.get().is_some() {
            return Ok(());
        }
        fs::create_dir_all(&self.dir)?;
        if let Some(twyla) = self.dir.parent() {
            let ignore = twyla.join(".gitignore");
            if !ignore.exists() {
                // Best effort: a missing .gitignore is cosmetic.
                let _ = fs::write(&ignore, "# Created by twyla.\n*\n");
            }
        }
        let _ = self.ready.set(());
        Ok(())
    }
}

/// A fresh temporary name in `dir`, unique across threads and processes.
pub(crate) fn temp_path(dir: &Path) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    dir.join(format!(".tmp-{}-{n}", std::process::id()))
}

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
