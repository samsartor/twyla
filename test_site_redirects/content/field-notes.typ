#import "/templates/page.typ": page-template
#set document(
  title: "Field Notes <draft>",
  kind: "post",
  date: datetime(year: 2026, month: 6, day: 1),
  extra: (topic: "hiking"),
  redirect: "https://example.com/field-notes/?a=1&b=2",
)
#show: page-template

This body is rendered by the template.
