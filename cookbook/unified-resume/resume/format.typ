// Print layout shared by `resume.typ` and `cv.typ` using built-in Typst fonts.

#let accent = rgb("#0f766e")
#let ink = rgb("#1c1917")
#let muted = rgb("#57534e")
#let rule-color = rgb("#d6d3d1")

#let show-range(data) = {
  if "start" in data {
    let tail = if data.at("end", default: none) == none { "Present" } else { data.end }
    [#data.start -- #tail]
  }
}

#let entry(data, compact: false) = {
  let heading-line = [
    #if "url" in data {
      link(data.url)[#strong(data.title)]
    } else {
      strong(data.title)
    }
    #if data.kind == "work" [
      #text(fill: muted)[ — #data.employer, #data.where]
    ] else if "hint" in data [
      #text(fill: muted)[ · #data.hint]
    ]
  ]

  block(breakable: false, below: if compact { 0.65em } else { 0.85em })[
    #grid(
      columns: (1fr, auto),
      align: (left, right),
      gutter: 0.75em,
      heading-line,
      text(size: 8.5pt, fill: muted, style: "italic", show-range(data)),
    )
    #v(0.2em)
    #if data.kind == "edu" {
      for deg in data.degrees [
        #deg \
      ]
      if not compact [
        #v(0.2em)
        #text(size: 9.5pt, fill: ink, data.text)
      ]
    } else if "text" in data [
      #text(size: 9.5pt, fill: ink, data.text)
    ]
  ]
}

#let resume-layout(profile, doc, subtitle: none) = {
  set page(
    paper: "us-letter",
    margin: (x: 1.6cm, y: 1.5cm),
    fill: white,
  )
  set text(
    font: "Libertinus Serif",
    size: 10.5pt,
    fill: ink,
    lang: "en",
  )
  set par(leading: 0.6em, spacing: 0.7em, justify: false)

  show heading.where(level: 1): it => {
    v(0.95em, weak: true)
    block(below: 0.55em, sticky: true)[
      #text(
        size: 10.5pt,
        weight: "bold",
        fill: accent,
        tracking: 0.08em,
        upper(it.body),
      )
      #v(-0.45em)
      #line(length: 100%, stroke: 0.6pt + rule-color)
    ]
  }

  // Header
  grid(
    columns: (1fr, auto),
    align: (bottom + left, bottom + right),
    [
      #text(size: 20pt, weight: "bold", fill: ink, profile.name) \
      #text(size: 10pt, fill: accent, weight: "semibold")[
        #profile.role #if subtitle != none [ · #subtitle]
      ]
    ],
    text(size: 8.5pt, fill: muted)[
      #profile.location \
      #link("mailto:" + profile.email)[#profile.email] \
      #link(profile.website)[#profile.website.replace("https://", "")]
    ],
  )
  v(0.35em)
  line(length: 100%, stroke: 1.2pt + accent)
  v(0.35em)

  doc
}
