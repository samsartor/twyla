#import template: page-heading, section-heading
#set document(
  title: "Assets",
  description: "Twyla's content-addressed asset pipeline, supported asset types, caching, and output path policies.",
  kind: "reference",
)

#page-heading("Assets", "assets-concept")

The #link(<asset>)[`asset`] module processes stylesheets, images, SVGs,
JavaScript/TypeScript bundles, standalone Typst outputs, and verbatim files or
in-memory data directly from Typst code.

Every `asset.*` constructor builds a pure, content-addressed specification.
Twyla deduplicates identical requests across pages, builds independent assets
in parallel, caches outputs on disk under `.twyla/cache/`, and records every
file touched during each build (Sass partials, Typst imports, JS module graphs)
so `twyla serve` rebuilds only what changed.

An asset can be consumed in three ways:

- *Link (`asset.*(..).url()`)*: requires `#context`; returns the public URL and
  emits the built file into the output directory.
- *Inline (`asset.*(..).read()`)*: requires `#context`; returns the built string
  or bytes directly without emitting a file (unless another call also emits
  it).
- *Side-effect emit (`#asset.*(..)`)*: placing an asset element directly in
  content emits the file and renders nothing, which is handy for fixed-path
  outputs like `/favicon.svg` or `/atom.xml`.

Every optional parameter on every `asset.*` element is settable with
`#set asset.<kind>(..)`, letting templates configure defaults for an entire
scope or site. For processing constructors (`asset.sass`, `asset.svg`,
`asset.image`), strings and paths name project files while `bytes` values pass
source data directly. `asset.file` and `asset.js` take project file paths only,
`asset.raw` treats strings and bytes as literal data, and `asset.typst` treats
strings/paths as `.typ` files and `content` values as inline Typst markup.

#section-heading("Asset types at a glance", "assets-overview", depth: 2)

#table(
  columns: 3,
  table.header[Constructor][Input][What it produces],
  [#link(<asset-file>)[`asset.file`]], [Project path], [Verbatim fingerprinted copy of a file on disk.],
  [#link(<asset-raw>)[`asset.raw`]], [`str` or `bytes`], [Verbatim file emitted from in-memory data (e.g. feeds, JSON).],
  [#link(<asset-image>)[`asset.image`]], [Path or `bytes`], [Resized/transcoded raster image (PNG, JPEG, GIF, WebP, AVIF), or rasterized SVG/PDF.],
  [#link(<asset-svg>)[`asset.svg`]], [Path or `bytes`], [Minified SVG (via `svgm`) with optional root `id` injection for `<use>`.],
  [#link(<asset-sass>)[`asset.sass`]], [Path or `bytes`], [Compiled CSS from Sass or SCSS (via `grass`).],
  [#link(<asset-typst>)[`asset.typst`]], [`.typ` path or `content`], [Standalone stock-Typst compilation to SVG, PNG, PDF, or HTML.],
  [#link(<asset-js>)[`asset.js`]], [Project entry path], [Bundled JS/TS/JSX with code splitting, asset queries, and workers (via `rolldown`).],
)

#section-heading("Output paths", "asset-output", depth: 2)

Every asset constructor except #link(<asset-js>)[`asset.js`] accepts a settable
`output` parameter controlling where emitted files land in the output directory
(`asset.js` always emits flat under `assets/` because rolldown bakes relative
chunk imports into the code):

- `auto` (default): writes to `assets/<stem>-<hash32>.<ext>` (first 32 hex
  characters of the output's SHA-256), or `assets/<hash32>.<ext>` when there is
  no filename stem. *Auto-reuse rule*: if the exact same asset spec is also
  requested with _one_ distinct explicit `output` path elsewhere in the build,
  `auto` usages reuse that path instead of emitting a second copy.
- A `str` (e.g. `"/favicon.svg"` or `"css/site.css"`): explicit
  bundle-root-relative path (leading `/` optional; `..` above root or empty
  paths error). Trailing `index.html` is stripped in the public URL.
- A `function` `(hash, ext, stem) => str`: derives a bundle-root-relative path
  from the output's full 64-character SHA-256 hex digest, output extension
  without leading dot (`"bin"` fallback), and source stem (`""` for inline or
  byte sources).

Requesting the same spec with multiple distinct explicit `output` paths builds
it once and emits copies at each path.

```example
// Emit a fixed root favicon with no visible output:
#asset.file("icon.svg", output: "/favicon.svg")

// Compute a custom fingerprinted path from the output's SHA-256:
#context html.link(
  rel: "stylesheet",
  href: asset.sass(
    "/sass/main.sass",
    output: (hash, ext, stem) => "css/" + stem + "-" + hash.slice(0, 8) + "." + ext,
  ).url(),
)
```
