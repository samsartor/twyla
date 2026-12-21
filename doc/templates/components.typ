// Reference-page rendering. Turns conceptual pages and the reflected stdlib
// (via `twyla-reflect.describe`, see crates/render/src/reflect.rs) into
// typst-reference-style HTML: a persistent multi-page sidebar with active-page
// expansion, section cards on the Reference landing page, Previous/Next page
// navigation, code-block function signatures with colored type pills, and
// parameter lists. Imported by `lib.typ`, so it is only in scope under
// `--reflect`.

#let describe = twyla-reflect.describe

// --- type pills -----------------------------------------------------------
//
// Each accepted type renders as a small colored chip, grouped into a handful
// of color categories. The chips are intentionally theme-independent pastels
// (dark text on a pale fill) so they read both on the light/dark page body and
// on the always-dark signature/code panels.

#let type-category(name) = {
  if name in ("none", "auto", "any") { "neutral" }
  else if name == "bool" { "bool" }
  else if name in ("int", "float", "decimal", "length", "ratio", "relative", "angle", "fraction", "duration") { "num" }
  else if name in ("str", "bytes", "label", "regex", "symbol") { "str" }
  else if name == "content" { "content" }
  else if name in ("array", "dictionary", "arguments") { "coll" }
  else if name in ("function", "module", "type") { "func" }
  else if name in ("color", "gradient", "tiling", "stroke") { "color" }
  else if name in ("datetime", "version") { "date" }
  else { "other" }
}

#let type-pill-raw(label, category: "other") = html.span(
  class: "type type-" + category,
  label,
)

#let type-pill(name) = type-pill-raw(name, category: type-category(name))

// Render a CastInfo dict (a parameter's accepted types, or a return type) as a
// run of type pills. A union becomes several adjacent pills (CSS spaces them).
#let render-type(info) = {
  if info == none {
    return
  } else if info.kind == "any" {
    type-pill("any")
  } else if info.kind == "type" {
    // repr wraps the bare-value types (`type(none)`, `type(auto)`); unwrap to
    // the plain name. Ordinary types (`int`, `str`, `content`) pass through.
    let name = repr(info.ty)
    if name.starts-with("type(") and name.ends-with(")") {
      name = name.slice(5, -1)
    }
    type-pill(name)
  } else if info.kind == "value" {
    let v = info.value
    let cat = if type(v) == str { "str" } else if type(v) in (int, float) { "num" } else { "neutral" }
    type-pill-raw(repr(v), category: cat)
  } else if info.kind == "union" {
    info.infos.map(render-type).join()
  }
}

// Drop the implicit instance parameter that method-style funcs (e.g.
// `document.url`) carry — it's machinery, not a user-facing argument.
#let visible-params(d) = d.at("params", default: ()).filter(p => p.name not in ("self", "this"))

// --- badges & headings ----------------------------------------------------

#let flag-pill(text) = html.span(class: "param-flag", text)

#let github-source-base = "https://github.com/samsartor/twyla/blob/main/doc"

#let source-icon-svg = raw-html(
  "<svg class=\"page-source-icon\" viewBox=\"0 0 16 16\" width=\"16\" height=\"16\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\" stroke-linecap=\"round\" stroke-linejoin=\"round\" aria-hidden=\"true\"><path d=\"M5.5 4.5 2 8l3.5 3.5\"/><path d=\"M10.5 4.5 14 8l-3.5 3.5\"/><path d=\"M9 3 7 13\"/></svg>"
)

// Show rule for level-1 headings on reference pages: wraps the `<h1>` and the
// GitHub source link in `.page-head`. The label's `id` goes on `.page-head`
// (where Typst also attaches it when targeted by `#link(<label>)`), avoiding
// duplicate `id`s and keeping the link out of a `<p>` wrapper.
#let reference-page-heading(it) = context {
  let src = document.source()
  let id-attr = if it.has("label") { (id: str(it.label)) } else { (:) }
  html.div(class: "page-head", ..id-attr, {
    html.h1(it.body)
    if src != none {
      html.elem(
        "a",
        attrs: (
          class: "page-source-link",
          href: github-source-base + src,
          target: "_blank",
          rel: "noopener external",
          title: "View Typst source on GitHub (doc" + src + ")",
          "aria-label": "View Typst source on GitHub",
        ),
        source-icon-svg,
      )
    }
  })
}

#let item-anchor(name, prefix) = if prefix == "" { name } else { prefix + "-" + name }

// API item heading with stable `id`, Typst `<label>`, and optional kind badges
// (`Element`, `Contextual`, `Module`, `Value`).
#let ref-heading(name, anchor, depth, badges: ()) = {
  let head = html.elem(
    "h" + str(calc.min(depth, 6)),
    attrs: (id: anchor, class: "ref-item"),
    {
      html.elem("code", name)
      if badges.len() > 0 {
        html.span(class: "ref-badges", badges.map(flag-pill).join())
      }
    },
  )
  [#head#label(anchor)]
}

// --- function & value signatures -----------------------------------------

#let render-signature(d, receiver: "") = html.elem("pre", attrs: (class: "signature"), {
  if receiver != "" { html.span(class: "sig-recv", receiver) }
  html.span(class: "sig-fn", d.name)
  "("
  let params = visible-params(d)
  for p in params {
    "\n  "
    if p.variadic { ".." }
    html.span(class: "sig-arg", p.name)
    ": "
    render-type(p.input)
    ","
  }
  if params.len() > 0 { "\n" }
  ")"
  if d.at("returns", default: none) != none {
    " -> "
    render-type(d.returns)
  }
})

#let render-value-signature(name, type-name, value-repr: none) = html.elem("pre", attrs: (class: "signature"), {
  html.span(class: "sig-fn", name)
  ": "
  type-pill(type-name)
  if value-repr != none {
    " = "
    value-repr
  }
})

// --- one parameter --------------------------------------------------------

#let render-param(p) = html.elem("div", attrs: (class: "param"), {
  html.elem("div", attrs: (class: "param-head"), {
    html.span(class: "param-name", p.name)
    render-type(p.input)
    if "default" in p {
      html.span(class: "param-default", "= " + repr(p.default))
    }
    if p.required { flag-pill("Required") }
    if p.positional and not p.named { flag-pill("Positional") }
    if p.settable { flag-pill("Settable") }
  })
  if p.docs != none {
    html.elem("div", attrs: (class: "param-body"), p.docs)
  }
})

// --- reflected item rendering --------------------------------------------

#let constructor-style(name, parent) = (
  display: if parent == "" { name } else { parent + "." + name },
  receiver: if parent == "" { "" } else { parent + "." },
)
#let method-style(name, receiver) = (
  display: "." + name + "()",
  receiver: receiver,
)

#let item-badges(d, extra-badges: ()) = {
  let badges = ()
  if d.at("element", default: false) == true { badges.push("Element") }
  if d.at("contextual", default: false) == true { badges.push("Contextual") }
  for b in extra-badges {
    if b not in badges { badges.push(b) }
  }
  badges
}

#let render-ref-item(
  name,
  value,
  depth: 2,
  prefix: "",
  skip-members: (),
  display: none,
  receiver: "",
  intro: none,
  extra-badges: (),
) = {
  let anchor = item-anchor(name, prefix)
  let head-label = if display == none { name } else { display }

  if type(value) == module {
    ref-heading(head-label, anchor, depth, badges: ("Module",))
    if intro != none { intro }
    let shared = if name == "asset" {
      dictionary(describe(dictionary(value).values().first()).scope)
    } else { (:) }
    for (m-name, m) in shared {
      render-ref-item(m-name, m, depth: depth + 1, prefix: anchor, ..method-style(m-name, "asset.*."))
    }
    for (member-name, member) in dictionary(value) {
      render-ref-item(
        member-name,
        member,
        depth: depth + 1,
        prefix: anchor,
        skip-members: shared.keys(),
        ..constructor-style(member-name, name),
      )
    }
    return
  }

  let d = describe(value)
  if d == none {
    return
  }

  ref-heading(head-label, anchor, depth, badges: item-badges(d, extra-badges: extra-badges))
  render-signature(d, receiver: receiver)

  if d.docs != none {
    d.docs
  }

  for p in visible-params(d) {
    render-param(p)
  }

  if d.at("returns", default: none) != none {
    html.elem("div", attrs: (class: "returns"), { strong("Returns") + [ ]; render-type(d.returns) })
  }

  if d.at("scope", default: none) != none {
    let method-recv = if receiver != "" { receiver + d.name + "." } else { d.name + "." }
    for (member-name, member) in dictionary(d.scope) {
      if member-name in skip-members { continue }
      render-ref-item(
        member-name,
        member,
        depth: depth + 1,
        prefix: anchor,
        ..method-style(member-name, method-recv),
      )
    }
  }
}

#let render-value-entry(entry, depth: 2) = {
  let name = entry.name
  let anchor = entry.at("anchor", default: name)
  let type-name = if "value" in entry { repr(type(entry.value)) } else { entry.type }
  let val-repr = if "value" in entry { repr(entry.value) } else { entry.at("value-repr", default: none) }
  ref-heading(name, anchor, depth, badges: ("Value",))
  render-value-signature(name, type-name, value-repr: val-repr)
  if entry.at("docs", default: none) != none {
    entry.docs
  }
}

#let render-api-items(items) = {
  for entry in items {
    let kind = entry.at("kind", default: "ref")
    if kind == "value" {
      render-value-entry(entry, depth: 2)
    } else {
      render-ref-item(
        entry.name,
        entry.value,
        intro: entry.at("intro", default: none),
        extra-badges: entry.at("badges", default: ()),
      )
    }
  }
}

// --- multi-page reference navigation -------------------------------------
//
// Single source of truth for the Reference landing page cards, persistent
// sidebar TOC, and Previous/Next footer links.

#let reference-api-items = (
  (kind: "ref", name: "document", value: document),
  (kind: "ref", name: "documents", value: documents, badges: ("Contextual",)),
  (
    kind: "ref",
    name: "asset",
    value: asset,
    intro: [
      See #link(<assets-concept>)[Assets] for the high-level asset model,
      default HTML rendering, caching, and #link(<asset-output>)[Output paths].
      Every asset type can be placed directly in content as an element and
      exposes `.url()` and `.read()` below, followed by the seven asset
      constructors.
    ],
  ),
  (kind: "ref", name: "raw-html", value: raw-html),
  (kind: "ref", name: "plain-text", value: plain-text),
  (
    kind: "value",
    name: "sys.twyla-version",
    value: sys.twyla-version,
    docs: [
      The version of Twyla currently compiling the site, exposed as a Typst
      `version` value. Use its presence in `sys` to detect whether a file is
      being compiled by Twyla or by plain Typst:

      ```example
      #if "twyla-version" in dictionary(sys) [
        Built with Twyla #sys.twyla-version
      ] else [
        Built with plain Typst
      ]
      ```
    ],
  ),
  (
    kind: "value",
    name: "sys.inputs.base_url",
    type: "str",
    docs: [
      The `--base-url` (or `TWYLA_BASE_URL`) value passed to Twyla with any
      trailing `/` removed, or `""` when no base URL is configured. Useful for
      building absolute URLs in feeds, Open Graph tags, or canonical links:

      ```example
      #let origin = sys.inputs.at("base_url", default: "")
      #context html.elem("meta", attrs: (
        property: "og:url",
        content: if origin != "" { document.url() } else { "https://example.com" + document.url() },
      ))
      ```
    ],
  ),
)

#let reference-pages = (
  (
    group: none,
    output: "/reference/index.html",
    href: "/reference/",
    title: "Overview",
    summary: "How Twyla compiles a site as a single Typst bundle.",
    children: (),
  ),
  (
    group: "Concepts",
    output: "/reference/documents/index.html",
    href: "/reference/documents/",
    title: "Documents & pages",
    summary: "Page metadata, inline documents, project routing, and redirects.",
    children: (
      (title: "Project layout & routing", anchor: "project-layout"),
      (title: "Redirects", anchor: "redirects"),
    ),
  ),
  (
    group: "Concepts",
    output: "/reference/assets/index.html",
    href: "/reference/assets/",
    title: "Assets",
    summary: "Content-addressed builds, asset types, caching, and output paths.",
    children: (
      (title: "Asset types at a glance", anchor: "assets-overview"),
      (title: "Output paths", anchor: "asset-output"),
    ),
  ),
  (
    group: "Concepts",
    output: "/reference/javascript/index.html",
    href: "/reference/javascript/",
    title: "JavaScript & TypeScript",
    summary: "Rolldown bundling, code splitting, asset queries, workers, and import.meta.",
    children: (
      (title: "Code splitting & chunks", anchor: "js-splitting"),
      (title: "Imports, queries & workers", anchor: "js-imports"),
      (title: "Environment & import.meta", anchor: "js-env"),
    ),
  ),
  (
    group: "Concepts",
    output: "/reference/templates/index.html",
    href: "/reference/templates/",
    title: "HTML & templates",
    summary: "Typst's html module, templates/lib.typ wrapping by kind, and remote themes.",
    children: (
      (title: "Templates & themes", anchor: "templates"),
    ),
  ),
  (
    group: "Concepts",
    output: "/reference/migrating/index.html",
    href: "/reference/migrating/",
    title: "Migrating an existing site",
    summary: "Diff-driven conversion from Zola or Hugo with twyla convert.",
    children: (
      (title: "Conversion gotchas", anchor: "migrating-gotchas"),
    ),
  ),
  (
    group: "API",
    output: "/reference/api/index.html",
    href: "/reference/api/",
    title: "Twyla API Extensions",
    summary: "Reflected reference for document, documents, asset.*, raw-html, plain-text, and sys.*.",
    api: true,
    children: (),
  ),
  (
    group: "CLI",
    output: "/reference/cli/index.html",
    href: "/reference/cli/",
    title: "Commands & flags",
    summary: "Global flags, environment variables, and serve, build, convert, and md2typ.",
    children: (
      (title: "Common flags & env vars", anchor: "cli-common"),
      (title: "twyla serve", anchor: "cli-serve", code: true),
      (title: "twyla build", anchor: "cli-build", code: true),
      (title: "twyla convert", anchor: "cli-convert", code: true),
      (title: "twyla md2typ", anchor: "cli-md2typ", code: true),
    ),
  ),
)

// Walk a reflected item for sidebar entries. When `deep` is true (on the API
// page itself), include nested methods and `asset.*` constructors; otherwise
// emit only the top-level symbol so other pages stay concise.
#let api-toc-entries(name, value, base-href: "", prefix: "", skip-members: (), display: none, receiver: "", deep: true) = {
  let anchor = item-anchor(name, prefix)
  let children = ()
  if deep {
    if type(value) == module {
      let shared = if name == "asset" {
        dictionary(describe(dictionary(value).values().first()).scope)
      } else { (:) }
      for (m-name, m) in shared {
        children += api-toc-entries(m-name, m, base-href: base-href, prefix: anchor, ..method-style(m-name, "asset.*."), deep: true)
      }
      for (member-name, member) in dictionary(value) {
        children += api-toc-entries(member-name, member, base-href: base-href, prefix: anchor, skip-members: shared.keys(), deep: true)
      }
    } else {
      let d = describe(value)
      if d == none { return () }
      if d.at("scope", default: none) != none {
        let method-recv = if receiver != "" { receiver + d.name + "." } else { d.name + "." }
        for (member-name, member) in dictionary(d.scope) {
          if member-name in skip-members { continue }
          children += api-toc-entries(member-name, member, base-href: base-href, prefix: anchor, ..method-style(member-name, method-recv), deep: true)
        }
      }
    }
  } else if type(value) != module and describe(value) == none {
    return ()
  }
  ((
    name: if display == none { name } else { display },
    href: base-href + "#" + anchor,
    code: true,
    children: children,
  ),)
}

#let render-toc-list(entries) = html.elem("ul", {
  for e in entries {
    html.elem("li", {
      html.a(
        href: e.href,
        ..if e.at("active", default: false) { (class: "toc-active") } else { (:) },
        if e.at("code", default: false) { html.elem("code", e.name) } else { e.name },
      )
      if e.children.len() > 0 { render-toc-list(e.children) }
    })
  }
})

// Persistent multi-page Reference sidebar. Highlights the current page and
// expands its in-page sections (or nested API items on `/reference/api/`).
#let reference-sidebar() = context {
  let current = document.output
  let is-overview = current == "/reference/index.html"
  html.div(class: "toc-title", html.a(
    href: "/reference/",
    ..if is-overview { (class: "toc-active") } else { (:) },
    "Reference",
  ))

  for group-name in ("Concepts", "API", "CLI") {
    let pages = reference-pages.filter(p => p.group == group-name)
    html.div(class: "toc-group", {
      html.div(class: "toc-group-title", group-name)
      if group-name == "API" {
        let api-page = pages.first()
        let on-api = current == api-page.output
        let base-href = if on-api { "" } else { api-page.href }
        let entries = reference-api-items.map(item => {
          let kind = item.at("kind", default: "ref")
          if kind == "value" {
            let anchor = item.at("anchor", default: item.name)
            ((name: item.name, href: base-href + "#" + anchor, code: true, children: ()),)
          } else {
            api-toc-entries(item.name, item.value, base-href: base-href, deep: on-api)
          }
        }).join()
        render-toc-list((
          (
            name: api-page.title,
            href: api-page.href,
            code: false,
            active: on-api,
            children: entries,
          ),
        ))
      } else {
        let entries = pages.map(p => {
          let active = current == p.output
          let children = if active {
            p.children.map(c => (
              name: c.title,
              href: "#" + c.anchor,
              code: c.at("code", default: false),
              children: (),
            ))
          } else { () }
          (
            name: p.title,
            href: p.href,
            code: false,
            active: active,
            children: children,
          )
        })
        render-toc-list(entries)
      }
    })
  }
}

// Section cards for the Reference landing page (`/reference/`).
#let reference-cards() = {
  let concept-pages = reference-pages.filter(p => p.group == "Concepts")
  html.elem("h2", "Concepts")
  html.div(class: "ref-cards", {
    for p in concept-pages {
      html.a(class: "ref-card", href: p.href, {
        html.div(class: "ref-card-title", p.title)
        html.div(class: "ref-card-summary", p.summary)
      })
    }
  })

  let ref-pages = reference-pages.filter(p => p.group in ("API", "CLI"))
  html.elem("h2", "API & CLI")
  html.div(class: "ref-cards", {
    html.a(
      class: "ref-card",
      href: "https://typst.app/docs/reference/",
      target: "_blank",
      rel: ("noopener", "external"),
      {
        html.div(class: "ref-card-title", "Typst API ↗")
        html.div(
          class: "ref-card-summary",
          "Typst's built-in standard library, scripting language, and html module on typst.app.",
        )
      },
    )
    for p in ref-pages {
      html.a(class: "ref-card", href: p.href, {
        html.div(class: "ref-card-title", p.title)
        html.div(class: "ref-card-summary", p.summary)
      })
    }
  })
}

// Previous / Next page links rendered at the bottom of every Reference page.
#let reference-pager() = context {
  let current = document.output
  let idx = reference-pages.position(p => p.output == current)
  if idx == none { return }
  let prev = if idx > 0 { reference-pages.at(idx - 1) } else { none }
  let next = if idx + 1 < reference-pages.len() { reference-pages.at(idx + 1) } else { none }
  html.elem("nav", attrs: (class: "ref-pager", "aria-label": "Reference pages"), {
    if prev != none {
      html.a(class: "ref-pager-link ref-pager-prev", href: prev.href, {
        html.span(class: "ref-pager-label", "← Previous")
        html.span(class: "ref-pager-title", prev.title)
      })
    } else {
      html.span()
    }
    if next != none {
      html.a(class: "ref-pager-link ref-pager-next", href: next.href, {
        html.span(class: "ref-pager-label", "Next →")
        html.span(class: "ref-pager-title", next.title)
      })
    }
  })
}
