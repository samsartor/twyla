// test_site post template, re-exported as `post-template` from
// `templates/lib.typ` so pages with `kind: "post"` are wrapped automatically.
//
// Emits the full `<html>` document; the remainder of the file is the body.
// Metadata comes from `#set document(..)` (twyla's overloaded element) — the
// template reads it back contextually, and twyla harvests the same fields into
// `documents()`.

#import "helpers.typ": (
  base-url,
  format-date,
  text-of,
  apply-base-rules,
)

#let page-template(body) = apply-base-rules(context {
  let title = document.title
  let date = document.date
  let description = document.description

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
        if document.draft {
          html.div(class: "draft-banner", [This page is a draft.])
        }
        body
      })
    })
  })
})
