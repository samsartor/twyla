// Shared template, tag helpers, and Atom/RSS syndication for The Brass Kettle.

#let fmt-date(d) = d.display("[month repr:short] [day padding:none], [year]")

#let blog-posts() = {
  documents()
    .filter(d => d.kind == "post" and not d.draft and d.date != none)
    .sorted(key: d => d.date)
    .rev()
}

#let all-tags() = {
  let tags = ()
  for post in blog-posts() {
    if type(post.extra) == dictionary {
      for t in post.extra.at("tags", default: ()) {
        tags.push(t)
      }
    }
  }
  tags.dedup().sorted()
}

#let tag-url(tag) = {
  let u = document.url("/tags/" + tag + "/index.html")
  if u != none { u } else { "/tags/" + tag + "/" }
}

#let tag-pill(tag) = context html.a(class: "tag", href: tag-url(tag))[\##tag]

#let post-card(post) = html.article(class: "post-card", {
  html.div(class: "post-card__meta", {
    if post.date != none {
      html.time(datetime: post.date, fmt-date(post.date))
    }
    let tags = if type(post.extra) == dictionary { post.extra.at("tags", default: ()) } else { () }
    if tags.len() > 0 {
      html.div(class: "tags", for t in tags { tag-pill(t) })
    }
  })
  html.h2(class: "post-card__title", html.a(href: post.url, post.title))
  if post.description != none {
    html.p(class: "post-card__desc", post.description)
  }
})

#let site-feed(format: "atom") = {
  let entries = blog-posts().map(d => (
    ..d,
    categories: if type(d.extra) == dictionary { d.extra.at("tags", default: ()) } else { () },
  ))
  asset.feed(
    entries,
    title: "The Brass Kettle",
    description: "Baking and woodworking notes from Pippin Moss.",
    author: (name: "Pippin Moss", email: "pippin@example.com"),
    language: "en",
    format: format,
  )
}

#let template(
  body,
  title: none,
  date: none,
  description: none,
  kind: none,
  extra: (:),
  feed: none,
) = {
  // Feed mode (`asset.feed`): emit raw article HTML with zero site chrome.
  if feed != none {
    return body
  }

  let page-title = if kind == "root" or title == none {
    "The Brass Kettle"
  } else {
    plain-text(title) + " — The Brass Kettle"
  }

  html.html(lang: "en", {
    html.head({
      html.meta(charset: "utf-8")
      html.meta(name: "viewport", content: "width=device-width, initial-scale=1")
      if description != none {
        html.meta(name: "description", content: plain-text(description))
      }
      html.title(page-title)
      context html.link(rel: "stylesheet", href: asset.sass("/sass/main.sass").url())
      context {
        site-feed(format: "atom")
        site-feed(format: "rss")
      }
    })
    html.body({
      html.header(class: "site-header", {
        html.div(class: "site-header__inner", {
          html.div(class: "brand", {
            context html.a(class: "brand__title", href: document.url("/index.html"))[The Brass Kettle]
            html.span(class: "brand__author")[by Pippin Moss]
          })
          html.nav(class: "site-nav", context {
            html.a(class: "site-nav__link", href: document.url("/index.html"))[Home]
            for tag in all-tags() {
              html.a(class: "site-nav__link", href: tag-url(tag))[\##tag]
            }
          })
        })
      })

      html.main(class: "container", {
        if kind == "post" {
          html.article(class: "post", {
            html.header(class: "post__header", {
              if date != none {
                html.time(
                  class: "post__date",
                  datetime: date,
                  fmt-date(date),
                )
              }
              html.h1(class: "post__title", title)
              let tags = if type(extra) == dictionary { extra.at("tags", default: ()) } else { () }
              if tags.len() > 0 {
                html.div(class: "tags", for t in tags { tag-pill(t) })
              }
            })
            html.div(class: "post__body", body)
            html.p(class: "back-link", context html.a(href: document.url("/index.html"))[← Back to all posts])
          })
        } else if kind == "tag" {
          html.section(class: "archive", {
            html.h1(class: "archive__title", title)
            body
          })
        } else {
          body
        }
      })

      html.footer(class: "site-footer", context {
        html.span[The Brass Kettle · Pippin Moss]
        html.span(class: "sep")[·]
        html.a(href: site-feed(format: "atom").url())[Atom]
        html.span(class: "sep")[·]
        html.a(href: site-feed(format: "rss").url())[RSS]
      })
    })
  })
}
