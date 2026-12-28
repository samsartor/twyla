#import template: blog-posts, all-tags, post-card, site-feed

#set document(
  title: "The Brass Kettle",
  description: [Baking, sharp tools, and quiet weekend projects by Pippin Moss.],
)

#html.section(class: "intro", {
  html.p(class: "intro__lead")[
    Field notes from a small kitchen and an even smaller woodshop: crusty
    sourdough, hand-tuned planes, and things built to last.
  ]
  html.div(class: "feeds", context {
    html.span(class: "feeds__label")[Subscribe:]
    html.a(class: "feed-pill", href: site-feed(format: "atom").url())[Atom (`/atom.xml`)]
    html.a(class: "feed-pill", href: site-feed(format: "rss").url())[RSS (`/rss.xml`)]
  })
})

#html.section(class: "post-list", context {
  for post in blog-posts() {
    post-card(post)
  }
})

// Dynamically emit a `/tags/<tag>/index.html` archive page for every unique tag.
#context {
  let posts = blog-posts()
  for tag in all-tags() {
    let matching = posts.filter(p => tag in p.extra.at("tags", default: ()))
    document(
      output: "/tags/" + tag + "/index.html",
      title: "Tag: #" + tag,
      description: [Posts filed under \#] + tag + [ on The Brass Kettle.],
      kind: "tag",
    )[
      #html.p(class: "archive__count")[
        #matching.len() #if matching.len() == 1 [post] else [posts] tagged with #html.strong[\##tag].
      ]
      #html.div(class: "post-list", {
        for post in matching {
          post-card(post)
        }
      })
      #html.p(class: "back-link", context html.a(href: document.url("/index.html"))[← All posts])
    ]
  }
}
