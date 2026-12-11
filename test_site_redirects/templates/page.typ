// A custom template whose `<head>` carries the client-side redirect tags the
// `redirect-refresh` / `redirect-canonical` lints ask for. Twyla adds none of
// these itself.
#let page-template(body) = context html.html({
  html.head({
    html.meta(charset: "utf-8")
    html.title(plain-text(document.title))
    if document.redirect != none {
      html.meta(http-equiv: "refresh", content: "0; url=" + document.redirect)
      html.link(rel: "canonical", href: document.redirect)
      html.meta(name: "robots", content: "noindex")
    }
  })
  html.body({
    html.h1(document.title)
    body
  })
})
