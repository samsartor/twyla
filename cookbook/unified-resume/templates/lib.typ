// Shared portfolio template and reusable components for Mina Kowalski's site.

#let date-range(e) = {
  let start = e.at("start", default: none)
  let end = e.at("end", default: none)
  if start == none { return none }
  let tail = if end == none { "Present" } else { end }
  start + " – " + tail
}

#let project-card(item) = {
  let inner = {
    html.div(class: "card__head", {
      html.span(class: "card__title", item.title)
      if "hint" in item {
        html.span(class: "card__hint", item.hint)
      }
    })
    html.p(class: "card__text", item.text)
    let range = date-range(item)
    if range != none {
      html.div(class: "card__meta", range)
    }
  }
  if "url" in item {
    html.a(class: "card", href: item.url, inner)
  } else {
    html.div(class: "card", inner)
  }
}

#let experience-row(item) = html.div(class: "role", {
  html.div(class: "role__head", {
    html.div({
      html.strong(class: "role__title", item.title)
      [ ]
      html.span(class: "role__org")[— #item.employer]
    })
    html.span(class: "role__meta")[#date-range(item) · #item.where]
  })
  html.p(class: "role__text", item.text)
})

#let template(body, title: none, description: none) = {
  let page-title = if title != none { plain-text(title) } else { "Portfolio" }
  html.html(lang: "en", {
    html.head({
      html.meta(charset: "utf-8")
      html.meta(name: "viewport", content: "width=device-width, initial-scale=1")
      if description != none {
        html.meta(name: "description", content: plain-text(description).trim())
      }
      html.title(page-title)
      context html.link(rel: "stylesheet", href: asset.sass("/sass/main.sass").url())
    })
    html.body({
      html.main(class: "page", body)
      html.footer(class: "footer")[
        Built from one Typst dataset with Twyla so the web portfolio, PDF resume, and CV stay in sync.
      ]
    })
  })
}
