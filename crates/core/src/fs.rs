//! Filesystem observations shared by project discovery, rendering and watching.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// What was observed at one path. Compared by [`Stamp::matches_now`] against a
/// fresh observation to decide whether the path changed since.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Stamp {
    /// The path didn't exist (or couldn't be stat'ed — the watcher treats
    /// both the same way, by polling `exists()`).
    Missing,
    /// A file (anything that isn't a directory). Not a content hash: cheap
    /// enough to take for every dependency, but (on unix) strong enough that
    /// any write, replace or `chmod` changes it — see [`Stamp::file`].
    File {
        mtime: SystemTime,
        len: u64,
        /// Unix: the inode change time (`st_ctime`). The kernel bumps it on
        /// every write, rename, link or permission change, and — unlike
        /// mtime — nothing can set it back, so an in-place rewrite that keeps
        /// the length and restores the mtime still changes the stamp. It is
        /// also what [`Dep::is_racy`](crate::ledger::Dep::is_racy) keys off.
        /// `None` elsewhere.
        ctime: Option<SystemTime>,
        /// Unix: `(st_dev, st_ino)`. A file replaced by a rename (an
        /// editor's atomic save) is a different file even if every time and
        /// the length agree. `None` elsewhere.
        inode: Option<(u64, u64)>,
        /// Permission bits (unix: `st_mode & 0o7777`; elsewhere 1 if
        /// read-only, else 0). A `chmod` can fix (or break) a failed read
        /// without touching anything else, so it must be a change — even on
        /// filesystems whose ctime is too coarse to show it.
        perm: u32,
    },
    /// A directory, by a hash of its sorted entry names and each entry's
    /// [`EntryKind`] (see [`Stamp::dir_listing`]). Only names and types
    /// matter: a directory is watched for pages/files appearing or
    /// disappearing; edits to the files inside are observed through their own
    /// stamps or events. The type is there because a file replaced by a
    /// same-named directory (or the reverse) keeps every name: an ignored
    /// `notes.txt` with no stamp of its own turning into a `notes.txt/`
    /// holding a page must still change its parent's stamp.
    Dir { listing: u64 },
    /// A directory that exists but can't be listed (e.g. permission
    /// denied). A stable observation, unlike [`Stamp::Unknown`]: an
    /// unreadable directory that stays unreadable has not changed, and
    /// treating it as changed would rebuild forever.
    Unreadable,
    /// Something of type `kind` exists here, and nothing else about it was
    /// observed: the stamp of an existence probe (sass import resolution
    /// asking "is `_partial.scss` a file?", a package lookup asking "is this
    /// version installed?"). Taken from a single `metadata` call
    /// ([`Stamp::existence`]), so a probed directory is never listed. The
    /// kind is the probe's actual answer: a FIFO at `_partial.scss` is "not a
    /// file" to sass, so replacing it with a regular stylesheet must change
    /// the stamp. Matches any later observation of the same kind, so
    /// `touch`ing a probed file doesn't invalidate the probe; in a
    /// [`WatchSet`] it merges with a full observation of the same path (see
    /// [`WatchSet::observe`]).
    Exists { kind: EntryKind },
    /// The observation can't be trusted: the file changed while the compile
    /// was reading it (see [`crate::ledger`]'s racy-read guard). Never
    /// matches, so re-checking it always reports a change. Only produced by
    /// an actual change, never by a stable state, so it forces at most one
    /// extra rebuild per change rather than a loop.
    Unknown,
}

/// What a path is, as far as a listing or an existence probe records it.
/// Follows symlinks (like the compile, and like the content scan).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "kebab-case")]
pub enum EntryKind {
    /// A regular file.
    File,
    Dir,
    /// Anything else that exists: a FIFO, socket, or device.
    Other,
}

impl EntryKind {
    pub fn of(meta: &fs::Metadata) -> EntryKind {
        if meta.is_dir() {
            EntryKind::Dir
        } else if meta.is_file() {
            EntryKind::File
        } else {
            EntryKind::Other
        }
    }

    /// The kind of a listed entry, or `None` if it can't be stat'ed (a
    /// dangling symlink). Free for anything but a symlink (the listing
    /// already carries the type); a symlink is followed with one `stat`.
    pub fn of_entry(entry: &fs::DirEntry) -> Option<EntryKind> {
        match entry.file_type() {
            Ok(t) if t.is_dir() => Some(EntryKind::Dir),
            Ok(t) if t.is_file() => Some(EntryKind::File),
            Ok(t) if !t.is_symlink() => Some(EntryKind::Other),
            _ => fs::metadata(entry.path()).ok().map(|m| EntryKind::of(&m)),
        }
    }
}

impl Stamp {
    /// Observe `path` as it is right now. Follows symlinks, like the compile.
    pub fn now(path: &Path) -> Stamp {
        let Ok(meta) = fs::metadata(path) else {
            return Stamp::Missing;
        };
        if meta.is_dir() {
            return match read_dir_entries(path) {
                Ok(entries) => Stamp::dir_listing(entries),
                Err(e) if e.kind() == io::ErrorKind::NotFound => Stamp::Missing,
                Err(_) => Stamp::Unreadable,
            };
        }
        Stamp::file(&meta)
    }

    /// The stamp of a non-directory from its metadata. Every field comes from
    /// this one `stat`, so they describe one moment. A platform that can't
    /// report an mtime gets the epoch: a stable (if weak) stamp, never
    /// [`Stamp::Unknown`], which would rebuild forever.
    pub fn file(meta: &fs::Metadata) -> Stamp {
        let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            Stamp::File {
                mtime,
                len: meta.len(),
                ctime: Some(unix_time(meta.ctime(), meta.ctime_nsec())),
                inode: Some((meta.dev(), meta.ino())),
                perm: meta.mode() & 0o7777,
            }
        }
        #[cfg(not(unix))]
        {
            Stamp::File {
                mtime,
                len: meta.len(),
                ctime: None,
                inode: None,
                perm: u32::from(meta.permissions().readonly()),
            }
        }
    }

    /// The stamp of an existence probe, from the probe's own `metadata`
    /// result (`None`: not found or not stat-able). See [`Stamp::Exists`].
    pub fn existence(meta: Option<&fs::Metadata>) -> Stamp {
        match meta {
            Some(meta) => Stamp::Exists {
                kind: EntryKind::of(meta),
            },
            None => Stamp::Missing,
        }
    }

    /// A directory stamp from its entries (name and kind, `None` for one
    /// that can't be stat'ed), in any order. FNV-1a over the sorted entries
    /// (each name followed by a 0 byte and a kind byte): stable across runs
    /// and platforms' hash seeds, so it can be persisted.
    pub fn dir_listing(mut entries: Vec<(OsString, Option<EntryKind>)>) -> Stamp {
        entries.sort();
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for (name, kind) in &entries {
            let kind = match kind {
                None => b'?',
                Some(EntryKind::File) => b'f',
                Some(EntryKind::Dir) => b'd',
                Some(EntryKind::Other) => b'o',
            };
            for &b in name.as_encoded_bytes().iter().chain(&[0, kind]) {
                hash ^= u64::from(b);
                hash = hash.wrapping_mul(0x0100_0000_01b3);
            }
        }
        Stamp::Dir { listing: hash }
    }

    /// Whether `path` still looks the way it did when this stamp was taken.
    /// An [`Exists`](Stamp::Exists) stamp only checks existence and type
    /// (one `metadata` call, no listing).
    pub fn matches_now(&self, path: &Path) -> bool {
        match self {
            Stamp::Unknown => false,
            Stamp::Exists { .. } => *self == Stamp::existence(fs::metadata(path).ok().as_ref()),
            stamp => *stamp == Stamp::now(path),
        }
    }
}

/// A unix `(seconds, nanoseconds)` timestamp as a [`SystemTime`].
#[cfg(unix)]
fn unix_time(secs: i64, nsec: i64) -> SystemTime {
    let nsec = Duration::from_nanos(nsec.clamp(0, 999_999_999) as u64);
    if secs >= 0 {
        SystemTime::UNIX_EPOCH + Duration::from_secs(secs as u64) + nsec
    } else {
        SystemTime::UNIX_EPOCH - Duration::from_secs(secs.unsigned_abs()) + nsec
    }
}

/// `dir`'s entries as [`Stamp::dir_listing`] takes them.
pub fn read_dir_entries(dir: &Path) -> io::Result<Vec<(OsString, Option<EntryKind>)>> {
    fs::read_dir(dir)?
        .map(|entry| entry.map(|e| (e.file_name(), EntryKind::of_entry(&e))))
        .collect()
}

/// Every path whose change should trigger a rebuild, with what the compile
/// observed there. Each path is watched non-recursively, files and directories
/// alike; paths that don't exist are polled until they appear.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct WatchSet {
    pub paths: BTreeMap<PathBuf, Stamp>,
    /// Content hashes of files whose stamp is *racy* (changed within the
    /// timestamp granularity of being read, so a same-length rewrite could
    /// keep the stamp — see [`Dep::is_racy`](crate::ledger::Dep::is_racy)).
    /// When the watcher re-checks such a path and its stamp still
    /// matches, it re-hashes it. A matching hash is a stable answer, so a
    /// racy file never forces a rebuild by itself.
    pub racy: BTreeMap<PathBuf, [u8; 32]>,
    /// The compile that produced this set failed. A failure can be fixed by
    /// a metadata-only change — `chmod` on an unreadable dependency (in a
    /// file's stamp on unix, but not in a directory's listing, nor in any
    /// stamp elsewhere) — so while this is set the watcher also treats
    /// metadata-only events as changes. (When the build succeeds, metadata events stay ignored, as
    /// they're noise: editors and backup tools touch them constantly.)
    pub failed: bool,
}

impl WatchSet {
    pub fn contains(&self, path: impl AsRef<Path>) -> bool {
        self.paths.contains_key(path.as_ref())
    }

    /// Record an observation, replacing any earlier one of the same path.
    pub fn insert(&mut self, path: PathBuf, stamp: Stamp) {
        self.racy.remove(&path);
        self.paths.insert(path, stamp);
    }

    /// Merge one of several observations of `path` made during one compile
    /// (a file both typst and an asset read, or a sass probe followed by the
    /// read). Compatible observations merge (see [`merge`]); disagreeing ones
    /// mean the path changed mid-compile, so neither can be trusted and the
    /// result is [`Stamp::Unknown`] (one recheck). `racy_hash` is the content
    /// hash for a racy read (see [`WatchSet::racy`]).
    pub fn observe(&mut self, path: PathBuf, stamp: Stamp, racy_hash: Option<[u8; 32]>) {
        let merged = match self.paths.get(&path) {
            None => Some(stamp),
            Some(seen) => merge(seen, &stamp),
        };
        let Some(merged) = merged else {
            self.racy.remove(&path);
            self.paths.insert(path, Stamp::Unknown);
            return;
        };
        if let Some(hash) = racy_hash {
            match self.racy.get(&path) {
                Some(seen) if *seen != hash => {
                    self.racy.remove(&path);
                    self.paths.insert(path, Stamp::Unknown);
                    return;
                }
                _ => {
                    self.racy.insert(path.clone(), hash);
                }
            }
        }
        self.paths.insert(path, merged);
    }

    /// Add every path of `older` that this set doesn't have, stamped as it
    /// is *now*. Used after a failed rebuild so the watch set never shrinks
    /// because a compile stopped early.
    ///
    /// Retained paths get a fresh baseline rather than their old stamp: this
    /// attempt didn't observe them, so the old stamp says nothing about what
    /// it saw. Keeping it would also loop forever — e.g. an import deleted
    /// while `main.typ` is broken before reaching it: the old `File` stamp
    /// never matches the now-missing path, so the watcher's post-subscribe
    /// re-check queues a rebuild, which fails the same way and retains the
    /// same stamp, with no filesystem event involved. Baselined at the
    /// current state, a retained path only triggers on its next transition.
    /// Paths this attempt did observe keep their compile observations.
    pub fn keep_from(&mut self, older: &WatchSet) {
        for path in older.paths.keys() {
            if !self.paths.contains_key(path) {
                self.paths.insert(path.clone(), Stamp::now(path));
            }
        }
    }
}

/// Two observations of one path from one compile, combined — or `None` if
/// they disagree. Equal observations agree. An existence probe
/// ([`Stamp::Exists`]) agrees with any full observation of the same type,
/// which is kept as the more precise: grass probes `_partial.scss` and then
/// reads it, and after a `touch` the read's stamp is refreshed (by
/// revalidation) while the probe's needn't be — comparing them for equality
/// would merge a stable state into a never-matching `Unknown` on every
/// rebuild. A [`Stamp::File`] is the full observation of any non-directory
/// (regular file or [`EntryKind::Other`]); it can stand in for the probe
/// because a different file at the path (a FIFO replaced by a stylesheet)
/// is a different inode, which changes it.
fn merge(a: &Stamp, b: &Stamp) -> Option<Stamp> {
    let same_type = |kind: EntryKind, full: &Stamp| match full {
        Stamp::File { .. } => kind != EntryKind::Dir,
        Stamp::Dir { .. } | Stamp::Unreadable => kind == EntryKind::Dir,
        _ => false,
    };
    match (a, b) {
        _ if a == b && *a != Stamp::Unknown => Some(a.clone()),
        (Stamp::Exists { kind }, full) | (full, Stamp::Exists { kind })
            if same_type(*kind, full) =>
        {
            Some(full.clone())
        }
        _ => None,
    }
}

/// What the watcher saw change.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ChangedPaths {
    /// Paths named by relevant events, missing paths that appeared, and paths
    /// whose re-check in the watcher failed. May include paths outside
    /// the watch set (children of a watched directory).
    pub paths: BTreeSet<PathBuf>,
    /// Events were lost (the backend's queue overflowed): treat everything as
    /// changed.
    pub unknown: bool,
}

impl ChangedPaths {
    pub fn is_empty(&self) -> bool {
        self.paths.is_empty() && !self.unknown
    }
}
