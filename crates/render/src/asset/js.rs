//! `asset.js` — Typst element binding and show rule for bundled JS/TS/JSX
//! assets.

use ecow::{EcoString, eco_format};
use typst_library::diag::{HintedStrResult, HintedString};
use typst_library::foundations::{
    Array, Content, Dict, Packed, ShowFn, Smart, Str, StyleChain, Value, elem, func, scope,
};
use typst_library::loading::{Encoding, Readable};

use super::{
    AssetInput, AssetSpec, CompanionKind, OutputReq, decode, decode_empty, emit_or_request,
    introspect_asset, resolve_or_request,
};

pub(crate) use twyla_asset_js::{Format, JsOptions, Platform, build_group};

/// Bundle a JavaScript, TypeScript or JSX entry module — and everything it
/// imports — into fingerprinted JS files with
/// #link("https://rolldown.rs")[rolldown].
///
/// Imports resolve the way a bundler resolves them: relative paths, packages
/// in `node_modules` (`package.json` `exports`, with the platform's
/// conditions), and `tsconfig.json` `paths` aliases. A path starting with
/// `/` (`import { x } from "/scripts/x.ts"`) is relative to the project
/// root, as in typst, in every kind of import (static, dynamic, queried,
/// `inject`). TypeScript and JSX are
/// compiled using the `tsconfig.json` that governs the entry (its `jsx`,
/// `jsxImportSource`, `jsxFactory`, decorator options, …), applied to every
/// module in the bundle. Install packages with your package manager as
/// usual; twyla only reads `node_modules`, it never runs anything.
///
/// Every file the bundle reads must be inside the project: imports that
/// reach outside it (including through a symlink) fail to resolve. Only
/// JavaScript, TypeScript, JSON and text modules can be imported as code.
/// Any other file can be imported with a query, as in Vite:
///
/// - `import shader from "./shader.glsl?raw"`: the file's contents, as a
///   string (any file, including a `.ts` file, whose source isn't compiled;
///   it must be valid UTF-8).
/// - `import logo from "./logo.png?url"`: the file's URL. The file is
///   emitted exactly as `asset.file` would emit it by default, at the same
///   URL (always that default fingerprinted name: an `output:` given to an
///   `asset.file` of the same file doesn't apply), along with every entry
///   whose code imports it (also when the entry is only inlined with
///   `.read()`: the URL is absolute, so it works from anywhere). A file
///   imported by a relative path through a symlink is named after the link,
///   like `asset.file` names it; one reached through a package or a
///   `paths` alias is named after the file the link points to.
/// - `import icon from "./icon.svg?inline"`: the file as a `data:` URL
///   (`data:image/svg+xml;base64,…`), with its type from its extension.
///
/// An import takes exactly one of these queries, and no `#` fragment
/// (a leading `#`, a package import like `#internal/x.txt?raw`, is fine);
/// anything else is an error. For TypeScript, declare them once, e.g. in a `queries.d.ts`:
///
/// ```ts
/// declare module "*?raw" { const source: string; export default source; }
/// declare module "*?url" { const url: string; export default url; }
/// declare module "*?inline" { const url: string; export default url; }
/// declare module "*?worker" {
///   const W: new (options?: WorkerOptions) => Worker; export default W;
/// }
/// declare module "*?worker&url" { const url: string; export default url; }
/// ```
///
/// A web worker is a script of its own, bundled as an extra entry of the
/// same build (sharing chunks with the rest of it):
///
/// - `import W from "./worker.ts?worker"`: a function that starts it,
///   `new W()` (or `W()`) being `new Worker(url, {type: "module"})` (other
///   `Worker` options can be passed: `new W({name: "w"})`).
/// - `import url from "./worker.ts?worker&url"`: just its URL (the only
///   combination of queries allowed).
/// - `new Worker(new URL("./worker.ts", import.meta.url), { type: "module" })`
///   (or `new SharedWorker(..)`), with a string literal path and the
///   `type: "module"` option written out (the worker is bundled as a
///   module; without it, it's an error): the URL is rewritten to the
///   worker's file, relative to the script.
///
/// `?worker` URLs are twyla URLs, root-absolute with the `base_url`, like
/// `?url`'s: they work from wherever the importing code runs, an inlined
/// (`.read()`) script included. A `new URL` worker's URL is relative to
/// the script, so a script that starts one can't be inlined. The worker's
/// files are emitted along with every entry whose code (after
/// tree-shaking) starts it, directly or from a chunk it imports (like a
/// dynamic import: never in `.preload()`), and with an inlined entry too.
/// A worker needs a file of its own, so it takes code splitting: with
/// `split: false` or `format: "iife"`, it's an error.
///
/// Any other `new URL("<path>", import.meta.url)` with a string literal
/// path is an error (a script included: a download link isn't a worker):
/// the URL would resolve next to the bundled script in `assets/`, where
/// the file isn't. Import its URL with `?url` instead. A `new URL` of
/// anything but a string literal, or of a URL with a scheme (or
/// `//host/…`), is left as written, and so is `import.meta.url`.
///
/// Stylesheets are better loaded with `asset.sass` (or `asset.file`) and
/// linked from the page.
///
/// With code splitting (the default for `"esm"`), every `asset.js` in the
/// site with identical options (all fields but `path`) is bundled together,
/// in one build, whichever pages they're on: a module two entries import
/// becomes one shared chunk, emitted once, so a browser that loaded it for
/// one page has it cached for the next. (The exception: entries governed
/// by different `tsconfig.json` files are bundled separately, since one
/// tsconfig applies to a whole bundle, and share no chunks.) Modules loaded
/// with dynamic `import()` become chunks too. The chunks are separate files
/// next to the entry, emitted along with it. Use
/// #link("#asset-js-preload")[`.preload()`] to list the chunks the entry
/// needs right away (which includes any it shares with other entries):
///
/// ```typ
/// #let app = asset.js(
///   "/scripts/main.tsx",
///   define: (SITE: (debug: false)),
///   modules: ("virtual:posts": posts),
/// )
/// #context {
///   for u in app.preload() { html.link(rel: "modulepreload", href: u) }
///   html.script(type: "module", src: app.url())
/// }
/// ```
///
/// `.read()` inlines the entry's code (for an inline `<script>`) only when it
/// has no chunks: an inline script can't resolve their relative URLs. Use
/// `split: false` to bundle everything into one file first (an entry with
/// code splitting can gain shared chunks when another page adds an entry
/// that imports the same modules).
///
/// Unlike the other asset types, `asset.js` has no `output` field: rolldown
/// names the entry and its chunks (`main-<hash>.js`) and the entry imports
/// its chunks by those relative names, so it can't be moved elsewhere. All
/// the files land flat in `assets/`.
///
/// Like every bundler targeting browsers, `process.env.NODE_ENV` is replaced
/// on the `"browser"` platform: with `"production"` when `minify` is on and
/// `"development"` when it's off (libraries like Preact and React key their
/// debug code off it). Override it with
/// `define: ("process.env.NODE_ENV": "production")`. Other platforms leave
/// it alone.
///
/// `import.meta.env.BASE_URL` is replaced with the prefix of every twyla
/// URL, with a trailing slash: the `base_url` (`"https://example.com/blog/"`),
/// or `"/"` without one. `define` overrides it. Twyla sets no other
/// `import.meta.env` value: there's no `MODE`, `DEV` or `PROD`, since twyla
/// has no development mode (`twyla serve` serves exactly what
/// `twyla build` writes). Code written for Vite that reads them can be
/// given them with `define`, and dead branches on them are removed:
///
/// ```typ
/// #asset.js("/main.ts", define: (
///   "import.meta.env": (MODE: "production", DEV: false, PROD: true),
/// ))
/// ```
///
/// In an `"iife"` script, which has no `import.meta`, any other
/// `import.meta` (`import.meta.url`, an `import.meta.env` value `define`
/// doesn't set) is an error.
#[elem(scope, name = "js")]
pub struct JsAsset {
    /// The entry module (`.js`, `.mjs`, `.ts`, `.tsx`, `.jsx`, …), relative to
    /// the calling file. Must be a path, not bytes: imports resolve relative
    /// to the entry's location.
    #[required]
    pub path: AssetInput,

    /// Minify the output (whitespace, names, dead code). Part of the asset
    /// key, so the minified and expanded builds of one entry resolve to
    /// distinct assets.
    #[default(true)]
    pub minify: bool,

    /// Emit a sourcemap (`<chunk>.sm.js.map`) next to every emitted JS file,
    /// referenced from it by a `//# sourceMappingURL` comment. (Files built
    /// with sourcemaps are named `<name>-<hash>.sm.js`, apart from the plain
    /// build's.) `.read()` drops the comment.
    #[default(false)]
    pub sourcemap: bool,

    /// The oldest JavaScript version to support, e.g. `"es2020"`: newer
    /// syntax is lowered to it. `{none}` leaves syntax as written.
    pub target: Option<EcoString>,

    /// The output format: `"esm"` (an ES module, for
    /// `<script type="module">`) or `"iife"` (a classic script wrapped in a
    /// function, for a plain `<script>`; it can't load chunks, so it implies
    /// `split: false`, and the entry's exports aren't reachable from outside).
    #[default(Format::Esm)]
    pub format: Format,

    /// Code splitting. When on, the entry is bundled together with every
    /// other `asset.js` with the same options, and every dynamic `import()`
    /// and every module shared between entries or chunks becomes its own
    /// chunk file, emitted with the entry. When off, the entry is bundled on
    /// its own, and everything — dynamic imports included — is inlined into
    /// the one entry file. `{auto}` means on for `"esm"` and off
    /// for `"iife"`; `split: true` with `format: "iife"` is an error.
    pub split: Smart<bool>,

    /// The platform to bundle for: `"browser"`, `"node"` or `"neutral"`.
    /// Decides which `package.json` conditions and fields are used to
    /// resolve packages (`browser`/`module`/`main` for the browser, none
    /// but `exports` for neutral) and whether `process.env.NODE_ENV` is
    /// replaced.
    #[default(Platform::Browser)]
    pub platform: Platform,

    /// Import specifiers to leave as imports in the output instead of
    /// bundling, e.g. a package loaded from an import map at runtime. Any
    /// other import that can't be resolved is an error. Some imports are
    /// always left alone without being listed: `http://`, `https://` and
    /// `//` URLs (a CDN), and on the `"node"` platform Node's builtin modules
    /// (`fs`, `node:path`, …).
    pub external: Vec<EcoString>,

    /// Global identifiers to replace with constants at build time. A nested
    /// dictionary defines each leaf by its dotted path —
    /// `(SITE: (debug: false))` replaces `SITE.debug` with `false` — so
    /// branches on it are removed by minification. Leaves are encoded as
    /// JSON: strings become string literals, arrays array literals.
    pub define: Dict,

    /// Virtual modules: each key is an import specifier, and importing it
    /// gives the value, as a JSON module. Passes typst data to scripts:
    /// `modules: ("virtual:posts": posts)` makes
    /// `import posts from "virtual:posts"` work.
    pub modules: Dict,

    /// Globals to supply by import: each key is a global name the code uses
    /// freely, and the value is the module to import it from — a specifier
    /// string (its default export) or a `(specifier, export)` array. An
    /// import is added only to modules that use the name. Specifiers are
    /// JavaScript ones, resolved like an import written in the module that
    /// uses the global: a package name, a `virtual:` module, a path
    /// relative to that module, or a `/…` path, relative to the project
    /// root.
    pub inject: Dict,
}

#[scope]
impl JsAsset {
    /// The resolved URL of the entry file. Its chunks are emitted with it.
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

    /// The entry file's code, to inline in a `<script>` instead of linking
    /// it. Errors if the entry imports chunks, since an inline script can't
    /// resolve their relative URLs: use `.url()`, or `split: false` to
    /// bundle everything into the one file. With `sourcemap: true`, the
    /// `sourceMappingURL` comment is removed: nothing is emitted for a
    /// `.read()`, so it would point at a missing file.
    #[func(contextual)]
    fn read(
        engine: &mut ::typst_library::engine::Engine,
        context: ::comemo::Tracked<::typst_library::foundations::Context>,
        this: Content,
        /// The encoding to read the asset with. If `{none}`, returns raw
        /// bytes; otherwise the bytes are decoded as UTF-8 into a string.
        #[named]
        #[default(Some(Encoding::Utf8))]
        encoding: Option<Encoding>,
    ) -> HintedStrResult<Readable> {
        let elem = this.into_packed::<JsAsset>().unwrap();
        let spec = spec(&elem, context.styles()?)?;
        let sourcemap = matches!(&spec, AssetSpec::Js { options, .. } if options.sourcemap);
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

    /// The URLs of the chunks the entry imports statically, directly or
    /// through other chunks — for `<link rel="modulepreload">`, so the
    /// browser fetches them in parallel with the entry instead of
    /// discovering them one import at a time. Excludes the entry itself and
    /// chunks only reached through a dynamic `import()`. Marks the entry
    /// (and so its chunks) for emission, like `.url()`.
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
/// nothing.
pub const SHOW_RULE: ShowFn<JsAsset> = |elem, engine, styles| {
    emit_or_request(engine, spec(elem, styles), elem.span(), Ok(OutputReq::Auto))
};

/// Build an `asset.js` element's [`AssetSpec`] from its (style-resolved)
/// fields.
fn spec(elem: &Packed<JsAsset>, styles: StyleChain) -> HintedStrResult<AssetSpec> {
    let (entry, options) = twyla_asset_js::parse_spec(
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
    )?;
    Ok(AssetSpec::Js { entry, options })
}
