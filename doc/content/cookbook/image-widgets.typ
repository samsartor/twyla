#import template: cookbook-intro, cookbook-example
#set document(
  title: "Image Widgets",
  description: "Before/after comparison sliders and image carousels written as Typst helpers backed by asset.js.",
  kind: "cookbook",
  extra: (group: "Interactive", order: 8, dir: "cookbook/image-widgets"),
)

= Image Widgets <cookbook-image-widgets>

#cookbook-intro(
  [Defines `#compare` (pointer/touch before/after slider) and `#carousel` helpers in Typst backed by a small TypeScript controller. Comparison sliders can also be nested directly inside a carousel.],
  inspired-by: [The comparison sliders and carousels in #link("https://blog.lwarfield.dev/layer-scope/")[Layer Scope] and #link("https://blog.lwarfield.dev/favorites/")[Favorite Things] on #link("https://blog.lwarfield.dev/")[blog.lwarfield.dev].],
)

#cookbook-example("../cookbook/image-widgets", title: "Image Widgets")
