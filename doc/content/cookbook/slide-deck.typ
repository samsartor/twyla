#import template: cookbook-intro, cookbook-example
#set document(
  title: "Slide Deck",
  description: "Write an HTML presentation in Typst with multi-step reveals, columns, CeTZ figures, and keyboard navigation.",
  kind: "cookbook",
  extra: (group: "Interactive", order: 7, dir: "cookbook/slide-deck"),
)

= Slide Deck <cookbook-slide-deck>

#cookbook-intro(
  [Builds a keyboard, button, and swipe-navigable HTML slide deck from one Typst file, with `#slide(n: 3, i => ...)` step reveals, `#side-by-side[...]` columns, native math, a CeTZ diagram, URL hash links, and fullscreen mode.],
  inspired-by: [Twyla's #link("https://github.com/samsartor/twyla/tree/presentation")[`presentation` branch] slide deck.],
)

#cookbook-example("../cookbook/slide-deck", title: "Slide Deck")
