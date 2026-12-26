# test_site

twyla's integration fixture — a small, self-contained, turn-key twyla
project used by `tests/site.rs`. It is **not** samsartor.com: its
templates are deliberately independent so the tests prove twyla's
engine primitives (bundle routing, `sys.inputs.base_url`, `raw-html`)
aren't hardcoded to one site.

What each page exercises:

- `templates/lib.typ` — automatic template entry point exporting
  `template(body, ..)` (wrapping `root` and `post` pages) and shared helpers
  via the global `template` module.
- `content/main.typ` — home page (default kind `root`); cross-document post
  enumeration via `documents()` and `#import template: post-list`.
- `content/hello.typ` — `kind: "post"` wrapped automatically by `template`;
  headings + auto-slug ids, an intra-document anchor link
  (label → fragment-only href), lists, fenced code.
- `content/diagram-demo.typ` — `read()` of a colocated asset spliced through
  `#template.inline-svg(...)` and the `raw-html` builtin.
- `content/_picture.typ` — underscore-prefixed; must be skipped by the
  scanner.
- `static/style.css` — verbatim static-file copy.

Run with `cargo test`. Pages whose features twyla doesn't implement yet
(nested sections, asset fingerprinting, feeds) have `#[ignore]`d tests
in `tests/site.rs` that serve as the executable to-do list.
