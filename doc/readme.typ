// Uppercase <P> bypasses typlite's lowercase <p> unwrapping while remaining
// valid HTML5/GFM so GitHub centers the teaser and pills.
#html.elem("P", attrs: (align: "center"), {
  html.elem("picture", {
    html.elem("source", attrs: (
      media: "(prefers-color-scheme: dark)",
      srcset: "doc/readme-teaser-dark.svg",
    ))
    html.elem("source", attrs: (
      media: "(prefers-color-scheme: light)",
      srcset: "doc/readme-teaser-light.svg",
    ))
    html.elem("img", attrs: (
      alt: "Twyla — Everything is Typst.",
      src: "doc/readme-teaser-light.svg",
      width: "100%",
    ))
  })
})

#html.elem("P", attrs: (align: "center"), {
  html.elem(
    "a",
    attrs: (href: "https://github.com/samsartor/twyla/actions/workflows/rolling.yml"),
    html.elem("img", attrs: (
      alt: "Build status",
      src: "https://img.shields.io/github/actions/workflow/status/samsartor/twyla/rolling.yml?branch=main&label=build&labelColor=0e1111",
    )),
  )
  " "
  html.elem(
    "a",
    attrs: (href: "https://twyla.dev"),
    html.elem("img", attrs: (
      alt: "Documentation",
      src: "https://img.shields.io/badge/docs-twyla.dev-167d81?labelColor=0e1111",
    )),
  )
})

#include "content/_intro.typ"
