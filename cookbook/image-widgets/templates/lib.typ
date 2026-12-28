// Image Widgets template: before/after comparison slider + snap-scroll carousel.

#import "art.typ": lantern, harbor-chart, astrolabe

/// Accessible interactive before/after comparison slider.
/// Accepts any image content (including `asset.typst`, `asset.image`, or `#image`).
#let compare(
  left,
  right,
  left-label: "Before",
  right-label: "After",
  caption: none,
) = html.elem("figure", attrs: (class: "imgcmp"), {
  html.elem(
    "div",
    attrs: (
      class: "imgcmp-stage",
      style: "--x: 50%",
      role: "slider",
      tabindex: "0",
      "aria-label": "Compare " + left-label + " and " + right-label,
      "aria-valuemin": "0",
      "aria-valuemax": "100",
      "aria-valuenow": "50",
    ),
    {
      html.div(class: "imgcmp-layer imgcmp-after", right)
      html.div(class: "imgcmp-layer imgcmp-before", left)
      html.span(class: "imgcmp-badge is-left", left-label)
      html.span(class: "imgcmp-badge is-right", right-label)
      html.elem("div", attrs: (class: "imgcmp-divider", "aria-hidden": "true"), {
        html.span(class: "imgcmp-handle", "◂ ▸")
      })
    },
  )
  if caption != none {
    html.elem("figcaption", attrs: (class: "imgcmp-caption"), caption)
  }
})

/// Smooth snap-scroll carousel. Composes with plain figures or `#compare(..)`.
#let carousel(..slides) = {
  let items = slides.pos()
  let count = items.len()

  html.elem("div", attrs: (class: "carousel", role: "region", "aria-roledescription": "carousel"), {
    html.div(class: "carousel-viewport", {
      html.div(class: "carousel-track", {
        for (idx, item) in items.enumerate() {
          html.elem(
            "div",
            attrs: (class: "carousel-slide", "data-index": str(idx)),
            item,
          )
        }
      })
    })
    html.div(class: "carousel-bar", {
      html.elem("button", attrs: (class: "carousel-btn carousel-prev", type: "button", "aria-label": "Previous item"), [‹ Prev])
      html.div(class: "carousel-dots", {
        for idx in range(count) {
          html.elem("button", attrs: (
            class: if idx == 0 { "carousel-dot is-active" } else { "carousel-dot" },
            type: "button",
            "data-slide": str(idx),
            "aria-label": "Go to slide " + str(idx + 1),
            "aria-pressed": if idx == 0 { "true" } else { "false" },
          ), [])
        }
      })
      html.span(class: "carousel-status", "1 / " + str(count))
      html.elem("button", attrs: (class: "carousel-btn carousel-next", type: "button", "aria-label": "Next item"), [Next ›])
    })
  })
}

#let template(body, title: none, description: none) = {
  let page-title = if title != none { plain-text(title) } else { "Image Widgets" }

  html.html(lang: "en", {
    html.head({
      html.meta(charset: "utf-8")
      html.meta(name: "viewport", content: "width=device-width, initial-scale=1")
      html.title(page-title)
      if description != none {
        html.meta(name: "description", content: plain-text(description))
      }
      context html.link(rel: "stylesheet", href: asset.sass("/sass/main.sass").url())
    })
    html.body({
      html.elem("main", attrs: (class: "gallery"), body)
      asset.js("/script/widgets.ts")
    })
  })
}
