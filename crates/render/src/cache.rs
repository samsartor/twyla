//! The on-disk asset cache, under `.twyla/cache` in the project root
//! ([`TwylaContext::cache_dir`](twyla_core::project::TwylaContext::cache_dir)).
//!
//! ```text
//! .twyla/cache/
//!   objects/ab/ab12…ef         an asset output, named by its SHA-256
//!   entries/cd/cd34…01.json    one per asset spec, named by its SpecKey
//!   runs/<run>.lock            held (locked) by each running twyla
//!   runs/<run>/entries/…json   that run's entries for specs no later run
//!                              can load
//!   runs/<run>/live.json       the objects that run holds in memory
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
//! **Objects are collected** ([`Cache::collect`]) after each successful
//! compile, not deleted when an entry stops pointing at them: one object can
//! be several specs' output, and other twyla processes (a `twyla build`
//! next to a `twyla serve`) may be using one no entry points at any more.
//! An object is deleted only once no entry, no live run, and nothing in
//! this process refers to it, and it hasn't been written or reused for an
//! hour (another process may have just filed it and not yet recorded it).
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
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use twyla_core::emit::{create_new, replace_via_temp, run_name};
use typst::diag::SourceDiagnostic;

use twyla_core::ledger::{self, Dep, Revalidation};

use crate::asset::{AssetSpec, Built, Companion, CompanionKind};
use crate::render::Emit;

/// The version of the entry format. Bump it on any change to `Entry` or to
/// how specs serialize ([`SpecKey`]); entries of another version are
/// ignored and overwritten.
pub const FORMAT_VERSION: u32 = 2;

/// The twyla version that wrote an entry. Builds of another version might
/// produce different outputs for the same spec, so their entries are
/// ignored.
const TWYLA_VERSION: &str = env!("CARGO_PKG_VERSION");

/// How long an unreferenced object is kept after it was last written or
/// reused: long enough that another process that just filed it has
/// recorded it in an entry or its `live.json`.
const GRACE: Duration = Duration::from_secs(60 * 60);

/// A project's on-disk cache. See the module docs.
#[derive(Debug)]
pub struct Cache {
    /// The cache root, `<root>/.twyla/cache`.
    dir: PathBuf,
    /// The project root. Entries record it: their deps (and verbatim
    /// copies) are absolute paths into it, so an entry carried into another
    /// checkout along with `.twyla` would validate against the wrong files.
    root: PathBuf,
    /// Optional external template root (`--template <dir>`). Specs that
    /// address `/__twyla_template__/...` fold this into their cache key and
    /// entry metadata so switching templates never reuses or collides with
    /// another template's cached assets.
    template_root: Option<PathBuf>,
    /// Set once the cache dir (and `.twyla/.gitignore`) exist.
    ready: OnceLock<()>,
    /// This process's run dir, created on first use.
    run: OnceLock<Run>,
}

/// A run's `runs/<run>/` dir, and the lock on `runs/<run>.lock` that tells
/// other processes it's still running. Removed when the [`Cache`] is
/// dropped.
#[derive(Debug)]
struct Run {
    dir: PathBuf,
    lock_path: PathBuf,
    lock: fs::File,
}

impl Drop for Cache {
    fn drop(&mut self) {
        if let Some(run) = self.run.take() {
            // Unlock (close) first: Windows can't delete an open file.
            drop(run.lock);
            let _ = fs::remove_dir_all(&run.dir);
            let _ = fs::remove_file(&run.lock_path);
        }
    }
}

/// A cache entry that still holds: what a spec built to.
#[derive(Debug)]
pub struct Loaded {
    pub built: Built,
    /// The build's deps, restamped if revalidation re-hashed any.
    pub deps: Vec<Dep>,
    /// The build's warnings, as plain text.
    pub warnings: Vec<String>,
    /// Files re-hashed by revalidation (for resolver statistics).
    pub content_reads: usize,
}

impl Cache {
    pub fn new(root: &Path, cache_dir: PathBuf) -> Self {
        Self::with_template(root, cache_dir, None)
    }

    pub fn with_template(root: &Path, cache_dir: PathBuf, template_root: Option<PathBuf>) -> Self {
        Self {
            dir: cache_dir,
            root: root.to_path_buf(),
            template_root,
            ready: OnceLock::new(),
            run: OnceLock::new(),
        }
    }

    /// Compute the on-disk [`SpecKey`] for `spec`, folding in the external
    /// template root when `spec` references the virtual template prefix.
    pub fn spec_key(&self, spec: &AssetSpec) -> SpecKey {
        SpecKey::with_template(spec, self.template_root.as_deref())
    }

    // -- objects ------------------------------------------------------------

    /// Where the object with this digest lives (whether or not it exists).
    pub fn object_path(&self, sha256: &[u8; 32]) -> PathBuf {
        let hex = hex::encode(sha256);
        self.dir.join("objects").join(&hex[..2]).join(hex)
    }

    /// File `bytes`, whose SHA-256 is `sha256`, as an object and return its
    /// path. Just touched if the object already exists: same digest, same
    /// bytes.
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
            // Reused: restart its grace period, so a concurrent `collect`
            // doesn't take it before this run records it.
            touch(&path);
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

    /// `entries/ab/<key>.json`, or `runs/<run>/entries/<key>.json` for an
    /// unstable spec: no other run could load it (its key is a
    /// process-local hash), so it lives and dies with this run.
    fn entry_path(&self, key: &SpecKey) -> io::Result<PathBuf> {
        let dir = if key.stable {
            self.dir.join("entries").join(&key.hex[..2])
        } else {
            self.run()?.dir.join("entries")
        };
        Ok(dir.join(format!("{}.json", key.hex)))
    }

    /// This process's run dir, created and locked on first use. The lock
    /// file comes first, so a dir whose lock is free is always a dead run's.
    fn run(&self) -> io::Result<&Run> {
        if let Some(run) = self.run.get() {
            return Ok(run);
        }
        self.ensure_dir()?;
        let runs = self.dir.join("runs");
        fs::create_dir_all(&runs)?;
        let name = run_name();
        let lock_path = runs.join(format!("{name}.lock"));
        let lock = create_new(&lock_path)?;
        lock.lock()?;
        let dir = runs.join(name);
        fs::create_dir_all(dir.join("entries"))?;
        let run = Run {
            dir,
            lock_path,
            lock,
        };
        // Another thread may have won; its run is used, and ours dropped.
        if let Err(run) = self.run.set(run) {
            drop(run.lock);
            let _ = fs::remove_dir_all(&run.dir);
            let _ = fs::remove_file(&run.lock_path);
        }
        Ok(self.run.get().expect("just set"))
    }

    /// Delete this run's entries for unstable specs (inline `asset.typst`
    /// content) except `keep`'s. Called once a run has compiled
    /// successfully, with the keys it holds; without it a long `serve`
    /// session would collect one per inline content edit. Their objects are
    /// left to [`collect`](Self::collect).
    pub fn sweep_unstable(&self, keep: &HashSet<String>) {
        let Some(run) = self.run.get() else {
            return;
        };
        let Ok(dir) = fs::read_dir(run.dir.join("entries")) else {
            return;
        };
        for file in dir.flatten() {
            let path = file.path();
            let Some(hex) = path.file_stem().and_then(|stem| stem.to_str()) else {
                continue;
            };
            if !keep.contains(hex) {
                let _ = fs::remove_file(&path);
            }
        }
    }

    /// Delete the objects nothing refers to, and the run dirs of twylas
    /// that are no longer running. `live` is every object this process
    /// holds in memory; it's recorded in this run's `live.json` first, for
    /// other processes collecting at the same time.
    ///
    /// An object is referenced by an entry (any version that parses), by a
    /// live run's `live.json` or entries, or by `live`. An unreferenced one
    /// is still kept until it's `GRACE` old, since another process may
    /// have filed it (or reused it) and not recorded it yet. Best effort
    /// throughout: an error skips a file, never fails the compile.
    pub fn collect(&self, live: &HashSet<[u8; 32]>) {
        let Ok(run) = self.run() else {
            return;
        };
        let mut live_list: Vec<String> = live.iter().map(hex::encode).collect();
        live_list.sort();
        let Ok(json) = serde_json::to_vec(&live_list) else {
            return;
        };
        if replace_via_temp(&run.dir.join("live.json"), |tmp| {
            create_new(tmp)?.write_all(&json)
        })
        .is_err()
        {
            return;
        }

        let mut referenced = live.clone();
        for path in json_files(&self.dir.join("entries"), 2) {
            referenced.extend(old_objects(&path));
        }
        let runs = self.dir.join("runs");
        for file in fs::read_dir(&runs).into_iter().flatten().flatten() {
            let path = file.path();
            if path.extension().is_some_and(|ext| ext == "lock") || path == run.dir {
                continue;
            }
            let lock_path = path.with_extension("lock");
            let running = fs::File::open(&lock_path).is_ok_and(|lock| match lock.try_lock() {
                Ok(()) => false,
                Err(fs::TryLockError::WouldBlock) => true,
                // Can't tell: assume it's running.
                Err(fs::TryLockError::Error(_)) => true,
            });
            if !running {
                let _ = fs::remove_dir_all(&path);
                let _ = fs::remove_file(&lock_path);
                continue;
            }
            if let Ok(bytes) = fs::read(path.join("live.json"))
                && let Ok(list) = serde_json::from_slice::<Vec<String>>(&bytes)
            {
                referenced.extend(list.iter().filter_map(|hex| parse_sha(hex)));
            }
            for entry in json_files(&path.join("entries"), 1) {
                referenced.extend(old_objects(&entry));
            }
        }
        // The lock files of runs that died before creating their dir.
        for file in fs::read_dir(&runs).into_iter().flatten().flatten() {
            let path = file.path();
            if path.extension().is_some_and(|ext| ext == "lock")
                && path != run.lock_path
                && !path.with_extension("").exists()
                && fs::File::open(&path).is_ok_and(|lock| lock.try_lock().is_ok())
            {
                let _ = fs::remove_file(&path);
            }
        }

        let now = SystemTime::now();
        let shards = fs::read_dir(self.dir.join("objects")).into_iter().flatten();
        for shard in shards.flatten() {
            for file in fs::read_dir(shard.path()).into_iter().flatten().flatten() {
                let path = file.path();
                let Some(sha) = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .and_then(parse_sha)
                else {
                    continue;
                };
                let old = file
                    .metadata()
                    .and_then(|meta| meta.modified())
                    .is_ok_and(|modified| now.duration_since(modified).unwrap_or_default() > GRACE);
                if old && !referenced.contains(&sha) {
                    remove_object(&path);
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
        let path = self.entry_path(key).ok()?;
        let mut entry: Entry = serde_json::from_slice(&fs::read(&path).ok()?).ok()?;
        let expected_template = key
            .uses_template
            .then(|| self.template_root.clone())
            .flatten();
        if entry.format != FORMAT_VERSION
            || entry.twyla != TWYLA_VERSION
            || entry.root != self.root
            || entry.template_root != expected_template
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
    /// revalidates. The replaced entry's objects are left to
    /// [`collect`](Self::collect).
    pub fn save(&self, key: &SpecKey, built: &Built, deps: &[Dep], warnings: &[SourceDiagnostic]) {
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
            template_root: key
                .uses_template
                .then(|| self.template_root.clone())
                .flatten(),
            spec: key.json.clone(),
            built: stored,
            deps: deps.to_vec(),
            warnings: warnings.iter().map(warning_text).collect(),
        };
        if self.ensure_dir().is_err() {
            return;
        }
        if let Ok(path) = self.entry_path(key) {
            let _ = write_atomically(&path, &entry);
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

/// Restart `path`'s `GRACE` period. Best effort.
fn touch(path: &Path) {
    let _ = fs::File::open(path).and_then(|file| file.set_modified(SystemTime::now()));
}

/// Delete an object, which is read-only: fine on Unix (it's the dir's mode
/// that matters), but Windows refuses until the flag is cleared.
fn remove_object(path: &Path) {
    #[cfg(windows)]
    if let Ok(meta) = fs::metadata(path) {
        let mut perms = meta.permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        perms.set_readonly(false);
        let _ = fs::set_permissions(path, perms);
    }
    let _ = fs::remove_file(path);
}

/// The `.json` files `depth` levels of directories below `dir`.
fn json_files(dir: &Path, depth: usize) -> Vec<PathBuf> {
    let Ok(read) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let files = read.flatten().map(|file| file.path());
    if depth <= 1 {
        files
            .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
            .collect()
    } else {
        files
            .flat_map(|path| json_files(&path, depth - 1))
            .collect()
    }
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
    /// The external template root, when the spec references the virtual
    /// template prefix.
    template_root: Option<PathBuf>,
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
    /// compact encoding (plus `template_root` when [`Self::uses_template`]).
    pub hex: String,
    /// [`AssetSpec::is_stable`]: whether `json` means the same thing in
    /// another process.
    pub stable: bool,
    /// Whether this spec references the external template virtual prefix.
    pub uses_template: bool,
}

impl SpecKey {
    pub fn new(spec: &AssetSpec) -> Self {
        Self::with_template(spec, None)
    }

    pub fn with_template(spec: &AssetSpec, template_root: Option<&Path>) -> Self {
        let json = serde_json::to_value(spec).expect("asset specs always serialize");
        let bytes = serde_json::to_vec(&json).expect("json values always serialize");
        let uses_template = spec_uses_template(spec);
        let mut hasher = Sha256::new();
        hasher.update(&bytes);
        if uses_template && let Some(root) = template_root {
            hasher.update(b"\0template-root\0");
            hasher.update(root.to_string_lossy().as_bytes());
        }
        let hex = hex::encode(&hasher.finalize()[..16]);
        let stable = spec.is_stable();
        Self {
            json,
            hex,
            stable,
            uses_template,
        }
    }
}

fn spec_uses_template(spec: &AssetSpec) -> bool {
    use twyla_core::asset::AssetSource;
    use twyla_core::template::is_template_vpath;
    let file_uses = |id: typst::syntax::FileId| is_template_vpath(id.vpath());
    let src_uses = |src: &AssetSource| match src {
        AssetSource::File(id) => file_uses(*id),
        AssetSource::Bytes(_) => false,
    };
    match spec {
        AssetSpec::File(s) => file_uses(s.file),
        AssetSpec::Sass(s) => src_uses(&s.source),
        AssetSpec::Raw(_) => false,
        AssetSpec::Svg(s) => src_uses(&s.source),
        AssetSpec::Image(s) => src_uses(&s.source),
        AssetSpec::Typst(s) => match &s.input {
            crate::asset::typst_doc::TypstInput::File(id) => file_uses(*id),
            crate::asset::typst_doc::TypstInput::Content(_) => false,
        },
        AssetSpec::Js(s) => file_uses(s.entry),
        AssetSpec::Feed(_) | AssetSpec::ProjectExample(_) | AssetSpec::DirTree(_) => false,
    }
}

#[cfg(test)]
mod tests;
