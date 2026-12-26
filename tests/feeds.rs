//! End-to-end integration tests for `asset.feed`, `template(.., feed: ..)`,
//! feed-aware `LINK_RULE`, feed lints, and watch-mode feed updates.

use std::fs;
use std::path::Path;
use std::time::Duration;

use twyla::RenderSession;
use twyla::TwylaContext;
use twyla::render::{Output, Outputs, render_site};
use twyla_core::fs::ChangedPaths;
use twyla_render::asset::ASSET_PENDING;
use twyla_render::test_support::render_site_with_feed_lints;

fn read_asset(outputs: &Outputs, key: &str) -> String {
    match outputs.get(key) {
        Some(Output::Asset(a)) => {
            let bytes = a.asset.built.emit.read().expect("read asset bytes");
            String::from_utf8(bytes.as_slice().to_vec()).expect("utf8 asset")
        }
        other => panic!("expected asset at {key:?}, got {other:?}"),
    }
}

fn page_html<'a>(outputs: &'a Outputs, key: &str) -> &'a str {
    match outputs.get(key) {
        Some(Output::Doc(d)) => &d.html,
        other => panic!("expected doc at {key:?}, got {other:?}"),
    }
}

/// Write a tiny valid 1x1 PNG file at `path`.
fn write_tiny_png(path: &Path) {
    let img = image::RgbaImage::from_pixel(1, 1, image::Rgba([255, 0, 0, 255]));
    img.save(path).expect("save tiny png");
}

#[test]
fn zero_config_atom_and_rss_in_head() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("templates")).unwrap();
    fs::create_dir_all(root.join("content/blog")).unwrap();

    fs::write(
        root.join("templates/lib.typ"),
        concat!(
            "#let template(body, title: none, feed: none) = {\n",
            "  if feed != none { return body }\n",
            "  html.html(lang: \"en\", {\n",
            "    html.head({\n",
            "      html.meta(charset: \"utf-8\")\n",
            "      html.title(if title != none { title } else { \"My Blog\" })\n",
            "      asset.feed(title: \"My Blog\", author: \"Sam\", format: \"atom\")\n",
            "      asset.feed(title: \"My Blog\", author: \"Sam\", format: \"rss\")\n",
            "    })\n",
            "    html.body(body)\n",
            "  })\n",
            "}\n",
        ),
    )
    .unwrap();

    fs::write(
        root.join("content/main.typ"),
        "#set document(title: \"Home\")\nWelcome!\n",
    )
    .unwrap();
    fs::write(
        root.join("content/about.typ"),
        "#set document(title: \"About\")\nUndated page.\n",
    )
    .unwrap();
    fs::write(
        root.join("content/blog/older.typ"),
        concat!(
            "#set document(\n",
            "  title: \"Older Post\",\n",
            "  date: datetime(year: 2026, month: 1, day: 10),\n",
            "  description: [First post summary.],\n",
            ")\n",
            "Older post body.\n",
        ),
    )
    .unwrap();
    fs::write(
        root.join("content/blog/newer-b.typ"),
        concat!(
            "#set document(\n",
            "  title: \"Newer B\",\n",
            "  date: datetime(year: 2026, month: 4, day: 1),\n",
            ")\n",
            "Newer B body.\n",
        ),
    )
    .unwrap();
    fs::write(
        root.join("content/blog/newer-a.typ"),
        concat!(
            "#set document(\n",
            "  title: \"Newer A\",\n",
            "  date: datetime(year: 2026, month: 4, day: 1),\n",
            ")\n",
            "Newer A body.\n",
        ),
    )
    .unwrap();
    fs::write(
        root.join("content/blog/secret-draft.typ"),
        concat!(
            "#set document(\n",
            "  title: \"Secret Draft\",\n",
            "  date: datetime(year: 2026, month: 5, day: 1),\n",
            "  draft: true,\n",
            ")\n",
            "Draft body.\n",
        ),
    )
    .unwrap();

    let ctx = TwylaContext::new(root, Some("https://example.com".into())).unwrap();
    let (outputs, feeds, lint_warnings) = render_site_with_feed_lints(&ctx).unwrap();

    assert!(
        lint_warnings.is_empty(),
        "expected no feed lint warnings, got: {lint_warnings:#?}"
    );

    // Both discovery links rendered on every page.
    for key in ["index.html", "about/index.html", "blog/older/index.html"] {
        let html = page_html(&outputs, key);
        assert!(
            html.contains(
                r#"<link rel="alternate" type="application/atom+xml" title="My Blog" href="https://example.com/atom.xml">"#
            ),
            "{key} missing Atom discovery link:\n{html}"
        );
        assert!(
            html.contains(
                r#"<link rel="alternate" type="application/rss+xml" title="My Blog" href="https://example.com/rss.xml">"#
            ),
            "{key} missing RSS discovery link:\n{html}"
        );
    }

    // Both feeds emitted once each at /atom.xml and /rss.xml.
    let atom = read_asset(&outputs, "atom.xml");
    let rss = read_asset(&outputs, "rss.xml");
    assert!(atom.contains("<?xml version=\"1.0\" encoding=\"utf-8\"?>"));
    assert!(rss.contains("<?xml version=\"1.0\" encoding=\"utf-8\"?>"));

    // Auto-selection: non-draft dated posts only, sorted newest-first then output ascending.
    assert_eq!(feeds.len(), 2);
    for feed in &feeds {
        let titles: Vec<&str> = feed
            .entries
            .iter()
            .map(|e| e.title_or_id.as_str())
            .collect();
        assert_eq!(titles, vec!["Newer A", "Newer B", "Older Post"]);
    }

    // Full XML assertions (verified when full twyla-asset-feed serialization is active).
    assert!(
        atom.contains("Newer A") && atom.contains("Older Post") && !atom.contains("Secret Draft"),
        "atom.xml missing expected entries:\n{atom}"
    );
    assert!(
        rss.contains("Newer A") && rss.contains("Older Post") && !rss.contains("Secret Draft"),
        "rss.xml missing expected entries:\n{rss}"
    );
}

#[test]
fn full_content_post_with_image_cross_link_raw_html_math_and_footnotes() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("templates")).unwrap();
    fs::create_dir_all(root.join("content/blog")).unwrap();
    write_tiny_png(&root.join("pic.png"));
    write_tiny_png(&root.join("feed-only.png"));

    fs::write(
        root.join("templates/lib.typ"),
        concat!(
            "#let template(body, feed: none) = {\n",
            "  if feed != none {\n",
            "    return {\n",
            "      image(\"/feed-only.png\", alt: \"Feed banner\")\n",
            "      body\n",
            "    }\n",
            "  }\n",
            "  asset.feed(title: \"Site Feed\", author: \"Sam\")\n",
            "  body\n",
            "}\n",
        ),
    )
    .unwrap();

    fs::write(
        root.join("content/main.typ"),
        "#set document(title: \"Home\")\nHello!\n",
    )
    .unwrap();
    fs::write(
        root.join("content/blog/beta.typ"),
        concat!(
            "#set document(\n",
            "  title: \"Beta Post\",\n",
            "  date: datetime(year: 2026, month: 2, day: 1),\n",
            ")\n",
            "= Beta Heading <beta-heading>\n",
            "Beta content.\n",
        ),
    )
    .unwrap();
    fs::write(
        root.join("content/blog/alpha.typ"),
        concat!(
            "#set document(\n",
            "  title: \"Alpha Post\",\n",
            "  kind: \"post\",\n",
            "  date: datetime(year: 2026, month: 3, day: 1),\n",
            ")\n",
            "= Local Section <local-sec>\n",
            "See #link(<beta-heading>)[Beta] and #link(<local-sec>)[above].\n\n",
            "A picture: #image(\"/pic.png\", alt: \"Sample\")\n\n",
            "#raw-html(\"<aside>raw note</aside>\")\n\n",
            "Math: $a^2 + b^2 = c^2$.\n\n",
            "A claim.#footnote[Footnote detail.]\n",
        ),
    )
    .unwrap();

    let ctx = TwylaContext::new(root, Some("https://example.com".into())).unwrap();
    let (outputs, feeds, lint_warnings) = render_site_with_feed_lints(&ctx).unwrap();

    assert!(
        lint_warnings.is_empty(),
        "expected zero feed lint warnings for rich post, got: {lint_warnings:#?}"
    );

    assert_eq!(feeds.len(), 1);
    let alpha = feeds[0]
        .entries
        .iter()
        .find(|e| e.title_or_id == "Alpha Post")
        .expect("Alpha Post entry");
    let html = alpha.html.as_deref().expect("Alpha Post HTML");

    assert!(
        !html.contains(ASSET_PENDING),
        "pending asset leaked into feed HTML:\n{html}"
    );
    assert!(
        !html.contains("<html") && !html.contains("<body"),
        "wrapper tags leaked into feed HTML:\n{html}"
    );
    assert!(
        html.contains("https://example.com/assets/pic-"),
        "image src should be absolute asset URL:\n{html}"
    );
    assert!(
        html.contains("https://example.com/assets/feed-only-"),
        "feed-only image src should resolve to absolute asset URL:\n{html}"
    );
    assert!(
        html.contains("href=\"https://example.com/blog/beta/#beta-heading\""),
        "cross-post link should resolve to absolute URL:\n{html}"
    );
    assert!(
        html.contains("href=\"#local-sec\""),
        "intra-post link should remain a local fragment:\n{html}"
    );
    assert!(
        html.contains("<aside>raw note</aside>"),
        "raw-html should be preserved verbatim:\n{html}"
    );
    assert!(
        html.contains("<math"),
        "math equation should render as MathML:\n{html}"
    );
    assert!(
        html.contains("Footnote detail.") && html.contains("doc-endnotes"),
        "footnote should render cleanly inside entry:\n{html}"
    );

    // Feed-only image must also be emitted in Outputs.
    assert!(
        outputs
            .assets()
            .any(|a| a.output_path.starts_with("assets/feed-only-")),
        "feed-only image was not emitted as an asset"
    );

    let atom = read_asset(&outputs, "atom.xml");
    assert!(
        atom.contains("https://example.com/blog/beta/#beta-heading"),
        "atom.xml should include absolute cross-post link:\n{atom}"
    );
}

#[test]
fn summary_only_opt_out_via_template_and_per_entry() {
    // 1. Opt-out via `if feed != none { return none }` in template.
    {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("templates")).unwrap();
        fs::create_dir_all(root.join("content")).unwrap();
        fs::write(
            root.join("templates/lib.typ"),
            concat!(
                "#let template(body, feed: none) = {\n",
                "  if feed != none { return none }\n",
                "  html.html({ html.head(asset.feed(title: \"Summary Feed\", author: \"Sam\")); html.body(body) })\n",
                "}\n",
            ),
        )
        .unwrap();
        fs::write(
            root.join("content/main.typ"),
            concat!(
                "#set document(\n",
                "  title: \"Post\",\n",
                "  date: datetime(year: 2026, month: 3, day: 15),\n",
                "  description: [Short summary.],\n",
                ")\n",
                "Long body that should not be in the feed.\n",
            ),
        )
        .unwrap();

        let ctx = TwylaContext::new(root, Some("https://example.com".into())).unwrap();
        let (outputs, feeds, lint_warnings) = render_site_with_feed_lints(&ctx).unwrap();
        assert!(lint_warnings.is_empty(), "{lint_warnings:#?}");
        assert_eq!(feeds.len(), 1);
        assert_eq!(feeds[0].entries.len(), 1);
        assert_eq!(feeds[0].entries[0].html, None);

        let atom = read_asset(&outputs, "atom.xml");
        assert!(!atom.contains("Long body that should not be in the feed."));
        assert!(!atom.contains("<content"));
    }

    // 2. Per-entry `body: none`, `body: [...]`, and `body: "<p>..."` overrides.
    {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("templates")).unwrap();
        fs::create_dir_all(root.join("content")).unwrap();
        fs::write(
            root.join("templates/lib.typ"),
            concat!(
                "#let template(body, feed: none) = {\n",
                "  if feed != none { return body }\n",
                "  html.html({\n",
                "    html.head({\n",
                "      context asset.feed(\n",
                "        documents().filter(d => d.date != none).sorted(key: d => d.output).map(d => {\n",
                "          if d.output == \"/a/index.html\" { (..d, body: none) }\n",
                "          else if d.output == \"/b/index.html\" { (..d, body: [Overridden *typst*]) }\n",
                "          else { (..d, body: \"<p>Pre-rendered HTML</p>\") }\n",
                "        }),\n",
                "        title: \"Overrides\",\n",
                "        author: \"Sam\",\n",
                "      )\n",
                "    })\n",
                "    html.body(body)\n",
                "  })\n",
                "}\n",
            ),
        )
        .unwrap();
        fs::write(root.join("content/main.typ"), "Home\n").unwrap();
        fs::write(
            root.join("content/a.typ"),
            "#set document(title: \"A\", date: datetime(year: 2026, month: 1, day: 1))\nBody A\n",
        )
        .unwrap();
        fs::write(
            root.join("content/b.typ"),
            "#set document(title: \"B\", date: datetime(year: 2026, month: 1, day: 2))\nBody B\n",
        )
        .unwrap();
        fs::write(
            root.join("content/c.typ"),
            "#set document(title: \"C\", date: datetime(year: 2026, month: 1, day: 3))\nBody C\n",
        )
        .unwrap();

        let ctx = TwylaContext::new(root, Some("https://example.com".into())).unwrap();
        let (_outputs, feeds, lint_warnings) = render_site_with_feed_lints(&ctx).unwrap();
        assert!(lint_warnings.is_empty(), "{lint_warnings:#?}");
        assert_eq!(feeds.len(), 1);
        let entries = &feeds[0].entries;
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].title_or_id, "A");
        assert_eq!(entries[0].html, None);
        assert_eq!(entries[1].title_or_id, "B");
        assert_eq!(
            entries[1].html.as_deref(),
            Some("<p>Overridden <strong>typst</strong></p>")
        );
        assert_eq!(entries[2].title_or_id, "C");
        assert_eq!(entries[2].html.as_deref(), Some("<p>Pre-rendered HTML</p>"));
    }
}

#[test]
fn custom_mapped_and_synthetic_entries_with_custom_output_and_read() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("templates")).unwrap();
    fs::create_dir_all(root.join("content")).unwrap();

    fs::write(
        root.join("templates/lib.typ"),
        concat!(
            "#let template(body, feed: none) = {\n",
            "  if feed != none { return body }\n",
            "  html.html({ html.head(html.meta(charset: \"utf-8\")); html.body(body) })\n",
            "}\n",
        ),
    )
    .unwrap();

    fs::write(
        root.join("content/main.typ"),
        concat!(
            "#let custom-feed = asset.feed(\n",
            "  (\n",
            "    (\n",
            "      title: \"Release v1.0\",\n",
            "      url: \"https://example.com/releases/v1\",\n",
            "      id: \"urn:uuid:12345678-1234-1234-1234-123456789abc\",\n",
            "      date: datetime(year: 2026, month: 4, day: 15, hour: 12, minute: 30, second: 0),\n",
            "      author: (name: \"Ada\", email: \"ada@example.com\", uri: \"https://example.com/ada\"),\n",
            "      categories: (\"release\", (term: \"rust\", label: \"Rust\")),\n",
            "      enclosure: (url: \"https://example.com/dl/v1.tar.gz\", length: 4096, type: \"application/gzip\"),\n",
            "      body: [Release *notes* here.],\n",
            "    ),\n",
            "  ),\n",
            "  title: \"Releases\",\n",
            "  output: \"/releases/atom.xml\",\n",
            "  self-url: auto,\n",
            ")\n",
            "#context [\n",
            "  FEED_URL:#custom-feed.url()\n",
            "  XML_LEN:#custom-feed.read().len()\n",
            "]\n",
        ),
    )
    .unwrap();

    let ctx = TwylaContext::new(root, Some("https://example.com".into())).unwrap();
    let (outputs, feeds, lint_warnings) = render_site_with_feed_lints(&ctx).unwrap();

    assert!(lint_warnings.is_empty(), "{lint_warnings:#?}");
    assert_eq!(feeds.len(), 1);
    assert_eq!(feeds[0].output_path, "releases/atom.xml");
    assert_eq!(
        feeds[0].entries[0].html.as_deref(),
        Some("<p>Release <strong>notes</strong> here.</p>")
    );

    let main_html = page_html(&outputs, "index.html");
    assert!(
        main_html.contains("FEED_URL:https://example.com/releases/atom.xml"),
        "custom-feed.url() did not resolve:\n{main_html}"
    );
    assert!(
        !main_html.contains("XML_LEN:0"),
        "custom-feed.read() returned empty XML:\n{main_html}"
    );

    let xml = read_asset(&outputs, "releases/atom.xml");
    assert!(xml.contains("https://example.com/releases/atom.xml"), "{xml}");
    assert!(xml.contains("Release v1.0"), "{xml}");
    assert!(xml.contains("Ada"), "{xml}");
    assert!(xml.contains("application/gzip"), "{xml}");
}

#[test]
fn feed_lints_fire_and_clear_end_to_end() {
    // 1. `feed-missing-base-url` when base_url is None.
    {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("content")).unwrap();
        fs::write(
            root.join("content/main.typ"),
            concat!(
                "#set document(title: \"Post\", date: datetime(year: 2026, month: 1, day: 1))\n",
                "#asset.feed(title: \"Blog\")\n",
                "Hello!\n",
            ),
        )
        .unwrap();

        let ctx = TwylaContext::new(root, None).unwrap();
        let (_outputs, _feeds, warnings) = render_site_with_feed_lints(&ctx).unwrap();
        assert!(
            warnings
                .iter()
                .any(|w| w.message.contains("[feed-missing-base-url]")),
            "expected feed-missing-base-url warning, got: {warnings:#?}"
        );
    }

    // 2. `feed-html-wrapper` when template forgets `if feed != none`, pointing at real span.
    {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("templates")).unwrap();
        fs::create_dir_all(root.join("content")).unwrap();
        fs::write(
            root.join("templates/lib.typ"),
            concat!(
                "#let template(body) = html.html({\n",
                "  html.head(asset.feed(title: \"Blog\"))\n",
                "  html.body(html.nav(html.a(href: \"https://example.com/\")[Home]) + body)\n",
                "})\n",
            ),
        )
        .unwrap();
        fs::write(
            root.join("content/main.typ"),
            "#set document(title: \"Post\", date: datetime(year: 2026, month: 1, day: 1))\nBody\n",
        )
        .unwrap();

        let ctx = TwylaContext::new(root, Some("https://example.com".into())).unwrap();
        let (_outputs, feeds, warnings) = render_site_with_feed_lints(&ctx).unwrap();
        assert!(
            feeds[0].entries[0].wrapper_span.is_some(),
            "expected non-detached wrapper_span pointing at template's html.html"
        );
        let wrapper_warn = warnings
            .iter()
            .find(|w| w.message.contains("[feed-html-wrapper]"))
            .expect("expected feed-html-wrapper warning");
        assert!(
            !wrapper_warn.span.is_detached(),
            "expected feed-html-wrapper diagnostic to carry a source span"
        );
        assert!(
            wrapper_warn
                .hints
                .iter()
                .any(|h| h.v.contains("if feed != none")),
            "expected hint showing `if feed != none`: {:?}",
            wrapper_warn.hints
        );
    }

    // 3. `feed-relative-url` when post contains a relative link under `--base-url`.
    {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("templates")).unwrap();
        fs::create_dir_all(root.join("content")).unwrap();
        fs::write(
            root.join("templates/lib.typ"),
            concat!(
                "#let template(body, feed: none) = {\n",
                "  if feed != none { return body }\n",
                "  html.html({ html.head(asset.feed(title: \"Blog\")); html.body(body) })\n",
                "}\n",
            ),
        )
        .unwrap();
        fs::write(
            root.join("content/main.typ"),
            concat!(
                "#set document(title: \"Post\", date: datetime(year: 2026, month: 1, day: 1))\n",
                "See #link(\"/about/\")[About].\n",
            ),
        )
        .unwrap();

        let ctx = TwylaContext::new(root, Some("https://example.com".into())).unwrap();
        let (_outputs, _feeds, warnings) = render_site_with_feed_lints(&ctx).unwrap();
        assert!(
            warnings
                .iter()
                .any(|w| w.message.contains("[feed-relative-url]") && w.message.contains("/about/")),
            "expected feed-relative-url warning for /about/, got: {warnings:#?}"
        );
    }
}

#[test]
fn watch_session_editing_post_updates_feed() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::create_dir_all(root.join("templates")).unwrap();
    fs::create_dir_all(root.join("content/blog")).unwrap();

    fs::write(
        root.join("templates/lib.typ"),
        concat!(
            "#let template(body, feed: none) = {\n",
            "  if feed != none { return body }\n",
            "  html.html({ html.head(asset.feed(title: \"Watch Blog\")); html.body(body) })\n",
            "}\n",
        ),
    )
    .unwrap();
    fs::write(root.join("content/main.typ"), "Index\n").unwrap();
    let post = root.join("content/blog/post.typ");
    fs::write(
        &post,
        "#set document(title: \"Post\", date: datetime(year: 2026, month: 4, day: 1))\nInitial body copy.\n",
    )
    .unwrap();

    let ctx = TwylaContext::new(&root, Some("https://example.com".into())).unwrap();
    let mut session = RenderSession::new(&ctx).unwrap();

    let r1 = session.render();
    let out1 = r1.result.expect("first render");
    let xml1 = read_asset(&out1, "atom.xml");
    assert!(xml1.contains("Initial body copy."), "{xml1}");

    std::thread::sleep(Duration::from_millis(15));
    fs::write(
        &post,
        "#set document(title: \"Post\", date: datetime(year: 2026, month: 4, day: 1))\nUpdated body copy.\n",
    )
    .unwrap();

    let mut changed = ChangedPaths::default();
    changed.paths.insert(post);
    let r2 = session.render_after(&changed);
    let out2 = r2.result.expect("second render");
    let xml2 = read_asset(&out2, "atom.xml");
    assert!(xml2.contains("Updated body copy."), "{xml2}");
    assert!(!xml2.contains("Initial body copy."), "{xml2}");
}

#[test]
fn invalid_feed_entries_and_timezone_error_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("content")).unwrap();

    // Non-dict entry should error cleanly.
    fs::write(
        root.join("content/main.typ"),
        "#asset.feed((1, 2), title: \"Bad\")\n",
    )
    .unwrap();
    let ctx = TwylaContext::new(root, Some("https://example.com".into())).unwrap();
    let err = render_site(&ctx).err().expect("expected error for non-dict entries");
    let msg = format!("{err}");
    assert!(
        msg.contains("expected each feed entry to be a dictionary"),
        "unexpected error:\n{msg}"
    );

    // Out-of-range timezone should error cleanly.
    fs::write(
        root.join("content/main.typ"),
        "#asset.feed(title: \"Bad TZ\", timezone: 2000)\n",
    )
    .unwrap();
    let err = render_site(&ctx).err().expect("expected error for bad timezone");
    let msg = format!("{err}");
    assert!(
        msg.contains("timezone"),
        "unexpected timezone error:\n{msg}"
    );
}

#[test]
fn feed_only_js_asset_and_body_opt_out_over_content_key() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir_all(root.join("templates")).unwrap();
    fs::create_dir_all(root.join("content")).unwrap();
    fs::create_dir_all(root.join("scripts")).unwrap();

    fs::write(
        root.join("scripts/feed_only.js"),
        "export const widget = () => 'ok';\n",
    )
    .unwrap();
    fs::write(
        root.join("templates/lib.typ"),
        concat!(
            "#let template(body, feed: none) = {\n",
            "  if feed != none {\n",
            "    return [\n",
            "      #body\n",
            "      #context html.a(href: asset.js(\"/scripts/feed_only.js\").url())[Script]\n",
            "    ]\n",
            "  }\n",
            "  html.html({\n",
            "    html.head({\n",
            "      context asset.feed(\n",
            "        (\n",
            "          ..documents().filter(d => not d.draft and d.date != none),\n",
            "          (\n",
            "            title: \"Opted Out\",\n",
            "            url: \"https://example.com/opted-out/\",\n",
            "            date: datetime(year: 2026, month: 4, day: 2),\n",
            "            body: none,\n",
            "            content: \"<p>Should not appear</p>\",\n",
            "          ),\n",
            "        ),\n",
            "        title: \"JS Feed\",\n",
            "        author: \"Sam\",\n",
            "      )\n",
            "    })\n",
            "    html.body(body)\n",
            "  })\n",
            "}\n",
        ),
    )
    .unwrap();
    fs::write(
        root.join("content/main.typ"),
        "#set document(title: \"Post\", date: datetime(year: 2026, month: 4, day: 1))\nHello feed.\n",
    )
    .unwrap();

    let ctx = TwylaContext::new(root, Some("https://example.com".into())).unwrap();
    let (outputs, _feeds, warnings) = render_site_with_feed_lints(&ctx).unwrap();
    assert!(
        !warnings.iter().any(|w| w.message.contains("[feed-missing-author]")),
        "did not expect feed-missing-author when author is set: {warnings:#?}"
    );
    let xml = read_asset(&outputs, "atom.xml");
    assert!(xml.contains("feed_only"), "feed-only JS asset URL missing:\n{xml}");
    assert!(
        !xml.contains("Should not appear"),
        "body: none opt-out leaked content key:\n{xml}"
    );
    assert!(
        outputs.assets().any(|a| a.output_path.contains("feed_only")),
        "feed-only JS asset should be emitted"
    );
}
