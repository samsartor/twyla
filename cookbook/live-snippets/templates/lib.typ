// Site template for Typesetters' Scratchpad.
// Exports `#callout` and `#specimen` — a side-by-side card that displays
// syntax-highlighted Typst source on the left and evaluates it live on the right.

/// Styled callout component exposed to both pages and evaluated snippets.
#let callout(title, body, tone: "info") = html.aside(class: "callout callout-" + tone, {
  html.div(class: "callout-title", title)
  html.div(class: "callout-body", body)
})

/// Render a two-column live workbench card for a Typst `raw` snippet.
/// Passes `callout` and the snippet's own `source` text into `eval`'s scope.
#let specimen(code, title: none) = {
  let src = code.text
  html.section(class: "specimen", {
    if title != none {
      html.div(class: "specimen-head", {
        html.span(class: "specimen-title", title)
        html.span(class: "specimen-tag", "eval(mode: \"markup\")")
      })
    }
    html.div(class: "specimen-grid", {
      html.div(class: "pane pane-source", {
        html.div(class: "pane-label")[Typst Source]
        html.div(class: "code-wrap", raw(src, block: true, lang: "typ"))
      })
      html.div(class: "pane pane-result", {
        html.div(class: "pane-label")[Live Output]
        html.div(
          class: "result-body",
          eval(src, mode: "markup", scope: (callout: callout, source: src)),
        )
      })
    })
  })
}

#let template(body, title: none, description: none) = html.html(lang: "en", {
  html.head({
    html.meta(charset: "utf-8")
    html.meta(name: "viewport", content: "width=device-width, initial-scale=1")
    html.title(if title != none { plain-text(title) } else { "Typesetters' Scratchpad" })
    if description != none {
      html.meta(name: "description", content: plain-text(description))
    }
    context html.link(rel: "stylesheet", href: asset.sass("/sass/main.sass").url())
  })
  html.body({
    html.header(class: "pad-header", {
      html.div(class: "pad-title")[Typesetters' Scratchpad]
      html.div(class: "pad-sub")[Live `eval()` Specimens · Source & Output from One String]
    })
    html.main(class: "pad-main", body)
    html.footer(class: "pad-footer")[
      Typesetters' Scratchpad · Fictional Typography Workbench · Powered by Typst `eval()`
    ]
  })
})
