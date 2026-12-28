// Slide deck template for Twyla.
// Automatically loaded as the global `template` module; `template(body, ..)`
// wraps every page in `content/` without needing `#show: template`.

#let frame = state("frame", 1)

/// Emits one or more `.slide` frames. Pass `n > 1` with a function `i => [..]`
/// to build incremental step-reveal frames; `frame` tracks the active step.
#let slide(body, n: 1) = for i in range(1, n + 1) {
  frame.update(i)
  html.div(
    class: "slide",
    if type(body) == content { body } else { body(i) },
  )
}

/// Even-column grid for comparing text, equations, and diagrams side by side.
#let side-by-side(..args) = html.div(
  class: "side-by-side",
  style: "grid-template-columns: repeat(" + str(args.pos().len()) + ", minmax(0, 1fr))",
  for item in args.pos() {
    html.div(class: "side-col", item)
  },
)

/// Full-slide centered section divider.
#let section(body) = html.div(
  class: "section-divider",
  html.div(class: "section-inner", body),
)

/// Muted footer note pinned to the bottom edge of a slide.
#let postscript(body) = html.div(class: "postscript", body)

#let template(body, title: none, description: none) = {
  let page-title = if title != none { plain-text(title) } else { "Slide Deck" }

  html.html(lang: "en", {
    html.head({
      html.meta(charset: "utf-8")
      html.meta(name: "viewport", content: "width=device-width, initial-scale=1")
      html.title(page-title)
      if description != none {
        html.meta(name: "description", content: plain-text(description))
      }
      context html.link(rel: "stylesheet", href: asset.sass("/sass/slides.sass").url())
    })
    html.body({
      html.div(class: "deck", {
        html.div(class: "deck-stage", {
          show math.equation.where(block: true): it => context {
            if target() == "html" {
              html.div(class: "math-block", html.frame(it))
            } else {
              it
            }
          }
          body
        })
        html.div(class: "deck-progress", html.div(class: "deck-progress-fill"))
        html.div(class: "deck-hud", {
          html.elem("button", attrs: (class: "deck-btn deck-prev", type: "button", "aria-label": "Previous slide"), [‹])
          html.span(class: "deck-counter", "1 / 1")
          html.elem("button", attrs: (class: "deck-btn deck-next", type: "button", "aria-label": "Next slide"), [›])
          html.elem("button", attrs: (class: "deck-btn deck-fullscreen", type: "button", "aria-label": "Toggle fullscreen", title: "Fullscreen (F)"), [⛶])
        })
      })
      asset.js("/script/slides.ts")
    })
  })
}
