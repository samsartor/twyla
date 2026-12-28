#set document(
  title: "Bibliography",
  description: [Shared references cited across Field Notes on Clockwork Ornithopters.],
  kind: "bibliography",
)

#html.p(class: "bib-intro")[
  References compiled automatically from `references.bib` across all pages in
  this site.
]

#bibliography("/references.bib", style: "ieee", title: none)

#html.p(class: "back-link", context html.a(href: document.url("/index.html"))[← Return to Field Notes])
