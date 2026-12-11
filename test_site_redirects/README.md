Fixture for `tests/redirects.rs`: pages that set `document(redirect: ..)`,
plus a hand-written `static/_redirects` that twyla must merge with its own
rules. (The static file deliberately has no trailing newline.)

- `field-notes.typ` and `templated.typ` (and its inline `/templated-inline/`
  document) use `templates/page.typ`, whose `<head>` emits the meta refresh,
  canonical and noindex tags; their output passes the redirect lints.
- `moved.typ` and the inline `/old/` and `/café space/` documents have no
  template. Twyla renders them with typst's default page, adds nothing, and
  the lints warn.
- `meta-only.typ` holds nothing but `#set document(redirect: ..)`.
