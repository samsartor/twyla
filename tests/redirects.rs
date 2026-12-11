//! Integration tests over `test_site_redirects/` — pages that set
//! `document(redirect: ..)`.

use std::fs;
use std::path::{Path, PathBuf};

use twyla::build::{Build, run as build_run};
use twyla::lint::{Page, lint_page};
use twyla::project::TwylaContext;
use twyla::render::{Output, Outputs, render_site};
use typst::syntax::Span;

fn site() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("test_site_redirects")
}

fn render() -> Outputs {
    let ctx = TwylaContext::new(site(), None).expect("ctx");
    render_site(&ctx).expect("render test_site_redirects")
}

fn page<'a>(outputs: &'a Outputs, key: &str) -> &'a str {
    &outputs
        .docs()
        .find(|d| d.output_path == key)
        .unwrap_or_else(|| panic!("no doc at {key:?}"))
        .html
}

fn redirects(outputs: &Outputs) -> String {
    match outputs.get("_redirects") {
        Some(Output::Generated { bytes, .. }) => {
            String::from_utf8(bytes.as_slice().to_vec()).unwrap()
        }
        other => panic!("expected a generated _redirects, got {other:?}"),
    }
}

#[test]
fn default_template_renders_an_escaped_redirect_page() {
    let outputs = render();
    let html = page(&outputs, "pointx/index.html");
    let url = "https://pointx-paper.github.io/?a=1&amp;b=2";
    for needle in [
        format!(r#"<meta http-equiv="refresh" content="0; url={url}">"#),
        format!(r#"<link rel="canonical" href="{url}">"#),
        r#"<meta name="robots" content="noindex">"#.to_string(),
        format!(r#"<a href="{url}">"#),
        // typst escapes `<` in text; `>` needs no escaping there.
        "<title>PointX &lt;paper></title>".to_string(),
    ] {
        assert!(html.contains(&needle), "no {needle:?} in:\n{html}");
    }
    // The default redirect page replaces typst's default wrapper; the body
    // isn't rendered.
    assert!(!html.contains("never shipped"), "body rendered:\n{html}");

    // Ordinary pages are untouched.
    let plain = page(&outputs, "plain/index.html");
    assert!(plain.contains("An ordinary page."));
    assert!(!plain.contains("refresh"), "{plain}");
}

#[test]
fn custom_template_is_left_alone() {
    let outputs = render();
    for key in ["templated/index.html", "templated-inline/index.html"] {
        let html = page(&outputs, key);
        // The template's own markup and the page body are rendered...
        assert!(html.contains("<h1>Templated</h1>"), "{key}:\n{html}");
        // ...with the tags its `redirect-head()` call added.
        assert!(
            html.contains(r#"<meta http-equiv="refresh" content="0; url=/plain/">"#),
            "{key}:\n{html}"
        );
        assert!(
            html.contains(r#"<link rel="canonical" href="/plain/">"#),
            "{key}:\n{html}"
        );
        // ...and nothing else: no fallback paragraph from the default page.
        assert!(!html.contains("This page has moved"), "{key}:\n{html}");
    }
    assert!(page(&outputs, "templated/index.html").contains("which twyla leaves alone"));
    assert!(page(&outputs, "templated-inline/index.html").contains("Inline body, also rendered."));
}

/// Every lint finding (message) over every page of `outputs`.
fn lint_messages(outputs: &Outputs) -> Vec<String> {
    outputs
        .docs()
        .filter_map(|d| Some((d, d.meta.as_ref()?)))
        .flat_map(|(d, meta)| {
            lint_page(&Page::new(&d.output_path, &d.html, meta), Span::detached())
        })
        .map(|diag| diag.message.to_string())
        .collect()
}

#[test]
fn fixture_passes_the_redirect_lints() {
    assert_eq!(lint_messages(&render()), Vec::<String>::new());
}

#[test]
fn redirect_lints_fire_on_a_template_without_redirect_tags() {
    let outputs = render_one(
        "#set document(title: \"Bad\", redirect: \"/new/\")\n\
         #show: body => html.html({ html.head(html.title[Bad]); html.body(body) })\n\
         Hi",
    )
    .unwrap();
    // The template is honored, not replaced...
    assert!(page(&outputs, "index.html").contains("Hi"));
    // ...and both lints flag what it's missing.
    let found = lint_messages(&outputs);
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(found[0].ends_with("[redirect-refresh]"), "{found:?}");
    assert!(found[1].ends_with("[redirect-canonical]"), "{found:?}");
}

#[test]
fn redirect_page_helper_in_a_custom_template() {
    let outputs = render_one(
        "#set document(title: \"Away\", redirect: \"/new/\")\n\
         #show: body => context if document.redirect != none { redirect-page() } \
           else { html.html(html.body(body)) }\n\
         Hi",
    )
    .unwrap();
    let html = page(&outputs, "index.html");
    assert!(html.contains("<title>Away</title>"), "{html}");
    assert!(html.contains(r#"<a href="/new/">/new/</a>"#), "{html}");
    assert_eq!(lint_messages(&outputs), Vec::<String>::new());
}

#[test]
fn redirect_head_is_empty_without_a_redirect() {
    let outputs = render_one(
        "#set document(title: \"x\")\n\
         #show: body => context html.html({ html.head(redirect-head()); html.body(body) })\n\
         Hi",
    )
    .unwrap();
    let html = page(&outputs, "index.html");
    assert!(
        !html.contains("refresh") && !html.contains("canonical"),
        "{html}"
    );
}

#[test]
fn redirect_page_needs_a_redirect() {
    let err = render_one("#show: body => context redirect-page()\nHi")
        .err()
        .expect("redirect-page on a plain page should fail");
    assert!(err.contains("redirect-page"), "{err}");
}

#[test]
fn documents_expose_redirect_and_keep_metadata() {
    let outputs = render();
    let home = page(&outputs, "index.html");
    // Listings can link straight to the target...
    assert!(
        home.contains(r#"href="https://pointx-paper.github.io/?a=1&amp;b=2""#),
        "listing should link to the redirect target:\n{home}"
    );
    // ...and the page keeps its other metadata.
    assert!(home.contains("kind paper"), "kind lost:\n{home}");
    assert!(
        home.contains("status 301"),
        "redirect-status not exposed:\n{home}"
    );
    assert!(
        home.contains("redirect none"),
        "plain page should have no redirect"
    );

    let meta = outputs
        .docs()
        .find(|d| d.output_path == "pointx/index.html")
        .and_then(|d| d.meta.as_ref())
        .expect("pointx meta");
    assert_eq!(meta.kind, "paper");
    assert!(meta.date.is_some());
}

#[test]
fn redirects_file_merges_static_rules_then_generated() {
    let outputs = render();
    let text = redirects(&outputs);
    let expected = "\
# Hand-written rules come first.
/legacy https://example.org 301
# Generated by twyla from `document(redirect: ..)`.
/moved /pointx/ 301
/moved/ /pointx/ 301
/old / 302
/old/ / 302
/pointx https://pointx-paper.github.io/?a=1&b=2 302
/pointx/ https://pointx-paper.github.io/?a=1&b=2 302
/templated /plain/ 308
/templated-inline /plain/ 308
/templated-inline/ /plain/ 308
/templated/ /plain/ 308
";
    assert_eq!(text, expected);
    // The inline document gets the default redirect page too.
    assert!(page(&outputs, "old/index.html").contains(r#"content="0; url=/""#));
}

#[test]
fn build_writes_redirects_file() {
    let out = tempfile::tempdir().unwrap();
    let ctx = TwylaContext::new(site(), None).expect("ctx");
    build_run(Build {
        ctx,
        output_dir: out.path().to_path_buf(),
        progress: false,
    })
    .expect("build");
    let text = fs::read_to_string(out.path().join("_redirects")).unwrap();
    assert!(text.starts_with("# Hand-written rules come first."));
    assert!(text.contains("/pointx/ https://pointx-paper.github.io/?a=1&b=2 302\n"));
    assert!(out.path().join("pointx/index.html").is_file());
}

/// A throwaway one-page site whose page source is `page`.
fn render_one(page: &str) -> Result<Outputs, String> {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("content")).unwrap();
    fs::write(dir.path().join("content/main.typ"), page).unwrap();
    let ctx = TwylaContext::new(dir.path().to_path_buf(), None).expect("ctx");
    render_site(&ctx).map_err(|e| e.to_string())
}

#[test]
fn no_redirects_means_no_redirects_file() {
    let outputs = render_one("#set document(title: \"x\")\nHi").unwrap();
    assert!(outputs.get("_redirects").is_none());
}

#[test]
fn rejects_unsupported_status() {
    let err = render_one("#set document(redirect: \"/x\", redirect-status: 303)\nHi")
        .err()
        .expect("status 303 should be rejected");
    assert!(err.contains("301, 302, 307, or 308"), "{err}");
}

#[test]
fn rejects_whitespace_in_target() {
    let err = render_one("#set document(redirect: \"/a b\")\nHi")
        .err()
        .expect("whitespace target should be rejected");
    assert!(err.contains("whitespace"), "{err}");
}
