// Source → live-preview components for the guide and reference docs.
//
// Each `project-example` describes a real mini Twyla project (`files` dict +
// optional `template`). Under Twyla (`--test-examples`), `twyla-examples.project`
// compiles the whole mini-site with Twyla's real compiler, template engine,
// Sass/image/Typst pipelines, and rolldown JS bundler, mounting the result
// under `/examples/<hash>/` for the preview iframe. Under `typlite` (README.md),
// it degrades cleanly to standard syntax-highlighted Markdown code blocks.

#let _in-twyla = "twyla-version" in dictionary(sys)

/// Render a fenced code block with a click-to-copy button on the web, falling
/// back to a plain fenced code block under `typlite` (`README.md`).
#let copy-code(code) = {
  if _in-twyla {
    let copy-icon = raw-html(
      "<svg class=\"copy-icon copy-icon-copy\" viewBox=\"0 0 16 16\" width=\"15\" height=\"15\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.5\" stroke-linecap=\"round\" stroke-linejoin=\"round\" aria-hidden=\"true\"><rect x=\"5.5\" y=\"5.5\" width=\"8\" height=\"8\" rx=\"1.5\"/><path d=\"M3.5 10.5H3a1.5 1.5 0 0 1-1.5-1.5V3A1.5 1.5 0 0 1 3 1.5h6A1.5 1.5 0 0 1 10.5 3v.5\"/></svg>"
    )
    let check-icon = raw-html(
      "<svg class=\"copy-icon copy-icon-check\" viewBox=\"0 0 16 16\" width=\"15\" height=\"15\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"1.75\" stroke-linecap=\"round\" stroke-linejoin=\"round\" aria-hidden=\"true\"><path d=\"M3.25 8.5 6.5 11.75 12.75 4.75\"/></svg>"
    )
    html.div(class: "copy-code", {
      code
      html.div(class: "copy-code-actions", html.elem(
        "button",
        attrs: (
          class: "copy-button",
          type: "button",
          "data-copy-button": "",
          "aria-label": "Copy command",
          title: "Copy to clipboard",
        ),
        {
          copy-icon
          check-icon
        },
      ))
    })
  } else {
    code
  }
}

// Infer a syntax-highlighting language tag from a filename extension.
#let _lang-for(path) = {
  if path.ends-with(".typ") { "typ" }
  else if path.ends-with(".sass") { "sass" }
  else if path.ends-with(".scss") { "scss" }
  else if path.ends-with(".css") { "css" }
  else if path.ends-with(".ts") { "ts" }
  else if path.ends-with(".tsx") { "tsx" }
  else if path.ends-with(".js") { "js" }
  else if path.ends-with(".jsx") { "jsx" }
  else if path.ends-with(".html") { "html" }
  else if path.ends-with(".json") { "json" }
  else if path.ends-with(".xml") { "xml" }
  else if path.ends-with(".svg") { "xml" }
  else { none }
}

// Extract displayable text + language from a file value (`str` or `raw`).
// Returns `none` for binary `bytes` values (which aren't shown as source code).
#let _display-file(path, value) = {
  if type(value) == bytes {
    none
  } else if type(value) == str {
    (text: value, lang: _lang-for(path))
  } else if type(value) == content and value.func() == raw {
    let lang = value.at("lang", default: none)
    if lang == none or lang == "example" or lang == "typst" {
      lang = _lang-for(path)
    }
    (text: value.text, lang: lang)
  } else {
    none
  }
}

// Recursively format a list of `/`-separated relative paths into a box-drawing
// tree matching the docs' `tree` blocks (top-level entries flush left, nested
// children connected with `├` / `└` / `│`).
#let _format-tree(entries, prefix: "", top: true) = {
  // Group entries by their leading path segment while preserving insertion order.
  let order = ()
  let children = (:)
  for parts in entries {
    let head = parts.first()
    let rest = parts.slice(1)
    if head not in order {
      order.push(head)
      children.insert(head, ())
    }
    if rest.len() > 0 {
      let list = children.at(head)
      list.push(rest)
      children.insert(head, list)
    }
  }

  let lines = ()
  for (i, name) in order.enumerate() {
    let is-last = i == order.len() - 1
    let sub = children.at(name)
    let is-dir = sub.len() > 0
    let branch = if top { "" } else if is-last { "└ " } else { "├ " }
    let label = if is-dir { name + "/" } else { name }
    lines.push(prefix + branch + label)
    if is-dir {
      let next-prefix = if top { "" } else if is-last { prefix + "  " } else { prefix + "│ " }
      for line in _format-tree(sub, prefix: next-prefix, top: false) {
        lines.push(line)
      }
    }
  }
  lines
}

#let _build-tree(paths) = {
  let split = paths.map(p => p.trim("/").split("/"))
  raw(_format-tree(split).join("\n"), block: true, lang: "tree")
}

/// Render a mini Twyla project as a source → live-preview workbench (on the
/// web) or clean fenced code blocks (in `README.md` via `typlite`).
///
/// - `files`: dictionary mapping project-relative paths (e.g. `"content/main.typ"`)
///   to `raw` blocks, `str`, or `bytes`.
/// - `show-files`: `auto` (all text/raw files in `files`), an array of paths to
///   display, or `none` (hide source files).
/// - `show-tree`: `auto` (show tree when `files` has multiple entries or when
///   `show-files` is a subset), `true`, or `false`.
/// - `preview`: whether to compile the mini-project and embed the live iframe.
/// - `preview-only`: shorthand for hiding both the tree and source files.
/// - `preview-label`: label shown in the preview browser bar.
/// - `template`: optional template source passed like `--template`.
/// - `entry`: output path inside the compiled example site to display.
/// - `height`: optional CSS height/min-height for the preview iframe (e.g. `"26rem"`).
/// - `class`: optional extra CSS class on the outer container.
#let project-example(
  files,
  show-files: auto,
  show-tree: auto,
  preview: true,
  preview-only: false,
  preview-label: "localhost:1111",
  template: none,
  entry: "index.html",
  height: none,
  class: "",
) = {
  let shown-paths = if preview-only or show-files == none {
    ()
  } else if show-files == auto {
    files.keys().filter(k => _display-file(k, files.at(k)) != none)
  } else {
    show-files
  }

  let include-tree = if preview-only {
    false
  } else if show-tree == auto {
    files.len() > 1 or shown-paths.len() < files.len()
  } else {
    show-tree
  }

  let has-source = include-tree or shown-paths.len() > 0

  if _in-twyla {
    let classes = "example-workspace journey-workspace"
    if not preview { classes += " no-preview" }
    if not has-source { classes += " preview-only" }
    if class != "" { classes += " " + class }

    let browser-attrs = if height != none {
      (class: "journey-browser", style: "height: " + height + "; min-height: " + height + ";")
    } else {
      (class: "journey-browser",)
    }

    html.div(class: classes, {
      if has-source {
        html.div(class: "journey-source", {
          if include-tree {
            html.div(class: "journey-panel-bar", html.span(class: "panel-meta", "Project layout"))
            html.div(class: "journey-tree", _build-tree(files.keys()))
          }
          for (i, path) in shown-paths.enumerate() {
            let info = _display-file(path, files.at(path))
            if info != none {
              if include-tree or i > 0 {
                html.div(class: "journey-source-sep")
              }
              html.div(class: "journey-panel-bar", html.span(class: "panel-meta", path))
              html.div(
                class: "journey-code",
                raw(info.text, block: true, lang: info.lang),
              )
            }
          }
        })
      }
      if preview {
        html.div(class: "journey-result", {
          html.div(class: "journey-result-bar", {
            html.span(class: "window-dots", [● ● ●])
            html.span(class: "panel-meta", preview-label)
          })
          context html.div(..browser-attrs, html.iframe(
            src: twyla-examples.project(files, template: template, entry: entry),
            title: preview-label,
          ))
        })
      }
    })
  } else {
    // Markdown / typlite fallback for README.md.
    if has-source {
      if include-tree {
        _build-tree(files.keys())
      }
      for path in shown-paths {
        let info = _display-file(path, files.at(path))
        if info != none {
          heading(level: 3, path)
          raw(info.text, block: true, lang: info.lang)
        }
      }
    }
  }
}
