// test_site template entry point.
//
// Automatically loaded by twyla (`templates/lib.typ`) and exposed to content
// pages as the global `template` module. Exports `template(body, ..)` to wrap
// `content/main.typ` (`kind: "root"`) and `kind: "post"` pages; leaf `"page"`
// fixtures intentionally return `body` unwrapped.

#import "helpers.typ": *
#import "home.typ": home-template, post-list
#import "page.typ": page-template

#let template(body, kind: none, ..args) = {
  if kind == "root" {
    home-template(body, ..args)
  } else if kind == "post" {
    page-template(body, ..args)
  } else {
    body
  }
}
