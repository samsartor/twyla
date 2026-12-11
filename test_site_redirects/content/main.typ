#set document(title: "Redirect fixture")

// An inline document can redirect too (e.g. an old URL kept alive).
#document(output: "/old/index.html", redirect: "/")[]

// An output path `_redirects` must percent-encode.
#document(output: "/café space/index.html", redirect: "/plain/")[]

#context for doc in documents().sorted(key: d => d.output) [
  - #link(if doc.redirect != none { doc.redirect } else { doc.url })[#doc.output]
    (kind #doc.kind, redirect #repr(doc.redirect), status #doc.redirect-status)
]
