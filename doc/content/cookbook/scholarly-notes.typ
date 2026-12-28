#import template: cookbook-intro, cookbook-example
#set document(
  title: "Scholarly Notes",
  description: "Margin sidenotes, a shared bibliography with hover citation popovers, numbered MathML equations, and a BibTeX citation box.",
  kind: "cookbook",
  extra: (group: "Academic", order: 6, dir: "cookbook/scholarly-notes"),
)

= Scholarly Notes <cookbook-scholarly-notes>

#cookbook-intro(
  [Turns `#footnote[...]` into margin sidenotes on wide screens and bottom footnotes on narrow screens, adds hover popovers to `@key` citations backed by a shared bibliography page, numbers display MathML equations, and builds a BibTeX block from `document` metadata.],
  inspired-by: [The web dissertation on #link("https://samsartor.com/dissertation/")[samsartor.com/dissertation] and sidenotes and BibTeX blocks on #link("https://blog.lwarfield.dev/")[blog.lwarfield.dev].],
)

#cookbook-example("../cookbook/scholarly-notes", title: "Scholarly Notes")
