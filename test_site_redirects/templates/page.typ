// A custom template that opts into redirects with one line.
#let page-template(body) = context html.html({
  html.head({
    html.meta(charset: "utf-8")
    html.title(plain-text(document.title))
    redirect-head()
  })
  html.body({
    html.h1(document.title)
    body
  })
})
