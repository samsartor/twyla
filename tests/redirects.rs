//! Integration tests over `test_site_redirects/` — pages that set
//! `document(redirect: ..)`.

use twyla_render::output::OutputGenerated;

use std::fs;
use std::path::{Path, PathBuf};

use twyla::TwylaContext;
use twyla::build::{Build, run as build_run};
use twyla::render::redirect::GENERATED_HEADER;
use twyla::render::{Output, Outputs, render_site};
use twyla_render::test_support::{Page, lint_page};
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
        Some(Output::Generated(OutputGenerated { bytes, .. })) => {
            String::from_utf8(bytes.as_slice().to_vec()).unwrap()
        }
        other => panic!("expected a generated _redirects, got {other:?}"),
    }
}

/// Every lint finding (output path and message) over every page of
/// `outputs`.
fn lint_messages(outputs: &Outputs) -> Vec<String> {
    outputs
        .docs()
        .filter_map(|d| Some((d, d.meta.as_ref()?)))
        .flat_map(|(d, meta)| {
            lint_page(
                &Page::new(&d.output_path, &d.html, meta, None),
                Span::detached,
            )
        })
        .map(|diag| diag.message.to_string())
        .collect()
}

#[test]
fn templates_render_redirecting_pages_untouched() {
    let outputs = render();
    for (key, title, url) in [
        (
            "field-notes/index.html",
            "Field Notes &lt;draft>",
            "https://example.com/field-notes/?a=1&amp;b=2",
        ),
        ("templated/index.html", "Templated", "/plain/"),
        ("templated-inline/index.html", "Templated", "/plain/"),
    ] {
        let html = page(&outputs, key);
        // The template's own markup and the page body are rendered...
        assert!(
            html.contains(&format!("<h1>{title}</h1>")),
            "{key}:\n{html}"
        );
        // ...with the tags the template itself emits.
        for needle in [
            format!(r#"<meta http-equiv="refresh" content="0; url={url}">"#),
            format!(r#"<link rel="canonical" href="{url}">"#),
            r#"<meta name="robots" content="noindex">"#.to_string(),
        ] {
            assert!(html.contains(&needle), "{key}: no {needle:?} in:\n{html}");
        }
    }
    assert!(page(&outputs, "field-notes/index.html").contains("rendered by the template"));
    assert!(page(&outputs, "templated-inline/index.html").contains("Inline body, also rendered."));
}

#[test]
fn twyla_never_injects_redirect_markup() {
    let outputs = render();
    // No template: typst's default page, with the body, and nothing added.
    let moved = page(&outputs, "moved/index.html");
    assert!(moved.contains("No template"), "{moved}");
    for html in [
        moved,
        page(&outputs, "old/index.html"),
        page(&outputs, "meta-only/index.html"),
        page(&outputs, "plain/index.html"),
    ] {
        assert!(
            !html.contains("refresh") && !html.contains("canonical"),
            "{html}"
        );
    }
}

#[test]
fn lints_flag_exactly_the_pages_without_tags() {
    let mut found = lint_messages(&render());
    found.sort();
    let pages: Vec<&str> = found.iter().map(|m| m.split('`').nth(1).unwrap()).collect();
    assert_eq!(
        pages,
        [
            "/café space/index.html",
            "/café space/index.html",
            "/meta-only/index.html",
            "/meta-only/index.html",
            "/moved/index.html",
            "/moved/index.html",
            "/old/index.html",
            "/old/index.html",
        ],
        "{found:#?}"
    );
}

#[test]
fn inline_documents_carry_their_declaration_span() {
    let outputs = render();
    let meta = |key: &str| {
        outputs
            .docs()
            .find(|d| d.output_path == key)
            .and_then(|d| d.meta.clone())
            .unwrap()
    };
    // Lint warnings on an inline document point at its `#document(..)`...
    assert!(!meta("old/index.html").span.0.is_detached());
    // ...while a file page's point into its source file.
    assert!(meta("moved/index.html").span.0.is_detached());
    assert!(meta("moved/index.html").source.is_some());
}

#[test]
fn redirect_lints_fire_on_a_template_without_redirect_tags() {
    let outputs = render_one(
        "#set document(title: \"Bad\", redirect: \"/new/\")\n\
         #show: body => html.html({ html.head(html.title[Bad]); html.body(body) })\n\
         Hi",
    )
    .unwrap();
    assert!(page(&outputs, "index.html").contains("Hi"));
    let found = lint_messages(&outputs);
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(found[0].ends_with("[redirect-refresh]"), "{found:?}");
    assert!(found[1].ends_with("[redirect-canonical]"), "{found:?}");
}

#[test]
fn absolute_tags_pass_under_a_matching_base_url() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("content")).unwrap();
    fs::write(
        dir.path().join("content/main.typ"),
        "#set document(redirect: \"/new/\")\n\
         #show: body => html.html({ html.head({\n\
           html.meta(http-equiv: \"refresh\", content: \"0; url=https://example.com/new/\")\n\
           html.link(rel: \"canonical\", href: \"https://example.com/new/\")\n\
         }); html.body(body) })\n\
         Hi",
    )
    .unwrap();
    let ctx = TwylaContext::new(dir.path().to_path_buf(), Some("https://example.com".into()))
        .expect("ctx");
    let outputs = render_site(&ctx).unwrap();
    let found: Vec<String> = outputs
        .docs()
        .filter_map(|d| Some((d, d.meta.as_ref()?)))
        .flat_map(|(d, meta)| {
            lint_page(
                &Page::new(&d.output_path, &d.html, meta, Some("https://example.com")),
                Span::detached,
            )
        })
        .map(|diag| diag.message.to_string())
        .collect();
    assert_eq!(found, Vec::<String>::new());
}

#[test]
fn documents_expose_redirect_and_keep_metadata() {
    let outputs = render();
    let home = page(&outputs, "index.html");
    // Listings can link straight to the target...
    assert!(
        home.contains(r#"href="https://example.com/field-notes/?a=1&amp;b=2""#),
        "listing should link to the redirect target:\n{home}"
    );
    // ...and the page keeps its other metadata.
    assert!(home.contains("kind post"), "kind lost:\n{home}");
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
        .find(|d| d.output_path == "field-notes/index.html")
        .and_then(|d| d.meta.as_ref())
        .expect("field-notes meta");
    assert_eq!(meta.kind, "post");
    assert!(meta.date.is_some());
}

#[test]
fn metadata_only_file_keeps_its_redirect() {
    let outputs = render();
    let meta = outputs
        .docs()
        .find(|d| d.output_path == "meta-only/index.html")
        .and_then(|d| d.meta.as_ref())
        .expect("meta-only meta");
    assert_eq!(meta.redirect.as_ref().unwrap().0, "/plain/");
    assert_eq!(meta.redirect_status.0, 307);
    assert!(
        meta.title
            .as_ref()
            .is_some_and(|t| t.plain_text() == "Only metadata")
    );
    assert!(redirects(&outputs).contains("/meta-only/ /plain/ 307\n"));
}

#[test]
fn redirects_file_merges_static_rules_then_generated() {
    let outputs = render();
    let text = redirects(&outputs);
    let expected = format!(
        "\
{GENERATED_HEADER}
# Hand-written rules come first.
/legacy https://example.org 301
# From document(redirect: ..):
/caf%C3%A9%20space /plain/ 302
/caf%C3%A9%20space/ /plain/ 302
/field-notes https://example.com/field-notes/?a=1&b=2 302
/field-notes/ https://example.com/field-notes/?a=1&b=2 302
/meta-only /plain/ 307
/meta-only/ /plain/ 307
/moved /field-notes/ 301
/moved/ /field-notes/ 301
/old / 302
/old/ / 302
/templated /plain/ 308
/templated-inline /plain/ 308
/templated-inline/ /plain/ 308
/templated/ /plain/ 308
"
    );
    assert_eq!(text, expected);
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
    assert!(text.starts_with(GENERATED_HEADER));
    assert!(text.contains("/field-notes/ https://example.com/field-notes/?a=1&b=2 302\n"));
    assert!(out.path().join("field-notes/index.html").is_file());
}

fn build_into(site: &Path, out: &Path) {
    let ctx = TwylaContext::new(site.to_path_buf(), None).expect("ctx");
    build_run(Build {
        ctx,
        output_dir: out.to_path_buf(),
        progress: false,
    })
    .expect("build");
}

#[test]
fn rebuild_removes_a_stale_generated_redirects_file() {
    let site = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    let main = site.path().join("content/main.typ");
    fs::create_dir_all(main.parent().unwrap()).unwrap();
    let redirects = out.path().join("_redirects");

    fs::write(&main, "#set document(title: \"x\")\nHi").unwrap();
    build_into(site.path(), out.path());
    assert!(!redirects.exists());

    // Add a redirect: twyla generates `_redirects`.
    fs::write(&main, "#set document(title: \"x\")\n#document(output: \"/old/index.html\", redirect: \"/\")[]\nHi").unwrap();
    build_into(site.path(), out.path());
    assert!(
        fs::read_to_string(&redirects)
            .unwrap()
            .contains("/old/ / 302")
    );

    // Remove it again, rebuilding into the same directory: the generated
    // file goes too.
    fs::write(&main, "#set document(title: \"x\")\nHi").unwrap();
    build_into(site.path(), out.path());
    assert!(!redirects.exists(), "stale _redirects left behind");

    // A `_redirects` twyla didn't generate is never deleted...
    fs::write(&redirects, "/hand /written 301\n").unwrap();
    build_into(site.path(), out.path());
    assert_eq!(
        fs::read_to_string(&redirects).unwrap(),
        "/hand /written 301\n"
    );

    // ...and an author-supplied `static/_redirects` ships verbatim.
    fs::create_dir_all(site.path().join("static")).unwrap();
    fs::write(site.path().join("static/_redirects"), "/s /t 302\n").unwrap();
    build_into(site.path(), out.path());
    assert_eq!(fs::read_to_string(&redirects).unwrap(), "/s /t 302\n");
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
fn rejects_bad_targets() {
    for (target, why) in [
        ("/a b", "whitespace"),
        ("next", "root-relative"),
        ("//example.org/x", "protocol-relative"),
        ("mailto:me@example.org", "scheme and host"),
    ] {
        let err = render_one(&format!("#set document(redirect: \"{target}\")\nHi"))
            .err()
            .unwrap_or_else(|| panic!("{target:?} should be rejected"));
        assert!(err.contains(why), "{target:?}: {err}");
    }
}

#[test]
fn rejects_output_paths_redirects_cannot_represent() {
    let err = render_one("#document(output: \"/a*b/index.html\", redirect: \"/\")[]\nHi")
        .err()
        .expect("`*` in a redirecting output should be rejected");
    assert!(err.contains("wildcard"), "{err}");
}
