#set document(
  title: "Assets",
  description: "Twyla's content-addressed asset pipeline, supported asset types, caching, and output path policies.",
  kind: "reference",
  extra: (group: "Concepts", order: 2),
)

= Assets <assets-concept>

The #link(<asset>)[`asset`] module processes stylesheets, images, SVGs,
JavaScript/TypeScript bundles, standalone Typst outputs, and verbatim files or
in-memory data directly from Typst code.

Every `asset.*` constructor builds a pure, content-addressed specification.
Twyla deduplicates identical requests across pages, builds independent assets
in parallel, caches outputs on disk under `.twyla/cache/`, and records every
file touched during each build (Sass partials, Typst imports, JS module graphs)
so `twyla serve` rebuilds only what changed.

An asset can be consumed in three ways:

- *Direct (`#asset.*(..)`)*: needs no `#context`; emits the built file(s) into
  the output directory and renders the asset's default HTML in place — `<img>`
  (with `width` and `height` when dimensions are available) for `asset.image`,
  `asset.svg`, and `asset.typst` (`"svg"`/`"png"`); `<link rel="modulepreload">`
  tags for static dependencies before `<script type="module">` (`"esm"`) or a
  classic `<script>` (`"iife"`) for `asset.js`; an inline `<style>` for
  `asset.sass`; `<link rel="alternate" type=".." title=".." href="..">` for
  `asset.feed`; and no HTML markup for `asset.file`, `asset.raw`, and
  `asset.typst` (`"pdf"`/`"html"`).
- *Link (`asset.*(..).url()`)*: requires `#context`; emits the built file(s)
  and returns the public URL string for custom HTML tags or attributes (such as
  `<link rel="stylesheet">`, `<img alt="..">`, or `<a href="..">`).
- *Inline (`asset.*(..).read()`)*: requires `#context`; returns the built
  string or bytes directly without emitting a file (unless another call also
  emits it).

Every optional parameter on every `asset.*` element is settable with
`#set asset.<kind>(..)`, letting templates configure defaults for an entire
scope or site. For processing constructors (`asset.sass`, `asset.svg`,
`asset.image`), strings and paths name project files while `bytes` values pass
source data directly. `asset.file` and `asset.js` take project file paths only,
`asset.raw` treats strings and bytes as literal data, and `asset.typst` treats
strings/paths as `.typ` files and `content` values as inline Typst markup.

== Asset types at a glance <assets-overview>

Every bare `#asset.*(..)` call emits its built output file(s); the rightmost
column lists the HTML markup it also renders in place on HTML pages:

#table(
  columns: 4,
  table.header[Constructor][Input][What it produces][Bare `#asset.*(..)` HTML],
  [#link(<asset-file>)[`asset.file`]], [Project path], [Verbatim fingerprinted copy of a file on disk.], [_None_ (emits file only).],
  [#link(<asset-raw>)[`asset.raw`]], [`str` or `bytes`], [Verbatim file emitted from in-memory data (e.g. feeds, JSON).], [_None_ (emits file only).],
  [#link(<asset-image>)[`asset.image`]], [Path or `bytes`], [Resized/transcoded raster image (PNG, JPEG, GIF, WebP, AVIF), or rasterized SVG/PDF.], [`<img src=".." width=".." height="..">`],
  [#link(<asset-svg>)[`asset.svg`]], [Path or `bytes`], [Minified SVG (via `svgm`) with optional root `id` injection for `<use>`.], [`<img src="..">` (with `width`/`height` when available).],
  [#link(<asset-sass>)[`asset.sass`]], [Path or `bytes`], [Compiled CSS from Sass or SCSS (via `grass`).], [Inline `<style>` (and still emits `.css` file).],
  [#link(<asset-typst>)[`asset.typst`]], [`.typ` path or `content`], [Standalone stock-Typst compilation to SVG, PNG, PDF, or HTML.], [`<img src="..">` for `"svg"`/`"png"` (with `width`/`height` when available); _none_ for `"pdf"`/`"html"`.],
  [#link(<asset-js>)[`asset.js`]], [Project entry path], [Bundled JS/TS/JSX with code splitting, asset queries, and workers (via `rolldown`).], [`<link rel="modulepreload">` for static chunks + `<script type="module" src="..">` (`"esm"`), or `<script src="..">` (`"iife"`).],
  [#link(<asset-feed>)[`asset.feed`]], [`auto` or entry dicts], [Atom 1.0 or RSS 2.0 XML syndication feed (defaults to `/atom.xml` / `/rss.xml`).], [`<link rel="alternate" type=".." title=".." href="..">`],
)

== Output paths <asset-output>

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
// Verbatim file emit at a fixed root path (asset.file renders no HTML):
#asset.file("icon.svg", output: "/favicon.svg")

// Emit a processed asset at a fixed path without rendering its default <img>:
#context {
  let _ = asset.image("audrey.jpg", width: 1200, format: "png", output: "/og.png").url()
}

// Compute a custom fingerprinted path from the output's SHA-256:
#context html.link(
  rel: "stylesheet",
  href: asset.sass(
    "/sass/main.sass",
    output: (hash, ext, stem) => "css/" + stem + "-" + hash.slice(0, 8) + "." + ext,
  ).url(),
)
```

== Feeds <asset-feeds>

#link(<asset-feed>)[`asset.feed`] builds Atom 1.0 (`format: "atom"`, default)
and RSS 2.0 (`format: "rss"`) XML feeds directly from your site's pages or
custom entry dictionaries.

- *Zero-config defaults*: place `#asset.feed(title: "My Blog")` inside `<head>`
  in `templates/lib.typ`. By default (`entries: auto`), Twyla includes every
  non-draft page from #link(<documents>)[`documents()`] with a `date`, sorted
  newest-first (tie-breaking by output path), writes `/atom.xml` (or `/rss.xml`
  for `format: "rss"`), deduplicates identical feed specs across pages, and
  renders `<link rel="alternate" type="application/atom+xml" title="My Blog" href="..">`.
- *Entry body rendering*: for each entry whose `output` matches a site page (or
  that provides Typst `content` in `body`), Twyla invokes your active
  `template(body, .., feed: "atom" | "rss")` function and compiles the result
  to an HTML fragment with absolute asset URLs and cross-document `#link(<label>)`
  URLs (under `--base-url`). Return `body` without site chrome when
  `feed != none`, or return `none` to omit full content for a summary-only feed.
  You can also override or opt out per entry by setting `body: none`,
  `body: [custom]`, or a pre-rendered HTML `str`.
- *Feed lints*: Twyla warns when a feed is built without `--base-url`
  (`feed-missing-base-url`), when an Atom feed has no feed-level `author` and
  not every entry sets one (`feed-missing-author`), when an entry renders
  full-page wrapper/chrome elements such as `<html>`, `<body>`, `<nav>`, or
  `<footer>` (`feed-html-wrapper`), or when an entry contains relative
  links/media URLs under `--base-url` (`feed-relative-url`).

=== Entry field mapping

Each entry dictionary may come directly from #link(<documents>)[`documents()`]
or be mapped/constructed by hand. Unrecognized keys (such as `draft`, `kind`,
`extra`, `output`, `source`, and `redirect-status`) are ignored.

#table(
  columns: 4,
  table.header[Dict key][Accepted types][Atom 1.0][RSS 2.0],
  [`title`], [`str` or `content`], [`<title>` (plain text)], [`<title>` (plain text)],
  [`url`], [`str`], [`<link rel="alternate" href=".."/>` (+ default `<id>`)], [`<link>` (+ default `<guid isPermaLink="true">`)],
  [`id`], [`str`], [`<id>` (defaults to `url`)], [`<guid isPermaLink="false">` (`"true"` if `http(s)://`)],
  [`date`], [`datetime`], [`<published>` (+ default `<updated>`)], [`<pubDate>`],
  [`updated`], [`datetime`], [`<updated>` (defaults to `date`)], [_Ignored_],
  [`description`], [`str` or `content`], [`<summary>` (plain text)], [`<description>` (plain text)],
  [`body` / `content`], [`content`, `str`, or `none`], [`<content type="html">`], [`<content:encoded>` (CDATA)],
  [`author` / `authors`], [`str`, `(name:, email:, uri:)`, or `array`], [`<author><name>..</name>..</author>`], [`<author>` (with email) or `<dc:creator>`],
  [`categories`], [`array` of `str` or `(term:, label:, scheme:)`], [`<category term=".." label=".." scheme=".."/>`], [`<category domain="..">term</category>`],
  [`enclosure`], [`(url:, length:, type:)`], [`<link rel="enclosure" href=".." length=".." type=".."/>`], [`<enclosure url=".." length=".." type=".."/>`],
)

```example
// Emit both Atom (/atom.xml) and RSS (/rss.xml) discovery links in <head>:
#asset.feed(title: "My Blog", author: "Ada Lovelace", format: "atom")
#asset.feed(title: "My Blog", author: "Ada Lovelace", format: "rss")

// Filter to blog posts, attach categories from `extra`, and opt out of body:
#context asset.feed(
  documents()
    .filter(d => d.kind == "post" and not d.draft and d.date != none)
    .map(d => (
      ..d,
      author: (name: "Ada", email: "ada@example.com"),
      categories: if d.extra != none { d.extra.at("tags", default: ()) } else { () },
      body: none,
    )),
  title: "Blog Summaries",
  output: "/blog/atom.xml",
)
```
