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
#let reference-page-heading(it, source: none) = {
  let id-attr = if it.has("label") { (id: str(it.label)) } else { (:) }
  html.div(class: "page-head", ..id-attr, {
    html.h1(it.body)
    if source != none {
      html.elem(
        "a",
        attrs: (
          class: "page-source-link",
          href: github-source-base + source,
          target: "_blank",
          rel: "noopener external",
          title: "View Typst source on GitHub (doc" + source + ")",
          "aria-label": "View Typst source on GitHub",
        ),
        source-icon-svg,
      )
    }
  })
}

#let item-anchor(name, prefix) = if prefix == "" { name } else { prefix + "-" + name }

// API item heading with stable `id`, Typst `<label>`, and optional kind badges
// (`Element`, `Contextual`, `Module`, `Value`). Emits a real Typst `heading`
// (styled via a local show rule) so the sidebar TOC discovers API items via
// `query(heading.within(document.location(..)))` like any other page.
#let ref-heading(name, anchor, depth, badges: ()) = {
  show heading: it => html.elem(
    "h" + str(calc.min(it.level, 6)),
    attrs: (id: anchor, class: "ref-item"),
    {
      it.body
      if badges.len() > 0 {
        html.span(class: "ref-badges", badges.map(flag-pill).join())
      }
    },
  )
  [#heading(level: depth, raw(name))#label(anchor)]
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
// Discovers every `kind: "reference"` page from `documents()` (ordered by
// `extra.order`) and introspects in-page and cross-page headings via
// `document.location(..)` for the sidebar TOC, landing cards, and pager.

#let reference-pages() = (
  documents()
    .filter(d => d.kind == "reference")
    .sorted(key: d => d.extra.at("order", default: 999))
)

#let render-toc-list(entries) = html.elem("ul", {
  for e in entries {
    html.elem("li", {
      if "location" in e {
        link(e.location, e.name)
      } else {
        html.a(
          href: e.href,
          ..if e.at("active", default: false) { (class: "toc-active") } else { (:) },
          e.name,
        )
      }
      if e.children.len() > 0 { render-toc-list(e.children) }
    })
  }
})

#let heading-entry(h, base-href: "") = {
  if h.has("label") {
    (name: h.body, href: base-href + "#" + str(h.label), children: ())
  } else {
    (name: h.body, location: h.location(), children: ())
  }
}

// Fold a flat sequence of headings into a nested TOC tree by heading level.
#let nest-headings(headings, min-level: 2, base-href: "") = {
  let entries = ()
  let i = 0
  while i < headings.len() {
    let h = headings.at(i)
    if h.level < min-level { break }
    i += 1
    let sub = ()
    while i < headings.len() and headings.at(i).level > h.level {
      sub.push(headings.at(i))
      i += 1
    }
    let entry = heading-entry(h, base-href: base-href)
    entry.children = nest-headings(sub, min-level: h.level + 1, base-href: base-href)
    entries.push(entry)
  }
  entries
}

// Headings within a single bundle page (`loc` from `document.location(..)`).
// When `deep` is true, nests all `level >= 2` headings; otherwise returns flat
// level-2 sections.
#let page-sections(loc, base-href: "", deep: false) = {
  if loc == none { return () }
  let sel = if deep { selector(heading) } else { heading.where(level: 2) }
  let hs = query(sel.within(loc)).filter(h => h.level >= 2)
  nest-headings(hs, base-href: base-href)
}

// Persistent multi-page Reference sidebar. Highlights the current page and
// expands its in-page sections (or nested API items on `/reference/api/`).
#let reference-sidebar(current) = context {
  let all-pages = reference-pages()
  let is-overview = current == "/reference/index.html"
  html.div(class: "toc-title", html.a(
    href: "/reference/",
    ..if is-overview { (class: "toc-active") } else { (:) },
    "Reference",
  ))

  for group-name in ("Concepts", "API", "CLI") {
    let pages = all-pages.filter(p => p.extra.at("group", default: none) == group-name)
    html.div(class: "toc-group", {
      html.div(class: "toc-group-title", group-name)
      let is-api = group-name == "API"
      let entries = pages.map(p => {
        let active = current == p.output
        let children = if active {
          page-sections(document.location(), deep: is-api)
        } else if is-api {
          page-sections(document.location(p), base-href: p.url)
        } else {
          ()
        }
        (
          name: p.title,
          href: p.url,
          active: active,
          children: children,
        )
      })
      render-toc-list(entries)
    })
  }
}

// Section cards for the Reference landing page (`/reference/`).
#let reference-cards() = context {
  let all-pages = reference-pages()
  let concept-pages = all-pages.filter(p => p.extra.at("group", default: none) == "Concepts")
  html.elem("h2", "Concepts")
  html.div(class: "ref-cards", {
    for p in concept-pages {
      html.a(class: "ref-card", href: p.url, {
        html.div(class: "ref-card-title", p.title)
        html.div(class: "ref-card-summary", p.description)
      })
    }
  })

  let ref-pages = all-pages.filter(p => p.extra.at("group", default: none) in ("API", "CLI"))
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
      html.a(class: "ref-card", href: p.url, {
        html.div(class: "ref-card-title", p.title)
        html.div(class: "ref-card-summary", p.description)
      })
    }
  })
}

// Previous / Next page links rendered at the bottom of every Reference page.
#let reference-pager(current) = context {
  let all-pages = reference-pages()
  let idx = all-pages.position(p => p.output == current)
  if idx == none { return }
  let prev = if idx > 0 { all-pages.at(idx - 1) } else { none }
  let next = if idx + 1 < all-pages.len() { all-pages.at(idx + 1) } else { none }
  html.elem("nav", attrs: (class: "ref-pager", "aria-label": "Reference pages"), {
    if prev != none {
      html.a(class: "ref-pager-link ref-pager-prev", href: prev.url, {
        html.span(class: "ref-pager-label", "← Previous")
        html.span(class: "ref-pager-title", prev.extra.at("nav-title", default: prev.title))
      })
    } else {
      html.span()
    }
    if next != none {
      html.a(class: "ref-pager-link ref-pager-next", href: next.url, {
        html.span(class: "ref-pager-label", "Next →")
        html.span(class: "ref-pager-title", next.extra.at("nav-title", default: next.title))
      })
    }
  })
}
