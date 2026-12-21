#import template: page-heading, section-heading
#set document(
  title: "JavaScript & TypeScript",
  description: "Bundling JavaScript, TypeScript, and JSX with rolldown in Twyla: code splitting, asset queries, workers, and import.meta.",
  kind: "reference",
)

#page-heading("JavaScript & TypeScript", "javascript")

Twyla bundles JavaScript, TypeScript, and JSX with
#link("https://rolldown.rs")[rolldown] via #link(<asset-js>)[`asset.js`].
Bundling runs in-process in Rust: Twyla never executes Node, JS config files,
or JS plugins. All bundler options are passed as fields on `asset.js`, and
every file read is sandboxed to the project root (imports escaping it,
including through symlinks, fail) and watched for hot reload.

#section-heading("Code splitting & chunks", "js-splitting", depth: 2)

With code splitting enabled (the default for `format: "esm"`), every `asset.js`
across the entire site that shares identical options (all fields except `path`)
is bundled together in one rolldown build. Modules shared between entries and
dynamic `import()` targets become separate chunk files under `assets/`, emitted
alongside any entry that uses them. Entries governed by different
`tsconfig.json` files are bundled separately and do not share chunks.

Placing `#asset.js(..)` directly in content emits the bundled entry and its
chunks, rendering `<link rel="modulepreload">` tags for every static chunk
dependency before `<script type="module" src="..">` (or a classic
`<script src="..">` when `format: "iife"`):

```example
#asset.js(
  "/scripts/main.tsx",
  define: (SITE: (debug: false)),
  modules: ("virtual:site": (title: "My Blog")),
)
```

When you need to place preload links in `<head>` separately from the `<script>`
tag or add custom attributes, call #link(<asset-js-preload>)[`.preload()`]
and `.url()` inside `#context`:

```example
#let app = asset.js("/scripts/main.tsx")

// In <head>:
#context for href in app.preload() {
  html.link(rel: "modulepreload", href: href)
}

// In <body>, or with custom attributes:
#context html.script(type: "module", src: app.url(), async: true)
```

To inline a bundle with `.read()`, the entry cannot import separate chunk files
or start a `new URL(..)` worker, because an inline `<script>` cannot resolve
relative chunk URLs. Pass `split: false` to bundle everything into a single
file.

#section-heading("Imports, queries & workers", "js-imports", depth: 2)

Imports resolve relative paths, `node_modules` packages (`package.json`
`exports` under the target `platform` conditions), `tsconfig.json` `paths`
aliases, and project-root-absolute `/...` paths (such as
`import { x } from "/scripts/x.ts"`). TypeScript and JSX transform options
(`jsx`, `jsxImportSource`, `jsxFactory`, decorators, …) are read from the
`tsconfig.json` governing the entry and applied to the whole bundle. Install
npm packages with your package manager as usual; Twyla only reads
`node_modules`. Stylesheets should be handled with
#link(<asset-sass>)[`asset.sass`] or #link(<asset-file>)[`asset.file`] and
linked from HTML.

Only JS, TS, JSON, and text modules can be imported directly as code. Other
files can be imported with Vite-style query suffixes (at most one query and no
`#` fragment; package `#` subpath imports like `#internal/x.txt?raw` are
supported):

- `?raw`: file contents as a UTF-8 string (including `.ts` source, uncompiled).
- `?url`: emits the file with `asset.file`'s default fingerprinted URL and
  exports that root-absolute URL (works even when the JS entry is inlined with
  `.read()`).
- `?inline`: exports the file as a base64 `data:` URL with MIME type inferred
  from its extension.
- `?worker`: bundles the target as an extra module worker entry (requires code
  splitting) and exports a constructor `new W(options?)` wrapping
  `new Worker(url, { type: "module", ...options })`.
- `?worker&url`: exports just the worker's root-absolute URL (the only allowed
  query combination).
- `new Worker(new URL("./worker.ts", import.meta.url), { type: "module" })`
  (or `SharedWorker`): rewrites the literal path to the bundled worker's
  relative URL. Requires explicit `type: "module"` and code splitting, and
  prevents inlining the calling script with `.read()`.

Any other `new URL("<literal>", import.meta.url)` is an error; import the file
with `?url` instead. Non-literal `new URL(...)` calls, full URLs with a scheme
(or `//host/...`), and bare `import.meta.url` are left untouched.

For TypeScript type-checking of query imports, declare them once in a `.d.ts`
file:

```ts
declare module "*?raw" { const source: string; export default source; }
declare module "*?url" { const url: string; export default url; }
declare module "*?inline" { const url: string; export default url; }
declare module "*?worker" {
  const W: new (options?: WorkerOptions) => Worker; export default W;
}
declare module "*?worker&url" { const url: string; export default url; }
```

#section-heading("Environment & import.meta", "js-env", depth: 2)

On `platform: "browser"`, `process.env.NODE_ENV` is replaced with
`"production"` when `minify: true` and `"development"` when `minify: false`
(override with `define`); other platforms leave it alone.
`import.meta.env.BASE_URL` is always replaced with the site's URL prefix ending
in `/` (`base_url` with a trailing slash, or `"/"` if unset).

Twyla does not set `MODE`, `DEV`, or `PROD`, because `twyla serve` builds the
exact same output as `twyla build`. When porting Vite code that reads them,
supply them through `define` so dead branches are eliminated:

```example
#let app = asset.js("/scripts/main.ts", define: (
  "import.meta.env": (MODE: "production", DEV: false, PROD: true),
))
```

In `format: "iife"` scripts (which have no `import.meta`), any remaining
`import.meta` access not replaced by `define` is an error.
