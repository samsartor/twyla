#import template: cookbook-intro, cookbook-example
#set document(
  title: "Themed Figures",
  description: "Compile CeTZ diagrams twice into light and dark PNGs and swap them in CSS with a theme toggle.",
  kind: "cookbook",
  extra: (group: "Graphics", order: 2, dir: "cookbook/themed-figures"),
)

= Themed Figures <cookbook-themed-figures>

#cookbook-intro(
  [Compiles each CeTZ figure twice (light palette and dark palette) into transparent PNGs via `asset.typst`, then switches between them in CSS when you click the theme toggle.],
  inspired-by: [Light and dark procedural thumbnails and dissertation figures on #link("https://samsartor.com/")[samsartor.com].],
)

#cookbook-example("../cookbook/themed-figures", title: "Themed Figures")
