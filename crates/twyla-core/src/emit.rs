//! Output payloads ([`Emit`]) and atomic temp-file replacement helpers shared
//! by asset emission, static site output, and the on-disk cache.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::{fs, io};

use typst_library::foundations::Bytes;

/// Some data which can be emitted to the output directory.
///
/// TODO(on-disk cache): `Copy` re-opens the live source path for `.read()`,
/// output writing and HTTP serving, but the asset's fingerprint was hashed
/// from an earlier read. A source replaced in between publishes new bytes
/// under the old fingerprint (serve can hit this even after a successful
/// build, while the next rebuild is pending). Snapshotting `asset.file`
/// sources into the object store while hashing would fix it.
#[derive(Clone, Debug, PartialEq)]
pub enum Emit {
    /// Output a build just produced, held in memory until the resolver files
    /// it in the object store. Only outlives that if the store can't be
    /// written.
    Bytes(Bytes),
    /// An immutable, content-addressed file in the object store.
    Object(PathBuf),
    /// A project file emitted verbatim (`asset.file`), read from its source.
    Copy(PathBuf),
}

impl Emit {
    /// Write this output to `dest`, replacing whatever is there (see
    /// [`replace_via_temp`]). A stored object is hard-linked into place when
    /// the output dir is on the cache's filesystem — no copy at all — and
    /// copied otherwise (and always on Windows); in-memory bytes are written;
    /// a verbatim project file is copied.
    pub fn write_to(&self, dest: &Path) -> io::Result<()> {
        match self {
            Emit::Bytes(bytes) => replace_via_temp(dest, |tmp| create_new(tmp)?.write_all(bytes)),
            Emit::Object(src) => {
                if same_file(src, dest) {
                    return Ok(());
                }
                // Windows can't rename over a read-only file, and a link
                // would share the object's read-only flag, so the next
                // build couldn't replace the output. Copy instead.
                if cfg!(windows) {
                    return replace_via_temp(dest, |tmp| copy_new(src, tmp));
                }
                replace_via_temp(dest, |tmp| {
                    fs::hard_link(src, tmp).or_else(|err| {
                        if err.kind() == io::ErrorKind::AlreadyExists {
                            return Err(err);
                        }
                        // Another filesystem (or one without hard links).
                        copy_new(src, tmp)
                    })
                })
            }
            Emit::Copy(src) => replace_via_temp(dest, |tmp| copy_new(src, tmp)),
        }
    }

    /// The output bytes — the in-memory buffer, or a fresh read of the file.
    /// Backs `asset.*().read()`. Not held in RAM for the path-backed
    /// variants, so reading a large asset is pay-as-you-go.
    pub fn read(&self) -> io::Result<Bytes> {
        match self {
            Emit::Bytes(bytes) => Ok(bytes.clone()),
            Emit::Object(src) | Emit::Copy(src) => Ok(Bytes::new(fs::read(src)?)),
        }
    }
}

/// Replace `dest` by filling a fresh temporary file next to it and renaming
/// that over `dest`, so a reader sees the old file or the new one, never a
/// partial one, and the old file is never opened for writing.
///
/// Writing in place would be wrong whenever `dest` is a hard link to a cache
/// object (an asset the last build linked there): it would fail on the
/// object's read-only mode, or — if someone made it writable — corrupt the
/// cache.
///
/// `fill` must create the temporary file exclusively (with [`create_new`]
/// or a hard link), failing with [`io::ErrorKind::AlreadyExists`] if the
/// name is taken: a file there (a stray temp from a crashed run, or a site
/// output that happens to look like one) is never truncated or deleted, just
/// skipped for another name.
pub fn replace_via_temp(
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
pub fn create_new(path: &Path) -> io::Result<fs::File> {
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
}

/// Copy `src` into a new file at `dest`. Not `fs::copy`, which would
/// truncate an existing `dest` and copy `src`'s mode (an object's
/// read-only one).
pub fn copy_new(src: &Path, dest: &Path) -> io::Result<()> {
    io::copy(&mut fs::File::open(src)?, &mut create_new(dest)?).map(drop)
}

/// This process's name for itself, unique across processes: the pid and a
/// random nonce (so a reused pid doesn't retrace a dead process's names).
pub fn run_name() -> &'static str {
    use std::hash::{BuildHasher, RandomState};
    static NAME: OnceLock<String> = OnceLock::new();
    NAME.get_or_init(|| {
        let nonce = RandomState::new().hash_one(std::process::id());
        format!("{}-{nonce:016x}", std::process::id())
    })
}

/// A fresh temporary name in `dir`: the process id, a per-process random
/// nonce (so a reused pid doesn't retrace a crashed run's names), and a
/// counter.
fn temp_path(dir: &Path) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    dir.join(format!(".tmp-{}-{n}", run_name()))
}

/// Whether `a` and `b` are the same file (`b` is already a hard link to `a`).
#[cfg(unix)]
fn same_file(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (fs::metadata(a), fs::metadata(b)) {
        (Ok(a), Ok(b)) => (a.dev(), a.ino()) == (b.dev(), b.ino()),
        _ => false,
    }
}

#[cfg(not(unix))]
fn same_file(_: &Path, _: &Path) -> bool {
    false
}
