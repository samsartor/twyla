#import "/templates/page.typ": page-template
#set document(
  title: "PointX <paper>",
  kind: "paper",
  date: datetime(year: 2026, month: 6, day: 1),
  extra: (venue: "SIGGRAPH"),
  redirect: "https://pointx-paper.github.io/?a=1&b=2",
)
#show: page-template

This body is rendered by the template.
