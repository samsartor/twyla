#import template: cookbook-intro, cookbook-example
#set document(
  title: "Live Snippets",
  description: "Show Typst source code beside its evaluated HTML output using eval().",
  kind: "cookbook",
  extra: (group: "Graphics", order: 3, dir: "cookbook/live-snippets"),
)

= Live Snippets <cookbook-live-snippets>

#cookbook-intro(
  [Displays a Typst `raw` block on the left and evaluates the same string on the right with `#eval(code.text, mode: "markup")`, passing custom helpers in `scope` and finishing with a short quine.],
  inspired-by: [The specimen panel on #link("https://twyla.dev/")[twyla.dev] and the quine slide from Twyla's #link("https://github.com/samsartor/twyla/tree/presentation")[`presentation` branch].],
)

#cookbook-example("../cookbook/live-snippets", title: "Live Snippets")
