// Acoustic diagrams for Alder Creek Acoustics Lab.
// Each function accepts `dark` (bool) and adapts strokes, fills, gridlines,
// labels, and accents to the active light or dark palette.

#import "@preview/cetz:0.5.2"
#import "themed.typ": theme-palette

#let figure-frame(dark, body) = {
  let pal = theme-palette(dark)
  set page(width: auto, height: auto, margin: 6pt, fill: none)
  set text(size: 8.5pt, fill: pal.fg)
  body(pal)
}

/// Figure 1: Damped acoustic resonance curve with Q-factor bandwidth and peaks.
#let resonance-curve(dark) = figure-frame(dark, pal => {
  // Two-mode damped Lorentzian response (baffled vs. open cavity).
  let baffled(x) = {
    let p0 = 2.85 / (1 + calc.pow((x - 3.1) / 0.42, 2))
    let p1 = 1.45 / (1 + calc.pow((x - 6.2) / 0.58, 2))
    0.32 + p0 + p1
  }
  let open-cav(x) = {
    let p0 = 1.65 / (1 + calc.pow((x - 3.35) / 0.85, 2))
    let p1 = 0.85 / (1 + calc.pow((x - 6.45) / 0.95, 2))
    0.26 + p0 + p1
  }

  cetz.canvas(length: 1.45cm, {
    import cetz.draw: *

    let w = 8.2
    let h = 3.85

    // Coordinate grid.
    for gx in (1.5, 3.0, 4.5, 6.0, 7.5) {
      line((gx, 0), (gx, h), stroke: (paint: pal.grid, thickness: 0.5pt))
    }
    for gy in (1.0, 2.0, 3.0) {
      line((0, gy), (w, gy), stroke: (paint: pal.grid, thickness: 0.5pt))
    }

    // Shaded -3 dB bandwidth band around primary peak f0.
    rect(
      (2.68, 0),
      (3.52, h),
      fill: pal.accent.transparentize(86%),
      stroke: none,
    )
    line((2.68, 0), (2.68, 2.15), stroke: (paint: pal.accent.transparentize(35%), thickness: 0.7pt, dash: "dashed"))
    line((3.52, 0), (3.52, 2.15), stroke: (paint: pal.accent.transparentize(35%), thickness: 0.7pt, dash: "dashed"))
    line(
      (2.68, 1.95),
      (3.52, 1.95),
      stroke: (paint: pal.accent, thickness: 0.8pt),
      mark: (symbol: "stealth", fill: pal.accent, scale: 0.45),
    )
    content((3.1, 1.62), text(size: 7.2pt, fill: pal.accent, weight: "bold")[-3 dB])

    // Open-cavity baseline curve (dashed secondary).
    let open-pts = range(0, 83).map(i => {
      let x = i * 0.1
      (x, open-cav(x))
    })
    line(..open-pts, stroke: (paint: pal.secondary, thickness: 1.1pt, dash: "densely-dashed", join: "round"))

    // Baffled cavity curve (solid primary).
    let baf-pts = range(0, 83).map(i => {
      let x = i * 0.1
      (x, baffled(x))
    })
    line(..baf-pts, stroke: (paint: pal.accent, thickness: 1.7pt, join: "round"))

    // Axes.
    line((0, 0), (w + 0.25, 0), stroke: (paint: pal.fg, thickness: 0.9pt), mark: (end: "stealth", fill: pal.fg, scale: 0.55))
    line((0, 0), (0, h + 0.22), stroke: (paint: pal.fg, thickness: 0.9pt), mark: (end: "stealth", fill: pal.fg, scale: 0.55))

    // Axis tick labels.
    for (gx, lbl) in ((1.5, "200"), (3.0, "400"), (4.5, "600"), (6.0, "800"), (7.5, "1000")) {
      line((gx, -0.07), (gx, 0.07), stroke: (paint: pal.fg, thickness: 0.7pt))
      content((gx, -0.26), text(size: 7.5pt, fill: pal.muted)[#lbl])
    }
    for (gy, lbl) in ((1.0, "-20"), (2.0, "-10"), (3.0, "0")) {
      line((-0.07, gy), (0.07, gy), stroke: (paint: pal.fg, thickness: 0.7pt))
      content((-0.36, gy), text(size: 7.5pt, fill: pal.muted)[#lbl])
    }
    content((w / 2, -0.62), text(size: 8pt, weight: "bold")[Frequency (Hz)])
    content((-0.78, h / 2), angle: 90deg, text(size: 8pt, weight: "bold")[Gain (dB)])

    // Peak markers and callouts.
    let y0 = baffled(3.1)
    circle((3.1, y0), radius: 0.09, fill: pal.accent, stroke: (paint: pal.fg, thickness: 0.6pt))
    content((3.1, y0 + 0.32), text(size: 7.8pt, fill: pal.accent, weight: "bold")[_f_#sub[0] = 412 Hz (Q = 14.2)])

    let y1 = baffled(6.2)
    circle((6.2, y1), radius: 0.085, fill: pal.highlight, stroke: (paint: pal.fg, thickness: 0.6pt))
    content((6.2, y1 + 0.30), text(size: 7.8pt, fill: pal.highlight, weight: "bold")[_f_#sub[1] = 824 Hz])

    // Compact legend box.
    rect((5.95, 2.95), (8.15, 3.78), radius: 0.08, fill: pal.surface, stroke: (paint: pal.grid, thickness: 0.6pt))
    line((6.12, 3.52), (6.58, 3.52), stroke: (paint: pal.accent, thickness: 1.6pt))
    content((6.70, 3.52), anchor: "west", text(size: 7.3pt)[Baffled Throat])
    line((6.12, 3.20), (6.58, 3.20), stroke: (paint: pal.secondary, thickness: 1.1pt, dash: "densely-dashed"))
    content((6.70, 3.20), anchor: "west", text(size: 7.3pt)[Open Cavity])
  })
})

/// Figure 2: Schematic of the fictional Resonator Cavity Probe (Model AC-7).
#let cavity-probe(dark) = figure-frame(dark, pal => {
  cetz.canvas(length: 1.38cm, {
    import cetz.draw: *

    // Subtle background reference baseline.
    line((0.2, 2.0), (8.8, 2.0), stroke: (paint: pal.grid, thickness: 0.55pt, dash: "dotted"))

    // 1. Exciter Coil block.
    rect((0.35, 1.25), (1.75, 2.75), radius: 0.1, fill: pal.surface, stroke: (paint: pal.fg, thickness: 1.0pt))
    for i in range(4) {
      let cx = 0.65 + i * 0.25
      line((cx, 1.48), (cx, 2.52), stroke: (paint: pal.secondary, thickness: 1.4pt, cap: "round"))
    }
    content((1.05, 3.08), text(size: 8pt, weight: "bold", fill: pal.secondary)[Exciter Coil])
    content((1.05, 0.94), text(size: 7.2pt, fill: pal.muted)[412 Hz Drive])

    // Drive arrow into baffle throat.
    line(
      (1.83, 2.0),
      (2.26, 2.0),
      stroke: (paint: pal.secondary, thickness: 1.2pt),
      mark: (end: "stealth", fill: pal.secondary, scale: 0.52),
    )

    // 2. Baffle Throat + Helmholtz Chamber cross-section.
    // Throat neck.
    rect((2.32, 1.62), (3.42, 2.38), fill: pal.surface, stroke: none)
    line((2.32, 2.38), (3.42, 2.38), stroke: (paint: pal.fg, thickness: 1.6pt))
    line((2.32, 1.62), (3.42, 1.62), stroke: (paint: pal.fg, thickness: 1.6pt))
    content((2.76, 2.72), text(size: 7.4pt, weight: "bold")[Baffle Throat])

    // Main cavity chamber.
    rect((3.42, 0.85), (6.15, 3.15), radius: 0.12, fill: pal.surface, stroke: (paint: pal.fg, thickness: 1.4pt))
    // Mask opening between throat and chamber.
    line((3.42, 1.66), (3.42, 2.34), stroke: (paint: pal.surface, thickness: 2.4pt))

    // Acoustic wavefront arcs propagating through the chamber.
    for r in (0.60, 1.06, 1.52, 1.98) {
      arc(
        (3.42, 2.0),
        start: -29deg,
        stop: 29deg,
        radius: r,
        anchor: "origin",
        stroke: (paint: pal.accent.transparentize(15%), thickness: 1.05pt),
      )
    }

    // Standing-wave node plane inside chamber.
    line((4.78, 0.98), (4.78, 3.02), stroke: (paint: pal.highlight, thickness: 1.0pt, dash: "dashed"))
    circle((4.78, 2.0), radius: 0.08, fill: pal.highlight, stroke: none)
    content((4.78, 3.42), text(size: 8pt, weight: "bold", fill: pal.accent)[Helmholtz Chamber])
    content((4.78, 1.18), text(size: 7pt, fill: pal.highlight)[Pressure Node])

    // 3. Piezo Pickup diaphragm mounted on rear wall.
    rect((6.15, 1.42), (6.52, 2.58), radius: 0.05, fill: pal.highlight.transparentize(65%), stroke: (paint: pal.highlight, thickness: 1.2pt))
    content((6.78, 2.86), text(size: 7.5pt, weight: "bold", fill: pal.highlight)[Piezo Pickup])

    // Signal flow arrow to Pre-Amp Bus.
    line(
      (6.60, 2.0),
      (7.32, 2.0),
      stroke: (paint: pal.fg, thickness: 1.1pt),
      mark: (end: "stealth", fill: pal.fg, scale: 0.55),
    )

    // 4. Pre-Amp Bus node.
    rect((7.38, 1.48), (8.72, 2.52), radius: 0.12, fill: pal.surface, stroke: (paint: pal.accent, thickness: 1.2pt))
    content((8.05, 2.12), text(size: 7.8pt, weight: "bold")[Pre-Amp])
    content((8.05, 1.82), text(size: 7.2pt, fill: pal.muted)[+24 dB Bus])

    // Chamber dimension callout along the bottom.
    line((3.42, 0.44), (6.15, 0.44), stroke: (paint: pal.muted, thickness: 0.8pt), mark: (symbol: "stealth", fill: pal.muted, scale: 0.45))
    line((3.42, 0.34), (3.42, 0.68), stroke: (paint: pal.muted, thickness: 0.6pt))
    line((6.15, 0.34), (6.15, 0.68), stroke: (paint: pal.muted, thickness: 0.6pt))
    content((4.78, 0.20), text(size: 7.4pt, fill: pal.muted)[Cavity Length L = 68 mm])
  })
})
