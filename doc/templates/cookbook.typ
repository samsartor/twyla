// Cookbook workbench, sidebar, cards, and pager for `/cookbook/...`.
//
// Each cookbook page lives under `doc/content/cookbook/<slug>.typ` with
// `kind: "cookbook"` and points `#cookbook-example("../cookbook/<slug>")` at
// the matching standalone project under `/cookbook/<slug>/`.

#let cookbook-github-base = "https://github.com/samsartor/twyla/tree/main/"
#let doc-github-base = "https://github.com/samsartor/twyla/blob/main/doc"

#let _source-icon-svg = raw-html(
  "<svg class=\"page-source-icon\" viewBox=\"0 0 16 16\" width=\"16\" height=\"16\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\" stroke-linecap=\"round\" stroke-linejoin=\"round\" aria-hidden=\"true\"><path d=\"M5.5 4.5 2 8l3.5 3.5\"/><path d=\"M10.5 4.5 14 8l-3.5 3.5\"/><path d=\"M9 3 7 13\"/></svg>"
)

#let _eyeball-icon-svg = raw-html(
  "<svg class=\"cookbook-tab-eye\" viewBox=\"0 0 24 24\" width=\"15\" height=\"15\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" aria-hidden=\"true\"><path d=\"M2.062 12.348a1 1 0 0 1 0-.696 10.75 10.75 0 0 1 19.876 0 1 1 0 0 1 0 .696 10.75 10.75 0 0 1-19.876 0\"/><circle cx=\"12\" cy=\"12\" r=\"3\"/></svg>"
)

#let _lang-for(path) = {
  if path.ends-with(".typ") { "typ" }
  else if path.ends-with(".sass") { "sass" }
  else if path.ends-with(".scss") { "scss" }
  else if path.ends-with(".css") { "css" }
  else if path.ends-with(".ts") { "ts" }
  else if path.ends-with(".tsx") { "tsx" }
  else if path.ends-with(".js") { "js" }
  else if path.ends-with(".jsx") { "jsx" }
  else if path.ends-with(".html") { "html" }
  else if path.ends-with(".json") { "json" }
  else if path.ends-with(".xml") or path.ends-with(".svg") { "xml" }
  else if path.ends-with(".bib") { "bib" }
  else if path.ends-with(".csv") { "csv" }
  else { none }
}

// Default display ordering for source tabs: primary content first, then
// templates, data/resume, scripts, stylesheets, and everything else.
#let _file-sort-key(path) = {
  if path == "content/main.typ" { (0, path) }
  else if path.starts-with("content/") { (1, path) }
  else if path == "templates/lib.typ" { (2, path) }
  else if path.starts-with("templates/") { (3, path) }
  else if path.starts-with("resume/") { (4, path) }
  else if path.starts-with("data/") or path.ends-with(".bib") { (5, path) }
  else if path.starts-with("script/") { (6, path) }
  else if path.starts-with("sass/") { (7, path) }
  else { (8, path) }
}

#let cookbook-pages() = (
  documents()
    .filter(d => d.kind == "cookbook" and d.extra.at("group", default: none) != none)
    .sorted(key: d => d.extra.at("order", default: 999))
)

#let cookbook-page-heading(it, source: none, cookbook-dir: none) = {
  let id-attr = if it.has("label") { (id: str(it.label)) } else { (:) }
  let link-href = if cookbook-dir != none {
    cookbook-github-base + cookbook-dir.trim("/")
  } else if source != none {
    doc-github-base + source
  } else {
    none
  }
  let link-title = if cookbook-dir != none {
    "Browse " + cookbook-dir + " on GitHub"
  } else if source != none {
    "View Typst source on GitHub (doc" + source + ")"
  } else {
    ""
  }
  html.div(class: "page-head", ..id-attr, {
    html.h1(it.body)
    if link-href != none {
      html.elem(
        "a",
        attrs: (
          class: "page-source-link",
          href: link-href,
          target: "_blank",
          rel: "noopener external",
          title: link-title,
          "aria-label": link-title,
        ),
        _source-icon-svg,
      )
    }
  })
}

#let cookbook-sidebar(current) = context {
  let all-pages = cookbook-pages()
  let is-overview = current == "cookbook/index.html" or current == "/cookbook/index.html"
  html.div(class: "toc-title", html.a(
    href: "/cookbook/",
    ..if is-overview { (class: "toc-active") } else { (:) },
    "Cookbook",
  ))

  for group-name in ("Graphics", "Publishing", "Academic", "Interactive") {
    let pages = all-pages.filter(p => p.extra.at("group", default: none) == group-name)
    if pages.len() == 0 { continue }
    html.div(class: "toc-group", {
      html.div(class: "toc-group-title", group-name)
      html.elem("ul", {
        for p in pages {
          let active = current == p.output
          html.elem("li", html.a(
            href: p.url,
            ..if active { (class: "toc-active") } else { (:) },
            p.title,
          ))
        }
      })
    })
  }
}

#let cookbook-cards() = context {
  let all-pages = cookbook-pages()
  for group-name in ("Graphics", "Publishing", "Academic", "Interactive") {
    let pages = all-pages.filter(p => p.extra.at("group", default: none) == group-name)
    if pages.len() == 0 { continue }
    html.elem("h2", group-name)
    html.div(class: "ref-cards", {
      for p in pages {
        html.a(class: "ref-card", href: p.url, {
          html.div(class: "ref-card-title", p.title)
          html.div(class: "ref-card-summary", p.description)
        })
      }
    })
  }
}

/// Lead block at the top of a cookbook page: concise summary and inspiration link.
#let cookbook-intro(summary, inspired-by: none) = html.div(class: "cookbook-intro", {
  html.p(class: "cookbook-summary", summary)
  if inspired-by != none {
    html.p(class: "cookbook-inspiration", {
      html.span(class: "cookbook-inspiration-label", "Inspired by: ")
      inspired-by
    })
  }
})

/// Interactive tabbed cookbook workbench: left-aligned source file tabs plus a
/// right-aligned Preview tab (open by default). When the compiled example defines
/// a `<link rel="icon">`, the Preview tab uses that actual favicon; otherwise it
/// displays the default eyeball icon.
#let cookbook-example(
  dir,
  files: auto,
  entry: "index.html",
  height: auto,
  title: "Example",
) = context {
  let ex = twyla-examples.dir(dir, entry: entry)
  let text-paths = ex.files.keys().filter(k => type(ex.files.at(k)) == str)
  let ordered-paths = if files == auto {
    text-paths.sorted(key: _file-sort-key)
  } else {
    let explicit = files.filter(k => k in text-paths)
    let rest = text-paths.filter(k => k not in explicit).sorted(key: _file-sort-key)
    explicit + rest
  }

  let preview-icon = if ex.favicon != none {
    html.img(
      class: "cookbook-tab-favicon",
      src: ex.favicon,
      alt: "",
      width: 16,
      height: 16,
    )
  } else {
    _eyeball-icon-svg
  }

  html.elem("div", attrs: (class: "cookbook-workbench", "data-cookbook-tabs": ""), {
    html.elem("div", attrs: (class: "cookbook-tabs", role: "tablist", "aria-label": title + " files and preview"), {
      html.div(class: "cookbook-tabs-files", {
        for path in ordered-paths {
          html.elem(
            "button",
            attrs: (
              type: "button",
              class: "cookbook-tab",
              role: "tab",
              "aria-selected": "false",
              "data-tab": path,
            ),
            path,
          )
        }
      })
      html.elem(
        "button",
        attrs: (
          type: "button",
          class: "cookbook-tab cookbook-tab-preview is-active",
          role: "tab",
          "aria-selected": "true",
          "data-tab": "__preview__",
        ),
        {
          preview-icon
          html.span("Preview")
        },
      )
    })

    html.div(class: "cookbook-panels", {
      html.elem(
        "div",
        attrs: (
          class: "cookbook-panel cookbook-panel-preview is-active",
          role: "tabpanel",
          "data-panel": "__preview__",
        ),
        {
          html.div(
            class: "cookbook-browser",
            ..if height != auto { (style: "height: " + height + "; min-height: " + height + ";") } else { (:) },
            html.iframe(
              src: ex.url,
              title: title + " preview",
            ),
          )
          html.div(class: "cookbook-preview-bar", {
            html.span(class: "cookbook-preview-path", dir.trim("../", at: start, repeat: false))
            html.a(
              class: "cookbook-open-link",
              href: ex.url,
              target: "_blank",
              rel: "noopener",
              "Open standalone ↗",
            )
          })
        },
      )

      for path in ordered-paths {
        let text = ex.files.at(path)
        html.elem(
          "div",
          attrs: (
            class: "cookbook-panel cookbook-panel-code",
            role: "tabpanel",
            hidden: "",
            "data-panel": path,
          ),
          raw(text, block: true, lang: _lang-for(path)),
        )
      }
    })
  })
  asset.js("/templates/cookbook.js")
}
