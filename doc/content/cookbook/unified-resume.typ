#import template: cookbook-intro, cookbook-example
#set document(
  title: "Unified Resume",
  description: "Drive homepage project cards and compiled Resume.pdf / CV.pdf files from one data.typ module.",
  kind: "cookbook",
  extra: (group: "Publishing", order: 4, dir: "cookbook/unified-resume"),
)

= Unified Resume <cookbook-unified-resume>

#cookbook-intro(
  [Keeps career and project entries in one `resume/data.typ` file that renders HTML cards on the homepage while compiling `Resume.pdf`, `CV.pdf`, and a page preview PNG with `asset.typst`. Entries adjust their text using `state("version")`.],
  inspired-by: [The shared resume, CV, and project cards on #link("https://samsartor.com/")[samsartor.com].],
)

#cookbook-example("../cookbook/unified-resume", title: "Unified Resume")
