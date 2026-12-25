// test_site post template, invoked by `template(body, ..)` in
// `templates/lib.typ` when `kind == "post"`.
//
// Emits the full `<html>` document; the remainder of the file is the body.
// Metadata comes from `#set document(..)` (twyla's overloaded element) and is
// passed directly as named arguments to `template(body, ..)`.

#import "helpers.typ": (
  base-url,
  format-date,
  text-of,
  apply-base-rules,
)

#let page-template(body, title: none, date: none, description: none, draft: false, ..) = apply-base-rules({
  html.elem("html", attrs: (lang: "en"), {
    html.elem("head", {
      html.elem("meta", attrs: (charset: "utf-8"))
      html.elem("title", title)
      if description != none {
        html.elem("meta", attrs: (name: "description", content: text-of(description)))
      }
      html.elem("link", attrs: (rel: "stylesheet", href: base-url + "/style.css"))
    })
    html.elem("body", {
      html.elem("header", html.a(href: base-url + "/", [home]))
      html.elem("article", {
        html.h1(title)
        if date != none {
          html.elem("time", attrs: (datetime: format-date(date)), format-date(date))
        }
        if draft {
          html.div(class: "draft-banner", [This page is a draft.])
        }
        body
      })
    })
  })
})
