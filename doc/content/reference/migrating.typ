#set document(
  title: "Migrating an existing site",
  description: "Diff-driven conversion from Zola or Hugo to Twyla using twyla convert and twyla md2typ.",
  kind: "reference",
  extra: (group: "Concepts", order: 5),
)

= Migrating an existing site <migrating>

Twyla includes a diff-driven conversion harness (`twyla convert`) for porting
existing Zola or Hugo sites without rewriting blind. Instead of overwriting
your current site's `public/` directory, `twyla convert` compiles your Typst
port in memory, diffs every rendered HTML page against the existing site's
output, and audits internal links.

The typical porting loop:

+ *Generate the ground truth*: build your existing site with its current SSG
  (e.g. `zola build --drafts` or `hugo`) so `public/` holds the reference HTML
  (or pass `--ground-truth <dir>`).
+ *Scaffold Typst drafts*: run
  `twyla convert --from zola --base-url https://example.com` (or
  `--from hugo`). Twyla writes sibling `.typ` drafts for missing Markdown pages
  without clobbering existing `.typ` files. To translate a single file without
  touching disk, use `twyla md2typ <file.md>`.
+ *Build your templates*: write reusable components and a `template(body, ..)`
  wrapper in `templates/lib.typ`.
+ *Verify and iterate*: run
  `twyla convert --verify --base-url https://example.com` (narrowing to one
  page with `--only <slug>`). `--verify` is read-only and exits `0` once all
  diffs and link checks pass (`1` on findings, `2` on compile/setup errors).

The HTML diff compares structure with whitespace relaxed, compares `<pre>`
blocks by text content only (ignoring syntax-highlight token spans), and
relaxes fingerprinted asset URL attributes while proving they resolve via the
link audit (page `<a href>` links remain strict). See
#link(<cli-convert>)[`twyla convert`] for the full flag list.

== Conversion gotchas <migrating-gotchas>

Common impedance mismatches between CommonMark/Zola and Typst's HTML export:

- *Inline custom elements split paragraphs (`box()`)*: unknown tags emitted with
  `html.elem` default to block, splitting the surrounding `<p>`. The importer
  auto-boxes mid-paragraph custom elements, but wrap custom-element helpers you
  write yourself — and standalone open/close custom elements that CommonMark
  wraps in `<p>` — in `box(...)` so they stay inline:

  ```typ
  #box(html.elem("col-s", attrs: (value: "460nm"), [460nm]))
  ```

- *Bare HTML blocks get `<p>`-wrapped (`raw-html()`)*: Typst wraps a lone
  inline or void element (such as a standalone `<span>` or `<br>`) in `<p>`,
  while `block()` adds `style="display:block"`. Use #link(<raw-html>)[`raw-html`]
  when the ground truth expects a bare block element:

  ```typ
  #raw-html("<br>")
  ```

- *Smart quotes*: Typst applies smart quotes to markup (not string literals).
  Use `#set smartquote(enabled: false)` inside scopes like site chrome that
  need straight quotes. In body text, an apostrophe after a digit becomes a
  prime `′` (e.g. `P3's` → `P3′s`); replace it with an explicit curly
  apostrophe (`P3’s`) on the affected page.

- *Shadowing the `asset` module*: a shortcode parameter named `asset:` shadows
  the global #link(<asset>)[`asset`] module inside that function. Bind a helper
  at module scope before the shortcode:

  ```typ
  #let asset-url(path) = asset.file(path).url()
  ```

- *Unpadded dates*: Zola prints dates without zero-padding (e.g. `2023-2-6`).
  Match it with:

  ```typ
  #d.display("[year]-[month padding:none]-[day padding:none]")
  ```

- *Syntax highlighting*: `<pre>` blocks are diffed text-only (ignore
  token-level `attr-drift` warnings), but Typst does not emit inline
  `color`/`background-color` on `<pre>` or read Zola's `highlight_theme`. Style
  `pre` in CSS/Sass and apply a TextMate theme with
  `#set raw(theme: "/templates/Some.tmTheme")`.

- *Zola `aliases`*: aliases are not converted automatically. Recreate each
  alias as an inline `#document(output: "/old/path/index.html", redirect: "/new/")[]`
  rendered through a template that emits the redirect `<head>` tags (see
  #link(<redirects>)[Redirects]).
