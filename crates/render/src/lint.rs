//! Lints over each page's emitted HTML.
//!
//! After a render, every page's final HTML (what `twyla build` writes and
//! `twyla serve` serves) runs through [`LINTS`]. A lint reads the page through
//! a [`Page`]: its output path, raw HTML, twyla `document` metadata, its own
//! URL, and a lazily parsed [`twyla_html`] tree, so a page no lint needs is
//! never parsed. Findings become warnings in twyla's usual diagnostic style,
//! attributed to the page's source. Lints never fail a build.
//!
//! Adding a lint is one `fn(&Page, &mut Vec<Finding>)` plus an entry in
//! [`LINTS`]. Today's lints check that a redirecting page's template emits
//! the client-side redirect tags (`redirect-refresh`, `redirect-canonical`).
//! Twyla never writes those tags itself; the hints say exactly what to add.

use std::cell::OnceCell;

use ecow::eco_format;
use typst::World;
use typst::diag::SourceDiagnostic;
use typst::syntax::{Span, SyntaxKind};
use url::Url;

use twyla_asset_feed::FeedFormat;
use twyla_core::project::build_document_url;
use twyla_html::{Element, Node, parse_html};

use crate::document::ResolvedDocument;
use crate::redirect::{PLACEHOLDER_ORIGIN, Redirect};

/// One page's emitted HTML, as a lint sees it.
pub struct Page<'a> {
    /// The page's bundle output path, e.g. `blog/post/index.html`.
    pub output_path: &'a str,
    /// The page's final HTML.
    pub html: &'a str,
    /// The page's twyla `document` metadata.
    pub meta: &'a ResolvedDocument,
    /// The page's own URL, which relative URLs in its HTML resolve against:
    /// under `--base-url` when the site has one, else under a placeholder
    /// origin.
    pub url: Url,
    dom: OnceCell<Node>,
}

impl<'a> Page<'a> {
    pub fn new(
        output_path: &'a str,
        html: &'a str,
        meta: &'a ResolvedDocument,
        base_url: Option<&str>,
    ) -> Self {
        let placeholder = Url::parse(PLACEHOLDER_ORIGIN).expect("placeholder origin");
        let url = build_document_url(base_url, output_path);
        let url = Url::parse(&url)
            .or_else(|_| placeholder.join(&url))
            .unwrap_or(placeholder);
        Self {
            output_path,
            html,
            meta,
            url,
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

    /// `url` resolved against the page's own URL.
    pub fn resolve(&self, url: &str) -> Option<Url> {
        self.url.join(url).ok()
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

/// Run [`LINTS`] on one page, as warnings at `span()` (see [`page_span`]),
/// which is only called if a lint fires.
pub fn lint_page(page: &Page, span: impl FnOnce() -> Span) -> Vec<SourceDiagnostic> {
    let mut found = Vec::new();
    for lint in LINTS {
        let mut findings = Vec::new();
        (lint.check)(page, &mut findings);
        found.extend(findings.into_iter().map(|f| (lint.name, f)));
    }
    if found.is_empty() {
        return Vec::new();
    }
    let span = span();
    found
        .into_iter()
        .map(|(name, finding)| {
            let diag = SourceDiagnostic::warning(
                span,
                eco_format!("`/{}`: {} [{name}]", page.output_path, finding.message),
            );
            match finding.hint {
                Some(hint) => diag.with_hint(hint),
                None => diag,
            }
        })
        .collect()
}

/// Lightweight metadata captured for each feed built during the converged pass,
/// consumed by [`lint_feed`].
#[derive(Debug, Clone)]
pub struct FeedLintInfo {
    pub feed_span: Span,
    pub output_path: String,
    pub format: FeedFormat,
    /// True when an Atom 1.0 feed has no feed-level `author` and either has no
    /// entries or at least one entry without an `author`/`authors` field.
    pub missing_atom_author: bool,
    pub entries: Vec<FeedEntryLintInfo>,
}

/// Per-entry metadata captured for feed linting.
#[derive(Debug, Clone)]
pub struct FeedEntryLintInfo {
    pub title_or_id: String,
    pub entry_url: Option<String>,
    pub html: Option<String>,
    /// Non-detached span if the entry's compiled HTML had a user-authored
    /// `<html>` or `<body>` element (usually pointing into `template(..)`).
    pub wrapper_span: Option<Span>,
}

/// Run feed-specific lints over a built feed, returning warnings.
///
/// Lints:
/// - `feed-missing-base-url`: warns once when `--base-url` is unset.
/// - `feed-html-wrapper`: warns when an entry contains full-page HTML wrapper
///   or chrome elements (`<html>`, `<head>`, `<body>`, `<nav>`, `<footer>`).
/// - `feed-relative-url`: when `--base-url` is set, warns on relative entry
///   URLs or relative `href`/`src` attributes in entry HTML.
pub fn lint_feed(feed: &FeedLintInfo, base_url: Option<&str>) -> Vec<SourceDiagnostic> {
    let mut warnings = Vec::new();
    let out = feed.output_path.trim_start_matches('/');

    if base_url.is_none() {
        warnings.push(
            SourceDiagnostic::warning(
                feed.feed_span,
                eco_format!(
                    "`/{out}`: {} feed built without `--base-url`, so feed and entry URLs are root-relative [feed-missing-base-url]",
                    feed.format.as_str()
                ),
            )
            .with_hint(
                "pass `--base-url https://example.com` (or set `TWYLA_BASE_URL`) so feed readers receive valid absolute URLs",
            ),
        );
    }

    if feed.missing_atom_author {
        warnings.push(
            SourceDiagnostic::warning(
                feed.feed_span,
                eco_format!(
                    "`/{out}`: Atom feed has no feed-level `author` and not every entry supplies one; using fallback `<author>` [feed-missing-author]"
                ),
            )
            .with_hint(
                "Atom 1.0 requires a feed-level `<author>` unless every entry sets one; \
                 pass `author: \"Your Name\"` on `asset.feed(..)` (or set `author` on every entry)",
            ),
        );
    }

    for entry in &feed.entries {
        let dom = entry.html.as_deref().map(parse_html);
        let elements = dom.as_ref().map(collect_elements).unwrap_or_default();

        // 1. `feed-html-wrapper`: full-page wrapper or site chrome inside feed entry.
        // Note: `twyla_html::parse_html` parses a full HTML5 document and always
        // synthesizes `<html>`/`<head>`/`<body>` around fragments, so those tags
        // are checked against `wrapper_span` (Typst-authored `<html>`/`<body>`)
        // and the raw HTML text (for `raw-html` or pre-rendered HTML strings),
        // while `<nav>`/`<footer>` are checked on the parsed DOM.
        let raw_wrapper_tag = entry.html.as_deref().and_then(find_raw_wrapper_tag);
        let chrome_tag = elements.iter().find_map(|el| {
            let name = el.name.as_str();
            if name.eq_ignore_ascii_case("nav") || name.eq_ignore_ascii_case("footer") {
                Some(name)
            } else {
                None
            }
        });
        let wrapper_tag = raw_wrapper_tag.or(chrome_tag);
        if entry.wrapper_span.is_some() || wrapper_tag.is_some() {
            let span = entry.wrapper_span.unwrap_or(feed.feed_span);
            let detail = match wrapper_tag {
                Some(tag) => format!("full-page HTML wrapper/chrome (`<{tag}>`)"),
                None => "full-page `<html>`/`<body>` wrapper".to_string(),
            };
            warnings.push(
                SourceDiagnostic::warning(
                    span,
                    eco_format!(
                        "`/{out}`: entry `{}` rendered {detail} [feed-html-wrapper]",
                        entry.title_or_id,
                    ),
                )
                .with_hint(
                    "branch on the `feed` argument in `template(body, .., feed: none)` — \
                     e.g. `if feed != none { return body }` for full-content feeds, or \
                     `if feed != none { return none }` for summary-only feeds",
                ),
            );
        }

        // 2. `feed-relative-url`: only meaningful once `--base-url` is configured.
        if base_url.is_some() {
            if let Some(url) = entry.entry_url.as_deref().map(str::trim)
                && !url.is_empty()
                && !has_uri_scheme(url)
            {
                warnings.push(
                    SourceDiagnostic::warning(
                        feed.feed_span,
                        eco_format!(
                            "`/{out}`: entry `{}` has relative URL `{url}` [feed-relative-url]",
                            entry.title_or_id,
                        ),
                    )
                    .with_hint(
                        "feed readers do not reliably resolve relative URLs; use absolute URLs \
                         with a scheme such as `https://`",
                    ),
                );
            }

            for el in &elements {
                let attr_name = if el.name.eq_ignore_ascii_case("a") {
                    "href"
                } else if el.name.eq_ignore_ascii_case("img")
                    || el.name.eq_ignore_ascii_case("video")
                    || el.name.eq_ignore_ascii_case("audio")
                    || el.name.eq_ignore_ascii_case("source")
                {
                    "src"
                } else {
                    continue;
                };
                if let Some(raw) = el.attrs.get(attr_name) {
                    let val = raw.trim();
                    if is_relative_html_url(val) {
                        warnings.push(
                            SourceDiagnostic::warning(
                                feed.feed_span,
                                eco_format!(
                                    "`/{out}`: entry `{}` contains relative `{attr_name}` URL `{val}` [feed-relative-url]",
                                    entry.title_or_id,
                                ),
                            )
                            .with_hint(
                                "feed readers do not reliably resolve relative URLs; use absolute \
                                 URLs (or `#link(<label>)` / `#image(..)` which Twyla resolves \
                                 against `--base-url`)",
                            ),
                        );
                    }
                }
            }
        }
    }

    warnings
}

/// Scan raw HTML for an explicit `<html>`, `<head>`, or `<body>` start tag
/// (avoiding false positives from `html5ever` synthesizing them around
/// fragments, and avoiding prefix collisions like `<header>`).
fn find_raw_wrapper_tag(html: &str) -> Option<&'static str> {
    let bytes = html.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            let rest = &bytes[i + 1..];
            for tag in ["html", "head", "body"] {
                let tag_bytes = tag.as_bytes();
                if rest.len() > tag_bytes.len()
                    && rest[..tag_bytes.len()].eq_ignore_ascii_case(tag_bytes)
                    && matches!(
                        rest[tag_bytes.len()],
                        b'>' | b'/' | b' ' | b'\t' | b'\n' | b'\r'
                    )
                {
                    return Some(tag);
                }
            }
        }
        i += 1;
    }
    None
}

fn collect_elements(node: &Node) -> Vec<&Element> {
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
    walk(node, &mut out);
    out
}

/// Whether `url` starts with an RFC 3986 URI scheme (`scheme:`).
fn has_uri_scheme(url: &str) -> bool {
    let Some((scheme, _)) = url.split_once(':') else {
        return false;
    };
    let mut chars = scheme.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    first.is_ascii_alphabetic()
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
}

/// Whether an HTML `href`/`src` attribute value is a relative URL (empty and
/// fragment-only `#anchor` values are allowed).
fn is_relative_html_url(url: &str) -> bool {
    if url.is_empty() || url.starts_with('#') {
        return false;
    }
    !has_uri_scheme(url)
}

/// Where to point diagnostics about a page: an inline document's own
/// `#document(..)` declaration; for a file page, the first markup of its
/// source file (usually its `#set document(..)`); or nowhere if neither is
/// known.
pub fn page_span(world: &dyn World, meta: &ResolvedDocument) -> Span {
    if !meta.span.0.is_detached() {
        return meta.span.0;
    }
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

/// Escape `s` for an HTML attribute value in a hint.
fn attr_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('"', "&quot;")
}

fn refresh_hint(target: &Redirect) -> String {
    format!(
        "when `document.redirect != none`, the template's `<head>` should contain \
         `<meta http-equiv=\"refresh\" content=\"0; url={}\">` (in typst: \
         `html.meta(http-equiv: \"refresh\", content: \"0; url=\" + document.redirect)`), \
         plus `<meta name=\"robots\" content=\"noindex\">`; it must be the page's first \
         refresh tag",
        attr_escape(&target.0)
    )
}

fn canonical_hint(target: &Redirect) -> String {
    format!(
        "when `document.redirect != none`, the template's `<head>` should contain exactly \
         one `<link rel=\"canonical\" href=\"{}\">` (in typst: \
         `html.link(rel: \"canonical\", href: document.redirect)`)",
        attr_escape(&target.0)
    )
}

/// A redirecting page must carry a `<meta http-equiv="refresh">` to its
/// target, or static hosts that don't honor `_redirects` never send visitors
/// there. Only the first refresh tag that parses takes effect, so only it is
/// checked. URLs are compared resolved against the page's URL, so `/new/`
/// and `https://example.com/new/` match under `--base-url
/// https://example.com`.
fn redirect_refresh(page: &Page, out: &mut Vec<Finding>) {
    let Some(target) = &page.meta.redirect else {
        return;
    };
    let effective = page
        .elements()
        .into_iter()
        .filter(|el| {
            el.name == "meta"
                && el
                    .attrs
                    .get("http-equiv")
                    .is_some_and(|v| v.trim().eq_ignore_ascii_case("refresh"))
        })
        .find_map(|el| parse_refresh(el.attrs.get("content")?));
    let message = match effective {
        None => format!(
            "redirects to `{}` but has no `<meta http-equiv=\"refresh\">`",
            target.0
        ),
        Some(None) => format!(
            "redirects to `{}` but its `<meta http-equiv=\"refresh\">` reloads the page \
             instead (no `url=`)",
            target.0
        ),
        Some(Some(url)) => {
            if page.resolve(url).is_some() && page.resolve(url) == target.resolve(&page.url) {
                return;
            }
            format!(
                "redirects to `{}` but its `<meta http-equiv=\"refresh\">` points to `{url}`",
                target.0
            )
        }
    };
    out.push(Finding {
        message,
        hint: Some(refresh_hint(target)),
    });
}

/// A redirecting page should name its target as canonical, so crawlers that
/// do index it credit the target. Several canonical links that disagree are
/// flagged too: crawlers then ignore them all.
fn redirect_canonical(page: &Page, out: &mut Vec<Finding>) {
    let Some(target) = &page.meta.redirect else {
        return;
    };
    let hrefs: Vec<&str> = page
        .elements()
        .into_iter()
        .filter(|el| {
            el.name == "link"
                && el.attrs.get("rel").is_some_and(|rel| {
                    rel.split_ascii_whitespace()
                        .any(|r| r.eq_ignore_ascii_case("canonical"))
                })
        })
        .map(|el| el.attrs.get("href").map_or("", |h| h.trim()))
        .collect();
    let mut resolved: Vec<Option<Url>> = hrefs.iter().map(|h| page.resolve(h)).collect();
    resolved.dedup();
    let message = match (hrefs.as_slice(), resolved.as_slice()) {
        ([], _) => format!(
            "redirects to `{}` but has no `<link rel=\"canonical\">`",
            target.0
        ),
        (_, [_, _, ..]) => format!(
            "redirects to `{}` but has conflicting `<link rel=\"canonical\">` tags: {}",
            target.0,
            hrefs
                .iter()
                .map(|h| format!("`{h}`"))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        ([href, ..], [url]) => {
            if url.is_some() && *url == target.resolve(&page.url) {
                return;
            }
            format!(
                "redirects to `{}` but its `<link rel=\"canonical\">` points to `{href}`",
                target.0
            )
        }
        _ => unreachable!("one href resolves to one url"),
    };
    out.push(Finding {
        message,
        hint: Some(canonical_hint(target)),
    });
}

/// Parse a refresh `content` value per the HTML spec's shared declarative
/// refresh steps: `None` if it doesn't parse (the tag is then ignored),
/// `Some(None)` for a bare delay (a plain reload), `Some(Some(url))` for a
/// redirect. Tolerates the spec's loose forms: any case of `url`, spaces
/// around `=`, `;` or `,` or whitespace after the delay, quotes, and no
/// `url=` at all.
pub fn parse_refresh(content: &str) -> Option<Option<&str>> {
    let ws = |c: char| matches!(c, '\t' | '\n' | '\x0C' | '\r' | ' ');
    let s = content.trim_start_matches(ws);
    let digits = s.len() - s.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    if digits == 0 && !s.starts_with('.') {
        return None;
    }
    let s = s.trim_start_matches(|c: char| c.is_ascii_digit() || c == '.');
    if s.is_empty() {
        return Some(None);
    }
    if !s.starts_with([';', ',']) && !s.starts_with(ws) {
        return None;
    }
    let s = s.trim_start_matches(ws);
    let s = s.strip_prefix([';', ',']).unwrap_or(s);
    let s = s.trim_start_matches(ws);
    if s.is_empty() {
        return Some(None);
    }
    // `url` `=`, both optional as a unit: without the `=`, the URL is
    // everything from `u` on.
    let after_key = s
        .get(..3)
        .filter(|key| key.eq_ignore_ascii_case("url"))
        .and_then(|_| s[3..].trim_start_matches(ws).strip_prefix('='))
        .map(|rest| rest.trim_start_matches(ws));
    let url = match after_key {
        Some(rest) => match rest.chars().next() {
            Some(q @ ('"' | '\'')) => rest[1..].split(q).next().unwrap_or(""),
            _ => rest,
        },
        None => match s.chars().next() {
            Some(q @ ('"' | '\'')) => s[1..].split(q).next().unwrap_or(""),
            _ => s,
        },
    };
    // The URL parser strips leading and trailing C0 controls and spaces.
    Some(Some(url.trim_matches(|c: char| c <= ' ')))
}

#[cfg(test)]
mod tests {
    use typst::foundations::Content;

    use super::*;
    use crate::document::DeclSpan;
    use crate::redirect::RedirectStatus;

    fn meta(redirect: Option<&str>) -> ResolvedDocument {
        ResolvedDocument {
            output: "field-notes/index.html".into(),
            title: None,
            date: None,
            description: None,
            kind: "page".into(),
            extra: typst::foundations::Value::None,
            draft: false,
            redirect: redirect.map(|r| Redirect::parse(r).unwrap()),
            redirect_status: RedirectStatus(302),
            body: Content::empty(),
            source: None,
            span: DeclSpan(Span::detached()),
        }
    }

    /// The messages of every finding on `head` (wrapped in a page).
    fn lint_with(redirect: Option<&str>, head: &str, base_url: Option<&str>) -> Vec<String> {
        let meta = meta(redirect);
        let html = format!("<!DOCTYPE html><html><head>{head}</head><body><p>hi</p></body></html>");
        lint_page(
            &Page::new("field-notes/index.html", &html, &meta, base_url),
            Span::detached,
        )
        .into_iter()
        .map(|d| d.message.to_string())
        .collect()
    }

    fn lint(redirect: Option<&str>, head: &str) -> Vec<String> {
        lint_with(redirect, head, None)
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
    fn span_is_only_resolved_when_a_lint_fires() {
        let meta = meta(Some("/new/?a=1&b=2"));
        let html = format!("<html><head>{GOOD}</head></html>");
        let page = Page::new("field-notes/index.html", &html, &meta, None);
        assert!(lint_page(&page, || panic!("span resolved for a clean page")).is_empty());
    }

    #[test]
    fn missing_refresh_and_canonical() {
        let found = lint(Some("/new/"), "<title>x</title>");
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found[0].contains("no `<meta http-equiv=\"refresh\">`"));
        assert!(found[0].ends_with("[redirect-refresh]"));
        assert!(found[0].starts_with("`/field-notes/index.html`"));
        assert!(found[1].contains("no `<link rel=\"canonical\">`"));
        assert!(found[1].ends_with("[redirect-canonical]"));
    }

    #[test]
    fn hints_spell_out_the_tags() {
        let meta = meta(Some("/new/?a=1&b=2"));
        let html = "<html><head></head></html>";
        let page = Page::new("field-notes/index.html", html, &meta, None);
        let hints: Vec<String> = lint_page(&page, Span::detached)
            .into_iter()
            .flat_map(|d| d.hints.into_iter().map(|h| h.v.to_string()))
            .collect();
        assert!(
            hints[0].contains(r#"<meta http-equiv="refresh" content="0; url=/new/?a=1&amp;b=2">"#),
            "{hints:?}"
        );
        assert!(hints[0].contains(r#"<meta name="robots" content="noindex">"#));
        assert!(
            hints[1].contains(r#"<link rel="canonical" href="/new/?a=1&amp;b=2">"#),
            "{hints:?}"
        );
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
    fn only_the_first_effective_refresh_counts() {
        let canonical = r#"<link rel="canonical" href="/new/">"#;
        // A later, correct refresh doesn't rescue a wrong first one.
        let found = lint(
            Some("/new/"),
            &format!(
                r#"{canonical}<meta http-equiv="refresh" content="0; url=/old/"><meta http-equiv="refresh" content="0; url=/new/">"#
            ),
        );
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("points to `/old/`"), "{found:?}");
        // An unparseable one is skipped, as browsers skip it.
        let found = lint(
            Some("/new/"),
            &format!(
                r#"{canonical}<meta http-equiv="refresh" content="soon"><meta http-equiv="refresh" content="0; url=/new/">"#
            ),
        );
        assert_eq!(found, Vec::<String>::new());
        // A bare delay just reloads.
        let found = lint(
            Some("/new/"),
            &format!(r#"{canonical}<meta http-equiv="refresh" content="5">"#),
        );
        assert!(found[0].contains("reloads the page"), "{found:?}");
    }

    #[test]
    fn urls_are_compared_resolved() {
        let head = r#"<link rel="canonical" href="https://example.com/new/"><meta http-equiv="refresh" content="0; url=https://example.com/new/">"#;
        assert_eq!(
            lint_with(Some("/new/"), head, Some("https://example.com")),
            Vec::<String>::new()
        );
        // Without a base URL, the host is unknown, so they differ.
        assert_eq!(lint_with(Some("/new/"), head, None).len(), 2);
        // A page-relative URL resolves against the page.
        let head = r#"<link rel="canonical" href="../new/"><meta http-equiv="refresh" content="0; url=../new/">"#;
        assert_eq!(lint(Some("/new/"), head), Vec::<String>::new());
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
    fn conflicting_canonicals() {
        let refresh = r#"<meta http-equiv="refresh" content="0; url=/new/">"#;
        let found = lint(
            Some("/new/"),
            &format!(
                r#"{refresh}<link rel="canonical" href="/new/"><link rel="canonical" href="/other/">"#
            ),
        );
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].contains("conflicting"), "{found:?}");
        // Duplicates that agree are fine.
        let found = lint(
            Some("/new/"),
            &format!(
                r#"{refresh}<link rel="canonical" href="/new/"><link rel="Canonical" href="/new/">"#
            ),
        );
        assert_eq!(found, Vec::<String>::new());
    }

    #[test]
    fn refresh_content_forms() {
        assert_eq!(parse_refresh("0; url=/x"), Some(Some("/x")));
        assert_eq!(parse_refresh("  0;URL = '/x'"), Some(Some("/x")));
        assert_eq!(
            parse_refresh("5, url=\"https://a.b/?c\" "),
            Some(Some("https://a.b/?c"))
        );
        assert_eq!(parse_refresh("0; /x"), Some(Some("/x")));
        assert_eq!(parse_refresh("0 /x"), Some(Some("/x")));
        assert_eq!(parse_refresh("0;'/x'"), Some(Some("/x")));
        assert_eq!(parse_refresh("1.5; url=/x"), Some(Some("/x")));
        assert_eq!(parse_refresh("0; urlx"), Some(Some("urlx")));
        assert_eq!(parse_refresh("30"), Some(None));
        assert_eq!(parse_refresh("30;"), Some(None));
        assert_eq!(parse_refresh("now; url=/x"), None);
        assert_eq!(parse_refresh("0x; url=/x"), None);
        assert_eq!(parse_refresh(""), None);
    }

    #[test]
    fn feed_lint_missing_base_url() {
        let info = FeedLintInfo {
            feed_span: Span::detached(),
            output_path: "atom.xml".into(),
            format: FeedFormat::Atom,
            missing_atom_author: false,
            entries: vec![],
        };
        let without = lint_feed(&info, None);
        assert_eq!(without.len(), 1);
        assert!(without[0].message.contains("[feed-missing-base-url]"));
        assert!(lint_feed(&info, Some("https://example.com")).is_empty());
    }

    #[test]
    fn feed_lint_missing_atom_author() {
        let info = FeedLintInfo {
            feed_span: Span::detached(),
            output_path: "atom.xml".into(),
            format: FeedFormat::Atom,
            missing_atom_author: true,
            entries: vec![],
        };
        let found = lint_feed(&info, Some("https://example.com"));
        assert_eq!(found.len(), 1);
        assert!(found[0].message.contains("[feed-missing-author]"));
    }

    #[test]
    fn feed_lint_html_wrapper_catches_chrome_and_wrapper_span() {
        let info = FeedLintInfo {
            feed_span: Span::detached(),
            output_path: "atom.xml".into(),
            format: FeedFormat::Atom,
            missing_atom_author: false,
            entries: vec![
                FeedEntryLintInfo {
                    title_or_id: "Nav Post".into(),
                    entry_url: Some("https://example.com/nav/".into()),
                    html: Some("<nav><a href=\"https://example.com/\">Home</a></nav><p>Hi</p>".into()),
                    wrapper_span: None,
                },
                FeedEntryLintInfo {
                    title_or_id: "Clean Post".into(),
                    entry_url: Some("https://example.com/clean/".into()),
                    html: Some("<p>Just prose</p>".into()),
                    wrapper_span: None,
                },
            ],
        };
        let found = lint_feed(&info, Some("https://example.com"));
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].message.contains("[feed-html-wrapper]"));
        assert!(found[0].message.contains("Nav Post"));
        assert!(found[0].hints.iter().any(|h| h.v.contains("if feed != none")));
    }

    #[test]
    fn feed_lint_relative_url_flags_relative_and_allows_absolute_and_fragments() {
        let info = FeedLintInfo {
            feed_span: Span::detached(),
            output_path: "rss.xml".into(),
            format: FeedFormat::Rss,
            missing_atom_author: false,
            entries: vec![FeedEntryLintInfo {
                title_or_id: "Post".into(),
                entry_url: Some("/blog/post/".into()),
                html: Some(
                    concat!(
                        "<p>",
                        "<a href=\"https://example.com/ok/\">abs</a>",
                        "<a href=\"mailto:a@b.com\">mail</a>",
                        "<a href=\"#fn-1\">frag</a>",
                        "<a href=\"/about/\">rel-a</a>",
                        "<img src=\"/img/pic.png\">",
                        "<img src=\"data:image/png;base64,AAAA\">",
                        "<video src=\"//cdn.example.com/v.mp4\"></video>",
                        "</p>",
                    )
                    .into(),
                ),
                wrapper_span: None,
            }],
        };
        let found = lint_feed(&info, Some("https://example.com"));
        let msgs: Vec<String> = found.iter().map(|d| d.message.to_string()).collect();
        assert_eq!(msgs.len(), 4, "{msgs:?}");
        assert!(msgs.iter().any(|m| m.contains("/blog/post/")));
        assert!(msgs.iter().any(|m| m.contains("/about/")));
        assert!(msgs.iter().any(|m| m.contains("/img/pic.png")));
        assert!(msgs.iter().any(|m| m.contains("//cdn.example.com/v.mp4")));
        // Suppressed when base_url is None (only feed-missing-base-url fires).
        let no_base = lint_feed(&info, None);
        assert_eq!(no_base.len(), 1);
        assert!(no_base[0].message.contains("[feed-missing-base-url]"));
    }
}
