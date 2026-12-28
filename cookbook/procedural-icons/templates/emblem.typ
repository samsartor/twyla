// Parameterized compass-rose & astrolabe emblem built with CeTZ.
// One Typst function powers inline HTML frames, specimen tiles, and `/favicon.svg`.

#import "@preview/cetz:0.5.2"

#let brass-grad = gradient.linear(rgb("#e8b95c"), rgb("#0e7c7b"), angle: 45deg)
#let vermilion-grad = gradient.linear(rgb("#f4a261"), rgb("#c14953"), angle: 35deg)
#let cobalt-grad = gradient.linear(rgb("#56cfe1"), rgb("#2b59c3"), angle: 45deg)

/// Draw a parameterized compass-rose emblem.
/// - `angle`: rotation of the star rays
/// - `arms`: number of primary compass points (e.g. 4, 6, 8, 12)
/// - `accent`: color or gradient for the lit facet of each ray
/// - `ink`: primary ink color for rings, ticks, and shaded facets
/// - `bg`: optional medallion background color or gradient
/// - `size`: overall width and height of the rendered canvas
/// - `weight`: stroke-thickness multiplier (bump up for tiny favicons)
#let compass-icon(
  angle: 0deg,
  arms: 4,
  accent: rgb("#0e7c7b"),
  ink: rgb("#1f2421"),
  bg: none,
  size: 1cm,
  weight: 1.0,
) = {
  let unit = size / 2.3
  let sw = 0.042 * size * weight
  let thin = 0.020 * size * weight

  cetz.canvas(length: unit, {
    import cetz.draw: *

    // Pin symmetric bounds so any rotation stays centered.
    rect((-1.15, -1.15), (1.15, 1.15), stroke: none)

    if bg != none {
      circle((0, 0), radius: 1.05, fill: bg, stroke: none)
    }

    // Outer astrolabe bezel and inner hairline track.
    circle((0, 0), radius: 1.0, stroke: (paint: ink, thickness: sw))
    circle((0, 0), radius: 0.72, stroke: (paint: ink.transparentize(55%), thickness: thin))

    // 16 graduated bezel ticks (cardinals slightly longer).
    for i in range(16) {
      let a = i * 22.5deg
      let inner = if calc.rem(i, 4) == 0 { 0.80 } else { 0.88 }
      line(
        (calc.cos(a) * inner, calc.sin(a) * inner),
        (calc.cos(a) * 0.99, calc.sin(a) * 0.99),
        stroke: (paint: ink.transparentize(30%), thickness: thin, cap: "round"),
      )
    }

    // Rotated compass star.
    group({
      rotate(angle)
      let step = 360deg / arms
      let half-w = calc.min(0.20, 0.75 / arms)

      // Secondary intercardinal rays behind the main star.
      for k in range(arms) {
        let a = (k + 0.5) * step
        let tip = (calc.cos(a) * 0.62, calc.sin(a) * 0.62)
        let left = (calc.cos(a + 90deg) * (half-w * 0.65), calc.sin(a + 90deg) * (half-w * 0.65))
        let right = (calc.cos(a - 90deg) * (half-w * 0.65), calc.sin(a - 90deg) * (half-w * 0.65))
        line((0, 0), left, tip, right, close: true, fill: ink.transparentize(72%), stroke: none)
      }

      // Primary faceted diamond rays: lit half in `accent`, shaded half in `ink`.
      for k in range(arms) {
        let a = k * step + 90deg
        let tip = (calc.cos(a) * 0.94, calc.sin(a) * 0.94)
        let left = (calc.cos(a + 90deg) * half-w, calc.sin(a + 90deg) * half-w)
        let right = (calc.cos(a - 90deg) * half-w, calc.sin(a - 90deg) * half-w)

        line((0, 0), left, tip, close: true, fill: accent, stroke: (paint: ink, thickness: thin * 0.7, join: "round"))
        line((0, 0), tip, right, close: true, fill: ink, stroke: (paint: ink, thickness: thin * 0.7, join: "round"))
      }

      // Brass center pivot hub.
      circle((0, 0), radius: 0.16, fill: ink, stroke: none)
      circle((0, 0), radius: 0.08, fill: accent, stroke: none)
    })
  })
}
