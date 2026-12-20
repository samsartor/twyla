// `AssetSpec::Raw` carries `Bytes`, whose `Arc` refcount reads to clippy as
// interior mutability — but the spec's `Hash`/`Eq` are purely content-based, so
// it's a sound `HashMap` key (the same reason typst hashes `Bytes` freely).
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

// ---------------------------------------------------------------------------
// Per-processor concrete option/input/result types (no processor crate deps)
// ---------------------------------------------------------------------------

pub mod sass {
    use typst_library::foundations::{AutoValue, Cast, cast};

    /// Sass input syntax selection: infer it from a file extension, or specify it
    /// explicitly. Inline bytes cannot use [`Auto`](Self::Auto).
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize)]
    #[serde(rename_all = "kebab-case")]
    pub enum Format {
        /// Infer syntax from the source file's extension.
        Auto,
        /// Use an explicit input syntax.
        Explicit(Syntax),
    }

    cast! {
        Format,
        self => match self {
            Self::Auto => AutoValue.into_value(),
            Self::Explicit(v) => v.into_value(),
        },
        _v: AutoValue => Self::Auto,
        v: Syntax => Self::Explicit(v),
    }

    impl Format {
        pub fn explicit(self) -> Option<Syntax> {
            match self {
                Self::Auto => None,
                Self::Explicit(syntax) => Some(syntax),
            }
        }
    }

    /// An explicitly selected Sass input syntax.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Cast, serde::Serialize)]
    #[serde(rename_all = "kebab-case")]
    pub enum Syntax {
        /// Indented Sass syntax (`.sass`).
        Sass,
        /// Brace-and-semicolon SCSS syntax (`.scss`).
        Scss,
    }
}

pub mod svg {
    use ecow::EcoString;
    use typst_library::foundations::{AutoValue, NoneValue, cast};

    /// The `id` field's value: leave the root untouched, derive a stable id from
    /// the source content hash, or use a fixed string.
    #[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize)]
    #[serde(rename_all = "kebab-case")]
    pub enum SvgId {
        None,
        Auto,
        Fixed(EcoString),
    }

    cast! {
        SvgId,
        self => match self {
            Self::None => NoneValue.into_value(),
            Self::Auto => AutoValue.into_value(),
            Self::Fixed(v) => v.into_value(),
        },
        _v: NoneValue => Self::None,
        _v: AutoValue => Self::Auto,
        v: EcoString => Self::Fixed(v),
    }
}

pub mod image {
    use typst_library::foundations::{AutoValue, Cast, cast};

    /// How an image is fit into the requested `width`×`height`.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Cast, serde::Serialize)]
    #[serde(rename_all = "kebab-case")]
    pub enum Fit {
        /// Scale to fit *inside* the box, preserving aspect ratio (no crop).
        Contain,
        /// Scale and crop to *fill* the box, preserving aspect ratio.
        Cover,
        /// Scale to the exact dimensions, distorting aspect ratio.
        Stretch,
    }

    /// Resampling filter used when scaling, mapped onto [`image`]'s [`FilterType`].
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Cast, serde::Serialize)]
    #[serde(rename_all = "kebab-case")]
    pub enum Filter {
        /// Nearest-neighbor — fastest, blocky.
        Nearest,
        /// Linear (triangle) filter.
        Triangle,
        /// Cubic (Catmull-Rom) filter.
        CatmullRom,
        /// Gaussian filter.
        Gaussian,
        /// Lanczos with window 3 — best downscaling quality.
        Lanczos,
    }

    /// Output image format selection.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize)]
    #[serde(rename_all = "kebab-case")]
    pub enum Format {
        /// Preserve the detected source format.
        Auto,
        /// Transcode to an explicit format.
        Explicit(OutputFormat),
    }

    cast! {
        Format,
        self => match self {
            Self::Auto => AutoValue.into_value(),
            Self::Explicit(v) => v.into_value(),
        },
        _v: AutoValue => Self::Auto,
        v: OutputFormat => Self::Explicit(v),
    }

    impl Format {
        pub fn explicit(self) -> Option<OutputFormat> {
            match self {
                Self::Auto => None,
                Self::Explicit(format) => Some(format),
            }
        }
    }

    /// An explicitly selected raster output format.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Cast, serde::Serialize)]
    #[serde(rename_all = "kebab-case")]
    pub enum OutputFormat {
        Png,
        Jpeg,
        Gif,
        Webp,
        Avif,
    }

    impl OutputFormat {
        /// The output file extension (also the static server's Content-Type key).
        pub fn ext(self) -> &'static str {
            match self {
                OutputFormat::Png => "png",
                OutputFormat::Jpeg => "jpg",
                OutputFormat::Gif => "gif",
                OutputFormat::Webp => "webp",
                OutputFormat::Avif => "avif",
            }
        }
    }
}

pub mod typst_doc {
    use typst_library::foundations::{Cast, Content, PathOrStr, cast};
    use typst_syntax::FileId;

    /// The `source` field's value: a path to a project `.typ` file, or an inline
    /// `content` value. A string casts to [`Path`](Self::Path) (a path, *not* text
    /// content); any other content casts to [`Content`](Self::Content).
    #[derive(Debug, Clone, PartialEq, Hash)]
    pub enum TypstSource {
        /// A path to a `.typ` file, resolved relative to the calling file.
        Path(PathOrStr),
        /// An inline content value.
        Content(Content),
    }

    cast! {
        TypstSource,
        self => match self {
            Self::Path(v) => v.into_value(),
            Self::Content(v) => v.into_value(),
        },
        // `PathOrStr` captures strings/paths first, so a string argument is a path
        // (not auto-coerced to text content); everything else content-y is content.
        v: PathOrStr => Self::Path(v),
        v: Content => Self::Content(v),
    }

    /// The resolved document source carried in [`AssetSpec::Typst`](super::AssetSpec::Typst):
    /// a project file id, or a captured content value (content-addressed, like
    /// [`AssetSpec::Raw`](super::AssetSpec::Raw) bytes).
    #[derive(Debug, Clone, Hash)]
    pub enum TypstInput {
        /// A project `.typ` file, compiled as `main` (read + watched).
        File(FileId),
        /// An inline content value, compiled through a synthetic `main`.
        Content(Content),
    }

    /// Content-addressed: two inline contents are the same input iff their
    /// typst hashes are equal. Typst's own `Content` equality is much looser than
    /// its `Hash` (it skips each element's location, label and span, among
    /// others), so a derived `PartialEq` would let two specs that hash apart
    /// compare equal. That breaks every map keyed by [`AssetSpec`](super::AssetSpec):
    /// a lookup could land on an *equal* entry for a different spec (a bucket-tag
    /// collision is enough), skip the build, and leave the spec unresolved in
    /// the hash-keyed introspector — shipping a pending URL.
    impl PartialEq for TypstInput {
        fn eq(&self, other: &Self) -> bool {
            match (self, other) {
                (Self::File(a), Self::File(b)) => a == b,
                (Self::Content(a), Self::Content(b)) => {
                    typst_utils::hash128(a) == typst_utils::hash128(b)
                }
                _ => false,
            }
        }
    }

    /// A file serializes as its stable id. Inline content has no stable
    /// serialization (its typst hash covers vtable addresses and interned
    /// spans), so it serializes as an explicit placeholder carrying that
    /// process-local hash: enough to keep distinct contents' cache entries apart
    /// within one run, never meaningful in another. Such a spec is
    /// [unstable](super::AssetSpec::is_stable), and the cache never loads one
    /// back.
    impl serde::Serialize for TypstInput {
        fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
            use serde::ser::SerializeMap;
            let mut map = s.serialize_map(Some(1))?;
            match self {
                Self::File(id) => map.serialize_entry("file", &super::StableFileId(*id))?,
                Self::Content(content) => map.serialize_entry(
                    "content",
                    &serde_json::json!({
                        "unstable-hash": format!("{:032x}", typst_utils::hash128(content)),
                    }),
                )?,
            }
            map.end()
        }
    }

    /// Output format for a compiled typst asset.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Cast, serde::Serialize)]
    #[serde(rename_all = "kebab-case")]
    pub enum Format {
        /// Scalable vector graphics (pages laid out, merged into one SVG).
        Svg,
        /// Raster PNG (rendered at `ppi` pixels per inch, pages stacked).
        Png,
        /// PDF document.
        Pdf,
        /// HTML document, compiled like the site's own pages.
        Html,
    }

    impl Format {
        /// The output file extension (also the static server's Content-Type key).
        pub fn ext(self) -> &'static str {
            match self {
                Format::Svg => "svg",
                Format::Png => "png",
                Format::Pdf => "pdf",
                Format::Html => "html",
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::TypstInput;
        use typst_library::foundations::Content;
        use typst_library::text::TextElem;
        use typst_syntax::Source;

        /// Typst's `Content` equality ignores spans (and locations, labels…) but
        /// its hash doesn't: inline-content inputs must follow the hash, or the
        /// asset maps' `Eq`/`Hash` disagree.
        #[test]
        fn inline_content_inputs_compare_by_hash() {
            let source = Source::detached("x");
            let s1 = source.root().span();
            let s2 = source.root().children().next().unwrap().span();
            assert_ne!(s1, s2);
            let a: Content = TextElem::packed("x").spanned(s1);
            let b: Content = TextElem::packed("x").spanned(s2);
            assert_eq!(a, b, "typst's own equality is span-blind");
            assert_ne!(TypstInput::Content(a.clone()), TypstInput::Content(b));
            assert_eq!(TypstInput::Content(a.clone()), TypstInput::Content(a));
        }
    }
}

pub mod js {
    use ecow::EcoString;
    use typst_library::foundations::Cast;

    use super::Built;

    /// `format`: what kind of script to produce.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Cast, serde::Serialize)]
    #[serde(rename_all = "kebab-case")]
    pub enum Format {
        /// An ES module.
        Esm,
        /// An immediately-invoked function expression: a classic script.
        Iife,
    }

    /// `platform`: the environment the bundle runs in.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Cast, serde::Serialize)]
    #[serde(rename_all = "kebab-case")]
    pub enum Platform {
        Browser,
        Node,
        Neutral,
    }

    /// Every `asset.js` option except the entry, normalized at spec time to the
    /// plain strings rolldown takes (typst values already JSON-encoded), so it's
    /// hashable and comparable. Entries with equal options can share a build.
    #[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize)]
    #[serde(rename_all = "kebab-case")]
    pub struct JsOptions {
        pub minify: bool,
        pub sourcemap: bool,
        pub target: Option<EcoString>,
        pub format: Format,
        /// Resolved from `Smart`: always `false` for `iife`.
        pub split: bool,
        pub platform: Platform,
        pub external: Vec<EcoString>,
        /// Flattened `define`: dotted key → JSON-encoded leaf, in dict order.
        pub define: Vec<(EcoString, EcoString)>,
        /// Virtual module specifier → its JSON source.
        pub modules: Vec<(EcoString, EcoString)>,
        /// Global name → (module specifier, export name; `None` = default).
        pub inject: Vec<(EcoString, EcoString, Option<EcoString>)>,
    }

    /// Every `asset.js` entry of one group, built together: each entry's
    /// [`Built`] (in input order), or the errors that failed the whole group.
    /// Warnings are kept on failure too.
    pub struct GroupBuilt {
        pub result: Result<Vec<Built>, Vec<String>>,
        /// Rendered rolldown warnings (`file:line` and a code frame).
        pub warnings: Vec<String>,
        /// rolldown builds run: one per `tsconfig.json` governing the entries
        /// (normally one).
        pub rolldown_builds: usize,
    }
}

// ---------------------------------------------------------------------------
// Keys: AssetSpec -> AssetRequest -> Asset
// ---------------------------------------------------------------------------

/// What produces an asset's bytes — the cache/store key. An asset's output is
/// a pure function of its spec, so this is what every map keys on.
///
/// In-process maps key on its `Hash`/`Eq`. The on-disk cache keys on its
/// [`Serialize`](serde::Serialize) form instead: `Hash` isn't stable across
/// processes (interned [`FileId`]s, typst's `Content` hashing vtable addresses
/// and spans). Serialization is one-way (no `Deserialize`): a cache hit
/// re-serializes the requested spec and compares. File ids serialize as their
/// package + path, and in-memory bytes as their SHA-256, so the key never
/// embeds source data.
#[derive(Clone, PartialEq, Hash, Debug, serde::Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum AssetSpec {
    File {
        #[serde(serialize_with = "ser_file_id")]
        file: FileId,
    },
    Sass {
        source: AssetSource,
        format: sass::Format,
        minify: bool,
    },
    Raw {
        #[serde(serialize_with = "ser_bytes")]
        bytes: Bytes,
        /// Output extension (drives the static server's Content-Type), sniffed
        /// by the caller; `None` → `bin`.
        ext: Option<EcoString>,
    },
    Svg {
        source: AssetSource,
        minify: bool,
        /// Root-element `id` request (`none`/`auto`/fixed). Part of the key, so
        /// differently-id'd uses of one file are distinct assets.
        id: svg::SvgId,
    },
    Image {
        source: AssetSource,
        width: Option<u32>,
        height: Option<u32>,
        fit: image::Fit,
        filter: image::Filter,
        format: image::Format,
        quality: u8,
    },
    Typst {
        input: typst_doc::TypstInput,
        format: typst_doc::Format,
        /// `png` resolution in pixels per inch. Normalized to `0` for the other
        /// formats, so it never fragments their output.
        ppi: i64,
        /// Minify `svg` output. Normalized to `false` for the other formats.
        minify: bool,
    },
    Js {
        /// The entry module, a project file.
        #[serde(serialize_with = "ser_file_id")]
        entry: FileId,
        /// Every other `asset.js` field. Two entries with equal options can
        /// share one rolldown build.
        options: js::JsOptions,
    },
}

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
#[derive(Clone, PartialEq, Hash, Debug)]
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

impl Eq for AssetSpec {}

impl AssetSpec {
    /// The `asset.*` function that requested this spec, e.g. `"asset.image"`.
    /// Names the spec's build in a `TWYLA_TIMING` trace.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::File { .. } => "asset.file",
            Self::Sass { .. } => "asset.sass",
            Self::Raw { .. } => "asset.raw",
            Self::Svg { .. } => "asset.svg",
            Self::Image { .. } => "asset.image",
            Self::Typst { .. } => "asset.typst",
            Self::Js { .. } => "asset.js",
        }
    }

    /// Whether this spec's [serialized form](serde::Serialize) means the
    /// same thing in every process, so a cache entry written for it can be
    /// loaded back by a later run. Only inline `asset.typst` content isn't:
    /// it serializes as a process-local placeholder.
    pub fn is_stable(&self) -> bool {
        !matches!(
            self,
            AssetSpec::Typst {
                input: typst_doc::TypstInput::Content(_),
                ..
            }
        )
    }

    /// A short `kind source` label, e.g. for a warning that has lost its span.
    pub fn describe(&self) -> String {
        fn src(s: &AssetSource) -> String {
            match s {
                AssetSource::File(id) => id.vpath().get_with_slash().to_string(),
                AssetSource::Bytes(b) => format!("<{} bytes>", b.len()),
            }
        }
        match self {
            AssetSpec::File { file } => format!("file {}", file.vpath().get_with_slash()),
            AssetSpec::Sass { source, .. } => format!("sass {}", src(source)),
            AssetSpec::Raw { bytes, .. } => format!("raw <{} bytes>", bytes.len()),
            AssetSpec::Svg { source, .. } => format!("svg {}", src(source)),
            AssetSpec::Image {
                source,
                width,
                height,
                format,
                ..
            } => format!("image {} {width:?}x{height:?} {format:?}", src(source)),
            AssetSpec::Typst { input, format, .. } => match input {
                typst_doc::TypstInput::File(id) => {
                    format!("typst {} {format:?}", id.vpath().get_with_slash())
                }
                typst_doc::TypstInput::Content(_) => format!("typst <content> {format:?}"),
            },
            AssetSpec::Js { entry, .. } => format!("js {}", entry.vpath().get_with_slash()),
        }
    }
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

fn ser_file_id<S: serde::Serializer>(id: &FileId, s: S) -> Result<S::Ok, S::Error> {
    serde::Serialize::serialize(&StableFileId(*id), s)
}

fn ser_bytes<S: serde::Serializer>(bytes: &Bytes, s: S) -> Result<S::Ok, S::Error> {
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
// Per-type build output + resolved record
// ---------------------------------------------------------------------------

pub fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

/// What a per-type `build` produces. The resolver turns it into a
/// [`ResolvedAsset`] by adding the fingerprinted name, output path, and URL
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
