//! Recorded Typst package lookup and recording sub-world shared by site
//! rendering and asset builds (`asset.typst` and `asset.image` vector
//! rasterization).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::ledger::{self, Dep, DepRecorder};
use crate::template::FileRoots;
use comemo::Tracked;
use typst_kit::downloader::SystemDownloader;
use typst_kit::files::FsRoot;
use typst_kit::packages::{FsPackages, SystemPackages, UniversePackages};
use typst_library::diag::{FileError, FileResult, PackageError, PackageResult, SourceDiagnostic};
use typst_library::foundations::{Bytes, Datetime, Duration};
use typst_library::text::{Font, FontBook};
use typst_library::{Library, World};
use typst_syntax::package::PackageSpec;
use typst_syntax::{FileId, Source, VirtualRoot};
use typst_utils::LazyHash;

/// The package sources every compile uses — the outer world's loader and each
/// `asset.typst` sub-world alike: local packages from `package_dir` (or the
/// system data dir), downloads cached in the system cache dir, fetched from
/// Typst Universe on a miss.
pub fn system_packages(package_dir: Option<&Path>) -> SystemPackages {
    let data = match package_dir {
        Some(dir) => Some(FsPackages::new(dir)),
        None => FsPackages::system_data(),
    };
    SystemPackages::from_parts(
        data,
        FsPackages::system_cache(),
        UniversePackages::new(SystemDownloader::new(concat!(
            "twyla/",
            env!("CARGO_PKG_VERSION"),
        ))),
    )
}

/// Find `spec`'s root directory, recording the lookup as a ledger probe
/// through `record`: the local candidate `<data>/<ns>/<name>/<version>`,
/// whose existence decides the lookup — a missing `@local` package fails
/// until it's installed there, and a local copy overrides a cached download.
/// The answer is derived from that same probe, so it can't disagree with the
/// record. (Downloads land in the cache dir, which only the compile itself
/// writes, so it isn't recorded.)
pub fn locate_package(
    packages: &SystemPackages,
    spec: &PackageSpec,
    record: &mut dyn FnMut(Dep),
) -> PackageResult<FsRoot> {
    if let Some(data) = packages.data() {
        let dir = data
            .path()
            .join(format!("{}/{}/{}", spec.namespace, spec.name, spec.version));
        let (dep, meta) = ledger::observe_probe(&dir);
        record(dep);
        if meta.is_some() {
            return Ok(FsRoot::new(dir));
        }
    }
    // Not installed locally (as recorded). Go straight to the download cache
    // and Universe — the same steps as `SystemPackages::obtain` after its own
    // local lookup, which isn't repeated: a package installed between the
    // recorded miss and a second lookup would load while the ledger says
    // `Missing`, and the first watch update would rebuild for nothing.
    let Some(cache) = packages.cache() else {
        return Err(PackageError::NotFound(spec.clone()));
    };
    if let Some(root) = cache.obtain(spec) {
        return Ok(root);
    }
    if spec.namespace == UniversePackages::NAMESPACE {
        let mut archive = packages.universe().package(spec)?;
        cache.store(spec, |tempdir| {
            archive
                .unpack(tempdir)
                .map_err(|err| PackageError::MalformedArchive(Some(ecow::eco_format!("{err}"))))
        })?;
        if let Some(root) = cache.obtain(spec) {
            return Ok(root);
        }
    }
    Err(PackageError::NotFound(spec.clone()))
}

/// A recording [`World`] with no meaningful `main`, for loading files *outside*
/// a compile — `asset.image`'s vector rasterization hands it to
/// [`SvgImage::with_fonts_images`](typst_library::visualize::SvgImage::with_fonts_images)
/// so an SVG's linked images are read through `rec` (and join the asset's
/// deps) instead of the live world's `FileStore`. Library, fonts and date
/// delegate to the live `world`.
pub fn file_world<'a>(
    world: Tracked<'a, dyn World + 'a>,
    roots: FileRoots<'a>,
    packages: &'a SystemPackages,
    rec: &'a DepRecorder,
) -> RecordingWorld<'a> {
    let main = Source::detached("");
    RecordingWorld::new(
        world,
        Arc::new(world.library().clone()),
        main.id(),
        Some(main),
        roots,
        packages,
        rec,
    )
}

/// A [`World`] for an asset sub-compile or vector image load: serves a caller-
/// supplied library + `main` (a synthetic source or a real project file), reads
/// project and package files itself through the [`DepRecorder`], and delegates
/// fonts and the date to the live world.
pub struct RecordingWorld<'a> {
    world: Tracked<'a, dyn World + 'a>,
    library: Arc<LazyHash<Library>>,
    main_id: FileId,
    /// `Some` for an inline-content compile (the synthetic main); `None` for a
    /// path source (the real file is read like any other project file).
    main_src: Option<Source>,
    /// The project and optional external template roots project-file ids
    /// resolve against.
    roots: FileRoots<'a>,
    /// Where package-file ids resolve (see [`locate_package`]).
    packages: &'a SystemPackages,
    rec: &'a DepRecorder,
    /// Files loaded so far, so each is read (and recorded) once per build —
    /// typst asks for the same file many times. Dropped with the sub-world
    /// when the build ends.
    loaded: Mutex<HashMap<FileId, FileResult<Loaded>>>,
    /// Package roots looked up so far, so each lookup is recorded once.
    located: Mutex<HashMap<PackageSpec, PackageResult<FsRoot>>>,
}

/// A loaded file: its bytes, and its parsed source once asked for.
#[derive(Clone)]
struct Loaded {
    bytes: Bytes,
    source: Option<Source>,
}

impl<'a> RecordingWorld<'a> {
    pub fn new(
        world: Tracked<'a, dyn World + 'a>,
        library: Arc<LazyHash<Library>>,
        main_id: FileId,
        main_src: Option<Source>,
        roots: FileRoots<'a>,
        packages: &'a SystemPackages,
        rec: &'a DepRecorder,
    ) -> Self {
        Self {
            world,
            library,
            main_id,
            main_src,
            roots,
            packages,
            rec,
            loaded: Mutex::new(HashMap::new()),
            located: Mutex::new(HashMap::new()),
        }
    }

    /// Where file `id` lives on disk. A package id first looks the package
    /// up, recording the lookup.
    fn path(&self, id: FileId) -> FileResult<PathBuf> {
        match id.root() {
            VirtualRoot::Project => self.roots.resolve_tracked(id, self.rec),
            VirtualRoot::Package(spec) => {
                let mut located = self.located.lock().unwrap();
                let root = located.entry(spec.clone()).or_insert_with(|| {
                    locate_package(self.packages, spec, &mut |dep| self.rec.ingest([dep]))
                });
                root.clone()?.resolve(id.vpath())
            }
        }
    }

    /// Load a file through the recorder, once per build.
    fn load(&self, id: FileId, as_source: bool) -> FileResult<Loaded> {
        let mut loaded = self.loaded.lock().unwrap();
        let entry = loaded.entry(id).or_insert_with(|| {
            let path = self.path(id)?;
            self.rec
                .read(&path)
                .map(|bytes| Loaded {
                    bytes: Bytes::new(bytes),
                    source: None,
                })
                .map_err(|err| FileError::from_io(err, &path))
        });
        if as_source
            && let Ok(file) = entry
            && file.source.is_none()
        {
            let text = std::str::from_utf8(&file.bytes).map_err(|_| FileError::InvalidUtf8)?;
            file.source = Some(Source::new(id, text.into()));
        }
        entry.clone()
    }

    /// Push the source of every file `diags` point into (their spans, hints
    /// and traces) that this build loaded, parsing it if it was only loaded
    /// as bytes. Files that failed to load (and so can't be pointed into)
    /// are skipped.
    pub fn capture_sources<'d>(
        &self,
        diags: impl Iterator<Item = &'d SourceDiagnostic>,
        out: &mut Vec<Source>,
    ) {
        for diag in diags {
            let spans = std::iter::once(diag.span)
                .chain(diag.hints.iter().map(|hint| hint.span))
                .chain(diag.trace.iter().map(|point| point.span.into()));
            for id in spans.filter_map(|span| span.id()) {
                if out.iter().any(|source| source.id() == id) {
                    continue;
                }
                let source = match &self.main_src {
                    Some(src) if id == self.main_id => Some(src.clone()),
                    _ => match self.loaded.lock().unwrap().get(&id) {
                        Some(Ok(file)) => file.source.clone().or_else(|| {
                            let text = std::str::from_utf8(&file.bytes).ok()?;
                            Some(Source::new(id, text.into()))
                        }),
                        _ => None,
                    },
                };
                out.extend(source);
            }
        }
    }
}

impl World for RecordingWorld<'_> {
    fn library(&self) -> &LazyHash<Library> {
        &self.library
    }
    fn book(&self) -> &LazyHash<FontBook> {
        self.world.book()
    }
    fn main(&self) -> FileId {
        self.main_id
    }
    fn source(&self, id: FileId) -> FileResult<Source> {
        if id == self.main_id
            && let Some(src) = &self.main_src
        {
            return Ok(src.clone());
        }
        Ok(self.load(id, true)?.source.expect("parsed by load"))
    }
    fn file(&self, id: FileId) -> FileResult<Bytes> {
        if id == self.main_id
            && let Some(src) = &self.main_src
        {
            return Ok(Bytes::new(src.text().as_bytes().to_vec()));
        }
        Ok(self.load(id, false)?.bytes)
    }
    fn font(&self, index: usize) -> Option<Font> {
        self.world.font(index)
    }
    fn today(&self, offset: Option<Duration>) -> Option<Datetime> {
        self.world.today(offset)
    }
}
