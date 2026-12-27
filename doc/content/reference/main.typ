#import template: reference-cards
#set document(
  title: "Reference",
  description: "Overview of Twyla's architecture, concepts, API extensions, and CLI.",
  kind: "reference",
  extra: (order: 0, nav-title: "Overview"),
)

= Reference <how-twyla-works>

Twyla compiles an entire static website as a single Typst bundle. Because every
page shares one compilation, pages can query other pages' metadata with
#link(<documents>)[`documents()`], link across pages and headings, or even
generate additional pages inside `#context` loops.

Each `.typ` file under `content/` becomes a page configured in code with
`#set document(..)`. Pages emit HTML through Typst's standard
#link("https://typst.app/docs/reference/html")[`html`] module, with
#link(<raw-html>)[`raw-html`] and #link(<plain-text>)[`plain-text`] available
when you need literal markup or stripped text. Shared layouts and components
live in ordinary Typst files under `templates/`.

Non-HTML resources (images, SVGs, Sass/SCSS, JS/TS bundles, standalone Typst
outputs such as PDFs or diagrams, and verbatim files) go through the
#link(<asset>)[`asset`] module. Assets are content-addressed, built in parallel,
cached on disk, and either placed directly in content to render default HTML or
resolved contextually to fingerprinted URLs or inlined bytes.

During development, `twyla serve` tracks every Typst source, asset dependency,
and content directory for incremental live reload. `twyla build` writes the
same static site to `public/`.

#reference-cards()
