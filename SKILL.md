---
name: twyla
description: >-
  Build, theme, and debug static websites with Twyla (a Typst-based static site
  generator), or migrate existing Zola and Hugo sites to Twyla using
  `twyla convert`. Use when working in a Twyla project, writing Twyla pages,
  templates, or assets, or porting an existing static site to Twyla.
---

# Twyla

Twyla compiles an entire static website as a single Typst bundle — there is no
configuration file, only Typst code. Because every page shares one compilation,
pages can query other pages' metadata with `documents()`, link across pages and
headings, or generate additional pages inside `#context` loops.

- **Pages**: Each `.typ` file under `content/` becomes a routed page configured
  in code with `#set document(..)` (files starting with `_` are private
  partials). Pages emit HTML through Typst's `html` module, with `raw-html` and
  `plain-text` for literal markup or stripped text.
- **Templates**: Shared layouts and components live in `templates/lib.typ` (or
  `--template <dir|git>`). Its exports become the global `template` module, and
  Twyla automatically wraps each page with its exported `template(body, ..)`
  function, passing the page's document properties (such as `kind`, `title`,
  and `extra`) as named arguments.
- **Assets**: Non-HTML resources (images, SVGs, Sass/SCSS, JS/TS bundles,
  standalone Typst outputs like PDFs or diagrams, and verbatim files/data) go
  through the `asset` module. Assets are content-addressed, built in parallel,
  cached under `.twyla/cache/`, and either placed directly in content to render
  default HTML or resolved contextually via `.url()` or `.read()`. Files under
  `static/` are copied verbatim to the output root.
- **Workflow**: `twyla serve` runs an incremental live-reload dev server;
  `twyla build` writes the static site to `public/`.

## Reference & Examples

Do not guess Twyla APIs or flags — look them up in the reference docs:

- **Rendered reference**: https://twyla.dev/reference/
- **Typst source on GitHub**: https://github.com/samsartor/twyla/blob/main/doc/content/reference/

The docs site is itself built with Twyla, so reading its Typst source (and
[doc/templates/](https://github.com/samsartor/twyla/blob/main/doc/templates/))
gives you both the authoritative reference and a working example of idiomatic
Twyla code. For stock Typst syntax and the `html` module, see the
[Typst reference](https://typst.app/docs/reference/).

Consult the specific reference page you need:

- [Documents & pages](https://twyla.dev/reference/documents/) — project layout, routing, `#set document(..)`, inline documents, redirects
- [Assets](https://twyla.dev/reference/assets/) — `asset.*` constructors, default HTML rendering, `.url()`/`.read()`, output path policies
- [JavaScript & TypeScript](https://twyla.dev/reference/javascript/) — `asset.js` (rolldown), code splitting, asset queries, workers, `import.meta`
- [HTML & templates](https://twyla.dev/reference/templates/) — built-in HTML rules, automatic `template(body, ..)` wrapping, local/Git themes
- [Migrating an existing site](https://twyla.dev/reference/migrating/) — `twyla convert`, diff rules, and CommonMark → Typst gotchas
- [API Extensions](https://twyla.dev/reference/api/) — reflected signatures for `document`, `documents`, `asset.*`, `raw-html`, `plain-text`, `sys.*`
- [CLI](https://twyla.dev/reference/cli/) — global flags, environment variables, `serve`, `build`, `convert`, `md2typ`

## Migrating an Existing Site (Zola / Hugo)

Twyla includes a diff-driven migration harness (`twyla convert`) that compiles
your Typst port in memory, diffs every page against the source SSG's output,
and audits internal links.

### The loop

```bash
zola build --drafts                                        # 1. build ground truth in public/ (or `hugo`)
twyla convert --from zola --base-url https://example.com   # 2. scaffold sibling .typ drafts
#                                                          # 3. build templates/ component library
twyla convert --verify --base-url https://example.com      # 4. diff + link audit; fix; repeat
```

- `--verify` is the read-only gate (`0` = clean, `1` = diff/audit findings, `2` = compile/setup error). Use `--only <slug>` to focus on one route.
- Because the site compiles as a single Typst bundle, clear compile errors first, then drive diffs and link-audit findings to `RESULT: OK`.

### Key migration notes

- **Build a component library, not translated templates.** A line-by-line port
  of Tera/Go templates produces awkward Typst. Split site chrome, reusable UI
  components, and shortcode functions into small modules under `templates/`,
  re-export them from `templates/lib.typ`, and keep `template(body, ..)`
  short (branching on `kind` as needed). Pages are wrapped automatically — do
  not add manual `#show: page-template` calls (use `#import template: ...` for
  helpers).
- **`twyla convert` gives you a starting point, not a maintained source.** Once
  a page is drafted, treat the `.typ` file as yours and edit it directly rather
  than trying to coax the importer into perfection. Avoid `--overwrite` once
  you have hand-edits (it overwrites all drafts); use `twyla md2typ <file.md>`
  to re-translate a single file to stdout instead.
- **Read the diff efficiently.** `-` is expected (ground truth) and `+` is
  Twyla's output. Whitespace is relaxed, `<pre>` compares text-only, and
  sub-resource URL attributes (`src`, `srcset`, stylesheet `href`) are relaxed
  while proven by the link audit; page `<a href>` links remain strict.
- **Do not reimplement built-in HTML rules.** Twyla already auto-slugs heading
  `id`s (an explicit `<label>` wins), adds `rel="noopener external" target="_blank"`
  to external `#link`s, and emits `#image()` and `#asset.*()` as fingerprinted
  assets.
- **Escalate unreasonable diffs.** If the ground truth itself looks wrong (for
  example, rendered HTML stuffed into `<meta name="description">`) or matching
  it requires fighting Typst, flag it to the user rather than engineering a
  brittle workaround.
- **Consider extending `twyla convert` for systemic gaps.** If you run into
  repeated conversion issues (or an unsupported SSG/feature), it may be useful
  to fork Twyla and add custom migration logic directly — flag this option to
  the user and consider opening a PR upstream later.
- **Check [Migrating → Conversion gotchas](https://twyla.dev/reference/migrating/#migrating-gotchas)**
  before debugging CommonMark/Zola mismatches (inline custom elements, bare
  HTML blocks, smart quotes, `asset` parameter shadowing, unpadded dates,
  syntax highlighting, and Zola `aliases`).
