#import template: compare, carousel, lantern, harbor-chart, astrolabe

#set document(
  title: "Brambleworks Restoration Log",
  description: "Interactive before/after sliders and composable carousels built with Twyla and CeTZ.",
)

#html.elem("header", attrs: (class: "page-header"), {
  html.span(class: "eyebrow", "Brambleworks Workshop · Bench Log")
  [= Antique Restoration Plates]
  html.p(class: "lead", [
    Drag the divider, click any plate, or use `←` / `→` keys to inspect each restoration step.
    Every illustration below is generated procedurally in Typst and compiled to PNG via `asset.typst`.
  ])
})

== Single Comparison Slider

#compare(
  lantern(restored: false),
  lantern(restored: true),
  left-label: "Tarnished",
  right-label: "Polished",
  caption: [*Brass Ship Lantern (c. 1912)* — verdigris stripped, globe replaced, and burner re-wicked.],
)

== Composable Restoration Carousel

Every slide below embeds a live `#compare(..)` slider inside `#carousel(..)`. Dragging a divider stays isolated from carousel navigation.

#carousel(
  compare(
    harbor-chart(restored: false),
    harbor-chart(restored: true),
    left-label: "Faded Sepia",
    right-label: "Restored Ink",
    caption: [*Harbor Chart of Northbay* — de-acidified vellum with recovered rhumb lines and channel markers.],
  ),
  compare(
    astrolabe(restored: false),
    astrolabe(restored: true),
    left-label: "Oxidized",
    right-label: "Gleaming",
    caption: [*Clockwork Astrolabe Dial* — patina removed from the rete and enamel restored on the tympan plate.],
  ),
  compare(
    lantern(restored: false),
    lantern(restored: true),
    left-label: "Before",
    right-label: "After",
    caption: [*Brass Ship Lantern* — full brass burnish and fresh borosilicate lens.],
  ),
)
