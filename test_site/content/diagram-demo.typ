#import "/templates/page.typ": *
#import "/templates/lib.typ": inline-svg
#set document(
  title: "Inline SVG via raw-html",
  description: "Exercises read() of a colocated asset + the raw-html builtin.",
  date: datetime(year: 2026, month: 5, day: 24),
  kind: "post",
)
#show: page-template

The figure below is an SVG file colocated under `content/`, read at
compile time and spliced inline through twyla's `raw-html` builtin.

#inline-svg("diagram-demo.svg")
