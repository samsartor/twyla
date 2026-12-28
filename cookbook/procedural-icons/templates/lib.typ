// Site template for Kestrel Compass Works.
// Compiles a bold procedural SVG favicon via `asset.typst` and re-exports
// emblem helpers for pages to use with `#import template: ...`.

#import "emblem.typ": compass-icon, brass-grad, vermilion-grad, cobalt-grad

// Standalone Typst document compiled once to `/favicon.svg`.
// High-contrast gold/teal star inside a dark rounded badge reads crisply at 16x16.
#let favicon-doc = [
  #set page(width: auto, height: auto, fill: none, margin: 0mm)
  #box(
    fill: rgb("#131d26"),
    stroke: 0.8mm + rgb("#e8b95c"),
    radius: 3.4mm,
    inset: 1.5mm,
    compass-icon(
      angle: 0deg,
      arms: 4,
      accent: gradient.linear(rgb("#f6c95b"), rgb("#2ec4b6"), angle: 45deg),
      ink: rgb("#f5f1e8"),
      size: 13mm,
      weight: 1.35,
    ),
  )
]

/// Render a specimen card wrapping a procedural emblem in `html.frame`.
#let icon-badge(icon, label, meta: none) = html.div(class: "specimen-card", {
  html.div(class: "specimen-glyph", html.frame(icon))
  html.div(class: "specimen-label", label)
  if meta != none {
    html.div(class: "specimen-meta", meta)
  }
})

/// Display the generated `/favicon.svg` at three real-world UI sizes.
#let favicon-showcase() = context {
  let href = asset.typst(favicon-doc, format: "svg", output: "/favicon.svg").url()
  html.div(class: "favicon-panel", {
    html.div(class: "favicon-sizes", {
      for (px, label) in ((64, "64px"), (32, "32px"), (16, "16px tab")) {
        html.div(class: "favicon-sample", {
          html.img(src: href, alt: "Kestrel Compass Works favicon", width: px, height: px)
          html.span(label)
        })
      }
    })
    html.div(class: "favicon-copy", {
      html.strong[Live Tab Icon: `/favicon.svg`]
      html.p[
        Compiled at build time by `asset.typst(..., format: "svg", output: "/favicon.svg")`
        from the same `compass-icon` function above. Look at this preview tab's icon:
        you are seeing this exact procedural SVG.
      ]
    })
  })
}

#let template(body, title: none, description: none) = html.html(lang: "en", {
  html.head({
    html.meta(charset: "utf-8")
    html.meta(name: "viewport", content: "width=device-width, initial-scale=1")
    html.title(if title != none { plain-text(title) } else { "Kestrel Compass Works" })
    if description != none {
      html.meta(name: "description", content: plain-text(description))
    }
    context html.link(
      rel: "icon",
      type: "image/svg+xml",
      href: asset.typst(favicon-doc, format: "svg", output: "/favicon.svg").url(),
    )
    context html.link(rel: "stylesheet", href: asset.sass("/sass/main.sass").url())
  })
  html.body({
    html.header(class: "studio-header", {
      html.div(class: "brand-mark", html.frame(compass-icon(
        arms: 8,
        accent: brass-grad,
        size: 1.05cm,
      )))
      html.div(class: "brand-text", {
        html.div(class: "brand-name")[Kestrel Compass Works]
        html.div(class: "brand-tag")[Fictional Cartography & Brass-Instrument Studio · Est. 1894]
      })
    })
    html.main(class: "studio-main", body)
    html.footer(class: "studio-footer")[
      Kestrel Compass Works · Port Alder, Fictional Isles · Drawn procedurally with CeTZ
    ]
  })
})
