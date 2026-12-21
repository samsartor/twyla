#import template: page-heading
#set document(
  title: "Migrating an existing site",
  description: "Diff-driven conversion from Zola or Hugo to Twyla using twyla convert and twyla md2typ.",
  kind: "reference",
)

#page-heading("Migrating an existing site", "migrating")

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
+ *Build your templates*: write reusable components and `{kind}-template`
  wrappers in `templates/lib.typ`.
+ *Verify and iterate*: run
  `twyla convert --verify --base-url https://example.com` (narrowing to one
  page with `--only <slug>`). `--verify` is read-only and exits `0` once all
  diffs and link checks pass (`1` on findings, `2` on compile/setup errors).

The HTML diff compares structure with whitespace relaxed, compares `<pre>`
blocks by text content only (ignoring syntax-highlight token spans), and
relaxes fingerprinted asset URL attributes while proving they resolve via the
link audit (page `<a href>` links remain strict). See
#link(<cli-convert>)[`twyla convert`] for the full flag list.
