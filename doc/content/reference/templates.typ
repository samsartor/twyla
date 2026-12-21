#import template: page-heading, section-heading
#import "/content/_journey.typ": project-example
#set document(
  title: "HTML & templates",
  description: "Authoring HTML with Typst's html module, automatic {kind}-template wrapping, and local or Git themes.",
  kind: "reference",
)

#page-heading("HTML & templates", "html-and-templates")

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

#section-heading("Templates & themes", "templates", depth: 2)

To share site chrome and helper components across pages, put a `lib.typ` in
`templates/` (or pass `--template <dir|git-remote>`). Twyla evaluates `lib.typ`
once per build, binds its exports into a global `template` module (so pages can
`#import template: note`), and automatically wraps each page with the
`{kind}-template(body)` function matching its resolved `document.kind`.

Dispatch is an exact match on `{kind}-template`: if absent, the page renders
unwrapped (there is no fallback to `page-template`, so a custom `kind` opts a
page out); if exported as a non-function, compilation errors. If no
`templates/lib.typ` or `--template` is present, `template` is empty and no
wrapping runs.

#project-example(
  [=== templates/lib.typ],
  ```typ
  #let note(body) = html.aside(class: "note", body)

  #let page-template(body) = context html.html(lang: "en", {
    html.head({
      html.meta(charset: "utf-8")
      html.title(if document.title != none { document.title } else { "My Site" })
      html.link(rel: "stylesheet", href: asset.sass("/sass/main.sass").url())
    })
    html.body(body)
  })

  // Reuse the same layout for content/main.typ (kind: "root"):
  #let root-template = page-template
  ```,
  [=== content/hello.typ],
  ```typ
  #import template: note
  #set document(title: "Hello")

  = Hello

  #note[Wrapped automatically by `page-template` because `kind` defaults to `"page"`.]
  ```,
  result: none,
)

Pass `--template` to load a template outside `templates/`: either a local
directory (relative to cwd) or a Git remote `remote[#ref][:subdir]` supporting
`https://`, `ssh://`, `git@host:path`, `github.com/owner/repo`, and
`github:owner/repo`. Remote checkouts are shallowly cached under
`.twyla/templates/`, reused offline while `#ref` matches, and refreshed with
`--update-template`. Relative paths inside an external template stay confined
to that directory, while leading `/` paths resolve against the site root. Only
use trusted remote templates and never embed credentials in URLs.
