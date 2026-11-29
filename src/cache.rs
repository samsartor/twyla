//! The on-disk asset cache, under `.twyla/cache` in the project root
//! ([`TwylaContext::cache_dir`](crate::project::TwylaContext::cache_dir)).
//!
//! ```text
//! .twyla/cache/
//!   objects/ab/ab12…ef     an asset output, named by its SHA-256
//!   entries/cd/cd34…01.json  one per asset spec, named by its SpecKey
//!   entries/unstable/…json   the same, for specs no later run can load
//! ```
//!
//! **Objects** are asset outputs, content-addressed, written once and never
//! modified, so the dev server can serve them and `twyla build` can
//! hard-link them into the output dir without either seeing a half-written
//! or later-rewritten file. Outputs are filed there as soon as they're built
//! ([`Cache::absorb`]), and the in-memory asset records keep just the path
//! ([`Emit::Object`]) — no build's output stays resident.
//!
//! **Entries** record what a spec built to, so a later run can reuse it
//! without rebuilding: the serialized spec, the output (as object digests)
//! and its metadata, every file the build touched (its ledger
//! [`Dep`]s), and its warnings as plain strings. They're looked up lazily,
//! when a spec is requested, and trusted only if the deps still
//! [revalidate](ledger::revalidate) against the disk — the same check the
//! dev server applies between rebuilds, so changes made while no twyla was
//! watching are caught. Anything unexpected (an unparseable file, another
//! [`FORMAT_VERSION`], twyla version or project root, a different spec under the same key,
//! a missing object) is a miss: the spec is rebuilt and its entry
//! overwritten. Failed builds aren't stored.
//!
//! Specs are keyed by their [`SpecKey`]: the SHA-256 of the spec's
//! serialized form. `Hash` can't be used for this — it isn't stable across
//! processes (see [`AssetSpec`]).
//!
//! What revalidation can't see, and so can go stale: anything a build
//! depends on that isn't a file it read — the fonts and the date an
//! `asset.typst` document sees, and twyla's own code (an entry written by
//! another twyla version is ignored, but builds of the same version number
//! aren't told apart).

use std::collections::HashSet;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use typst::diag::SourceDiagnostic;

use crate::asset::{AssetSpec, Built, Companion, CompanionKind};
use crate::ledger::{self, Dep, Revalidation};
use crate::render::Emit;

/// The version of the entry format. Bump it on any change to [`Entry`] or to
/// how specs serialize ([`SpecKey`]); entries of another version are
/// ignored and overwritten.
pub const FORMAT_VERSION: u32 = 1;

/// The twyla version that wrote an entry. Builds of another version might
/// produce different outputs for the same spec, so their entries are
/// ignored.
const TWYLA_VERSION: &str = env!("CARGO_PKG_VERSION");

/// A project's on-disk cache. See the module docs.
#[derive(Debug)]
pub struct Cache {
    /// The cache root, `<root>/.twyla/cache`.
    dir: PathBuf,
    /// The project root. Entries record it: their deps (and verbatim
    /// copies) are absolute paths into it, so an entry carried into another
    /// checkout along with `.twyla` would validate against the wrong files.
    root: PathBuf,
    /// Set once the cache dir (and `.twyla/.gitignore`) exist.
    ready: OnceLock<()>,
}

/// A cache entry that still holds: what a spec built to.
#[derive(Debug)]
pub struct Loaded {
    pub built: Built,
    /// The build's deps, restamped if revalidation re-hashed any.
    pub deps: Vec<Dep>,
    /// The build's warnings, as plain text.
    pub warnings: Vec<String>,
    /// Files re-hashed by revalidation (for [`ResolverStats`](crate::resolver::ResolverStats)).
    pub content_reads: usize,
}

impl Cache {
    pub fn new(root: &Path, cache_dir: PathBuf) -> Self {
        Self {
            dir: cache_dir,
            root: root.to_path_buf(),
            ready: OnceLock::new(),
        }
    }

    // -- objects ------------------------------------------------------------

    /// Where the object with this digest lives (whether or not it exists).
    pub fn object_path(&self, sha256: &[u8; 32]) -> PathBuf {
        let hex = hex::encode(sha256);
        self.dir.join("objects").join(&hex[..2]).join(hex)
    }

    /// File `bytes`, whose SHA-256 is `sha256`, as an object and return its
    /// path. A no-op if the object already exists: same digest, same bytes.
    ///
    /// Written to a temporary name and renamed into place, so a reader
    /// (another thread, or a second twyla process sharing the cache) sees a
    /// whole object or none. Made read-only: `twyla build` hard-links
    /// objects into the output dir, and a hard link shares permissions, so
    /// an accidental in-place edit of an output fails instead of corrupting
    /// the cache. (Most tools replace files by renaming, which is harmless.)
    pub fn put(&self, bytes: &[u8], sha256: &[u8; 32]) -> io::Result<PathBuf> {
        let path = self.object_path(sha256);
        if path.exists() {
            return Ok(path);
        }
        self.ensure_dir()?;
        fs::create_dir_all(path.parent().expect("objects have a parent"))?;
        let written = replace_via_temp(&path, |tmp| {
            let mut file = create_new(tmp)?;
            file.write_all(bytes)?;
            let mut perms = file.metadata()?.permissions();
            perms.set_readonly(true);
            file.set_permissions(perms)
        });
        // Lost a race with another writer of the same object: fine.
        if written.is_err() && path.exists() {
            return Ok(path);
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

    // -- entries ------------------------------------------------------------

    /// `entries/ab/<key>.json`, or `entries/unstable/<key>.json` for an
    /// unstable spec (see [`sweep_unstable`](Self::sweep_unstable)).
    fn entry_path(&self, key: &SpecKey) -> PathBuf {
        let shard = if key.stable {
            &key.hex[..2]
        } else {
            "unstable"
        };
        self.dir
            .join("entries")
            .join(shard)
            .join(format!("{}.json", key.hex))
    }

    /// Delete the entries of unstable specs (inline `asset.typst` content)
    /// except `keep`'s, with the objects only they used (unless `live`).
    ///
    /// No run can load an unstable entry (its key is a process-local hash),
    /// and the next run of the same site writes its own under new keys, so
    /// they'd otherwise pile up run after run. They're kept only to record
    /// which objects the run that wrote them uses: a run calls this once it
    /// has compiled successfully, with the keys it holds. (A second twyla
    /// running on the same project at the same time loses its unstable
    /// entries this way, and possibly their objects, until it rebuilds them.)
    pub fn sweep_unstable(&self, keep: &HashSet<String>, live: impl Fn(&[u8; 32]) -> bool) {
        let Ok(dir) = fs::read_dir(self.dir.join("entries").join("unstable")) else {
            return;
        };
        for file in dir.flatten() {
            let path = file.path();
            let Some(hex) = path.file_stem().and_then(|stem| stem.to_str()) else {
                continue;
            };
            if keep.contains(hex) || path.extension().is_none_or(|ext| ext != "json") {
                continue;
            }
            let objects = old_objects(&path);
            if fs::remove_file(&path).is_ok() {
                for sha in objects {
                    if !live(&sha) {
                        let _ = fs::remove_file(self.object_path(&sha));
                    }
                }
            }
        }
    }

    /// The stored build of `key`'s spec, if there is one and it still holds: same
    /// format and twyla version, same project root, same spec, every object present, and every
    /// dep still valid. Never for an [unstable](AssetSpec::is_stable) spec,
    /// whose entry another run wrote for a different spec.
    ///
    /// If revalidation had to re-hash a touched file, the entry is rewritten
    /// with the fresh stamps, so the next run doesn't re-hash it again.
    pub fn load(&self, key: &SpecKey) -> Option<Loaded> {
        if !key.stable {
            return None;
        }
        let path = self.entry_path(key);
        let mut entry: Entry = serde_json::from_slice(&fs::read(&path).ok()?).ok()?;
        if entry.format != FORMAT_VERSION
            || entry.twyla != TWYLA_VERSION
            || entry.root != self.root
            || entry.spec != key.json
        {
            return None;
        }
        let built = entry.built.to_built(self)?;
        let mut content_reads = 0;
        match ledger::revalidate(&entry.deps, &mut content_reads) {
            Revalidation::Valid => {}
            Revalidation::Restamped(deps) => {
                entry.deps = deps;
                let _ = write_atomically(&path, &entry);
            }
            Revalidation::Changed => return None,
        }
        Some(Loaded {
            built,
            deps: entry.deps,
            warnings: entry.warnings,
            content_reads,
        })
    }

    /// Store `built` as `key`'s entry, replacing any previous one. Skipped
    /// (best effort, like every cache write) when it can't be reused later:
    /// an output still in memory (the object store is unwritable), or a dep
    /// that hit a [transient](ledger::is_transient) error, which never
    /// revalidates.
    ///
    /// The objects only the replaced entry used are deleted, unless `live`
    /// says something in memory still points at them. Another entry on disk
    /// may share one (two specs that built identical bytes); it then finds
    /// its object missing when loaded, and rebuilds.
    pub fn save(
        &self,
        key: &SpecKey,
        built: &Built,
        deps: &[Dep],
        warnings: &[SourceDiagnostic],
        live: impl Fn(&[u8; 32]) -> bool,
    ) {
        if deps
            .iter()
            .any(|dep| dep.error.is_some_and(ledger::is_transient))
        {
            return;
        }
        let Some(stored) = StoredBuilt::of(built) else {
            return;
        };
        let entry = Entry {
            format: FORMAT_VERSION,
            twyla: TWYLA_VERSION.into(),
            root: self.root.clone(),
            spec: key.json.clone(),
            built: stored,
            deps: deps.to_vec(),
            warnings: warnings.iter().map(warning_text).collect(),
        };
        let path = self.entry_path(key);
        let old = old_objects(&path);
        if self.ensure_dir().is_err() || write_atomically(&path, &entry).is_err() {
            return;
        }
        let new = entry.built.objects();
        for sha in old {
            if !new.contains(&sha) && !live(&sha) {
                let _ = fs::remove_file(self.object_path(&sha));
            }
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

/// Replace `dest` by filling a fresh temporary file next to it and renaming
/// that over `dest`, so a reader sees the old file or the new one, never a
/// partial one, and the old file is never opened for writing.
///
/// `fill` must create the temporary file exclusively (with [`create_new`]
/// or a hard link), failing with [`io::ErrorKind::AlreadyExists`] if the
/// name is taken: a file there (a stray temp from a crashed run, or a site
/// output that happens to look like one) is never truncated or deleted, just
/// skipped for another name.
pub(crate) fn replace_via_temp(
    dest: &Path,
    mut fill: impl FnMut(&Path) -> io::Result<()>,
) -> io::Result<()> {
    let dir = dest.parent().unwrap_or(Path::new("."));
    let mut attempts = 0;
    loop {
        let tmp = temp_path(dir);
        match fill(&tmp) {
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists && attempts < 8 => {
                attempts += 1;
            }
            Err(err) => {
                // Only a file this call created; `AlreadyExists` means
                // `fill` created nothing.
                if err.kind() != io::ErrorKind::AlreadyExists {
                    let _ = fs::remove_file(&tmp);
                }
                return Err(err);
            }
            Ok(()) => {
                let renamed = fs::rename(&tmp, dest);
                if renamed.is_err() {
                    let _ = fs::remove_file(&tmp);
                }
                return renamed;
            }
        }
    }
}

/// Create a file that must not exist yet (see [`replace_via_temp`]).
pub(crate) fn create_new(path: &Path) -> io::Result<fs::File> {
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
}

/// A fresh temporary name in `dir`: the process id, a per-process random
/// nonce (so a reused pid doesn't retrace a crashed run's names), and a
/// counter.
fn temp_path(dir: &Path) -> PathBuf {
    use std::hash::{BuildHasher, RandomState};
    static NONCE: OnceLock<u64> = OnceLock::new();
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nonce = NONCE.get_or_init(|| RandomState::new().hash_one(std::process::id()));
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    dir.join(format!(".tmp-{}-{nonce:016x}-{n}", std::process::id()))
}

/// Write `entry` to `path` via a temporary file and a rename, so a reader
/// never sees a partial entry.
fn write_atomically(path: &Path, entry: &Entry) -> io::Result<()> {
    fs::create_dir_all(path.parent().expect("entries have a parent"))?;
    let json = serde_json::to_vec_pretty(entry).map_err(io::Error::other)?;
    replace_via_temp(path, |tmp| create_new(tmp)?.write_all(&json))
}

/// The objects the entry at `path` points to, as far as it can be read: any
/// entry that parses, even of another version, so a format or twyla upgrade
/// cleans up after itself as specs are rebuilt.
fn old_objects(path: &Path) -> Vec<[u8; 32]> {
    let Some(entry) = fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
    else {
        return Vec::new();
    };
    let built = &entry["built"];
    let mut files = vec![built];
    if let Some(companions) = built["companions"].as_array() {
        files.extend(companions);
    }
    files
        .into_iter()
        .filter(|file| file["emit"] == "object")
        .filter_map(|file| parse_sha(file["sha256"].as_str()?))
        .collect()
}

fn parse_sha(hex: &str) -> Option<[u8; 32]> {
    hex::decode(hex).ok()?.try_into().ok()
}

/// A warning as an entry stores it: its message and hints, without the
/// spans, which mean nothing to another process.
fn warning_text(diag: &SourceDiagnostic) -> String {
    let mut text = diag.message.to_string();
    for hint in &diag.hints {
        text.push_str(&format!(" (hint: {})", hint.v));
    }
    text
}

// ---------------------------------------------------------------------------
// The entry format
// ---------------------------------------------------------------------------

/// One `entries/…/<key>.json`. Never read back across versions (see
/// [`FORMAT_VERSION`]), so it needs no compatibility shims.
#[derive(Debug, Serialize, Deserialize)]
struct Entry {
    format: u32,
    twyla: String,
    /// The project root the entry's paths point into (see [`Cache::root`]).
    root: PathBuf,
    /// The spec, as [`SpecKey::json`].
    spec: serde_json::Value,
    built: StoredBuilt,
    deps: Vec<Dep>,
    warnings: Vec<String>,
}

/// A [`Built`], with its outputs as references into the object store.
#[derive(Debug, Serialize, Deserialize)]
struct StoredBuilt {
    emit: StoredEmit,
    #[serde(with = "hex_sha")]
    sha256: [u8; 32],
    ext: Option<String>,
    stem: Option<String>,
    dimensions: Option<(u32, u32)>,
    elem_id: Option<String>,
    output_path: Option<String>,
    companions: Vec<StoredCompanion>,
    preload: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct StoredCompanion {
    path: String,
    emit: StoredEmit,
    #[serde(with = "hex_sha")]
    sha256: [u8; 32],
    kind: CompanionKind,
}

/// Where an output's bytes are: the object named by its `sha256`, or a
/// project file emitted verbatim ([`Emit::Copy`]).
#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum StoredEmit {
    Object,
    Copy(PathBuf),
}

impl StoredEmit {
    /// `None` for in-memory bytes, which can't be stored.
    fn of(emit: &Emit) -> Option<Self> {
        match emit {
            Emit::Bytes(_) => None,
            Emit::Object(_) => Some(Self::Object),
            Emit::Copy(path) => Some(Self::Copy(path.clone())),
        }
    }

    /// `None` if the object is gone.
    fn to_emit(&self, cache: &Cache, sha256: &[u8; 32]) -> Option<Emit> {
        match self {
            Self::Object => {
                let path = cache.object_path(sha256);
                path.exists().then_some(Emit::Object(path))
            }
            Self::Copy(path) => Some(Emit::Copy(path.clone())),
        }
    }
}

impl StoredBuilt {
    fn of(built: &Built) -> Option<Self> {
        Some(Self {
            emit: StoredEmit::of(&built.emit)?,
            sha256: built.sha256,
            ext: built.ext.clone(),
            stem: built.stem.clone(),
            dimensions: built.dimensions,
            elem_id: built.elem_id.clone(),
            output_path: built.output_path.clone(),
            companions: built
                .companions
                .iter()
                .map(|c| {
                    Some(StoredCompanion {
                        path: c.path.clone(),
                        emit: StoredEmit::of(&c.emit)?,
                        sha256: c.sha256,
                        kind: c.kind,
                    })
                })
                .collect::<Option<_>>()?,
            preload: built.preload.clone(),
        })
    }

    fn to_built(&self, cache: &Cache) -> Option<Built> {
        Some(Built {
            emit: self.emit.to_emit(cache, &self.sha256)?,
            sha256: self.sha256,
            ext: self.ext.clone(),
            stem: self.stem.clone(),
            dimensions: self.dimensions,
            elem_id: self.elem_id.clone(),
            output_path: self.output_path.clone(),
            companions: self
                .companions
                .iter()
                .map(|c| {
                    Some(Companion {
                        path: c.path.clone(),
                        emit: c.emit.to_emit(cache, &c.sha256)?,
                        sha256: c.sha256,
                        kind: c.kind,
                    })
                })
                .collect::<Option<_>>()?,
            preload: self.preload.clone(),
        })
    }

    /// The objects this build's outputs are.
    fn objects(&self) -> Vec<[u8; 32]> {
        let own = (self.emit == StoredEmit::Object).then_some(self.sha256);
        own.into_iter()
            .chain(
                self.companions
                    .iter()
                    .filter(|c| c.emit == StoredEmit::Object)
                    .map(|c| c.sha256),
            )
            .collect()
    }
}

/// A SHA-256 as lowercase hex.
mod hex_sha {
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    pub fn serialize<S: Serializer>(sha: &[u8; 32], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&hex::encode(sha))
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<[u8; 32], D::Error> {
        let hex = String::deserialize(d)?;
        super::parse_sha(&hex).ok_or_else(|| D::Error::custom("not a sha256"))
    }
}

// ---------------------------------------------------------------------------
// Keys
// ---------------------------------------------------------------------------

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
    /// [`AssetSpec::is_stable`]: whether `json` means the same thing in
    /// another process.
    pub stable: bool,
}

impl SpecKey {
    pub fn new(spec: &AssetSpec) -> Self {
        let json = serde_json::to_value(spec).expect("asset specs always serialize");
        let bytes = serde_json::to_vec(&json).expect("json values always serialize");
        let hex = hex::encode(&Sha256::digest(&bytes)[..16]);
        let stable = spec.is_stable();
        Self { json, hex, stable }
    }
}

#[cfg(test)]
mod tests;
