// Observatory dashboard template for Twyla.

/// Static build-time KPI summary card rendered in HTML before any JS loads.
#let kpi-card(label, value, detail) = html.div(class: "kpi-card", {
  html.span(class: "kpi-label", label)
  html.strong(class: "kpi-value", value)
  html.span(class: "kpi-detail", detail)
})

#let template(body, title: none, description: none) = {
  let page-title = if title != none { plain-text(title) } else { "Interactive Charts" }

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
      html.elem("main", attrs: (class: "dashboard"), body)
    })
  })
}
