//! Shared asset build primitives, source types, and lightweight `file`/`raw`
//! asset builds.
//!
//! Per-processor option types and concrete `*Spec` structs live in each
//! `twyla-asset-*` crate, and the wrapping `AssetSpec` enum plus Typst element
//! bindings live above the processors in `twyla-render`.

// `RawSpec` carries `Bytes`, whose `Arc` refcount reads to clippy as interior
// mutability — but its `Hash`/`Eq` are purely content-based, so it's a sound
// `HashMap` key (the same reason typst hashes `Bytes` freely).
#![allow(clippy::mutable_key_type)]

pub mod file;
pub mod raw;

use std::hash::{Hash, Hasher};

use ecow::{EcoString, eco_format};
use sha2::{Digest, Sha256};
use typst_library::diag::HintedStrResult;
use typst_library::foundations::{Bytes, PathOrStr, Str, cast};
use typst_library::loading::{Encoding, Readable};
use typst_syntax::{FileId, Span, VirtualRoot};

use crate::emit::Emit;

pub use file::FileSpec;
pub use raw::RawSpec;

/// A path-or-string argument names a file; bytes are source data already in
/// memory. This is the user-facing input type shared by the processing asset
/// constructors.
#[derive(Clone, PartialEq, Hash, Debug)]
pub enum AssetInput {
    Path(PathOrStr),
    Bytes(Bytes),
}

cast! {
    AssetInput,
    self => match self {
        Self::Path(v) => v.into_value(),
        Self::Bytes(v) => v.into_value(),
    },
    // Keep this ordering: strings are paths, never source text.
    v: PathOrStr => Self::Path(v),
    v: Bytes => Self::Bytes(v),
}

/// Where a processing asset's source bytes come from.
#[derive(Clone, PartialEq, Eq, Hash, Debug)]
pub enum AssetSource {
    /// A project file, read from disk (and watched). Fingerprinted by content.
    File(FileId),
    /// In-memory bytes (an inline image), content-addressed by the bytes.
    Bytes(Bytes),
}

/// Resolve a constructor input relative to the call site. Inline bytes need no
/// path resolution and are content-addressed directly in the asset spec.
pub fn resolve_input(input: &AssetInput, span: Span) -> HintedStrResult<AssetSource> {
    Ok(match input {
        AssetInput::Path(path) => AssetSource::File(resolve_path(path, span)?),
        AssetInput::Bytes(bytes) => AssetSource::Bytes(bytes.clone()),
    })
}

impl serde::Serialize for AssetSource {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut map = s.serialize_map(Some(1))?;
        match self {
            Self::File(id) => map.serialize_entry("file", &StableFileId(*id))?,
            Self::Bytes(bytes) => map.serialize_entry("bytes", &bytes_digest(bytes))?,
        }
        map.end()
    }
}

/// A [`FileId`] as `{package, path}`: its root (`null` for the project,
/// `"@ns/name:version"` for a package) and its root-relative path. Unlike
/// the id itself, which is interned per process, this is stable.
pub struct StableFileId(pub FileId);

impl serde::Serialize for StableFileId {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let package = match self.0.root() {
            VirtualRoot::Project => None,
            VirtualRoot::Package(spec) => Some(spec.to_string()),
        };
        let mut st = s.serialize_struct("FileId", 2)?;
        st.serialize_field("package", &package)?;
        st.serialize_field("path", self.0.vpath().get_with_slash())?;
        st.end()
    }
}

/// Serialize a [`FileId`] via [`StableFileId`] for `#[serde(serialize_with = ...)]`.
pub fn ser_file_id<S: serde::Serializer>(id: &FileId, s: S) -> Result<S::Ok, S::Error> {
    serde::Serialize::serialize(&StableFileId(*id), s)
}

/// Serialize in-memory [`Bytes`] as their SHA-256 digest for
/// `#[serde(serialize_with = ...)]`.
pub fn ser_bytes<S: serde::Serializer>(bytes: &Bytes, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&bytes_digest(bytes))
}

/// In-memory source bytes as they appear in a serialized spec.
fn bytes_digest(bytes: &Bytes) -> String {
    format!("sha256:{}", hex::encode(sha256(bytes)))
}

/// Apply `read`'s `encoding` to resolved bytes: `none` → raw bytes, UTF-8 →
/// decode to a string (erroring on invalid UTF-8, like the native `read`).
pub fn decode(bytes: Bytes, encoding: Option<Encoding>) -> HintedStrResult<Readable> {
    match encoding {
        None => Ok(Readable::Bytes(bytes)),
        Some(Encoding::Utf8) => {
            Ok(Readable::Str(bytes.to_str().map_err(|err| {
                eco_format!("asset is not valid UTF-8: {err}")
            })?))
        }
    }
}

/// The empty placeholder returned on a miss, of the type `encoding` selects.
pub fn decode_empty(encoding: Option<Encoding>) -> Readable {
    match encoding {
        None => Readable::Bytes(Bytes::new(Vec::<u8>::new())),
        Some(Encoding::Utf8) => Readable::Str(Str::from("")),
    }
}

/// Placeholder URL returned for an as-yet-unresolved asset. By convergence
/// every consumer has re-run against a populated map, so this never survives
/// into output (a leak means non-convergence — a bug).
pub const ASSET_PENDING: &str = "/__twyla-asset-pending__";

/// Resolve an asset element's `path` field to the `FileId` it names, relative
/// to `span`'s file (the file the asset call was written in — mirrors how
/// `read`/`image` resolve their paths). Shared by the element `.url()`/`.read()`
/// methods, which resolve lazily off the element's own span.
pub fn resolve_path(path: &PathOrStr, span: Span) -> HintedStrResult<FileId> {
    Ok(path.resolve_if_some(span.id())?.intern())
}

// ---------------------------------------------------------------------------
// Per-type build output
// ---------------------------------------------------------------------------

pub fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

/// What a per-type `build` produces. The resolver turns it into a
/// `ResolvedAsset` by adding the fingerprinted name, output path, and URL
/// (all shared logic).
#[derive(Clone, Debug, PartialEq)]
pub struct Built {
    /// How the bytes reach the output. The only way to get at them: use
    /// [`Emit::read`] / [`Emit::write_to`], not the variants. A build
    /// returns [`Emit::Bytes`]; the resolver moves them into the object store
    /// right away.
    pub emit: Emit,
    /// SHA-256 of the *output* bytes (the fingerprint).
    pub sha256: [u8; 32],
    /// Output extension (`css` for sass, the source ext for a copy)
    pub ext: Option<String>,
    /// The name of the original asset file, if any.
    pub stem: Option<String>,
    /// Intrinsic pixel dimensions of the output, when it's a raster image —
    /// lets the native image rule emit `<img width height>` for aspect-ratio
    /// reservation. `None` for non-image assets.
    pub dimensions: Option<(u32, u32)>,
    /// The `id` injected on the root `<svg>` element — what
    /// `asset.svg(..).elem-id()` resolves to. `None` for every other asset
    /// type (and for `id: none` svgs).
    pub elem_id: Option<String>,
    /// Where this asset must be emitted, overriding twyla's fingerprinted
    /// naming ([`default_asset_output`](crate::project::default_asset_output)).
    /// Set by `asset.js`: rolldown names the entry and its chunks itself and
    /// embeds those names in the code (`import "./chunk-x.js"`), so the
    /// entry has to land exactly where rolldown put it. `None` for every
    /// other asset type.
    pub output_path: Option<String>,
    /// Further files emitted next to this asset whenever it is emitted (a
    /// `.url()` or bare usage, not `.read()` alone): an `asset.js` entry's
    /// chunks and sourcemaps. Empty for every other asset type.
    pub companions: Vec<Companion>,
    /// Bundle-relative paths of the [`companions`](Self::companions) this
    /// asset statically imports, transitively: what `asset.js(..).preload()`
    /// lists. Empty for every other asset type.
    pub preload: Vec<String>,
}

/// A file emitted alongside an asset (see [`Built::companions`]). Its
/// `path` is final and chosen by the tool that produced it, so two assets
/// whose builds share a chunk name the same `path` — with the same bytes,
/// since rolldown's chunk names are content hashes — and it's written once.
#[derive(Clone, Debug, PartialEq)]
pub struct Companion {
    /// Bundle-relative output path, e.g. `assets/chunk-BmPq2sXz.js`.
    pub path: String,
    pub emit: Emit,
    /// SHA-256 of the emitted bytes.
    pub sha256: [u8; 32],
    pub kind: CompanionKind,
}

/// What a [`Companion`] is, which decides when it must be emitted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CompanionKind {
    /// A JS chunk the asset imports (statically or dynamically). An entry
    /// with chunk companions can't be inlined with `.read()`: its relative
    /// chunk imports wouldn't resolve.
    Chunk,
    /// A sourcemap. Not needed by an inlined (`.read()`) entry, whose
    /// sourcemap directive is stripped.
    SourceMap,
    /// A file the code references by its absolute URL (an `asset.js`
    /// `?url` import). Needed even by an inlined entry, so it's emitted
    /// whenever its asset is used at all.
    File,
    /// A file of a worker an `asset.js` entry starts (its entry chunk, its
    /// chunks, their sourcemaps). The worker is fetched by its absolute URL
    /// (`?worker`) and its own files relative to it, so, like a `File`, it's
    /// needed even by an inlined entry.
    Worker,
    /// The entry chunk of a worker the code starts by a URL relative to the
    /// script (`new Worker(new URL("./w.ts", import.meta.url))`). Like a
    /// `Chunk`, it keeps the entry from being inlined.
    RelativeWorker,
}

impl Built {
    /// Full lowercase hex SHA-256 of the emitted bytes.
    pub fn sha256_hex(&self) -> EcoString {
        EcoString::from(hex::encode(self.sha256))
    }
}

impl Hash for Built {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.sha256.hash(state);
        self.stem.hash(state);
        if let Emit::Copy(path) = &self.emit {
            path.hash(state);
        }
        self.output_path.hash(state);
        for companion in &self.companions {
            companion.path.hash(state);
            companion.sha256.hash(state);
        }
        self.preload.hash(state);
    }
}
