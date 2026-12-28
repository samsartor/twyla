#import template: themed-img, lab-figure, resonance-curve, cavity-probe

#set document(
  title: "Baffle Throat Damping in Brass Cavities",
  description: "Dual-theme Typst diagrams swapped purely via CSS.",
)

= Baffle Throat Damping in Brass Cavities

#html.p(class: "note-meta")[
  Technical Note AC-042 · Instrumentation Division · Toggle *Light / Dark Mode* in the
  header to watch both Typst-compiled PNG figures swap instantaneously with zero flash.
]

Each diagram below is rendered twice at build time by `themed-img` (once with
`dark: false` and once with `dark: true`), using separate light and dark palettes
for strokes, gridlines, fills, and callout accents instead of crude CSS color inversion.

#lab-figure(
  1,
  [Measured frequency response of the baffled Helmholtz throat versus an open brass cavity, highlighting the primary $f_0 = 412 "Hz"$ peak and $-3 "dB"$ bandwidth.],
  themed-img(resonance-curve, alt: "Damped acoustic resonance curve with primary and overtone peaks"),
)

Narrowing the throat aperture shifts the fundamental resonance down by 24 Hz while
sharpening the quality factor to $Q = 14.2$. The bench schematic below documents the
probe geometry used across all Alder Creek test runs.

#lab-figure(
  2,
  [Cross-section schematic of the fictional Model AC-7 Resonator Cavity Probe showing exciter coil, acoustic wavefronts, standing-wave pressure node, and piezo pickup bus.],
  themed-img(cavity-probe, alt: "Schematic of the Model AC-7 Resonator Cavity Probe"),
)
