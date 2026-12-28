// Procedural CeTZ illustrations compiled to PNG via `asset.typst` so the
// cookbook stays 100% self-contained with pixel-aligned Before/After pairs.

#import "@preview/cetz:0.5.2"

#let render-plate(canvas-body) = asset.typst(
  {
    set page(width: 10cm, height: 6.25cm, margin: 0pt)
    cetz.canvas(length: 1cm, canvas-body)
  },
  format: "png",
  ppi: 144,
)

/// Pair 1: Brass Ship Lantern (tarnished vs. polished)
#let lantern(restored: false) = render-plate({
  import cetz.draw: *

  let bg = if restored { rgb("#17202a") } else { rgb("#2a2926") }
  let bench = if restored { rgb("#3b281c") } else { rgb("#3c352e") }
  let brass-dark = if restored { rgb("#b88022") } else { rgb("#595645") }
  let brass-mid = if restored { rgb("#e2b144") } else { rgb("#716e5a") }
  let brass-hi = if restored { rgb("#fbe29b") } else { rgb("#8c8874") }
  let ink = if restored { rgb("#261a0a") } else { rgb("#2f2e28") }

  // Full-bleed backdrop & workbench ledge
  rect((0, 0), (10, 6.25), fill: bg, stroke: none)
  rect((0, 0), (10, 1.15), fill: bench, stroke: none)
  line((0, 1.15), (10, 1.15), stroke: (paint: if restored { rgb("#6e4c34") } else { rgb("#524a40") }, thickness: 1.5pt))

  // Warm radial glow when restored
  if restored {
    circle((5, 3.05), radius: 2.65, fill: rgb("#f59e0b1a"), stroke: none)
    circle((5, 3.05), radius: 1.85, fill: rgb("#fbbf242a"), stroke: none)
    circle((5, 3.05), radius: 1.15, fill: rgb("#fde68a38"), stroke: none)
  }

  // Top carry ring
  arc((5.7, 5.45), start: 0deg, stop: 180deg, radius: 0.7, stroke: (paint: brass-mid, thickness: 4pt, cap: "round"))
  arc((5.68, 5.45), start: 18deg, stop: 162deg, radius: 0.68, stroke: (paint: brass-hi, thickness: 1.2pt))

  // Domed chimney cap
  rect((4.2, 4.95), (5.8, 5.38), radius: 0.14, fill: brass-dark, stroke: (paint: ink, thickness: 1.2pt))
  rect((3.55, 4.48), (6.45, 4.98), radius: 0.22, fill: brass-mid, stroke: (paint: ink, thickness: 1.3pt))
  rect((3.72, 4.78), (6.28, 4.92), radius: 0.05, fill: brass-hi, stroke: none)
  // Chimney vent holes
  for x in (4.15, 4.7, 5.3, 5.85) {
    circle((x, 4.72), radius: 0.1, fill: bg, stroke: (paint: ink, thickness: 0.8pt))
  }

  // Glass globe chamber
  let glass-fill = if restored { rgb("#fef3c7d8") } else { rgb("#8f8a78a8") }
  rect((3.8, 1.88), (6.2, 4.48), radius: 0.18, fill: glass-fill, stroke: (paint: ink, thickness: 1.2pt))

  // Inner wick burner & flame
  rect((4.62, 1.88), (5.38, 2.38), radius: 0.06, fill: brass-dark, stroke: (paint: ink, thickness: 1pt))
  if restored {
    bezier((5.0, 2.42), (5.0, 3.65), (4.5, 2.85), (4.62, 3.35), fill: rgb("#f97316"), stroke: none)
    bezier((5.0, 2.42), (5.0, 3.65), (5.5, 2.85), (5.38, 3.35), fill: rgb("#f97316"), stroke: none)
    circle((5.0, 2.85), radius: 0.28, fill: rgb("#fef08a"), stroke: none)
    // Crisp specular glass reflection
    line((4.05, 2.2), (4.05, 4.2), stroke: (paint: rgb("#ffffffaa"), thickness: 2.2pt, cap: "round"))
  } else {
    // Burnt wick, soot cloud, and cracked glass
    rect((4.94, 2.38), (5.06, 2.66), fill: rgb("#201e1a"), stroke: none)
    circle((5.0, 4.18), radius: 0.55, fill: rgb("#2b282266"), stroke: none)
    line((3.85, 3.95), (4.85, 3.15), (4.55, 2.65), (5.45, 2.15), stroke: (paint: rgb("#3b3930"), thickness: 1.2pt))
    line((4.85, 3.15), (5.65, 3.4), stroke: (paint: rgb("#3b3930"), thickness: 0.9pt))
  }

  // Protective vertical guard bars & mid-ring
  for x in (3.72, 4.58, 5.42, 6.28) {
    line((x, 1.88), (x, 4.48), stroke: (paint: brass-mid, thickness: 2.6pt))
    line((x - 0.03, 1.92), (x - 0.03, 4.44), stroke: (paint: brass-hi, thickness: 0.8pt))
  }
  rect((3.62, 3.08), (6.38, 3.24), radius: 0.06, fill: brass-dark, stroke: (paint: ink, thickness: 1pt))

  // Stepped brass base
  rect((3.4, 1.48), (6.6, 1.9), radius: 0.1, fill: brass-mid, stroke: (paint: ink, thickness: 1.3pt))
  rect((3.15, 1.08), (6.85, 1.52), radius: 0.12, fill: brass-dark, stroke: (paint: ink, thickness: 1.4pt))
  rect((3.35, 1.38), (6.65, 1.48), fill: brass-hi, stroke: none)

  // Rivets on base
  for x in (3.6, 4.3, 5.0, 5.7, 6.4) {
    circle((x, 1.28), radius: 0.07, fill: brass-hi, stroke: (paint: ink, thickness: 0.7pt))
  }

  // Verdigris oxidation patches only on "Before"
  if not restored {
    for (pos, r) in (((3.8, 1.65), 0.24), ((6.15, 1.25), 0.28), ((4.2, 4.65), 0.25), ((5.7, 4.9), 0.22), ((3.72, 2.55), 0.16)) {
      circle(pos, radius: r, fill: rgb("#527a68aa"), stroke: none)
    }
    rect((0, 0), (10, 6.25), fill: rgb("#40362222"), stroke: none)
  }

  // Subtle plate tag
  content((1.65, 0.55), text(size: 7.5pt, fill: rgb("#cbd5e1"), font: "DejaVu Sans", weight: "bold", "PLATE I · LANTERN"))
})

/// Pair 2: Harbor Chart of Northbay (faded sepia vs. restored ink)
#let harbor-chart(restored: false) = render-plate({
  import cetz.draw: *

  let paper = if restored { rgb("#faf5e8") } else { rgb("#d9c7a4") }
  let sea = if restored { rgb("#dceef2") } else { rgb("#cbbba0") }
  let land = if restored { rgb("#e9dec4") } else { rgb("#c4b18e") }
  let coast = if restored { rgb("#1e3a5f") } else { rgb("#6e5f4a") }
  let rhumb = if restored { rgb("#2c6e8a66") } else { rgb("#7c6d5644") }
  let route = if restored { rgb("#b91c1c") } else { rgb("#855b4888") }
  let accent = if restored { rgb("#b45309") } else { rgb("#78664e") }

  // Paper base and framed sea
  rect((0, 0), (10, 6.25), fill: paper, stroke: none)
  rect((0.35, 0.35), (9.65, 5.9), fill: sea, stroke: (paint: coast, thickness: 1.4pt))
  rect((0.46, 0.46), (9.54, 5.79), fill: none, stroke: (paint: coast, thickness: 0.6pt))

  // Rhumb lines radiating from compass center (7.75, 1.95)
  let cx = 7.75
  let cy = 1.95
  for deg in range(0, 360, step: 30) {
    let rad = deg * calc.pi / 180
    let len = if restored { 6.2 } else { 3.2 }
    let x2 = calc.max(0.5, calc.min(9.5, cx + calc.cos(rad) * len))
    let y2 = calc.max(0.5, calc.min(5.75, cy + calc.sin(rad) * len))
    line((cx, cy), (x2, y2), stroke: (paint: rhumb, thickness: 0.7pt))
  }

  // Bathymetry depth contours
  bezier((1.5, 0.5), (5.8, 4.9), (3.6, 1.4), (4.5, 3.2), stroke: (paint: rhumb, thickness: 1pt, dash: "dotted"))
  bezier((2.2, 0.5), (6.6, 5.7), (4.3, 1.8), (5.4, 3.8), stroke: (paint: rhumb, thickness: 0.9pt, dash: "dotted"))

  // Main western peninsula
  line(
    (0.46, 0.46), (2.4, 0.46), (2.8, 1.35), (3.4, 2.05), (3.0, 2.95),
    (3.75, 3.65), (4.55, 4.35), (4.15, 5.1), (4.9, 5.79), (0.46, 5.79),
    close: true,
    fill: land,
    stroke: (paint: coast, thickness: 1.5pt),
  )

  // Offshore islands (Gull Shoal & Tern Key)
  line(
    (5.75, 4.15), (6.55, 4.05), (7.1, 4.45), (6.8, 4.95), (5.95, 4.8),
    close: true,
    fill: land,
    stroke: (paint: coast, thickness: 1.3pt),
  )
  line(
    (7.6, 4.75), (8.45, 4.65), (8.75, 5.15), (8.1, 5.4), (7.55, 5.15),
    close: true,
    fill: land,
    stroke: (paint: coast, thickness: 1.3pt),
  )

  // Shipping channel & beacons
  bezier((3.4, 2.05), (9.35, 3.6), (5.2, 2.45), (7.2, 3.7), stroke: (paint: route, thickness: 1.6pt, dash: "dashed"))
  for pt in ((3.4, 2.05), (5.75, 4.15), (7.6, 4.75)) {
    circle(pt, radius: 0.12, fill: route, stroke: (paint: paper, thickness: 0.8pt))
  }

  // 8-point compass rose
  circle((cx, cy), radius: 0.85, fill: paper, stroke: (paint: coast, thickness: 1.2pt))
  circle((cx, cy), radius: 0.68, fill: none, stroke: (paint: accent, thickness: 0.8pt))
  for deg in (0, 90, 180, 270) {
    let rad = deg * calc.pi / 180
    let tip = (cx + calc.cos(rad) * 0.8, cy + calc.sin(rad) * 0.8)
    let left = (cx + calc.cos(rad + 0.5) * 0.2, cy + calc.sin(rad + 0.5) * 0.2)
    let right = (cx + calc.cos(rad - 0.5) * 0.2, cy + calc.sin(rad - 0.5) * 0.2)
    line((cx, cy), left, tip, right, close: true, fill: if deg == 90 { route } else { coast }, stroke: none)
  }
  circle((cx, cy), radius: 0.12, fill: accent, stroke: (paint: paper, thickness: 0.7pt))
  content((cx, cy + 1.05), text(size: 7.5pt, fill: coast, weight: "bold", "N"))

  // Title cartouche
  rect((0.62, 4.55), (3.95, 5.55), radius: 0.08, fill: paper, stroke: (paint: coast, thickness: 1.1pt))
  content((2.28, 5.2), text(size: 7.5pt, fill: coast, weight: "bold", "NORTHBAY HARBOR"))
  content((2.28, 4.82), text(size: 5.8pt, fill: accent, "SOUNDINGS IN FATHOMS · 1894"))

  // Aging water stains & fold creases on "Before"
  if not restored {
    circle((6.2, 2.8), radius: 1.25, fill: rgb("#8c6b3f36"), stroke: none)
    circle((6.55, 2.55), radius: 0.85, fill: rgb("#7d5b3230"), stroke: none)
    circle((2.1, 1.9), radius: 1.0, fill: rgb("#8f6f4233"), stroke: none)
    line((5.0, 0.0), (5.0, 6.25), stroke: (paint: rgb("#5c4a3255"), thickness: 1.2pt))
    line((0.0, 3.12), (10.0, 3.12), stroke: (paint: rgb("#5c4a3248"), thickness: 1pt))
  }
})

/// Pair 3: Clockwork Astrolabe Dial (oxidized vs. gleaming)
#let astrolabe(restored: false) = render-plate({
  import cetz.draw: *

  let bg = if restored { rgb("#151c2c") } else { rgb("#272624") }
  let brass = if restored { rgb("#d8a437") } else { rgb("#6c6756") }
  let brass-hi = if restored { rgb("#f9df8e") } else { rgb("#85806d") }
  let brass-dark = if restored { rgb("#8d6216") } else { rgb("#4c493d") }
  let plate = if restored { rgb("#1b3556") } else { rgb("#46453e") }
  let silver = if restored { rgb("#e2e8f0") } else { rgb("#8c897d") }
  let ink = if restored { rgb("#1e1608") } else { rgb("#2c2a24") }

  rect((0, 0), (10, 6.25), fill: bg, stroke: none)

  let cx = 5.0
  let cy = 2.95

  // Subtle bench glow behind restored astrolabe
  if restored {
    circle((cx, cy), radius: 2.75, fill: rgb("#d8a43718"), stroke: none)
  }

  // Top suspension throne & ring
  circle((cx, 5.72), radius: 0.34, fill: none, stroke: (paint: brass, thickness: 3pt))
  line((4.45, 5.15), (5.0, 5.55), (5.55, 5.15), close: true, fill: brass, stroke: (paint: ink, thickness: 1pt))

  // Outer graduated mater ring
  circle((cx, cy), radius: 2.32, fill: brass, stroke: (paint: ink, thickness: 1.4pt))
  circle((cx, cy), radius: 2.18, fill: none, stroke: (paint: brass-hi, thickness: 0.9pt))
  circle((cx, cy), radius: 1.85, fill: plate, stroke: (paint: ink, thickness: 1.2pt))

  // Degree tick marks around outer ring
  for deg in range(0, 360, step: 15) {
    let rad = deg * calc.pi / 180
    let r0 = if calc.rem(deg, 45) == 0 { 1.88 } else { 1.98 }
    let r1 = 2.26
    line(
      (cx + calc.cos(rad) * r0, cy + calc.sin(rad) * r0),
      (cx + calc.cos(rad) * r1, cy + calc.sin(rad) * r1),
      stroke: (paint: ink, thickness: if calc.rem(deg, 45) == 0 { 1.3pt } else { 0.8pt }),
    )
  }

  // Celestial tympan latitude arcs
  circle((cx, cy), radius: 1.32, fill: none, stroke: (paint: silver, thickness: 0.8pt, dash: "dashed"))
  circle((cx, cy), radius: 0.72, fill: none, stroke: (paint: silver, thickness: 0.7pt))
  line((cx - 1.82, cy), (cx + 1.82, cy), stroke: (paint: silver, thickness: 0.7pt))
  line((cx, cy - 1.82), (cx, cy + 1.82), stroke: (paint: silver, thickness: 0.7pt))

  // Eccentric golden ecliptic ring (rete)
  circle((cx + 0.22, cy + 0.28), radius: 1.18, fill: none, stroke: (paint: brass, thickness: 5pt))
  circle((cx + 0.22, cy + 0.28), radius: 1.18, fill: none, stroke: (paint: brass-hi, thickness: 1.4pt))

  // Star pointers
  for (px, py, tx, ty) in (
    (3.75, 3.65, 4.18, 3.4),
    (6.25, 3.85, 5.82, 3.55),
    (3.9, 2.05, 4.25, 2.4),
    (6.15, 2.1, 5.75, 2.45),
  ) {
    line((px, py), (tx, ty), stroke: (paint: brass-hi, thickness: 2.2pt, cap: "round"))
    circle((tx, ty), radius: 0.08, fill: if restored { rgb("#fef08a") } else { rgb("#85806d") }, stroke: none)
  }

  // Diagonal alidade sight rule & central jewel pin
  line((3.3, 1.9), (6.7, 4.0), stroke: (paint: brass-dark, thickness: 5pt, cap: "round"))
  line((3.3, 1.9), (6.7, 4.0), stroke: (paint: brass-hi, thickness: 1.5pt, cap: "round"))
  circle((cx, cy), radius: 0.24, fill: brass, stroke: (paint: ink, thickness: 1.1pt))
  circle((cx, cy), radius: 0.1, fill: if restored { rgb("#dc2626") } else { rgb("#595449") }, stroke: none)

  // Corrosion & haze on "Before"
  if not restored {
    for (pos, r) in (((3.15, 3.5), 0.34), ((6.75, 2.3), 0.38), ((4.4, 1.1), 0.3), ((5.85, 4.85), 0.28)) {
      circle(pos, radius: r, fill: rgb("#4e706099"), stroke: none)
    }
    rect((0, 0), (10, 6.25), fill: rgb("#38332828"), stroke: none)
  }

  content((1.75, 0.55), text(size: 7.5pt, fill: rgb("#cbd5e1"), font: "DejaVu Sans", weight: "bold", "PLATE III · ASTROLABE"))
})
