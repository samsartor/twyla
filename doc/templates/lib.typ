// Theme entry point. Automatically loaded by twyla (`templates/lib.typ`) and
// exposed to pages as the global `template` module. Exports `template`, which
// wraps every page (adding the shared sidebar and pager on `kind: "reference"`).

#import "@preview/frame-it:2.0.0": *

#import "theme.typ": *
#import "components.typ": *
#import "cookbook.typ": *
#import "boxdraw.typ": boxdraw

#let note = frame("Note", blue)
#let horizontalrule = context { if target() == "html" { html.hr() } else { line(length: 100%) } }

// Content show rules shared by every page: callout quotes, the `tree` and
// `example` code fences, and the (always-dark) syntax theme for code blocks.
//
// TODO: code-block colors are baked in as inline `<span style="color:…">` by
// typst's HTML export (see typst-html html_span_filled), so they can't follow
// the light/dark toggle. We pin code panels to a dark theme for now; revisit
// once twyla ships its own CSS-class-based `raw` show rule.
#let content-rules(body) = {
  show quote.where(block: true): it => note(it.body)
  show raw.where(lang: "tree"): it => boxdraw(it.text)
  show raw.where(lang: "boxdraw"): it => boxdraw(it.text)
  show: frame-style(styles.hint)
  // `--test-examples`: compile-check each `example` block and highlight as typst.
  show raw.where(lang: "example"): twyla-examples.compile-example
  set raw(theme: "/templates/Dracula.tmTheme")
  body
}

// The page shell: `<html>` + head + header + `<main>` + footer. With a
// `sidebar`, `<main>` becomes a two-column [toc | article] grid.
#let page-shell(body, title: none, description: none, sidebar: none) = html.elem("html", attrs: (lang: "en"), {
  site-head(title: title, description: description)
  html.elem("body", {
    site-header
    html.elem("main", attrs: (class: "content" + if sidebar != none { " with-sidebar" } else { "" }), {
      if sidebar != none {
        html.elem("aside", attrs: (class: "toc"), sidebar)
      }
      html.elem("article", attrs: (class: "prose"), content-rules(body))
    })
    site-footer
    asset.js("/templates/copy.js")
  })
})

// Full-viewport shell for individual cookbook example pages: fixed header,
// narrow left sidebar, compact top description panel, and a lower-right editor
// workbench that fills the remaining viewport with no outer page scroll.
#let cookbook-app-shell(body, title: none, description: none, sidebar: none) = html.elem("html", attrs: (lang: "en"), {
  site-head(title: title, description: description)
  html.elem("body", attrs: (class: "cookbook-app-body"), {
    site-header
    html.elem("main", attrs: (class: "cookbook-app"), {
      html.elem("aside", attrs: (class: "toc cookbook-sidebar"), sidebar)
      html.elem("article", attrs: (class: "prose cookbook-main"), content-rules(body))
    })
  })
})

// Automatic template: wraps every page, adding the shared sidebar, heading
// source link, and pager on `kind: "reference"` pages, and the full-viewport
// workbench shell on individual `kind: "cookbook"` example pages.
#let template(body, kind: none, title: none, description: none, output: none, source: none, extra: (:)) = {
  if kind == "reference" {
    page-shell(
      title: title,
      description: description,
      sidebar: reference-sidebar(output),
      {
        show heading.where(level: 1): it => reference-page-heading(it, source: source)
        body
        reference-pager(output)
      },
    )
  } else if kind == "cookbook" {
    let cookbook-dir = extra.at("dir", default: none)
    if cookbook-dir != none {
      cookbook-app-shell(
        title: title,
        description: description,
        sidebar: cookbook-sidebar(output),
        {
          show heading.where(level: 1): it => cookbook-page-heading(
            it,
            source: source,
            cookbook-dir: cookbook-dir,
          )
          body
        },
      )
    } else {
      page-shell(
        title: title,
        description: description,
        sidebar: cookbook-sidebar(output),
        {
          show heading.where(level: 1): it => cookbook-page-heading(
            it,
            source: source,
            cookbook-dir: none,
          )
          body
        },
      )
    }
  } else {
    page-shell(title: title, description: description, body)
  }
}
