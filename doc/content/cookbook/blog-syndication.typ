#import template: cookbook-intro, cookbook-example
#set document(
  title: "Dynamic Blog",
  description: "Generate tag pages in a context loop with inline document() and emit Atom and RSS feeds with asset.feed.",
  kind: "cookbook",
  extra: (group: "Publishing", order: 5, dir: "cookbook/blog-syndication"),
)

= Dynamic Blog <cookbook-blog-syndication>

#cookbook-intro(
  [Reads all posts with `documents()`, generates `/tags/<tag>/index.html` pages in a loop using inline `#document(...)`, and publishes `/atom.xml` and `/rss.xml` with `asset.feed`. When `feed != none`, `template()` returns plain article HTML without page chrome.],
  inspired-by: [Twyla's #link("https://twyla.dev/reference/documents/")[inline documents], #link("https://twyla.dev/reference/assets/#asset-feeds")[`asset.feed`], and feed rendering on #link("https://samsartor.com/")[samsartor.com].],
)

#cookbook-example("../cookbook/blog-syndication", title: "Dynamic Blog")
