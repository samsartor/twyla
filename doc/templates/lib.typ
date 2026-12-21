// Theme entry point. Automatically loaded by twyla (`templates/lib.typ`) and
// exposed to pages as the global `template` module. Exports `root-template`,
// `page-template`, and `reference-template` (for `kind: "reference"` pages).

#import "@preview/frame-it:2.0.0": *

#import "theme.typ": *
#import "components.typ": *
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
#let page-shell(body, sidebar: none) = html.elem("html", attrs: (lang: "en"), {
  site-head
  html.elem("body", {
    site-header
    html.elem("main", attrs: (class: "content" + if sidebar != none { " with-sidebar" } else { "" }), {
      if sidebar != none {
        html.elem("aside", attrs: (class: "toc"), sidebar)
      }
      html.elem("article", attrs: (class: "prose"), content-rules(body))
    })
    site-footer
  })
})

// Automatic templates: `root-template` wraps `content/main.typ`,
// `page-template` wraps ordinary leaf pages, and `reference-template` wraps
// every `kind: "reference"` page with the shared sidebar and pager.
#let root-template(body) = page-shell(body)
#let page-template(body) = page-shell(body)
#let reference-template(body) = page-shell(
  sidebar: reference-sidebar(),
  {
    show heading.where(level: 1): reference-page-heading
    body
    reference-pager()
  },
)
