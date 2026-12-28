#import template: slide, side-by-side, section, postscript
#import "@preview/cetz:0.5.2"

#set document(
  title: "Designing Better Tea Kettles",
  description: "Spout geometry, laminar pours, and thermal balance — Kettlecraft Symposium 2026.",
)

#let spout-diagram = cetz.canvas(length: 0.72cm, {
  import cetz.draw: *

  let ink = rgb("#1e293b")
  let teal = rgb("#0f766e")
  let water = rgb("#0ea5e9")
  let copper = rgb("#b45309")
  let muted = rgb("#64748b")

  // Water fill inside kettle body
  rect((0.35, 0.35), (3.45, 2.75), fill: rgb("#e0f2fe"), stroke: none)
  line((0.35, 2.75), (3.45, 2.75), stroke: (paint: water, thickness: 1.4pt, dash: "dashed"))

  // Kettle body wall
  line((0.35, 3.8), (0.35, 0.35), (3.45, 0.35), (3.45, 1.35), stroke: (paint: ink, thickness: 2pt, cap: "round"))
  line((3.45, 2.15), (3.45, 3.8), stroke: (paint: ink, thickness: 2pt, cap: "round"))
  // Lid dome
  bezier((0.25, 3.8), (3.55, 3.8), (1.2, 4.45), (2.6, 4.45), stroke: (paint: ink, thickness: 1.8pt))
  circle((1.9, 4.35), radius: 0.2, fill: copper, stroke: (paint: ink, thickness: 1.2pt))

  // Tapered curved spout
  bezier((3.45, 1.35), (6.5, 3.4), (5.0, 1.4), (5.6, 2.9), stroke: (paint: ink, thickness: 2pt, cap: "round"))
  bezier((3.45, 2.15), (6.25, 3.55), (4.65, 2.15), (5.25, 3.2), stroke: (paint: ink, thickness: 2pt, cap: "round"))
  // Sharp lip highlight
  circle((6.45, 3.45), radius: 0.16, fill: none, stroke: (paint: copper, thickness: 1.5pt))

  // Laminar pour stream arc
  bezier((6.45, 3.42), (8.2, 0.45), (7.55, 3.2), (8.05, 1.9), stroke: (paint: water, thickness: 2.8pt, cap: "round"))
  bezier((6.38, 3.35), (8.02, 0.45), (7.42, 3.12), (7.88, 1.85), stroke: (paint: rgb("#7dd3fc"), thickness: 1pt))

  // Head height Δh dimension
  line((1.2, 1.75), (1.2, 2.75), stroke: (paint: teal, thickness: 1.2pt), mark: (symbol: ">", size: 0.16, fill: teal, start: "<"))
  content((1.85, 2.25), text(size: 8.5pt, fill: teal, weight: "bold", $Delta h$))

  // Pour angle θ reference
  line((5.3, 2.6), (7.1, 2.6), stroke: (paint: muted, thickness: 0.9pt, dash: "dotted"))
  arc((6.15, 2.6), start: 0deg, stop: 38deg, radius: 0.85, stroke: (paint: copper, thickness: 1.2pt))
  content((6.55, 2.88), text(size: 8.5pt, fill: copper, weight: "bold", $theta$))

  // Callout labels
  content((1.9, 0.85), text(size: 8pt, fill: ink, "Kettle Chamber"))
  content((5.1, 4.05), text(size: 8pt, fill: copper, weight: "semibold", "Sharp Lip (1.2 mm)"))
  line((5.8, 3.85), (6.32, 3.56), stroke: (paint: copper, thickness: 0.9pt))
  content((7.45, 0.15), text(size: 8pt, fill: teal, weight: "semibold", "Laminar Stream"))
})

// ── Slide 1: Title ────────────────────────────────────────────────────────────
#slide[
  #html.div(class: "title-slide", {
    html.span(class: "eyebrow", "Kettlecraft Symposium 2026")
    [= Designing Better Tea Kettles]
    html.p(class: "subtitle", "Spout geometry, laminar pours, and thermal balance in everyday vessels.")
    html.div(class: "speaker-line", {
      html.span(class: "speaker-name", "Tessa Bramwell")
      html.span(class: "speaker-affil", "Northwick Vessel Works · example.org")
    })
  })
  #postscript[Use `←` / `→` or `Space` to advance · Press `F` for fullscreen]
]

// ── Slide 2: Multi-step reveal (3 frames) ─────────────────────────────────────
#slide(n: 3, i => [
  #html.div(class: "slide-header", {
    [== Comparing Spout Geometry]
    html.span(class: "step-pill", "Step " + str(i) + " of 3")
  })
  #html.p(class: "lead", "Small changes at the spout tip govern whether water breaks cleanly or clings to the wall.")

  #html.div(class: "step-grid", {
    html.div(class: "step-card is-visible", {
      html.span(class: "step-num", "01")
      html.h3("Wide Stub Spout")
      html.p("Fast fill rate, but rounded edges invite the teapot effect: droplets curl underneath at gentle tilts.")
    })
    html.div(class: if i >= 2 { "step-card is-visible" } else { "step-card is-hidden" }, {
      html.span(class: "step-num", "02")
      html.h3("Tapered Gooseneck")
      html.p("Long S-curve damps sloshing and throttles velocity, giving steady vertical pours for delicate leaves.")
    })
    html.div(class: if i >= 3 { "step-card is-visible" } else { "step-card is-hidden" }, {
      html.span(class: "step-num", "03")
      html.h3("Sharp-Lipped Beak")
      html.p("A crisp 1.2 mm exit edge pins the contact line so the stream detaches cleanly even at low flow.")
    })
  })

  #postscript[Incremental reveal built with `#slide(n: 3, i => [...])`]
])

// ── Slide 3: Side-by-side math + CeTZ schematic ───────────────────────────────
#slide[
  == Physics of a Drip-Free Pour

  #side-by-side(
    [
      Flow rate scales with the discharge coefficient $C_d$ and static head $Delta h$, while clean detachment requires sufficient inertia over surface tension:

      $ Q = C_d A sqrt(2 g Delta h) $

      $ "We" = (rho v^2 d) / sigma > "We"_"crit" $

      - *Keep lip radius small*: sharper curvature lowers $"We"_"crit"$.
      - *Taper smoothly*: avoids eddies before the exit plane.
      - *Balance handle torque*: steady wrist tilt $theta$ keeps $Delta h$ constant.
    ],
    html.div(class: "diagram-card", {
      html.frame(spout-diagram)
      html.div(class: "diagram-caption", "Fig 1. Spout exit geometry and laminar arc.")
    }),
  )
]

// ── Slide 4: Section divider ──────────────────────────────────────────────────
#slide[
  #section[
    #html.span(class: "eyebrow", "Part II")
    = Testing the Pour
    #html.p(class: "section-sub", "Bench rig measurements across 40°–75° tilt angles")
  ]
]

// ── Slide 5: Closing summary ──────────────────────────────────────────────────
#slide[
  == Three Rules for Better Kettles

  #html.div(class: "takeaway-list", {
    html.div(class: "takeaway", {
      html.span(class: "takeaway-tag", "1")
      html.div([
        *Finish the exit lip last.* Honing a crisp undercut prevents stray drips more reliably than exotic coatings.
      ])
    })
    html.div(class: "takeaway", {
      html.span(class: "takeaway-tag", "2")
      html.div([
        *Match spout diameter to brew style.* Aim for `6–8 mm` for precision pour-over and `11–13 mm` for teapots.
      ])
    })
    html.div(class: "takeaway", {
      html.span(class: "takeaway-tag", "3")
      html.div([
        *Vent the lid away from the thumb.* Steam diversion keeps pour angles steady during long steeps.
      ])
    })
  })

  #html.div(class: "closing-note", [
    Slides & CAD sketches · *Kettlecraft Symposium 2026* · `tessa@example.org`
  ])

  #postscript[Navigate with `←` / `→`, `Space`, or the corner buttons · Press `F` for fullscreen]
]
