#import template: compass-icon, icon-badge, favicon-showcase, brass-grad, vermilion-grad, cobalt-grad

#set document(
  title: "Kestrel Compass Works — Procedural Icons",
  description: "Parameterized CeTZ compass emblems and a procedural SVG favicon.",
)

= Brass & Ink Emblem Specimens

Every mark on this page comes from a single parameterized `compass-icon` function
in `templates/emblem.typ`. Changing `arms`, `angle`, `accent`, or `fill` produces
a fresh inline SVG via `html.frame(...)`, with no exported vector files to keep in sync.

#html.div(class: "specimen-grid", {
  icon-badge(
    compass-icon(arms: 4, angle: 0deg, accent: rgb("#0e7c7b"), size: 1.75cm),
    [Cardinal Rose],
    meta: [4 arms · 0° · teal],
  )
  icon-badge(
    compass-icon(arms: 8, angle: 0deg, accent: brass-grad, size: 1.75cm),
    [Gilded Wind Rose],
    meta: [8 arms · 0° · brass gradient],
  )
  icon-badge(
    compass-icon(arms: 4, angle: 22.5deg, accent: vermilion-grad, size: 1.75cm),
    [Magnetic Offset],
    meta: [4 arms · 22.5° · vermilion],
  )
  icon-badge(
    compass-icon(arms: 6, angle: 15deg, accent: cobalt-grad, size: 1.75cm),
    [Meridian Dial],
    meta: [6 arms · 15° · cobalt],
  )
  icon-badge(
    compass-icon(
      arms: 12,
      angle: 0deg,
      accent: rgb("#b86b24"),
      bg: rgb("#f3ead8"),
      size: 1.75cm,
    ),
    [Surveyor's Medallion],
    meta: [12 arms · parchment fill],
  )
  icon-badge(
    compass-icon(
      arms: 8,
      angle: -18deg,
      accent: gradient.linear(rgb("#f6c95b"), rgb("#2ec4b6"), angle: 45deg),
      ink: rgb("#ede7dc"),
      bg: rgb("#16222c"),
      size: 1.75cm,
    ),
    [Night Bearing],
    meta: [8 arms · -18° · dark slate],
  )
})

== Procedural Tab Favicon

Because `asset.typst` compiles arbitrary Typst content into standalone SVG assets,
we wrap the same emblem in a dark rounded badge and emit it straight to `/favicon.svg`.

#favicon-showcase()
