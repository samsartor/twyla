#import "/templates/page.typ": page-template
#set document(title: "Templated", redirect: "/plain/", redirect-status: 308)
#show: page-template

This page has its own template, which twyla leaves alone.

// An inline document with a template of its own keeps it too.
#document(output: "/templated-inline/index.html", redirect: "/plain/")[
  #show: page-template
  Inline body, also rendered.
]
