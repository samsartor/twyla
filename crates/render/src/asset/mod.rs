//! Asset system facade, introspection/request protocol, and Typst `asset`
//! module registration.
//!
//! Shared build primitives (`AssetInput`, `AssetSource`, `Built`, `Companion`,
//! `decode`, `sha256`, and lightweight `file`/`raw` builds) live in
//! [`twyla_core::asset`]. Heavyweight processor implementations live in
//! `twyla-asset-*`; their Typst element bindings (`asset.file`, `asset.sass`,
//! `asset.svg`, `asset.image`, `asset.raw`, `asset.typst`, `asset.js`) and
//! request/resolution types live here.

// `AssetSpec::Raw` carries `Bytes`, whose `Arc` refcount reads to clippy as
// interior mutability — but the spec's `Hash`/`Eq` are purely content-based, so
// it's a sound `HashMap` key (the same reason typst hashes `Bytes` freely).
#![allow(clippy::mutable_key_type)]

/// Generate the shared `.url()` / `.read()` contextual scope methods for an
/// asset element. Every asset element behaves identically bar *how its spec is
/// built* and how its `output` field is read, so each module supplies those:
/// `$spec` is its `fn(&Packed<Elem>, StyleChain) -> HintedStrResult<AssetSpec>`
/// (which folds in `#set` styles), `$output` is its output-field accessor, and
/// `$default_encoding` is its `.read()` default (`Some(..)`
/// for text-ish assets, `None` for binary like images).
///
/// Both methods build the spec, then resolve it through the introspector —
/// `.url()` to a fingerprinted URL, `.read()` to the asset's bytes. They are
/// contextual so they run during realization, when the introspector (and so the
/// resolved asset) exists, rather than eagerly at eval. Types are fully
/// qualified so the macro needs nothing imported at its call site beyond the
/// `func`/`scope` attributes the element already uses.
macro_rules! asset_methods {
    ($this:ty, $spec:path, $output:path, $default_encoding:expr) => {
        asset_methods!($this, $spec, $output, $default_encoding, extra {});
    };
    // The `extra { .. }` arm appends element-specific contextual methods to the
    // one `#[scope]` impl (a type has exactly one scope, so extras can't live
    // in a second impl at the call site) — e.g. `asset.svg`'s `elem-id()`.
    ($this:ty, $spec:path, $output:path, $default_encoding:expr, extra { $($extra:item)* }) => {
        #[scope]
        impl $this {
            /// Resolves the asset's public URL and marks the built asset for
            /// emission.
            ///
            /// Requires `#context`. The returned URL reflects the asset's
            /// #link(<asset-output>)[`output`] policy (defaulting to a
            /// content-fingerprinted path under `/assets/`) and includes
            /// `--base-url` when configured. Use `.url()` to wire an asset into
            /// custom HTML tags or attributes.
            ///
            /// ```example
            /// #context html.link(
            ///   rel: "stylesheet",
            ///   href: asset.sass("/sass/main.sass").url(),
            /// )
            /// ```
            #[func(contextual, name = "url")]
            fn get_url(
                engine: &mut ::typst_library::engine::Engine,
                context: ::comemo::Tracked<::typst_library::foundations::Context>,
                this: ::typst_library::foundations::Content,
            ) -> ::typst_library::diag::HintedStrResult<::typst_library::foundations::Str> {
                let elem = this.into_packed::<$this>().unwrap();
                let styles = context.styles()?;
                let spec = $spec(&elem, styles)?;
                let output = $output(&elem, styles)?;
                Ok($crate::asset::resolve_or_request(
                    engine,
                    spec,
                    elem.span(),
                    output,
                ))
            }

            /// Returns the built asset's contents directly, for inlining
            /// instead of linking to a separate file.
            ///
            /// Requires `#context`. Calling `.read()` alone does _not_ emit a
            /// file into the output directory unless `.url()` or a bare
            /// `#asset.*(..)` element also requests emission.
            ///
            /// Text-oriented assets (`asset.file`, `asset.sass`, `asset.svg`,
            /// `asset.typst`, `asset.js`) default to `encoding: "utf8"` and
            /// return a `str`. Binary assets (`asset.image`, `asset.raw`)
            /// default to `encoding: none` and return raw `bytes`. Mirrors
            /// Typst's built-in
            /// #link("https://typst.app/docs/reference/data-loading/read")[`read`].
            ///
            /// ```example
            /// // Inline compiled CSS into a <style> tag without emitting a .css file:
            /// #context html.style(asset.sass("/sass/main.sass").read())
            /// ```
            #[func(contextual, name = "read")]
            fn get_read(
                engine: &mut ::typst_library::engine::Engine,
                context: ::comemo::Tracked<::typst_library::foundations::Context>,
                this: ::typst_library::foundations::Content,
                /// How to decode the built bytes: `"utf8"` returns a `str`;
                /// `none` returns raw `bytes`. Defaults to `"utf8"` for text
                /// assets and `none` for `asset.image` and `asset.raw`.
                #[named]
                #[default($default_encoding)]
                encoding: Option<::typst_library::loading::Encoding>,
            ) -> ::typst_library::diag::HintedStrResult<::typst_library::loading::Readable> {
                let elem = this.into_packed::<$this>().unwrap();
                let spec = $spec(&elem, context.styles()?)?;
                $crate::asset::read_or_request(engine, spec, elem.span(), encoding)
            }

            $($extra)*
        }
    };
}
pub(crate) mod feed;
pub(crate) mod file;
pub(crate) mod image;
pub(crate) mod js;
pub(crate) mod raw;
pub(crate) mod sass;
pub(crate) mod svg;
pub(crate) mod typst_doc;

use std::hash::{Hash, Hasher};

use comemo::Tracked;
use ecow::{EcoString, EcoVec, eco_format, eco_vec};
use iddqd::IdHashItem;
use twyla_core::ledger::Dep;
use typst::foundations::{Binding, Module, Scope, Value};
use typst::syntax::{Source, Span};
use typst_html::{HtmlElem, attr, tag};
use typst_library::diag::{At, HintedStrResult, HintedString, SourceDiagnostic, SourceResult};
use typst_library::engine::Engine;
use typst_library::foundations::{
    AutoValue, Content, Func, NativeElement, Repr, Str, StyleChain, TargetElem, cast, ty,
};
use typst_library::introspection::{History, Introspect, Introspector};
use typst_library::loading::{Encoding, Readable};
use typst_library::text::TextElem;
use typst_utils::hash128;

pub use twyla_asset_feed::{FeedFormat, FeedMeta, FeedSpec};
pub use twyla_asset_image::ImageSpec;
pub use twyla_asset_js::JsSpec;
pub use twyla_asset_sass::SassSpec;
pub use twyla_asset_svg::SvgSpec;
pub use twyla_asset_typst::TypstSpec;
pub use twyla_core::asset::{
    ASSET_PENDING, AssetInput, AssetSource, Built, Companion, CompanionKind, FileSpec, RawSpec,
    StableFileId, decode, decode_empty, resolve_input, resolve_path, sha256,
};

// ---------------------------------------------------------------------------
// Keys: AssetSpec -> AssetRequest -> Asset
// ---------------------------------------------------------------------------

/// What produces an asset's bytes — the cache/store key. An asset's output is
/// a pure function of its spec, so this is what every map keys on.
///
/// In-process maps key on its `Hash`/`Eq`. The on-disk cache keys on its
/// [`Serialize`](serde::Serialize) form instead: `Hash` isn't stable across
/// processes (interned [`FileId`](typst::syntax::FileId)s, typst's `Content`
/// hashing vtable addresses and spans). Serialization is one-way (no
/// `Deserialize`): a cache hit re-serializes the requested spec and compares.
/// File ids serialize as their package + path, and in-memory bytes as their
/// SHA-256, so the key never embeds source data.
#[derive(Clone, PartialEq, Eq, Hash, Debug, serde::Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum AssetSpec {
    File(FileSpec),
    Sass(SassSpec),
    Raw(RawSpec),
    Svg(SvgSpec),
    Image(ImageSpec),
    Typst(TypstSpec),
    Js(JsSpec),
    Feed(FeedSpec),
    ProjectExample(crate::examples::ProjectExampleSpec),
    DirTree(crate::examples::DirTreeSpec),
}

impl AssetSpec {
    /// The `asset.*` function that requested this spec, e.g. `"asset.image"`.
    /// Names the spec's build in a `TWYLA_TIMING` trace.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::File(_) => "asset.file",
            Self::Sass(_) => "asset.sass",
            Self::Raw(_) => "asset.raw",
            Self::Svg(_) => "asset.svg",
            Self::Image(_) => "asset.image",
            Self::Typst(_) => "asset.typst",
            Self::Js(_) => "asset.js",
            Self::Feed(_) => "asset.feed",
            Self::ProjectExample(_) => "twyla-examples.project",
            Self::DirTree(_) => "twyla-examples.dir",
        }
    }

    /// Whether this spec's [serialized form](serde::Serialize) means the
    /// same thing in every process, so a cache entry written for it can be
    /// loaded back by a later run. Only inline `asset.typst` content and
    /// `asset.feed` aren't: they serialize as process-local placeholders.
    pub fn is_stable(&self) -> bool {
        match self {
            AssetSpec::Typst(spec) => spec.is_stable(),
            AssetSpec::Feed(spec) => spec.is_stable(),
            _ => true,
        }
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
            AssetSpec::File(FileSpec { file }) => format!("file {}", file.vpath().get_with_slash()),
            AssetSpec::Sass(SassSpec { source, .. }) => format!("sass {}", src(source)),
            AssetSpec::Raw(RawSpec { bytes, .. }) => format!("raw <{} bytes>", bytes.len()),
            AssetSpec::Svg(SvgSpec { source, .. }) => format!("svg {}", src(source)),
            AssetSpec::Image(ImageSpec {
                source,
                width,
                height,
                format,
                ..
            }) => format!("image {} {width:?}x{height:?} {format:?}", src(source)),
            AssetSpec::Typst(TypstSpec { input, format, .. }) => match input {
                typst_doc::TypstInput::File(id) => {
                    format!("typst {} {format:?}", id.vpath().get_with_slash())
                }
                typst_doc::TypstInput::Content(_) => format!("typst <content> {format:?}"),
            },
            AssetSpec::Js(JsSpec { entry, .. }) => format!("js {}", entry.vpath().get_with_slash()),
            AssetSpec::Feed(spec) => format!("feed {}", spec.meta.format.as_str()),
            AssetSpec::ProjectExample(spec) => {
                format!("project-example {}/{}", spec.mount_prefix, spec.entry)
            }
            AssetSpec::DirTree(spec) => format!("dir-tree {}", spec.dir),
        }
    }
}

#[derive(Clone, PartialEq, Hash, Debug)]
pub enum OutputReq {
    /// The user wants to read the asset bytes directly.
    Read,
    /// The user wants a URL/emission path, using the default/reuse policy.
    Auto,
    /// The user wants a specific bundle-relative output path.
    Fixed(EcoString),
    /// The user derives a bundle-relative output path from hash/ext/stem.
    Derive(Func),
}

cast! {
    OutputReq,
    self => match self {
        Self::Read => Value::None,
        Self::Auto => AutoValue.into_value(),
        Self::Fixed(v) => v.into_value(),
        Self::Derive(v) => v.into_value(),
    },
    v: AutoValue => {
        let _ = v;
        Self::Auto
    },
    v: EcoString => Self::Fixed(v),
    v: Func => Self::Derive(v),
}

/// A spec plus the call site that requested it, and its future output policy.
#[derive(Clone, PartialEq, Hash, Debug)]
pub(crate) struct AssetReq {
    pub spec: AssetSpec,
    /// Carried so a failed build (missing file, sass error) can blame a real
    /// source location instead of `<detached>`.
    pub span: Span,
    /// How the asset is going to be used.
    pub outputs: Vec<OutputReq>,
}

#[derive(Clone, PartialEq, Hash, Debug)]
pub(crate) struct AssetReqIntrospect(pub AssetReq);

pub(crate) fn hash_spec(spec: &AssetSpec) -> u128 {
    hash128(&("__twyla_asset__", &spec))
}

impl Introspect for AssetReqIntrospect {
    type Output = Option<ResolvedAsset>;

    fn introspect(
        &self,
        _engine: &mut Engine,
        introspector: Tracked<dyn Introspector + '_>,
    ) -> Self::Output {
        let Some(Value::Dyn(value)) = Introspector::value(&*introspector, hash_spec(&self.0.spec))
        else {
            return None;
        };
        value.downcast().cloned()
    }

    fn diagnose(&self, _history: &History<Self::Output>) -> SourceDiagnostic {
        // An asset's output is a pure function of its spec, so the realistic
        // cause of non-convergence is a generator that derives the *spec* from
        // something unstable (e.g. an asset whose contents depend on a counter).
        SourceDiagnostic::warning(self.0.span, "this asset did not stabilize").with_hint(
            "an asset's output should be a pure function of its source; resolving one whose \
             inputs keep changing each pass cannot converge",
        )
    }
}

/// The resolve-or-request protocol every `asset.*` consumer obeys, in one
/// place: [`introspect`](Engine::introspect) the spec through the resolver-backed
/// introspector ([`AssetReqIntrospect`]). A **hit** returns the built
/// [`ResolvedAsset`]; a **miss** returns `None` *and* records the request, so
/// the compile loop builds it and a later iteration re-runs this against the
/// now-populated introspector (that re-run is what makes the page converge).
///
/// `outputs` records how the caller intends to use the asset (a URL vs raw
/// bytes) — carried for emission policy and per-request output paths. `span`
/// blames a real source location when a build fails (missing file, sass error).
pub(crate) fn introspect_asset(
    engine: &mut Engine,
    spec: AssetSpec,
    span: Span,
    outputs: Vec<OutputReq>,
) -> Option<ResolvedAsset> {
    engine.introspect(AssetReqIntrospect(AssetReq {
        spec,
        span,
        outputs,
    }))
}

/// Resolve a spec's URL, or request it (returns [`ASSET_PENDING`] on a miss).
/// Shared by the asset elements' `.url()` and the native image rule.
pub(crate) fn resolve_or_request(
    engine: &mut Engine,
    spec: AssetSpec,
    span: Span,
    output: OutputReq,
) -> Str {
    match introspect_asset(engine, spec, span, vec![output.clone()]) {
        Some(asset) => Str::from(asset.url_for(&output)),
        None => Str::from(ASSET_PENDING),
    }
}

/// A resolved image: its URL plus the output's intrinsic pixel dimensions (when
/// known). Returned by [`resolve_image_or_request`] for the native image rule.
pub(crate) struct ResolvedImage {
    pub url: Str,
    pub dimensions: Option<(u32, u32)>,
}

/// Resolve a raster-image spec to its URL *and* output dimensions, or request it
/// on a miss. Like [`resolve_or_request`] but also surfaces `built.dimensions`
/// so the native rule can emit `<img width height>`.
pub(crate) fn resolve_image_or_request(
    engine: &mut Engine,
    spec: AssetSpec,
    span: Span,
) -> ResolvedImage {
    match introspect_asset(engine, spec, span, vec![OutputReq::Auto]) {
        Some(asset) => ResolvedImage {
            url: Str::from(asset.url.as_str()),
            dimensions: asset.built.dimensions,
        },
        None => ResolvedImage {
            url: Str::from(ASSET_PENDING),
            dimensions: None,
        },
    }
}

/// Reserve the image's box before it loads when the processor knows its size.
pub(crate) fn image_tag(src: &str, dimensions: Option<(u32, u32)>) -> HtmlElem {
    let mut img = HtmlElem::new(tag::img).with_attr(attr::src, src);
    if let Some((width, height)) = dimensions {
        img = img
            .with_attr(attr::width, eco_format!("{width}"))
            .with_attr(attr::height, eco_format!("{height}"));
    }
    img
}

/// Request emission and render the resolved asset's default HTML in place.
///
/// Every bare `#asset.*(..)` call requests file emission under `output` and
/// returns empty content until resolved (or on non-HTML targets). Once resolved
/// on `Target::Html`:
/// - `asset.image`, `asset.svg`, and `asset.typst` (`svg`/`png`) render
///   `<img src="..">` (with `width` and `height` when `built.dimensions` is
///   available).
/// - `asset.js` renders `<link rel="modulepreload" href="..">` for each static
///   dependency chunk before `<script type="module" src="..">` (`esm`) or a
///   classic `<script src="..">` (`iife`).
/// - `asset.sass` renders an inline `<style>` element with the compiled CSS
///   (while still emitting the `.css` file).
/// - `asset.file`, `asset.raw`, and `asset.typst` (`pdf`/`html`) render empty
///   content (emit-only).
pub(crate) fn show_asset(
    engine: &mut Engine,
    styles: StyleChain,
    spec: HintedStrResult<AssetSpec>,
    span: Span,
    output: HintedStrResult<OutputReq>,
) -> SourceResult<Content> {
    let spec = spec.map_err(|err| hinted_error(span, err))?;
    let output = output.map_err(|err| hinted_error(span, err))?;
    let Some(asset) = introspect_asset(engine, spec, span, vec![output.clone()]) else {
        return Ok(Content::empty());
    };
    if !styles.get(TargetElem::target).is_html() {
        return Ok(Content::empty());
    }
    let url = asset.url_for(&output);
    let html = match &asset.spec {
        AssetSpec::Image(_)
        | AssetSpec::Svg(_)
        | AssetSpec::Typst(TypstSpec {
            format: typst_doc::Format::Svg | typst_doc::Format::Png,
            ..
        }) => image_tag(url, asset.built.dimensions).pack(),
        AssetSpec::Js(spec) => {
            let mut script = HtmlElem::new(tag::script);
            if spec.options.format == js::Format::Esm {
                script = script.with_attr(attr::r#type, "module");
            }
            let links = asset.preload.iter().map(|href| {
                HtmlElem::new(tag::link)
                    .with_attr(attr::rel, "modulepreload")
                    .with_attr(attr::href, href.as_str())
                    .pack()
            });
            Content::sequence(links.chain(std::iter::once(script.with_attr(attr::src, url).pack())))
        }
        AssetSpec::Sass(_) => {
            let bytes = asset
                .built
                .emit
                .read()
                .map_err(|err| eco_format!("failed to read CSS: {err}"))
                .at(span)?;
            let css = bytes
                .as_str()
                .map_err(|err| eco_format!("invalid CSS encoding: {err}"))
                .at(span)?;
            HtmlElem::new(tag::style)
                .with_body(Some(TextElem::packed(css)))
                .pack()
        }
        AssetSpec::Feed(spec) => {
            let title = spec
                .meta
                .title
                .as_ref()
                .map(|c| c.plain_text())
                .filter(|t| !t.is_empty());
            HtmlElem::new(tag::link)
                .with_attr(attr::rel, "alternate")
                .with_attr(attr::r#type, spec.meta.format.mime_type())
                .with_optional_attr(attr::title, title)
                .with_attr(attr::href, url)
                .pack()
        }
        AssetSpec::File(_)
        | AssetSpec::Raw(_)
        | AssetSpec::Typst(_)
        | AssetSpec::ProjectExample(_)
        | AssetSpec::DirTree(_) => Content::empty(),
    };
    Ok(html.spanned(span))
}

fn hinted_error(span: Span, err: HintedString) -> EcoVec<SourceDiagnostic> {
    let mut diag = SourceDiagnostic::error(span, err.message().clone());
    for hint in err.hints() {
        diag = diag.with_hint(hint.clone());
    }
    eco_vec![diag]
}

/// Resolve a spec's bytes, or request it (returns an empty value on a miss — the
/// placeholder, discarded before convergence). Backs the elements' `.read()`;
/// `encoding` selects `str` (UTF-8) vs raw `bytes`, mirroring the native `read`.
/// The bytes come from `built.emit`, so a path-backed asset is read from disk
/// here rather than held in RAM.
pub(crate) fn read_or_request(
    engine: &mut Engine,
    spec: AssetSpec,
    span: Span,
    encoding: Option<Encoding>,
) -> HintedStrResult<Readable> {
    match introspect_asset(engine, spec, span, vec![OutputReq::Read]) {
        Some(asset) => {
            let bytes = asset
                .built
                .emit
                .read()
                .map_err(|err| eco_format!("failed to read asset bytes: {err}"))?;
            decode(bytes, encoding)
        }
        None => Ok(decode_empty(encoding)),
    }
}

/// One processed asset: where it lives, how to emit it, and what it depends on.
///
/// This is the value the introspector hands back (`TwylaIntrospector::value`),
/// so `asset.*().url()` / `.read()` read straight off it. Its `built.emit` is
/// either in-memory bytes (Arc-shared, cheap to clone) or a path the bytes are
/// read from on demand — so handing the whole record around never pulls asset
/// bytes into RAM.
#[derive(Clone, Debug, PartialEq, Hash)]
pub struct Resolution {
    pub policy: OutputReq,
    pub output_path: String,
    pub url: String,
}

impl Repr for Resolution {
    fn repr(&self) -> EcoString {
        eco_format!("{}", self.url)
    }
}

#[ty]
#[derive(Clone, Debug)]
pub struct ResolvedAsset {
    /// The spec that produced it (its key).
    pub spec: AssetSpec,
    /// Span of a source usage, for diagnostics while resolving output policies.
    pub span: Span,
    /// The built asset
    pub built: Built,
    /// Bundle-relative output path, e.g. `assets/main-<hash>.css`.
    pub output_path: String,
    /// The public, root-relative URL for the auto output (`output_path` resolved
    /// through [`TwylaContext::asset_url`](twyla_core::project::TwylaContext::asset_url),
    /// so it folds in any `base_url`).
    pub url: String,
    /// Per-output-policy resolved paths/URLs for `.url()` usages.
    pub resolutions: Vec<Resolution>,
    /// Public URLs of [`Built::preload`] (each resolved through
    /// [`TwylaContext::asset_url`](twyla_core::project::TwylaContext::asset_url),
    /// like `url`): what `asset.js(..).preload()` returns.
    pub preload: Vec<String>,
    /// How this asset is used *this compile* — the union of [`OutputReq`]s over
    /// its call sites, accumulated as requests are discovered. Drives emission:
    /// any non-[`OutputReq::Read`] usage is written as a file.
    pub outputs: Vec<OutputReq>,
    /// For each of [`outputs`](Self::outputs), the span of the first request
    /// *this compile* that asked for it: what an output-policy error (an
    /// invalid `output:` path) blames. Not [`span`](Self::span), which is the
    /// request that ran the build, possibly compiles ago and since moved.
    /// Cleared with `outputs`; excluded from [`Hash`]/[`PartialEq`].
    pub output_spans: Vec<(OutputReq, Span)>,
    /// Every file the build touched, recorded at access time by the
    /// resolver's [`DepRecorder`](twyla_core::ledger::DepRecorder). Drives
    /// revalidation and the dev server's watch set. Excluded from
    /// [`Hash`]/[`PartialEq`]: provenance, not output — a `touch` re-stamps
    /// it without changing what the asset resolves to.
    pub deps: Vec<Dep>,
    /// Warnings the build raised, re-emitted on every compile that uses the
    /// asset. Excluded from [`Hash`]/[`PartialEq`] like `deps`.
    pub warnings: Vec<SourceDiagnostic>,
    /// The sources `warnings` point into that the build itself loaded (an
    /// `asset.typst` sub-document and its imports), captured from the build
    /// so rendering a warning's snippet doesn't load them into the live
    /// world's persistent `FileStore`. Excluded from [`Hash`]/[`PartialEq`].
    pub diag_sources: Vec<Source>,
}

// Identity is the resolved result (spec → built → path → url).
impl PartialEq for ResolvedAsset {
    fn eq(&self, other: &Self) -> bool {
        self.spec == other.spec
            && self.built == other.built
            && self.output_path == other.output_path
            && self.url == other.url
            && self.resolutions == other.resolutions
            && self.preload == other.preload
            && self.outputs == other.outputs
    }
}

impl Hash for ResolvedAsset {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.spec.hash(state);
        self.built.hash(state);
        self.output_path.hash(state);
        self.url.hash(state);
        self.resolutions.hash(state);
        self.preload.hash(state);
        self.outputs.hash(state);
    }
}

impl Repr for ResolvedAsset {
    fn repr(&self) -> EcoString {
        todo!()
    }
}

impl IdHashItem for ResolvedAsset {
    type Key<'a> = &'a AssetSpec;

    fn key(&self) -> &AssetSpec {
        &self.spec
    }

    iddqd::id_upcast!();
}

impl ResolvedAsset {
    pub fn url_for(&self, policy: &OutputReq) -> &str {
        self.resolutions
            .iter()
            .find(|resolution| &resolution.policy == policy)
            .map(|resolution| resolution.url.as_str())
            .unwrap_or(self.url.as_str())
    }
}

/// Build the `asset` module (`asset.file`, `asset.raw`, …) for the global
/// scope. Each name binds an *element* so `#set asset.sass(..)` works.
pub(crate) fn module() -> Module {
    let mut scope = Scope::new();
    scope.define_elem::<file::FileAsset>();
    scope.define_elem::<raw::RawAsset>();
    scope.define_elem::<image::ImageAsset>();
    scope.define_elem::<svg::SvgAsset>();
    scope.define_elem::<sass::SassAsset>();
    scope.define_elem::<typst_doc::TypstAsset>();
    scope.define_elem::<js::JsAsset>();
    scope.define_elem::<feed::FeedAsset>();
    Module::new("asset", scope)
}

/// Bind the `asset` module into a global scope. Called from
/// [`crate::render::install_stdlib`].
pub(crate) fn install(global: &mut Scope) {
    global.bind("asset".into(), Binding::detached(Value::Module(module())));
}

#[cfg(test)]
mod assets_tests;

#[cfg(test)]
mod asset_js_tests;
