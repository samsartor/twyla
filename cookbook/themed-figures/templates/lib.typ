// Site template for Alder Creek Acoustics Lab.
// Pairs `themed-img` dual-theme Typst PNGs with a working Light/Dark toggle.

#import "themed.typ": themed-img, theme-palette
#import "figures.typ": resonance-curve, cavity-probe

/// Render a numbered lab figure frame with a crisp caption.
#let lab-figure(number, caption, body) = html.figure(class: "lab-figure", {
  html.div(class: "figure-stage", body)
  html.figcaption({
    html.strong[Fig. #number.]
    " "
    caption
  })
})

#let template(body, title: none, description: none) = html.html(lang: "en", {
  html.head({
    html.meta(charset: "utf-8")
    html.meta(name: "viewport", content: "width=device-width, initial-scale=1")
    html.title(if title != none { [#plain-text(title) — Alder Creek Acoustics Lab] } else { "Alder Creek Acoustics Lab" })
    if description != none {
      html.meta(name: "description", content: plain-text(description))
    }
    context html.link(rel: "stylesheet", href: asset.sass("/sass/main.sass").url())
  })
  html.body({
    html.header(class: "lab-header", {
      html.div(class: "lab-brand", {
        html.span(class: "lab-code")[AC-042]
        html.span(class: "lab-name")[Alder Creek Acoustics Lab]
      })
      html.elem(
        "button",
        attrs: (
          id: "theme-toggle",
          class: "theme-toggle",
          type: "button",
          "aria-label": "Switch between light and dark theme",
        ),
        [☾ Dark Mode],
      )
    })
    html.main(class: "lab-note", body)
    html.footer(class: "lab-footer")[
      Alder Creek Acoustics Lab · Fictional Technical Memorandum · Diagrams compiled per theme by Twyla
    ]
    asset.js("/script/theme.ts")
  })
})
