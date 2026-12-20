#import "_journey.typ": *

#let horizontalrule = context { if target() == "html" { html.hr() } else { line(length: 100%) } }

<twyla>
Twyla is a static site generator (SSG) similar to #link("https://gohugo.io/")[Hugo] or
#link("https://www.getzola.org")[Zola], but built entirely around the
#link("https://typst.app")[Typst] typesetting and scripting language.

Content is written in Typst. Your templates are written in Typst. Your
themes are written in Typst (and in
#link("https://sass-lang.com/")[SASS];). Everything is Typst! Except
Twyla itself, which is written in Rust.

#quote(block: true)[
Twyla is still in early development, and mostly vibe-coded. Use for your
personal blog, not your company homepage.
]

= Installing
<installing>
Your best option (for now) is to compile Twyla from source:

```
cargo install --git https://github.com/samsartor/twyla
```

= Getting Started
<getting-started>
All you need to start using twyla is a single file!

#project-example(
  ```tree
  content/
  └ main.typ
  ```,
  [=== content/main.typ],
  ```example
  #set document(title: "My Blog")

  = My Blog

  I make bread!
  ```,
  class: "first-page-example",
)

If you `twyla serve` and point your browser at
#link("http://localhost:1111") you will see your `main.typ` as HTML. Go
ahead and add something, possibly your name? The webpage reloads
automatically.

To deploy your website, run
`twyla build --base-url https://example.com` and copy the `public` dir
to the provider of your choice.

Additional pages are additional files:

#project-example(
  ```tree
  content/
  ├ main.typ
  ├ rewriting-my-blog.typ
  ├ oops-i-vibecoded-my-blog.typ
  └ how-to-bake-bread.typ
  ```,
  [=== content/main.typ],
  ```example
  = My Blog

  I make bread! And wrote these posts:

  #context for doc in documents() {
    if not doc.draft and doc.kind == "post" [
      == #link(doc.url, doc.title)
      #doc.date.display()

      #doc.description
    ]
  }
  ```,
)

For a blog you will probably want to list your other pages on your home
page. To do that, use the
#link("https://twyla.dev/reference/#documents")[documents()] iterator:

You can see Twyla's main idea in action: _there is no configuration, only code._
Typst is a real programming language. If you want to create sidebars, listings,
tags, "recents", whatever ... well that is what for loops are for!

Before you get carried away, please include basic information like `title` and `date`:

```example
#set document(
  title: "Rewriting My Blog",
  date: datetime(year: 2026, month: 4, day: 12),
  description: [
    My blog was written in normal everyday Markdown, but as a
    tech hipster I found that unacceptable...
  ],
  extra: (
    color: blue,
  ),
)
```

Twyla's #link("https://twyla.dev/reference#document")[document] function
supports a number of additional features, beyond what are available in normal
Typst, including an `extra` field you can fill with whatever data you want.

A page can also stand in for content hosted elsewhere. With `redirect` set, it
still shows up in `documents()` (title, date, `extra` and all), but its URL sends
visitors to the target:

```typ
#set document(
  title: "Field Notes",
  redirect: "https://example.com/field-notes/",
  // redirect-status: 301,  // default 302; 301, 307 and 308 also allowed
)
```

Twyla collects every redirect into a `_redirects` file at the output root. On
Cloudflare Pages, those rules make the old URL answer with a real HTTP redirect
(and `twyla serve` does the same locally). If your `static/` already has a
`_redirects`, your rules are kept first and Twyla's are appended. Listings can
link straight to `doc.redirect` when it isn't `none`. The target must be an
absolute URL (`https://…`) or a root-relative path (`/…`).

Other hosts read `_redirects` differently or not at all. Netlify, for example,
serves the page's own file in preference to a non-forced rule and has no 307. So
the page itself, which your templates render like any other page, should
redirect too. Twyla never adds markup to a page. Instead, it warns at build time
when a redirecting page's HTML lacks these tags, which belong in your template's
`<head>`:

```typ
if document.redirect != none {
  html.meta(http-equiv: "refresh", content: "0; url=" + document.redirect)
  html.link(rel: "canonical", href: document.redirect)
  html.meta(name: "robots", content: "noindex")
}
```

For the purpose of theming you can also add a SCSS file and
#link("https://typst.app/docs/reference/html")[some HTML]:

#project-example(
  ```tree
  content/
  ├ main.typ
  ├ rewriting-my-blog.typ
  ├ oops-i-vibecoded-my-blog.typ
  └ how-to-bake-bread.typ
  sass/
  └ main.sass
  ```,
  [=== sass/main.sass],
  ```sass
  .post-header
    display: flex
    align-items: end
    border-bottom: 1px solid grey

  .post-title
    flex-grow: 1
    font-size: 1.2em

  .post-date
    color: grey
  ```,
  [=== content/main.typ],
  ```example
  #context for doc in documents() {
    if not doc.draft and doc.kind == "post" [
      #html.div({
        html.div(
          [#doc.title],
          class: "post-title",
          style: "color: " + doc.extra.color,
        )
        html.div(
          [#doc.date.display()],
          class: "post-date",
        )
      }, class: "post-header")

      #doc.description
    ]
  }
  ```,
)

If you would like to include an image, you can use either the built-in
image function or handle it explicitly with Twyla's
#link("https://twyla.dev/reference/assets")[asset system];:

#let image-example = ```example
Don't talk to me
#image("./audrey.jpg")

Or my son
#context html.img(src: asset.image(
  "./audrey.jpg",
  format: "webp",
  width: 32,
).url())

#html.style("img {
  max-width: 256px;
  width: auto;
  height: auto;
}")
```

#project-example(
  image-example,
  source-label: "content/my-post.typ",
  result-label: "Rendered images",
  class: "asset-example image-example",
)

Assets are pretty powerful, you can use them to do all kinds of stuff!

#let asset-example = ```example
#let icon = context html.img(
  src: asset.file("icon.svg").url(),
  style: "height: 1.5em; baseline-shift: bottom;"
)

Check out this pretty icon: #icon

#figure(
  context raw-html(asset.typst(
    "./_diagram.typ",
    format: "svg",
  ).read()),
  caption: [File as an inline diagram],
)

#figure(
  context block(html.img(
    src: asset.typst([
      #set page(width: auto, height: auto, margin: 2mm)
      #circle(fill: red, stroke: 1mm + blue)
    ], format: "svg").url(),
    style: "width: 5em; margin: auto",
  )),
  caption: [Link to this circle],
)
```

#project-example(
  asset-example,
  source-label: "content/assets.typ",
  result-label: "Generated assets",
  class: "asset-example generated-example",
)

Ok, so what is happening there in that last example? Twyla is rendering a
`circle()` as an SVG, writing that SVG to a generated path in your `public/`
folder, and then providing the URL to reference as the src of an image _OR_
inline as an `<svg>` element.

You can find an even cooler example here on Twyla's own website. See the
little fireplace tongs we use as an icon? Those are drawn procedurally in a
#link("https://cetz-package.github.io")[Cetz] canvas, and then rendered by Twyla
as part of the theme, in order to generate the actual favicon URL!

= Customization
<customization>
Twyla customization and theming builds on Typst's
#link("https://typst.app/docs/reference/styling#show-rules")[show rules];,
packaged into a template directory containing `lib.typ`.

For a single page, you can always write a show rule directly in content:

```example
#show: body => {
  set smartquote(enabled: true)
  set raw(theme: "/templates/Dracula.tmTheme")

  show heading.where(level: 1): it => {
    html.h1(smallcaps(it.body), class: "title")
  }

  html.elem("html", attrs: (lang: "en"), {
    html.elem("head", {
      html.elem("meta", attrs: (charset: "UTF-8"))
      html.elem("meta", attrs: (
        name: "viewport",
        content: "width=device-width, initial-scale=1",
      ))
      context html.elem("meta", attrs: (
        name: "description",
        content: if document.description == none { "" }
          else { plain-text(document.description) },
      ))
      context html.elem("title", document.title)
      context html.link(rel: "stylesheet", href: asset.sass("/sass/main.sass").url())
      context html.link(rel: "icon", href: asset.typst(circle(fill: blue), format: "png").url())
    })
    html.elem("body", body)
  })
}

= My Blog
...
```

Again, notice the uses of `asset.url()`. Twyla's #link("/reference/#asset")[asset
system] automatically processes SASS to CSS (via
#link("https://github.com/connorskees/grass")[grass]), Typst #emph[content] into
PNG/SVG/PDF/HTML, raster/vector images, SVGs, and JS/TS/JSX bundles (via
#link("https://rolldown.rs")[rolldown]).

== Automatic Templates and the `template` Module

Instead of repeating `#show` rules on every page, put your theme in
`templates/lib.typ`:

#project-example(
  ```tree
  content/
  ├ main.typ
  └ how-to-bake-bread.typ
  sass/
  └ main.sass
  templates/
  └ lib.typ
  ```,
  [=== templates/lib.typ],
  ```typst
  #let note(body) = html.aside(class: "note", body)

  #let post-template(body) = context html.html({
    html.head({
      html.meta(charset: "utf-8")
      html.title(document.title)
      html.link(rel: "stylesheet", href: asset.sass("/sass/main.sass").url())
    })
    html.body({
      html.h1(document.title)
      body
    })
  })
  ```,
  [=== content/how-to-bake-bread.typ],
  ```typst
  #import template: note
  #set document(
    title: "How to Bake Bread",
    kind: "post",
    description: "The recipe for bread I learned from that talking rat",
  )

  #note[Start with good flour.]

  == Step 1: Finding Grinded Wheat
  ...
  ```,
  result: [
    #html.h1[How to Bake Bread]
    #html.aside(class: "note")[Start with good flour.]
    == Step 1: Finding Grinded Wheat
  ],
)

When `templates/lib.typ` exists, Twyla automatically evaluates it and applies
the matching `{kind}-template(body)` export as an outer wrapper around every
page (including inline `#document(..)` pages):

- Page kinds default from the source filename: `"root"` for `content/main.typ`,
  `"dir"` for `content/<dir>/main.typ`, and `"page"` for any other file or
  inline `document(..)`. Set `#set document(kind: "post")` to pick a different
  template (`post-template`).
- Inside the template wrapper, `#context document.title`, `document.kind`,
  `document.output`, `document.extra`, and `document.url()` all see the page's
  resolved fields.
- Ordinary `#show:` rules inside a page continue to work and stack inside the
  outer template wrapper.
- #strong[No-match opt-out:] If the template does not export
  `{kind}-template`, the page renders unchanged — there is no fallback to
  `page-template`. Inventing an unmatched kind (for example
  `#set document(kind: "raw")`) opts a page out of automatic wrapping. If a
  matching `{kind}-template` export exists but is not a function, compilation
  fails with an error.
- #strong[Global `template` module:] All exports of the active `lib.typ` are
  exposed to content pages as a built-in Typst module named `template`, so both
  `#import template: note` and `#template.note[...]` work without hardcoding a
  path. Project `/templates/...` imports are never shadowed. If no implicit
  `templates/lib.typ` exists, `template` is an empty module and no wrapping
  occurs.
- #strong[Breaking change:] Earlier Twyla sites manually wrote
  `#import "/templates/lib.typ": *` and `#show: {kind}-template` in each page.
  Remove those redundant manual `#show` rules when `templates/lib.typ` exports
  `{kind}-template`, otherwise the page will be wrapped twice.

== External and Remote Templates (`--template`)

Pass `--template <source>` (or `TWYLA_TEMPLATE`) to `twyla build`,
`twyla serve`, or `twyla convert` to select an explicit template directory or a
Git repository instead of `templates/lib.typ`. An explicit `--template` must
contain `lib.typ` (missing or invalid modules fail the build).

```sh
twyla build --template ../my-theme
twyla serve --template https://github.com/owner/theme
twyla build --template https://github.com/owner/theme.git#v1.2.0
twyla build --template github:owner/themes#release/v2:themes/blog
twyla build --template github.com/owner/themes#:themes/minimal
twyla build --template git@github.com:owner/theme.git#main
twyla build --template ssh://git@git.example.com/team/theme
```

Inside an external template directory, relative imports and assets
(`#import "parts.typ"`, `asset.sass("styles/main.scss")`) resolve within the
template directory, while absolute `/...` paths (including `/templates/...` and
`/sass/...`) resolve from the site root. Local `--template` paths resolve
relative to the caller's current directory and are watched for live reload in
`twyla serve`.

Remote templates use the `remote[#ref][:subdir]` syntax:

- Supported remotes: `https://...` (with or without `.git`), `ssh://...`,
  `git@host:path`, `github.com/owner/repo`, and `github:owner/repo`. Ordinary
  filesystem paths remain local.
- Branches, tags (including names with `/`), commit hashes, and nested
  subdirectories are supported (`remote`, `remote#ref`, `remote#:subdir`,
  `remote#ref:subdir`). The repository root is the default directory.
- Remote repositories are fetched shallowly with the system `git` binary into
  the git-ignored `.twyla/templates/` directory, keyed by remote. Twyla reuses
  the cached checkout offline on subsequent builds (and never refreshes per
  watch rebuild in `twyla serve`). Pass `--update-template` to re-fetch, or
  switch the requested `#ref` (including switching back to the default branch or
  a previously used ref).
- #strong[Trust and security:] A template runs Typst code during your build with
  read access to files inside your site root (via absolute `/...` paths) and
  uses Twyla's asset pipelines. Only use templates from authors you trust, pin
  immutable tags or commit hashes for reproducible builds, and never embed
  credentials in `--template` URLs (use SSH keys or a Git credential helper
  instead).

= Migrating

Twyla provides a pretty capable `twyla convert` utility for existing
Hugo/Zola sites. It will attempt to parse every `*.md` file in your existing
website and create a sibling `*.typ` file. Once done, your site gets compiled
but instead of overwriting `public/` like `twyla build`, the `twyla convert
--verify` command will #strong[display a diff against the existing HTML there].

You can iterate on the Typst version of your source personally: replacing
placeholders, writing templates, recreating your theme, etc until the diff
is small enough that you are satisfied. Or alternatively, you can download
#link("https://raw.githubusercontent.com/samsartor/twyla/refs/heads/main/TWYLA_SKILL.md")[TWYLA_SKILL.md]
and throw your agent of choice at the problem.

Feel free to simultaneously iterate on the `twyla convert` utility itself too,
especially if you use a currently-unsupported SSG (or unusual features thereof).
Each site converted so far has required quite a bit of this (mainly via Claude),
but we hope there will be less of it each time.
