// Light/dark color palettes and the `themed-img` helper.
// Each figure function `dark => content` is compiled twice to transparent PNGs
// via `asset.typst`, and CSS swaps `.themed.--light` / `.themed.--dark` with
// zero runtime redraws or color-inversion artifacts.

#let theme-colors = (
  light: (
    fg: rgb("#17212e"),
    muted: rgb("#5c6b7e"),
    grid: rgb("#d7e0ea"),
    surface: rgb("#eef3f8"),
    accent: rgb("#0f6cbd"),
    secondary: rgb("#c84b1a"),
    highlight: rgb("#0d8a7e"),
  ),
  dark: (
    fg: rgb("#e6edf5"),
    muted: rgb("#8a9cb5"),
    grid: rgb("#2a3749"),
    surface: rgb("#1a2433"),
    accent: rgb("#5cb8ff"),
    secondary: rgb("#fb923c"),
    highlight: rgb("#2dd4bf"),
  ),
)

#let theme-palette(dark) = theme-colors.at(if dark { "dark" } else { "light" })

#let themed-img(doc, alt: "", class: none, ppi: 144) = {
  for theme in ("light", "dark") {
    context html.img(
      src: asset.typst(doc(theme == "dark"), format: "png", ppi: ppi).url(),
      alt: alt,
      class: (if class != none { class + " " } else { "" }) + "themed --" + theme,
    )
  }
}
