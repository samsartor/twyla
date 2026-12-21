//! `asset.js` — Typst element binding and show rule for bundled JS/TS/JSX
//! assets.

use ecow::{EcoString, eco_format};
use typst_library::diag::{HintedStrResult, HintedString};
use typst_library::foundations::{
    Array, Content, Dict, Packed, ShowFn, Smart, Str, StyleChain, Value, elem, func, scope,
};
use typst_library::loading::{Encoding, Readable};

use super::{
    AssetInput, AssetSpec, CompanionKind, OutputReq, decode, decode_empty, introspect_asset,
    resolve_or_request, show_asset,
};

pub(crate) use twyla_asset_js::{Format, JsOptions, JsSpec, Platform, build_group};

/// Bundles a JavaScript, TypeScript, or JSX entry module and everything it
/// imports into fingerprinted JS files using
/// #link("https://rolldown.rs")[rolldown].
///
/// Bundling runs entirely in Rust without executing Node, JS config files, or
/// JS plugins. Every file read is sandboxed to the project root and tracked for
/// hot-reload invalidation, and all optional fields are settable with
/// `#set asset.js(..)`. Unlike other asset types, `asset.js` has no `output`
/// parameter: entries and chunks always land flat under `assets/` so relative
/// chunk imports remain valid.
///
/// Placing `#asset.js(..)` directly in content emits the bundled entry (with
/// its chunks and companions) and renders `<link rel="modulepreload">` tags for
/// static chunk dependencies before `<script type="module" src="..">` (or a
/// classic `<script src="..">` when `format: "iife"`). Use `.preload()` and
/// `.url()` inside `#context` when placing preload links separately in
/// `<head>` or adding custom `<script>` attributes. Use `.read()` to inline a
/// single-file bundle.
///
/// See #link(<javascript>)[JavaScript & TypeScript] for details on shared-chunk
/// code splitting, module and `tsconfig.json` resolution, Vite-style asset
/// queries (`?raw`, `?url`, `?inline`, `?worker`), web workers, and
/// `process.env.NODE_ENV` / `import.meta.env`.
///
/// ```example
/// // Emit the bundle and render modulepreload <link>s + <script type="module">:
/// #asset.js(
///   "/scripts/main.tsx",
///   define: (SITE: (debug: false)),
///   modules: ("virtual:site": (title: "My Blog")),
/// )
///
/// // Or customize placement and attributes manually:
/// #let app = asset.js("/scripts/main.tsx")
/// #context {
///   for href in app.preload() {
///     html.link(rel: "modulepreload", href: href)
///   }
///   html.script(type: "module", src: app.url(), async: true)
/// }
/// ```
#[elem(scope, name = "js")]
pub struct JsAsset {
    /// Path to the entry module (`.js`, `.mjs`, `.ts`, `.tsx`, `.jsx`, …),
    /// resolved relative to the calling file or from the project root with a
    /// leading `/`. Must be a project file path; `bytes` and package paths are
    /// rejected because imports resolve relative to the entry's location.
    #[required]
    pub path: AssetInput,

    /// Minify whitespace, identifiers, and dead code. Part of the asset key, so
    /// minified and unminified builds of an entry are distinct assets.
    #[default(true)]
    pub minify: bool,

    /// Emit a `<chunk>.sm.js.map` sourcemap beside every emitted JS file,
    /// linked by a `//# sourceMappingURL` comment (and naming files
    /// `<name>-<hash>.sm.js` so sourcemap builds stay separate from plain
    /// builds). `.read()` strips the directive because no map file is emitted.
    #[default(false)]
    pub sourcemap: bool,

    /// Oldest JavaScript version to target (e.g. `"es2020"`), lowering newer
    /// syntax as needed. `none` (default) leaves syntax as written.
    pub target: Option<EcoString>,

    /// Output script format:
    ///
    /// - `"esm"` (default): ES module for `<script type="module">`.
    /// - `"iife"`: classic script wrapped in an immediately-invoked function
    ///   for a plain `<script>` tag. Implies `split: false`; entry exports are
    ///   not exposed globally.
    #[default(Format::Esm)]
    pub format: Format,

    /// Controls code splitting. When enabled, entries sharing the same options
    /// are bundled together and shared or dynamically imported modules become
    /// separate chunks. When disabled, each entry is bundled into a single
    /// self-contained file.
    ///
    /// `auto` (default) enables splitting for `"esm"` and disables it for
    /// `"iife"`. Passing `split: true` with `format: "iife"` is an error.
    pub split: Smart<bool>,

    /// Target runtime environment: `"browser"` (default), `"node"`, or
    /// `"neutral"`. Controls `package.json` resolution fields/conditions
    /// (`browser`/`module`/`main` for `"browser"`; `exports` only for
    /// `"neutral"`), Node built-in externals, and `process.env.NODE_ENV`
    /// replacement.
    #[default(Platform::Browser)]
    pub platform: Platform,

    /// Array of import specifiers to leave external instead of bundling (for
    /// example packages supplied by an import map). `http://`, `https://`, and
    /// `//` URLs, as well as Node built-ins on `platform: "node"`, are always
    /// treated as external automatically.
    pub external: Vec<EcoString>,

    /// Compile-time constant replacements. Nested dictionaries flatten to
    /// dotted paths: `(SITE: (debug: false))` replaces `SITE.debug` with
    /// `false` so minification eliminates dead branches. Leaf values are
    /// JSON-encoded.
    pub define: Dict,

    /// Virtual JSON modules passed from Typst into JavaScript. Each key is an
    /// import specifier and each value is JSON-encoded:
    /// `modules: ("virtual:posts": posts)` enables
    /// `import posts from "virtual:posts"`.
    pub modules: Dict,

    /// Shims global identifiers by automatically inserting imports into modules
    /// that reference them. Each value is either a module specifier string (for
    /// its default export) or a `(specifier, export)` two-element array.
    /// Specifiers resolve like imports in the consuming module (package name,
    /// `virtual:` module, relative path, or project-root `/...` path).
    pub inject: Dict,
}

#[scope]
impl JsAsset {
    /// Returns the public URL of the bundled entry file and marks the entry
    /// (plus its chunks, `?url` files, workers, and sourcemaps) for emission.
    #[func(contextual)]
    fn url(
        engine: &mut ::typst_library::engine::Engine,
        context: ::comemo::Tracked<::typst_library::foundations::Context>,
        this: Content,
    ) -> HintedStrResult<Str> {
        let elem = this.into_packed::<JsAsset>().unwrap();
        let spec = spec(&elem, context.styles()?)?;
        Ok(resolve_or_request(
            engine,
            spec,
            elem.span(),
            OutputReq::Auto,
        ))
    }

    /// Returns the bundled entry code for inlining inside a `<script>` element.
    ///
    /// Errors if the entry imports separate chunks or starts a `new URL(..)`
    /// worker, because an inline script cannot resolve their relative URLs.
    /// Link with `.url()` or set `split: false` instead. `?url` files and
    /// `?worker` workers use root-absolute URLs and still work (and are emitted
    /// alongside the page). When `sourcemap: true`, the trailing
    /// `//# sourceMappingURL` comment is stripped.
    #[func(contextual)]
    fn read(
        engine: &mut ::typst_library::engine::Engine,
        context: ::comemo::Tracked<::typst_library::foundations::Context>,
        this: Content,
        /// How to decode the bundled code: `"utf8"` (default) returns a `str`;
        /// `none` returns raw `bytes`.
        #[named]
        #[default(Some(Encoding::Utf8))]
        encoding: Option<Encoding>,
    ) -> HintedStrResult<Readable> {
        let elem = this.into_packed::<JsAsset>().unwrap();
        let spec = spec(&elem, context.styles()?)?;
        let sourcemap = matches!(&spec, AssetSpec::Js(js) if js.options.sourcemap);
        let Some(asset) = introspect_asset(engine, spec, elem.span(), vec![OutputReq::Read]) else {
            return Ok(decode_empty(encoding));
        };
        // Its `?url` files and `?worker`s are referenced by absolute URLs,
        // which work from anywhere; a chunk referenced relatively doesn't.
        for companion in &asset.built.companions {
            let name = companion.path.rsplit('/').next().unwrap_or(&companion.path);
            match companion.kind {
                CompanionKind::Chunk => {
                    return Err(HintedString::new(eco_format!(
                        "this script imports a chunk (`{name}`), so it can't be inlined"
                    ))
                    .with_hint("an inline script can't resolve relative chunk imports")
                    .with_hint(
                        "link it with `.url()`, or bundle into one file with `split: false`",
                    ));
                }
                CompanionKind::RelativeWorker => {
                    return Err(HintedString::new(eco_format!(
                        "this script starts the worker `{name}` by a URL relative to the script \
                         (`new URL(.., import.meta.url)`), so it can't be inlined"
                    ))
                    .with_hint(
                        "an inline script's `import.meta.url` is the page's URL, not the script's",
                    )
                    .with_hint(
                        "link it with `.url()`, or import the worker with \
                         `import W from \"./worker.ts?worker\"`, whose URL is absolute",
                    ));
                }
                CompanionKind::SourceMap | CompanionKind::File | CompanionKind::Worker => {}
            }
        }
        let bytes = asset
            .built
            .emit
            .read()
            .map_err(|err| eco_format!("failed to read asset bytes: {err}"))?;
        // `.read()` alone emits nothing, so the sourcemap the code points at
        // wouldn't exist: drop the directive rather than ship a dangling one.
        let bytes = match sourcemap {
            true => twyla_asset_js::strip_sourcemap_directive(bytes),
            false => bytes,
        };
        decode(bytes, encoding)
    }

    /// Returns an array of public URLs for every chunk the entry statically
    /// imports (directly or transitively), for `<link rel="modulepreload">`
    /// tags so the browser fetches chunks in parallel with the entry.
    ///
    /// Requires `#context`. Excludes the entry itself, dynamic `import()`
    /// chunks, and workers. Marks the entry and its chunks for emission just
    /// like `.url()`. Bare `#asset.js(..)` renders these
    /// `<link rel="modulepreload">` tags automatically before its module
    /// `<script>`; call `.preload()` directly when placing or customizing them
    /// yourself.
    #[func(contextual)]
    fn preload(
        engine: &mut ::typst_library::engine::Engine,
        context: ::comemo::Tracked<::typst_library::foundations::Context>,
        this: Content,
    ) -> HintedStrResult<Array> {
        let elem = this.into_packed::<JsAsset>().unwrap();
        let spec = spec(&elem, context.styles()?)?;
        Ok(
            match introspect_asset(engine, spec, elem.span(), vec![OutputReq::Auto]) {
                Some(asset) => asset
                    .preload
                    .iter()
                    .map(|url| Value::Str(url.as_str().into()))
                    .collect(),
                None => Array::new(),
            },
        )
    }
}

/// Default show: a bare `asset.js(..)` emits (with its chunks) and renders
/// `<link rel="modulepreload">` tags for static dependencies before
/// `<script type="module" src="..">` (or a classic `<script src="..">` for
/// `format: "iife"`).
pub const SHOW_RULE: ShowFn<JsAsset> = |elem, engine, styles| {
    show_asset(
        engine,
        styles,
        spec(elem, styles),
        elem.span(),
        Ok(OutputReq::Auto),
    )
};

/// Build an `asset.js` element's [`AssetSpec`] from its (style-resolved)
/// fields.
fn spec(elem: &Packed<JsAsset>, styles: StyleChain) -> HintedStrResult<AssetSpec> {
    Ok(AssetSpec::Js(JsSpec::from_fields(
        &elem.path,
        elem.span(),
        elem.minify.get(styles),
        elem.sourcemap.get(styles),
        elem.target.get_cloned(styles),
        elem.format.get(styles),
        elem.split.get(styles),
        elem.platform.get(styles),
        elem.external.get_cloned(styles),
        &elem.define.get_cloned(styles),
        &elem.modules.get_cloned(styles),
        &elem.inject.get_cloned(styles),
    )?))
}
