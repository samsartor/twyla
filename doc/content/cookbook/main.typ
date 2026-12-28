#import template: cookbook-cards
#set document(
  title: "Cookbook",
  description: "Small standalone Twyla projects showing practical patterns: procedural icons, dual-theme figures, shared resume PDFs, tag pages, feeds, citations, slide decks, and interactive TypeScript.",
  kind: "cookbook",
  extra: (order: 0),
)

= Cookbook <cookbook-overview>

Every example below is a complete Twyla project under
#link("https://github.com/samsartor/twyla/tree/main/cookbook")[`cookbook/`] in
the repository. Each preview compiles live during the docs build. Use the tabs
on the left to read the source files, or run `twyla serve --root cookbook/<name>`
locally.

#cookbook-cards()
