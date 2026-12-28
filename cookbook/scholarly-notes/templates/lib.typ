// Scholarly notes template: responsive sidenotes/footnotes, numbered MathML
// equations with flattened fences, hover citation popovers, and auto-BibTeX.

#let fn-counter = counter("sidenote")

// Parse `url` (or `doi`) fields from `/references.bib` by citation key.
#let bib-urls = {
  let urls = (:)
  let field(entry, name) = {
    let m = entry.match(regex(`(?i)\b`.text + name + `\s*=\s*[{"]\s*([^}"\s]+)`.text))
    if m != none { m.captures.first().replace("\\", "") }
  }
  for entry in read("/references.bib").split(regex(`\n\s*@`.text)) {
    let k = entry.match(regex(`^\s*@?[A-Za-z]+\s*\{\s*([^,\s]+)\s*,`.text))
    if k == none { continue }
    let url = field(entry, "url")
    if url == none {
      let doi = field(entry, "doi")
      if doi != none { url = "https://example.org/doi/" + doi }
    }
    if url != none { urls.insert(k.captures.first(), url) }
  }
  urls
}

// Keep MathML stretchy fences only around genuinely tall expressions so
// ordinary parentheses like `(alpha)` stay tight and crisp in browsers.
#let math-tall(c) = {
  if type(c) != content { return false }
  let f = c.func()
  if f in (math.frac, math.mat, math.vec, math.cases, math.binom, math.root) { return true }
  if f == math.attach and (c.has("t") or c.has("b")) and c.base.func() == math.op { return true }
  if f == math.attach and c.has("b") and c.has("t") { return true }
  for (_, v) in c.fields() {
    if type(v) == content and math-tall(v) { return true }
    if type(v) == array and v.any(math-tall) { return true }
  }
  false
}

#let mathml-fences(body) = {
  show math.lr: it => if it.size != 100% or math-tall(it.body) { it } else { it.body }
  body
}

// Auto-generated BibTeX citation box derived from the current document metadata.
#let cite-this-work(author: "") = context {
  let title = if document.title != none { plain-text(document.title) } else { "Untitled" }
  let date = document.date
  let year = if date != none { str(date.year()) } else { "2026" }
  let month = if date != none { lower(date.display("[month repr:short]")) } else { none }
  let url = document.url()
  let surname = lower(author.split().last()).replace(regex("[^a-z0-9]"), "")
  let lead-word = lower(title.split().first()).replace(regex("[^a-z0-9]"), "")
  let key = surname + year + lead-word

  let lines = (
    "@misc{" + key + ",",
    "  author = {" + author + "},",
    "  title  = {{" + title + "}},",
    "  year   = {" + year + "},",
  )
  if month != none {
    lines.push("  month  = " + month + ",")
  }
  if url != none {
    lines.push("  url    = {" + url + "},")
  }
  lines.push("}")

  html.elem("section", attrs: (class: "bibtex-box", "aria-label": "Citing this work"), {
    html.h2(class: "bibtex-box__title")[Citing this work]
    html.pre(class: "bibtex-box__code", html.code(lines.join("\n")))
  })
}

// Bottom footnotes list shown on narrow viewports (paired with inline sidenotes).
#let footnotes-section() = context {
  let loc = document.loc()
  if loc == none { return }
  let notes = query(selector(footnote).within(loc))
  if notes.len() == 0 { return }
  html.elem("section", attrs: (class: "footnotes", "aria-label": "Footnotes"), {
    html.h2[Footnotes]
    html.ol({
      for (i, fn) in notes.enumerate() {
        let n = str(i + 1)
        html.li(id: "fn-" + n, {
          mathml-fences(fn.body)
          [ ]
          html.a(class: "fn-back", href: "#fnref-" + n, aria-label: "Back to text")[↩]
        })
      }
    })
  })
}

// Hidden citation payloads consumed by `script/citepop.ts` for hover/tap popovers.
#let cite-refs() = context {
  let loc = document.loc()
  if loc == none { return }
  let keys = query(selector(cite).within(loc))
    .filter(c => c.at("form", default: "normal") == "normal")
    .map(c => c.key)
    .dedup()
  if keys.len() == 0 { return }
  html.elem("div", attrs: (class: "cite-refs", hidden: ""), for k in keys {
    let url = bib-urls.at(str(k), default: none)
    html.elem("div", attrs: if url == none { (:) } else { ("data-url": url) }, {
      {
        // Keep the outer bibliography link intact while flattening any inline URL
        // links emitted by the CSL style so browsers never see nested `<a>` tags.
        show link: it => if type(it.dest) == str { it.body } else { it }
        cite(k, form: "full", style: "ieee")
      }
      if url != none {
        link(url, url.replace(regex("^https?://"), ""))
      }
    })
  })
  asset.js("/script/citepop.ts")
}

// Scholarly content rules: sidenotes + footnotes, MathML fences, and equation numbers.
#let scholarly-rules(body) = {
  fn-counter.update(0)
  counter(math.equation).update(0)

  set math.equation(numbering: "(1)")
  show math.equation.where(block: false): mathml-fences
  show math.equation.where(block: true): it => html.div(class: "eq-row", {
    mathml-fences(it)
    if it.numbering != none {
      html.div(class: "eq-num", context counter(math.equation).display(it.numbering))
    }
  })

  show footnote: it => {
    fn-counter.step()
    context {
      let n = str(fn-counter.get().first())
      html.sup(class: "fn-ref", id: "fnref-" + n, html.a(href: "#fn-" + n, "[" + n + "]"))
      html.span(class: "sidenote", role: "note", {
        html.span(class: "sidenote__num", n + ". ")
        it.body
      })
    }
  }

  body
}

#let template(
  body,
  title: none,
  date: none,
  description: none,
  kind: none,
  extra: (:),
) = {
  let page-title = if title != none { plain-text(title) } else { "Scholarly Notes" }
  let author = if type(extra) == dictionary { extra.at("author", default: none) } else { none }
  let affiliation = if type(extra) == dictionary { extra.at("affiliation", default: none) } else { none }

  html.html(lang: "en", {
    html.head({
      html.meta(charset: "utf-8")
      html.meta(name: "viewport", content: "width=device-width, initial-scale=1")
      if description != none {
        html.meta(name: "description", content: plain-text(description))
      }
      html.title(page-title)
      context html.link(rel: "stylesheet", href: asset.sass("/sass/main.sass").url())
    })
    html.body({
      html.header(class: "topbar", {
        html.nav(class: "topbar__nav", context {
          html.a(class: "topbar__brand", href: document.url("/index.html"))[Institute of Aerostatic Whimsy]
          html.div(class: "topbar__links", {
            html.a(href: document.url("/index.html"))[Field Notes]
            html.a(href: document.url("/bibliography/index.html"))[Bibliography]
          })
        })
      })

      html.main(class: "layout" + if kind == "article" { " layout--sidenotes" } else { "" }, {
        html.article(class: "paper", {
          html.header(class: "paper__head", {
            html.h1(class: "paper__title", title)
            if author != none or affiliation != none or date != none {
              html.div(class: "paper__meta", {
                if author != none { html.span(class: "paper__author", author) }
                if affiliation != none { html.span(class: "paper__affil")[ · #affiliation] }
                if date != none {
                  html.span(class: "paper__date")[ · #date.display("[month repr:long] [year]")]
                }
              })
            }
          })
          scholarly-rules(body)
          if kind == "article" {
            footnotes-section()
            cite-refs()
          }
        })
      })
    })
  })
}
