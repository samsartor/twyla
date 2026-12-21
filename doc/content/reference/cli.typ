#import template: page-heading, section-heading
#set document(
  title: "CLI",
  description: "Commands, global flags, and environment variables for twyla serve, build, convert, and md2typ.",
  kind: "reference",
)

#page-heading("Commands & flags", "cli")

The `twyla` CLI operates on the current working directory by default (or the
directory passed to `--root`), requiring a `content/` subdirectory.

#section-heading("Common flags & environment variables", "cli-common", depth: 2)

These global flags apply to `serve`, `build`, and `convert`:

#table(
  columns: 3,
  table.header[Flag][Env var][Description],
  [`--root <PATH>`], [`TWYLA_ROOT`], [Project root directory (defaults to current working directory).],
  [`--base-url <URL>`], [`TWYLA_BASE_URL`], [Site origin and optional path prefix (e.g. `https://example.com/blog`). Exposed as `sys.inputs.base_url`, used for public URLs, same-site link detection, and required by `convert`.],
  [`--template <SOURCE>`], [`TWYLA_TEMPLATE`], [Local template directory (relative to cwd) or remote Git template `remote[#ref][:subdir]`. Defaults to `<root>/templates` when `templates/lib.typ` exists.],
  [`--update-template`], [_none_], [Re-fetch a cached remote `--template` under `.twyla/templates/`. Ignored for local or implicit templates.],
  [`--reflect`], [`TWYLA_REFLECT`], [Expose the `twyla-reflect` module (`twyla-reflect.describe`) for self-hosting Twyla's own reference docs. Off by default.],
  [`--test-examples`], [`TWYLA_TEST_EXAMPLES`], [Expose the `twyla-examples` module (`twyla-examples.compile-example`) to compile-check `example` code blocks. Off by default.],
)

#section-heading("twyla serve", "cli-serve", depth: 2)

Starts a local development server with live reload, incremental dependency
watching, an in-browser error overlay for compile errors, and real HTTP `30x`
responses for redirecting pages. Keeps the Typst and asset caches warm across
edits.

#table(
  columns: 3,
  table.header[Flag][Default][Description],
  [`--host <HOST>`], [`127.0.0.1`], [Host or IP address to bind. Ignored when `--bind` is given.],
  [`-p`, `--port <PORT>`], [`1111`], [TCP port to bind. Ignored when `--bind` is given.],
  [`-b`, `--bind <HOST:PORT>`], [_none_], [Full bind address, overriding `--host` and `--port`.],
)

#section-heading("twyla build", "cli-build", depth: 2)

Compiles every page under `content/`, builds every referenced asset, copies
`static/`, merges `_redirects` when needed, and writes the static site to disk.
Existing files in the output directory are overwritten in place; unrelated
files are not deleted (except a stale Twyla-generated `_redirects` when no
redirecting pages remain).

#table(
  columns: 3,
  table.header[Flag][Default][Description],
  [`-o`, `--output-dir <DIR>`], [`<root>/public`], [Destination directory for the compiled site.],
)

#section-heading("twyla convert", "cli-convert", depth: 2)

Migration harness for porting an existing Zola or Hugo site to Twyla (see
#link(<migrating>)[Migrating an existing site]). Requires `--base-url` (or
`TWYLA_BASE_URL`). Exits `0` when clean, `1` on diff/audit findings, and `2` on
setup or compile errors.

#table(
  columns: 3,
  table.header[Flag][Default][Description],
  [`--from <zola|hugo>`], [`zola`], [Source static site generator format.],
  [`--verify`], [`false`], [Read-only gate: skip draft generation and only diff + audit against ground truth.],
  [`--overwrite`], [`false`], [Regenerate every `.typ` draft, overwriting existing `.typ` files (conflicts with `--verify`).],
  [`--ground-truth <DIR>`], [`<root>/public`], [Directory containing the source SSG's built HTML to diff against.],
  [`--output-dir <DIR>`], [_none_], [Also write Twyla's compiled HTML here for manual inspection.],
  [`--only <SLUG>`], [_none_], [Scope diffing and auditing to a single route slug.],
  [`-A`, `--above <N>`], [`1`], [Context lines shown above each diff hunk.],
  [`-B`, `--below <N>`], [`1`], [Context lines shown below each diff hunk.],
)

#section-heading("twyla md2typ", "cli-md2typ", depth: 2)

```
twyla md2typ <INPUT.md>
```

Translates a single Markdown file to a Typst draft on stdout without touching
disk, useful for re-translating one file without overwriting hand-edited drafts
across the whole site.
