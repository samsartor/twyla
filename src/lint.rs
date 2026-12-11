//! Lints over each page's emitted HTML.
//!
//! After a render, every page's final HTML (what `twyla build` writes and
//! `twyla serve` serves) runs through [`LINTS`]. A lint reads the page through
//! a [`Page`]: its output path, raw HTML, twyla `document` metadata, and a
//! lazily parsed [`crate::html`] tree, so a page no lint needs is never
//! parsed. Findings become warnings in twyla's usual diagnostic style,
//! attributed to the page's source file. Lints never fail a build.
//!
//! Adding a lint is one `fn(&Page, &mut Vec<Finding>)` plus an entry in
//! [`LINTS`]. Today's lints check that a redirecting page's own template
//! actually redirects (`redirect-refresh`, `redirect-canonical`).

use std::cell::OnceCell;

use ecow::eco_format;
use typst::World;
use typst::diag::SourceDiagnostic;
use typst::syntax::{Span, SyntaxKind};

use crate::document::ResolvedDocument;
use crate::html::{Element, Node, parse_html};

/// One page's emitted HTML, as a lint sees it.
pub struct Page<'a> {
    /// The page's bundle output path, e.g. `blog/post/index.html`.
    pub output_path: &'a str,
    /// The page's final HTML.
    pub html: &'a str,
    /// The page's twyla `document` metadata.
    pub meta: &'a ResolvedDocument,
    dom: OnceCell<Node>,
}

impl<'a> Page<'a> {
    pub fn new(output_path: &'a str, html: &'a str, meta: &'a ResolvedDocument) -> Self {
        Self {
            output_path,
            html,
            meta,
            dom: OnceCell::new(),
        }
    }

    /// The page's parsed HTML, parsed on first use.
    pub fn dom(&self) -> &Node {
        self.dom.get_or_init(|| parse_html(self.html))
    }

    /// Every element in document order.
    pub fn elements(&self) -> Vec<&Element> {
        fn walk<'n>(node: &'n Node, out: &mut Vec<&'n Element>) {
            let children = match node {
                Node::Document(children) => children,
                Node::Element(el) => {
                    out.push(el);
                    &el.children
                }
                _ => return,
            };
            for child in children {
                walk(child, out);
            }
        }
        let mut out = Vec::new();
        walk(self.dom(), &mut out);
        out
    }
}

/// One problem a lint found on a page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub message: String,
    pub hint: Option<String>,
}

/// A named check over one page's HTML.
pub struct Lint {
    /// Shown with each finding, e.g. `redirect-refresh`.
    pub name: &'static str,
    pub check: fn(&Page, &mut Vec<Finding>),
}

/// Every lint, run on every page.
pub const LINTS: &[Lint] = &[
    Lint {
        name: "redirect-refresh",
        check: redirect_refresh,
    },
    Lint {
        name: "redirect-canonical",
        check: redirect_canonical,
    },
];

/// Run [`LINTS`] on one page, as warnings at `span` (see [`page_span`]).
pub fn lint_page(page: &Page, span: Span) -> Vec<SourceDiagnostic> {
    let mut out = Vec::new();
    for lint in LINTS {
        let mut findings = Vec::new();
        (lint.check)(page, &mut findings);
        for finding in findings {
            let mut diag = SourceDiagnostic::warning(
                span,
                eco_format!(
                    "`/{}`: {} [{}]",
                    page.output_path,
                    finding.message,
                    lint.name
                ),
            );
            if let Some(hint) = finding.hint {
                diag = diag.with_hint(hint);
            }
            out.push(diag);
        }
    }
    out
}

/// Where to point a page's lint warnings: the first markup of its source file
/// (usually its `#set document(..)`), or nowhere if the source is unknown.
pub fn page_span(world: &dyn World, meta: &ResolvedDocument) -> Span {
    meta.source
        .and_then(|id| world.source(id).ok())
        .and_then(|source| {
            source
                .root()
                .children()
                .find(|node| !node.kind().is_trivia() && node.kind() != SyntaxKind::Hash)
                .map(|node| node.span())
        })
        .unwrap_or(Span::detached())
}

const REDIRECT_HINT: &str = "add `#redirect-head()` to the template's `<head>`, \
                             or render redirecting pages with `#redirect-page()`";

/// A redirecting page must carry `<meta http-equiv="refresh">` to its target,
/// or static hosts without `_redirects` support never send visitors there.
fn redirect_refresh(page: &Page, out: &mut Vec<Finding>) {
    let Some(target) = &page.meta.redirect else {
        return;
    };
    let target = target.0.as_str();
    let urls: Vec<&str> = page
        .elements()
        .into_iter()
        .filter(|el| {
            el.name == "meta"
                && el
                    .attrs
                    .get("http-equiv")
                    .is_some_and(|v| v.eq_ignore_ascii_case("refresh"))
        })
        .map(|el| el.attrs.get("content").map_or("", |c| refresh_url(c)))
        .collect();
    let message = match urls.as_slice() {
        [] => format!("redirects to `{target}` but has no `<meta http-equiv=\"refresh\">`"),
        urls if urls.contains(&target) => return,
        [url, ..] => format!(
            "redirects to `{target}` but its `<meta http-equiv=\"refresh\">` points to `{url}`"
        ),
    };
    out.push(Finding {
        message,
        hint: Some(REDIRECT_HINT.into()),
    });
}

/// A redirecting page should name its target as canonical, so crawlers that
/// do index the stub credit the target.
fn redirect_canonical(page: &Page, out: &mut Vec<Finding>) {
    let Some(target) = &page.meta.redirect else {
        return;
    };
    let target = target.0.as_str();
    let hrefs: Vec<&str> = page
        .elements()
        .into_iter()
        .filter(|el| {
            el.name == "link"
                && el
                    .attrs
                    .get("rel")
                    .is_some_and(|rel| rel.split_ascii_whitespace().any(|r| r == "canonical"))
        })
        .map(|el| el.attrs.get("href").map_or("", String::as_str))
        .collect();
    let message = match hrefs.as_slice() {
        [] => format!("redirects to `{target}` but has no `<link rel=\"canonical\">`"),
        hrefs if hrefs.contains(&target) => return,
        [href, ..] => {
            format!("redirects to `{target}` but its `<link rel=\"canonical\">` points to `{href}`")
        }
    };
    out.push(Finding {
        message,
        hint: Some(REDIRECT_HINT.into()),
    });
}

/// The URL of a refresh `content` value: `0; url=/x` → `/x`. Accepts the
/// spec's loose forms (`URL=`, quotes, spaces around `=`); a bare delay
/// (a plain reload) yields `""`.
fn refresh_url(content: &str) -> &str {
    let Some((_, rest)) = content.split_once([';', ',']) else {
        return "";
    };
    let rest = rest.trim_start();
    let rest = match rest.get(..3) {
        Some(key) if key.eq_ignore_ascii_case("url") => {
            match rest[3..].trim_start().strip_prefix('=') {
                Some(rest) => rest.trim_start(),
                None => rest,
            }
        }
        _ => rest,
    };
    let rest = match rest.chars().next() {
        Some(q @ ('"' | '\'')) => rest[1..].split(q).next().unwrap_or(""),
        _ => rest,
    };
    rest.trim()
}

#[cfg(test)]
mod tests {
    use typst::foundations::Content;

    use super::*;
    use crate::document::{Redirect, RedirectStatus};

    fn meta(redirect: Option<&str>) -> ResolvedDocument {
        ResolvedDocument {
            output: "pointx/index.html".into(),
            title: None,
            date: None,
            description: None,
            kind: "page".into(),
            extra: typst::foundations::Value::None,
            draft: false,
            redirect: redirect.map(|r| Redirect(r.into())),
            redirect_status: RedirectStatus(302),
            own_root: true,
            body: Content::empty(),
            source: None,
        }
    }

    /// The messages of every finding on `head` (wrapped in a page).
    fn lint(redirect: Option<&str>, head: &str) -> Vec<String> {
        let meta = meta(redirect);
        let html = format!("<!DOCTYPE html><html><head>{head}</head><body><p>hi</p></body></html>");
        lint_page(
            &Page::new("pointx/index.html", &html, &meta),
            Span::detached(),
        )
        .into_iter()
        .map(|d| d.message.to_string())
        .collect()
    }

    const GOOD: &str = r#"<link rel="canonical" href="/new/?a=1&amp;b=2"><meta http-equiv="refresh" content="0; url=/new/?a=1&amp;b=2">"#;

    #[test]
    fn redirect_with_both_tags_is_clean() {
        assert_eq!(lint(Some("/new/?a=1&b=2"), GOOD), Vec::<String>::new());
    }

    #[test]
    fn plain_page_is_never_linted() {
        assert_eq!(lint(None, ""), Vec::<String>::new());
    }

    #[test]
    fn missing_refresh_and_canonical() {
        let found = lint(Some("/new/"), "<title>x</title>");
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found[0].contains("no `<meta http-equiv=\"refresh\">`"));
        assert!(found[0].ends_with("[redirect-refresh]"));
        assert!(found[0].starts_with("`/pointx/index.html`"));
        assert!(found[1].contains("no `<link rel=\"canonical\">`"));
        assert!(found[1].ends_with("[redirect-canonical]"));
    }

    #[test]
    fn mismatched_refresh() {
        let found = lint(
            Some("/new/"),
            r#"<link rel="canonical" href="/new/"><meta http-equiv="Refresh" content="0;URL='/old/'">"#,
        );
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("points to `/old/`"), "{found:?}");
        assert!(found[0].ends_with("[redirect-refresh]"));
    }

    #[test]
    fn mismatched_canonical() {
        let found = lint(
            Some("/new/"),
            r#"<link rel="canonical" href="/elsewhere/"><meta http-equiv="refresh" content="0; url=/new/">"#,
        );
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("points to `/elsewhere/`"), "{found:?}");
        assert!(found[0].ends_with("[redirect-canonical]"));
    }

    #[test]
    fn refresh_url_forms() {
        assert_eq!(refresh_url("0; url=/x"), "/x");
        assert_eq!(refresh_url("0;URL = '/x'"), "/x");
        assert_eq!(refresh_url("5, url=\"https://a.b/?c\""), "https://a.b/?c");
        assert_eq!(refresh_url("0; /x"), "/x");
        assert_eq!(refresh_url("30"), "");
    }
}
