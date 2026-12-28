#import template: cookbook-intro, cookbook-example
#set document(
  title: "Interactive Charts",
  description: "Read a CSV in Typst at build time and pass the parsed rows to TypeScript via an asset.js virtual module.",
  kind: "cookbook",
  extra: (group: "Interactive", order: 9, dir: "cookbook/interactive-charts"),
)

= Interactive Charts <cookbook-interactive-charts>

#cookbook-intro(
  [Parses `data/readings.csv` in Typst at build time to render static summary cards, then passes the structured rows into a bundled TypeScript chart with `asset.js(..., modules: ("virtual:weather": data))`.],
  inspired-by: [The interactive charts on #link("https://blog.lwarfield.dev/what-music-does-decision-gemini-like/")[blog.lwarfield.dev] and Twyla's #link("https://twyla.dev/reference/javascript/")[`asset.js` virtual modules].],
)

#cookbook-example("../cookbook/interactive-charts", title: "Interactive Charts")
