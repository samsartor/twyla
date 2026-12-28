// README header teaser graphic, inspired by the twyla.dev homepage hero
// ("Everything is Typst." + the "Fun Facts!" source -> rendered preview).
//
// Compiled for both light and dark GitHub themes by `just doc2readme`:
//   typst compile --root doc --input theme=light doc/readme-teaser.typ doc/readme-teaser-light.svg
//   typst compile --root doc --input theme=dark  doc/readme-teaser.typ doc/readme-teaser-dark.svg

#import "@preview/cetz:0.5.2"
#import "grabber.typ": grabber, grabber-canvas, grabber-grad

#let theme = sys.inputs.at("theme", default: "light")
#let is-dark = theme == "dark"

// Homepage palette (mirrors doc/sass/main.sass).
#let c-bg      = if is-dark { rgb("#161819") } else { rgb("#f3f0e9") }
#let c-fg      = if is-dark { rgb("#e9ece7") } else { rgb("#252824") }
#let c-muted   = if is-dark { rgb("#9ca39a") } else { rgb("#656a63") }
#let c-border  = if is-dark { rgb("#303534") } else { rgb("#d6d2c8") }
#let c-accent  = if is-dark { rgb("#65cdd0") } else { rgb("#167d81") }
#let c-copper  = if is-dark { rgb("#e69361") } else { rgb("#a9562e") }
#let c-glow    = if is-dark { rgb(77, 203, 205, 13%) } else { rgb(84, 197, 199, 20%) }
#let c-orbit   = if is-dark { rgb(101, 205, 208, 22%) } else { rgb(22, 125, 129, 22%) }
#let c-shadow  = color.mix((c-accent, 30%), (c-border, 70%))

// Bench (code editor) palette — always dark, matching `.hero-specimen`.
#let c-bench       = rgb("#0e1111")
#let c-bench-edge  = rgb("#3a4440")
#let c-bar-edge    = rgb("#35403b")
#let c-bar-text    = rgb("#8d9890")
#let c-dots        = rgb("#657069")
#let c-code        = rgb("#e8ece7")
#let c-lineno      = rgb("#536059")
#let c-syn-muted   = rgb("#929d96")
#let c-syn-key     = rgb("#70d4d3")
#let c-syn-value   = rgb("#efb16d")
#let c-syn-mark    = rgb("#eb8d5b")

// Rendered preview paper palette — always warm paper, matching `.specimen-result`.
#let c-paper       = rgb("#f4f0e4")
#let c-paper-ink   = rgb("#272b27")
#let c-paper-muted = rgb("#777b74")
#let c-paper-rule  = rgb("#c9c7bd")

#let mono-font  = ("Iosevka", "DejaVu Sans Mono")
#let sans-font  = ("Iosevka Aile", "DejaVu Sans")
#let serif-font = ("Libertinus Serif", "Noto Serif", "Liberation Serif")

#let canvas-w = 672pt
#let canvas-h = 368pt

#set page(
  width: canvas-w,
  height: canvas-h,
  margin: 0pt,
  fill: none,
)

// Tinted, semi-transparent grabber gradients for orbiting icons and paper watermark.
#let muted-grad = if is-dark {
  gradient.linear(rgb(92, 198, 232, 62%), rgb(232, 167, 108, 62%), relative: "parent", space: oklch)
} else {
  gradient.linear(rgb(92, 198, 232, 68%), rgb(232, 167, 108, 68%), relative: "parent", space: oklch)
}

#let watermark-grad = gradient.linear(
  rgb(92, 198, 232, 55%),
  rgb(232, 167, 108, 55%),
  relative: "parent",
  space: oklch,
)

#let orbit-tongs(theta: 0deg, phi: 30deg, scale-factor: 100%) = {
  scale(scale-factor, reflow: true, grabber-canvas(
    theta: theta,
    phi: phi,
    color: muted-grad,
    ht: 0.65mm,
    st: 1.75mm,
    gt: 0.9mm,
  ))
}

// Syntax-highlighted source line for the specimen code pane.
#let tok(color, s) = text(fill: color, raw(s))
#let code-line(num, body) = {
  box(width: 17pt, text(fill: c-lineno, raw(num)))
  body
}

// Left pane: dark code editor showing `content/main.typ`.
#let specimen-source = align(left, {
  set text(font: mono-font, size: 7.9pt, fill: c-code)
  set smartquote(enabled: false)
  show raw: set text(font: mono-font, size: 7.9pt)
  block(width: 100%, height: 100%, {
    // Window chrome bar
    block(
      width: 100%,
      height: 24pt,
      inset: (x: 11pt),
      stroke: (bottom: 0.75pt + c-bar-edge),
      grid(
        columns: (1fr, auto, 1fr),
        align: (left + horizon, center + horizon, right + horizon),
        text(size: 6.5pt, fill: c-dots, tracking: 1.6pt)[● ● ●],
        text(size: 7.2pt, fill: c-bar-text)[content/main.typ],
        [],
      ),
    )
    // Source code
    block(
      width: 100%,
      inset: (left: 12pt, right: 10pt, top: 15pt, bottom: 10pt),
      {
        set par(leading: 0.88em)
        code-line("1", tok(c-syn-muted, "#set document("))
        linebreak()
        code-line("2", {
          raw("  ")
          tok(c-syn-key, "title")
          raw(": ")
          tok(c-syn-value, "\"My Blog\"")
          raw(",")
        })
        linebreak()
        code-line("3", tok(c-syn-muted, ")"))
        linebreak()
        code-line("4", [])
        linebreak()
        code-line("5", {
          tok(c-syn-mark, "=")
          raw(" Fun Facts!")
        })
        linebreak()
        code-line("6", {
          tok(c-syn-muted, "- ")
          raw("Written entirely in ")
          tok(c-syn-key, "#emph[Typst]")
          raw(".")
        })
        linebreak()
        code-line("7", {
          tok(c-syn-muted, "- ")
          raw("Can show equations like ")
          tok(c-syn-muted, "$")
          tok(c-syn-value, "sqrt")
          tok(c-syn-muted, "(")
          tok(c-syn-value, "b^2 - 4 a c")
          tok(c-syn-muted, ")$")
          raw(".")
        })
      },
    )
  })
})

// Right pane: tilted warm-paper rendered site preview.
#let specimen-result = align(left, {
  box(
    width: 100%,
    height: 100%,
    clip: true,
    {
      // Soft shadow under the tilted paper sheet
      place(
        center + horizon,
        dx: -3pt,
        dy: 4pt,
        rotate(
          2.6deg,
          rect(
            width: 222pt,
            height: 148pt,
            radius: 2.5pt,
            fill: rgb(0, 0, 0, 36%),
          ),
        ),
      )
      // Tilted paper sheet
      place(
        center + horizon,
        dx: 0pt,
        dy: 1pt,
        rotate(
          2.6deg,
          block(
            width: 222pt,
            height: 148pt,
            radius: 2.5pt,
            fill: c-paper,
            clip: true,
            {
              // Decorative tongs watermark tucked along the upper-right edge
              place(
                top + right,
                dx: 22pt,
                dy: 26pt,
                rotate(
                  -170deg,
                  scale(54%, reflow: true, grabber-canvas(
                    theta: -18deg,
                    phi: 42deg,
                    color: watermark-grad,
                  )),
                ),
              )
              // Page content
              align(left, block(
                width: 100%,
                inset: (x: 14pt, y: 12pt),
                {
                  // Mini navbar
                  grid(
                    columns: (1fr, auto),
                    align: (left + horizon, right + horizon),
                    text(font: serif-font, weight: "bold", size: 8.6pt, fill: c-paper-ink)[My Blog],
                    text(font: mono-font, size: 6.2pt, fill: c-paper-muted)[Archive#h(8pt)About],
                  )
                  v(5pt)
                  line(length: 100%, stroke: 0.7pt + c-paper-rule)
                  v(14pt)
                  text(font: serif-font, size: 22pt, fill: c-paper-ink)[Fun Facts!]
                  v(8pt)
                  set text(font: sans-font, size: 8.5pt, fill: c-paper-ink)
                  set par(leading: 0.62em)
                  set list(indent: 2pt, body-indent: 5pt, spacing: 6pt)
                  [
                    - Written entirely in #emph[Typst].
                    - Can show equations like $sqrt(b^2 - 4 a c)$.
                  ]
                },
              ))
            },
          ),
        ),
      )
    },
  )
})

// Specimen card (source + rendered preview) with tilted frame and hard offset shadow.
#let specimen-card = {
  let card-w = 524pt
  let card-h = 166pt
  let card-box = block(
    width: card-w,
    height: card-h,
    fill: c-bench,
    stroke: 0.9pt + c-bench-edge,
    radius: 6pt,
    clip: true,
    grid(
      columns: (280pt, 1fr),
      rows: (card-h,),
      specimen-source,
      specimen-result,
    ),
  )

  box(
    width: card-w + 24pt,
    height: card-h + 24pt,
    {
      // Twyla's signature hard geometric offset shadow
      place(
        center + horizon,
        dx: 7.5pt,
        dy: 7.5pt,
        rotate(
          -1.2deg,
          rect(
            width: card-w,
            height: card-h,
            radius: 6pt,
            fill: c-shadow,
          ),
        ),
      )
      // Foreground tilted specimen card
      place(
        center + horizon,
        rotate(-1.2deg, card-box),
      )
    },
  )
}

// Main rounded teaser canvas (inset by 0.5pt so the 1pt border stays unclipped).
#pad(0.5pt, block(
  width: canvas-w - 1pt,
  height: canvas-h - 1pt,
  radius: 12pt,
  fill: c-bg,
  stroke: 1pt + c-border,
  clip: true,
  {
    // 1. Subtle radial teal glow behind the headline
    place(
      top + center,
      dy: -46pt,
      ellipse(
        width: 480pt,
        height: 260pt,
        fill: gradient.radial(
          (c-glow, 0%),
          (c-glow.transparentize(100%), 100%),
        ),
      ),
    )

    // 2. Tilted elliptical orbit rings
    place(
      top + center,
      dy: 20pt,
      rotate(
        -11deg,
        ellipse(
          width: 560pt,
          height: 145pt,
          stroke: 0.75pt + c-orbit,
        ),
      ),
    )
    place(
      top + center,
      dy: -22pt,
      rotate(
        16deg,
        ellipse(
          width: 690pt,
          height: 215pt,
          stroke: 0.75pt + c-orbit,
        ),
      ),
    )

    // 3. Procedural orbiting fireplace-tongs icons (from doc/grabber.typ)
    place(top + left, dx: 24pt, dy: 42pt, orbit-tongs(theta: -82deg, phi: 18deg, scale-factor: 46%))
    place(bottom + left, dx: 12pt, dy: -22pt, orbit-tongs(theta: -39deg, phi: 31deg, scale-factor: 36%))
    place(top + right, dx: -24pt, dy: 34pt, orbit-tongs(theta: 4deg, phi: 46deg, scale-factor: 42%))
    place(bottom + right, dx: -12pt, dy: -20pt, orbit-tongs(theta: 47deg, phi: 62deg, scale-factor: 36%))
    place(top + left, dx: 144pt, dy: 12pt, orbit-tongs(theta: 90deg, phi: 38deg, scale-factor: 27%))
    place(top + right, dx: -144pt, dy: 14pt, orbit-tongs(theta: 133deg, phi: 24deg, scale-factor: 27%))

    // 4. Foreground hero copy + specimen card
    place(
      top + center,
      dy: 18pt,
      align(center, stack(
        dir: ttb,
        spacing: 0pt,
        // Brand eyebrow with Twyla's two-tone teal/copper accent rule
        stack(
          dir: ttb,
          spacing: 3.5pt,
          text(
            font: mono-font,
            weight: "bold",
            size: 11pt,
            tracking: 0.1em,
            fill: c-fg,
          )[TWYLA],
          box(width: 34pt, height: 2pt, clip: true, radius: 1pt, {
            place(left, rect(width: 23pt, height: 2pt, fill: c-accent))
            place(right, rect(width: 11pt, height: 2pt, fill: c-copper))
          }),
        ),
        v(15pt),
        // Hero title
        text(
          font: mono-font,
          weight: "bold",
          size: 38pt,
          tracking: -0.05em,
          fill: c-fg,
        )[Everything is #text(fill: c-copper)[Typst].],
        v(15pt),
        // Tagline
        text(
          font: sans-font,
          size: 11.2pt,
          fill: c-muted,
        )[Write static website content, templates, and logic in one expressive language.],
        v(18pt),
        // Tilted source -> rendered preview specimen
        specimen-card,
      )),
    )
  },
))
