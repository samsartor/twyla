#import template: specimen, callout

#set document(
  title: "Typesetters' Scratchpad — Live Snippets",
  description: "Side-by-side Typst source and live evaluated HTML output.",
)

= Live Evaluated Specimens

Every card below passes a single raw Typst block to `#specimen(...)`. The left pane
syntax-highlights the source text, while the right pane compiles the exact same string
live with `eval(code.text, mode: "markup", scope: ...)`, so documentation and
rendered output impossible to drift apart.

#specimen(title: "1. Formatted Prose & Native Math", ```typ
The *Boreal String* decays smoothly over time,
with harmonic overtones spaced at integer
multiples of $f_0$:

$ H_n (t) = A_0 e^(-gamma t) cos(2 pi n f_0 t) $

When _damping_ $gamma -> 0$, each mode rings
indefinitely.
```)

#specimen(title: "2. Programmatic Spice Ledger", ```typ
#let spices = (
  ("Ember Clove",    "Warm",   "42 g"),
  ("Tide Fennel",    "Briny",  "65 g"),
  ("Glass Cardamom", "Floral", "28 g"),
  ("Cinder Mace",    "Smoky",  "19 g"),
)

#table(
  columns: 3,
  table.header[Spice][Profile][Jar],
  ..for (name, note, jar) in spices {
    ([*#name*], note, jar)
  },
)
```)

#specimen(title: "3. Scoped Custom Components", ```typ
#callout("Pressroom Note", tone: "tip")[
  Helpers passed in `eval`'s `scope` behave
  just like built-in Typst functions:
  - Reusable styled HTML containers
  - Nested *formatting* and `inline code`
]
```)

#specimen(title: "4. Self-Referential Mini Quine", ```typ
#let lines = source.split("\n")
This snippet has *#lines.len() lines* and
*#source.len() characters*, echoing itself:

#for (i, line) in lines.enumerate() [
  #raw(str(i + 1)) #raw(line) \
]
```)
