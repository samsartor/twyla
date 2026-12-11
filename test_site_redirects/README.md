Fixture for `tests/redirects.rs`: pages that set `document(redirect: ..)`,
plus a hand-written `static/_redirects` that twyla must merge with its own
rules. (The static file deliberately has no trailing newline.)

- `pointx.typ`, `moved.typ` and the inline `/old/` document have no template,
  so twyla's default template renders them as redirect pages.
- `templated.typ` (and its inline `/templated-inline/` document) use
  `templates/page.typ`, which calls `redirect-head()`; twyla renders the
  template as usual and its output passes the redirect lints.
