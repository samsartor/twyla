#import "/content/_journey.typ": project-example
#set document(
  title: "HTML & templates",
  description: "Authoring HTML with Typst's html module, automatic template(body, ..) wrapping, and local or Git themes.",
  kind: "reference",
  extra: (group: "Concepts", order: 4),
)

= HTML & templates <html-and-templates>

Twyla builds HTML with Typst's standard
#link("https://typst.app/docs/reference/html")[`html`] module and ordinary
`#show` rules. When you need to splice pre-built markup (such as an inlined
SVG) or extract plain text for HTML attributes, use
#link(<raw-html>)[`raw-html`] and #link(<plain-text>)[`plain-text`].

A few built-in HTML details worth knowing:

- Headings automatically get slugified `id` attributes; attach an explicit
  `<label>` (e.g. `= Gallery <photos>`) to set a custom `id`.
- External `http://` and `https://` links automatically get
  `rel="noopener external" target="_blank"`, while links matching `--base-url`
  stay internal.
- `#image(..)` honors any `#set asset.image(..)` or `#set asset.svg(..)` rules
  in scope, and emits intrinsic `width` and `height` attributes for raster
  images.

```example
#set asset.image(format: "webp", quality: 82)

= Gallery <photos>
#image("audrey.jpg", alt: "Portrait")
```

== Templates & themes <templates>

To share site chrome and helper components across pages, put a `lib.typ` in
`templates/` (or pass `--template <dir|git-remote>`). Twyla evaluates `lib.typ`
once per build, binds its exports into a global `template` module (so pages can
`#import template: note`), and automatically wraps each page (both files under
`content/` and inline `document(..)` pages) by calling its exported `template`
function.

Twyla invokes `template(body, ..)` with the page's content as the positional
`body` argument and the page's resolved #link(<document>)[`document`]
properties as named arguments—so templates can branch on `kind`, render
metadata, or install conditional `#show`/`#set` rules without `#context`:

#table(
  columns: 3,
  table.header[Argument][Type][Description],
  [`body` _(positional)_], [`content`], [The evaluated page body.],
  [`url`], [`str`], [Public URL (trailing `index.html` stripped, with `--base-url` if set).],
  [`output`], [`str`], [Root-absolute bundle output path, e.g. `"/blog/post/index.html"`.],
  [`source`], [`str` or `none`], [Project-root-relative source path, e.g. `"/content/blog/post.typ"`, or `none` if outside the project.],
  [`title`], [`content` or `none`], [Page title from `document(title: ..)`.],
  [`date`], [`datetime` or `none`], [Publication date from `document(date: ..)`.],
  [`description`], [`content` or `none`], [Summary from `document(description: ..)`.],
  [`kind`], [`str`], [Resolved page kind (`"root"`, `"dir"`, `"page"`, or custom).],
  [`draft`], [`bool`], [Whether the page is marked as a draft.],
  [`extra`], [`any`], [Author-defined data from `document(extra: ..)`, defaulting to `(:)` when omitted (matching `document.extra`).],
  [`redirect`], [`str` or `none`], [Normalized redirect target, or `none`.],
  [`redirect-status`], [`int`], [Configured HTTP redirect status (`301`, `302`, `307`, or `308`).],
  [`feed`], [`"atom"`, `"rss"`, or `none`], [Non-`none` when rendering an entry body for #link(<asset-feed>)[`asset.feed`]; `none` on ordinary HTML pages.],
)

You only need to declare the named parameters you use (for example
`#let template(body)` or `#let template(body, title: none, kind: none)`): when
`template` has no argument sink, Twyla passes only the named parameters it
declares so existing templates stay forwards-compatible as new arguments are
added. Add a sink (`..args`) when you want to capture or forward all named
arguments.

When a site uses #link(<asset-feed>)[`asset.feed`], Twyla invokes `template`
with `feed: "atom"` or `feed: "rss"` for each entry body. Branch on
`feed != none` to keep navigation chrome out of feed readers: return `body`
directly (or with feed-safe `#show` rules) for full-content feeds, or return
`none` to omit `<content>` for summary-only feeds.

If `lib.typ` does not export `template` (or if no `templates/lib.typ` or
`--template` is present), pages render unwrapped; if `template` is exported as
a non-function, compilation errors. To opt an individual page out of wrapping,
return `body` directly (e.g. `if kind == "raw" { return body }`).

Import helpers from `template` explicitly (`#import template: note`) or qualify
them (`#template.note[...]`). Avoid `#import template: *`, because `lib.typ`'s
`template` export shadows the global `template` module in that file.

#project-example(
  (
    "templates/lib.typ": ```typ
    #let note(body) = html.aside(class: "note", body)

    #let template(body, title: none, kind: none, feed: none) = {
      if feed != none { return body }
      if kind == "raw" { return body }
      html.html(lang: "en", {
        html.head({
          html.meta(charset: "utf-8")
          html.title(if title != none { title } else { "My Site" })
          asset.feed(title: "My Site")
          context html.link(rel: "stylesheet", href: asset.sass("/sass/main.sass").url())
        })
        html.body(body)
      })
    }
    ```,
    "content/hello.typ": ```typ
    #import template: note
    #set document(title: "Hello")

    = Hello

    #note[Wrapped automatically by `template(body, ..)` with `kind: "page"`.]
    ```,
  ),
  show-tree: false,
  preview: false,
)

Pass `--template` to load a template outside `templates/`: either a local
directory (relative to cwd) or a Git remote `remote[#ref][:subdir]` supporting
`https://`, `ssh://`, `git@host:path`, `github.com/owner/repo`, and
`github:owner/repo`. Remote checkouts are shallowly cached under
`.twyla/templates/`, reused offline while `#ref` matches, and refreshed with
`--update-template`. Relative paths inside an external template stay confined
to that directory, while leading `/` paths resolve against the site root. Only
use trusted remote templates and never embed credentials in URLs.
