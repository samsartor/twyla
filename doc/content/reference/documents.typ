#import "/content/_journey.typ": project-example
#set document(
  title: "Documents & pages",
  description: "How Twyla discovers pages, configures metadata with document(), routes files, and handles redirects.",
  kind: "reference",
  extra: (group: "Concepts", order: 1),
)

= Documents & pages <documents-concept>

Every HTML page in a Twyla site is a #link(<document>)[`document`]. Pages come
from `.typ` files under `content/` or from inline `#document(..)[body]` calls
evaluated inside another page or loop. Once discovered, both behave identically.

Near the top of a content file, configure the page with `#set document(..)`:

```example
#set document(
  title: "Baking Sourdough",
  date: datetime(year: 2026, month: 4, day: 12),
  description: [Notes on hydration, fermentation, and crust.],
  kind: "post",
  extra: (tags: ("bread", "kitchen")),
)
```

Inside `#context`, a page can read its own metadata fields directly (such as
`document.title`, `document.output`, and `document.extra`), inspect itself or
other pages through the #link(<document-methods>)[document methods], or
enumerate every page in the site with #link(<documents>)[`documents()`].
Because inline documents participate in the same fixed-point pass, a listing or
pagination loop can read `documents()` and emit new pages dynamically.

== Project layout & routing <project-layout>

A Twyla project is any directory with a `content/` folder. Twyla routes `.typ`
files under `content/`, copies `static/` verbatim to the output root, and
writes compiled output to `public/` by default:

```tree
my-site/
├ content/          # Routed .typ pages and ignored _partials
│ ├ main.typ        # → public/index.html            (kind: "root")
│ ├ about.typ       # → public/about/index.html      (kind: "page")
│ └ blog/
│   ├ main.typ      # → public/blog/index.html       (kind: "dir")
│   ├ _helpers.typ  # private partial (skipped by routing)
│   └ hello.typ     # → public/blog/hello/index.html (kind: "page")
├ static/           # Copied verbatim to public/
├ templates/
│ └ lib.typ         # Optional implicit template (`template` module)
├ .twyla/           # Internal asset & template cache (safe to gitignore)
└ public/           # Default build output
```

#table(
  columns: 3,
  table.header[Source path][Default output][Behavior],
  [`content/main.typ`], [`index.html`], [Site root (`/`), default `kind: "root"`.],
  [`content/<dir>/main.typ`], [`<dir>/index.html`], [Section index (`/<dir>/`), default `kind: "dir"`.],
  [`content/<path>/<name>.typ`], [`<path>/<name>/index.html`], [Leaf page (`/<path>/<name>/`), default `kind: "page"`.],
  [`content/**/_*.typ`], [_none_], [Private partial (leading `_`): not routed; available to `#import` and `#include`.],
  [Non-`.typ` files in `content/`], [_none_], [Not copied automatically; emit via `#image(..)` or #link(<asset>)[`asset.*(..)`].],
  [`static/**`], [Same relative path], [Copied verbatim to the output root (e.g. `static/robots.txt` → `/robots.txt`).],
)

Override any page's output path with `document(output: ..)` (for example
`"/404.html"`, `"/feed.xml"`, or a page literally at `"/main/index.html"`).
Public URLs returned by `document.url()` and `documents()` strip trailing
`index.html` (`blog/index.html` → `/blog/`) and prepend `--base-url` when
configured.

Source paths in `#import`, `#include`, `#image`, and `asset.*` follow Typst's
convention: a leading `/` resolves from the project root, and relative paths
resolve against the calling `.typ` file.

== Document methods <document-methods>

Four contextual methods inspect a page's resolved properties or contents from
inside `#context`:

#table(
  columns: 3,
  table.header[Method][Returns][Purpose],
  [#link(<document-url>)[`document.url`]], [`str` or `none`], [Public URL (trailing `index.html` stripped, with `--base-url` when set).],
  [#link(<document-source>)[`document.source`]], [`str` or `none`], [Project-root-relative `.typ` source path (e.g. `"/content/blog/post.typ"`), or `none` outside the project.],
  [#link(<document-loc>)[`document.loc`]], [`location` or `none`], [Bundle `location` of the page's root element, for scoping queries with `selector(..).within(..)`.],
  [#link(<document-body>)[`document.body`]], [`content` or `none`], [Raw evaluated Typst body without template wrapping.],
)

=== Calling conventions <document-method-targets>

Every document method requires `#context` and accepts the same optional
`target` argument. You can identify a page in four ways:

- *Current page (`document.url()`)*: Omit the argument (or pass `none`) to
  inspect the current page.
- *Document dictionary (`document.url(doc)`)*: Pass a dictionary from
  #link(<documents>)[`documents()`] (or any dictionary with an `output` path).
- *Output path (`document.url("/blog/post/index.html")`)*: Pass a bundle output
  path string. A leading `/` is optional.
- *Inline document (`note.url()` or `document.url(note)`)*: Call the method on
  an inline `document(..)[..]` value, or pass that value as the argument. This
  registers the page for emission (deduplicated by `output`) even if the
  element is never placed in the page body.

Passing a dictionary or output path that matches no emitted page returns `none`.

```example
#let note = document(output: "note.html")[
  = Inline Note
  Hello from an inline page.
]

#context {
  // Current page (no argument):
  let self-url = document.url()
  let headings = query(selector(heading).within(document.loc()))

  // Inline document (method call):
  let note-url = note.url()
  let note-loc = note.loc()
  let note-headings = if note-loc != none {
    query(selector(heading).within(note-loc))
  } else { () }

  // Output path (string):
  let about-url = document.url("/about/index.html")

  // Dictionary from documents():
  for post in documents().filter(d => d.kind == "post") {
    let body = document.body(post)
    if body != none {
      let words = plain-text(body).split().len()
      [#link(post.url, post.title) (#words words)]
    }
  }
}
```

== Redirects <redirects>

Setting `document(redirect: ..)` keeps the page and its metadata in
#link(<documents>)[`documents()`] (so listings can still display or link
straight to it) while redirecting visitors from its URL to an absolute URL or
root-relative path. `redirect-status` defaults to `302` and also accepts `301`,
`307`, and `308`.

Twyla writes Cloudflare Pages-format rules into `_redirects` at the output root
(keeping any hand-written `static/_redirects` first so your rules win, and
removing a stale Twyla-generated `_redirects` when no redirects remain) and
answers with HTTP `30x` redirects under `twyla serve`. Because some static
hosts ignore `_redirects` or serve existing HTML files over non-forced rules,
Twyla warns (`redirect-refresh`, `redirect-canonical`) if a redirecting page's
template omits client-side fallback tags in `<head>`:

#project-example(
  (
    "content/field-notes.typ": ```typ
    #set document(
      title: "Field Notes",
      kind: "post",
      redirect: "https://example.com/field-notes/",
    )
    ```,
    "templates/lib.typ": ```typ
    #let template(body, title: none, redirect: none) = html.html({
      html.head({
        if title != none { html.title(title) }
        if redirect != none {
          html.meta(http-equiv: "refresh", content: "0; url=" + redirect)
          html.link(rel: "canonical", href: redirect)
          html.meta(name: "robots", content: "noindex")
        }
      })
      html.body(body)
    })
    ```,
  ),
  show-tree: false,
  preview: false,
)
