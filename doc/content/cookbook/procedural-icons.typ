#import template: cookbook-intro, cookbook-example
#set document(
  title: "Procedural Icons",
  description: "Draw an icon once in CeTZ, render rotated variants inline with html.frame, and compile /favicon.svg with asset.typst.",
  kind: "cookbook",
  extra: (group: "Graphics", order: 1, dir: "cookbook/procedural-icons"),
)

= Procedural Icons <cookbook-procedural-icons>

#cookbook-intro(
  [Draws a compass icon in CeTZ, places rotated and recolored copies inline with `html.frame`, and compiles `/favicon.svg` via `asset.typst`. The Preview tab icon below is that generated favicon.],
  inspired-by: [Twyla's procedural tongs icon (#link("https://github.com/samsartor/twyla/blob/main/doc/grabber.typ")[`grabber.typ`] and #link("https://github.com/samsartor/twyla/blob/main/doc/templates/theme.typ")[`theme.typ`]).],
)

#cookbook-example("../cookbook/procedural-icons", title: "Procedural Icons")
