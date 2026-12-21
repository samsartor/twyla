// test_site template entry point.
//
// Automatically loaded by twyla (`templates/lib.typ`) and exposed to content
// pages as the global `template` module. Exports `root-template` (for
// `content/main.typ`) and `post-template` (for `kind: "post"` pages); leaf
// `"page"` fixtures intentionally have no `page-template` so they stay
// unwrapped.

#import "helpers.typ": *
#import "home.typ": home-template as root-template, post-list
#import "page.typ": page-template as post-template
