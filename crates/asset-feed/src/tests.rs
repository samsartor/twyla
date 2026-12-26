use quick_xml::Reader;
use quick_xml::events::Event;
use typst_library::foundations::{Array, Content, Datetime, Dict, Str, Value};
use typst_library::text::TextElem;
use typst_syntax::Span;

use crate::datetime::{iso_weekday, validate_datetime};
use crate::{FeedFormat, FeedMeta, build};

fn base_meta(format: FeedFormat) -> FeedMeta {
    FeedMeta {
        format,
        title: None,
        description: None,
        url: None,
        self_url: None,
        id: None,
        updated: None,
        author: Value::None,
        language: None,
        rights: None,
        icon: None,
        logo: None,
        timezone_offset_minutes: 0,
    }
}

fn text_content(s: &str) -> Content {
    TextElem::packed(s)
}

fn dict(pairs: impl IntoIterator<Item = (&'static str, Value)>) -> Dict {
    let mut d = Dict::new();
    for (k, v) in pairs {
        d.insert(Str::from(k), v);
    }
    d
}

fn build_xml(
    meta: &FeedMeta,
    entries: &[Dict],
    bodies: &[Option<String>],
) -> (twyla_core::asset::Built, String) {
    let built = build(meta, entries, bodies, Span::detached()).expect("build should succeed");
    let raw = built.emit.read().expect("emit bytes");
    let xml = String::from_utf8(raw.to_vec()).expect("valid utf-8 xml");
    assert_valid_xml(&xml);
    (built, xml)
}

/// Parse `xml` strictly with `quick_xml::Reader` to verify well-formedness.
fn assert_valid_xml(xml: &str) {
    let mut reader = Reader::from_str(xml);
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(e) => panic!("invalid XML at position {}: {e}\n{xml}", reader.error_position()),
        }
        buf.clear();
    }
}

/// Extract concatenated text + CDATA payload of the first element matching `tag`.
fn extract_elem_text(xml: &str, tag: &str) -> Option<String> {
    let mut reader = Reader::from_str(xml);
    let mut buf = Vec::new();
    let mut inside = false;
    let mut out = String::new();
    loop {
        match reader.read_event_into(&mut buf).expect("valid xml") {
            Event::Start(e) if e.name().as_ref() == tag.as_bytes() => {
                inside = true;
            }
            Event::End(e) if inside && e.name().as_ref() == tag.as_bytes() => {
                return Some(out);
            }
            Event::Text(t) if inside => {
                out.push_str(&t.decode().expect("utf8"));
            }
            Event::CData(c) if inside => {
                out.push_str(std::str::from_utf8(&c.into_inner()).expect("utf8"));
            }
            Event::Eof => return None,
            _ => {}
        }
        buf.clear();
    }
}

#[test]
fn atom_full_output() {
    let mut meta = base_meta(FeedFormat::Atom);
    meta.title = Some(Content::sequence([
        text_content("My "),
        text_content("Blog & Notes"),
    ]));
    meta.description = Some(text_content("Thoughts on <rust> & typst"));
    meta.url = Some("https://example.com/".into());
    meta.self_url = Some("https://example.com/atom.xml".into());
    meta.id = Some("urn:uuid:site-root".into());
    meta.language = Some("en-US".into());
    meta.rights = Some(text_content("CC BY 4.0"));
    meta.icon = Some("https://example.com/favicon.ico".into());
    meta.logo = Some("https://example.com/logo.png".into());
    meta.author = Value::Array(Array::from_iter([
        Value::Str("Alice".into()),
        Value::Dict(dict([
            ("name", Value::Str("Bob".into())),
            ("email", Value::Str("bob@example.com".into())),
            ("uri", Value::Str("https://bob.example.com".into())),
        ])),
    ]));

    let e0 = dict([
        ("title", Value::Content(text_content("First <Post>"))),
        ("url", Value::Str("https://example.com/posts/first/".into())),
        (
            "date",
            Value::Datetime(Datetime::from_ymd(2026, 4, 10).unwrap()),
        ),
        (
            "updated",
            Value::Datetime(Datetime::from_ymd_hms(2026, 4, 12, 15, 30, 0).unwrap()),
        ),
        (
            "description",
            Value::Content(text_content("Summary with & ampersand")),
        ),
        ("author", Value::Str("Guest Author".into())),
        (
            "categories",
            Value::Array(Array::from_iter([
                Value::Str("rust".into()),
                Value::Dict(dict([
                    ("term", Value::Str("ssg".into())),
                    ("label", Value::Str("Static Sites".into())),
                    ("scheme", Value::Str("https://example.com/tags".into())),
                ])),
            ])),
        ),
        (
            "enclosure",
            Value::Dict(dict([
                ("url", Value::Str("https://example.com/ep1.mp3".into())),
                ("length", Value::Int(123_456)),
                ("type", Value::Str("audio/mpeg".into())),
            ])),
        ),
    ]);

    let e1 = dict([
        ("id", Value::Str("urn:uuid:custom-entry-id".into())),
        ("title", Value::Str("Second Post".into())),
        (
            "url",
            Value::Str("https://example.com/posts/second/".into()),
        ),
        (
            "date",
            Value::Datetime(Datetime::from_ymd(2026, 4, 11).unwrap()),
        ),
        ("content", Value::Str("<p>Fallback HTML</p>".into())),
        (
            "enclosure",
            Value::Array(Array::from_iter([
                Value::Dict(dict([("url", Value::Str("https://example.com/a.bin".into()))])),
                Value::Dict(dict([
                    ("url", Value::Str("https://example.com/b.ogg".into())),
                    ("type", Value::Str("audio/ogg".into())),
                ])),
            ])),
        ),
    ]);

    let bodies = vec![
        Some("<p>Hello <em>world</em> &amp; friends</p>".to_owned()),
        None,
    ];
    let (built, xml) = build_xml(&meta, &[e0, e1], &bodies);

    assert_eq!(built.ext.as_deref(), Some("xml"));
    assert_eq!(built.output_path.as_deref(), Some("atom.xml"));
    assert_eq!(
        built.sha256,
        twyla_core::asset::sha256(xml.as_bytes())
    );

    assert!(xml.starts_with("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n"));
    assert!(xml.contains(
        "<feed xmlns=\"http://www.w3.org/2005/Atom\" xml:lang=\"en-US\" xml:base=\"https://example.com/\">"
    ));
    assert!(xml.contains("<id>urn:uuid:site-root</id>"));
    assert!(xml.contains("<title>My Blog &amp; Notes</title>"));
    assert!(xml.contains("<subtitle>Thoughts on &lt;rust&gt; &amp; typst</subtitle>"));
    // max_updated derived from e0's updated (2026-04-12T15:30:00Z > e1's 2026-04-11)
    assert!(xml.contains("<updated>2026-04-12T15:30:00Z</updated>"));
    assert!(xml.contains(
        "<link rel=\"self\" type=\"application/atom+xml\" href=\"https://example.com/atom.xml\"/>"
    ));
    assert!(xml.contains(
        "<link rel=\"alternate\" type=\"text/html\" href=\"https://example.com/\"/>"
    ));
    assert!(xml.contains("<name>Alice</name>"));
    assert!(xml.contains("<name>Bob</name>"));
    assert!(xml.contains("<email>bob@example.com</email>"));
    assert!(xml.contains("<uri>https://bob.example.com</uri>"));
    assert!(xml.contains("<rights>CC BY 4.0</rights>"));
    assert!(xml.contains("<icon>https://example.com/favicon.ico</icon>"));
    assert!(xml.contains("<logo>https://example.com/logo.png</logo>"));
    assert!(xml.contains("<generator>twyla</generator>"));

    // Entry 0
    assert!(xml.contains("<id>https://example.com/posts/first/</id>"));
    assert!(xml.contains("<title>First &lt;Post&gt;</title>"));
    assert!(xml.contains("<published>2026-04-10T00:00:00Z</published>"));
    assert!(xml.contains("<summary>Summary with &amp; ampersand</summary>"));
    assert!(xml.contains(
        "<content type=\"html\">&lt;p&gt;Hello &lt;em&gt;world&lt;/em&gt; &amp;amp; friends&lt;/p&gt;</content>"
    ));
    assert!(xml.contains("<name>Guest Author</name>"));
    assert!(xml.contains("<category term=\"rust\"/>"));
    assert!(xml.contains(
        "<category term=\"ssg\" label=\"Static Sites\" scheme=\"https://example.com/tags\"/>"
    ));
    assert!(xml.contains(
        "<link rel=\"enclosure\" href=\"https://example.com/ep1.mp3\" length=\"123456\" type=\"audio/mpeg\"/>"
    ));

    // Entry 1
    assert!(xml.contains("<id>urn:uuid:custom-entry-id</id>"));
    assert!(xml.contains("<content type=\"html\">&lt;p&gt;Fallback HTML&lt;/p&gt;</content>"));
    assert!(xml.contains("<link rel=\"enclosure\" href=\"https://example.com/a.bin\"/>"));
    assert!(xml.contains(
        "<link rel=\"enclosure\" href=\"https://example.com/b.ogg\" type=\"audio/ogg\"/>"
    ));
}

#[test]
fn atom_zero_config_and_relative_url_no_xml_base() {
    let mut meta = base_meta(FeedFormat::Atom);
    meta.url = Some("/".into());
    meta.self_url = Some("/atom.xml".into());

    let (_, xml) = build_xml(&meta, &[], &[]);
    assert!(xml.contains("<feed xmlns=\"http://www.w3.org/2005/Atom\">"));
    assert!(!xml.contains("xml:base"));
    assert!(!xml.contains("xml:lang"));
    assert!(xml.contains("<id>/atom.xml</id>"));
    assert!(xml.contains("<title></title>"));
    assert!(xml.contains("<generator>twyla</generator>"));
}

#[test]
fn rss_minimal_omits_unused_namespaces() {
    let meta = base_meta(FeedFormat::Rss);
    let e0 = dict([
        ("title", Value::Str("Minimal Item".into())),
        ("url", Value::Str("https://example.com/1".into())),
        ("author", Value::Str("alice@example.com".into())),
    ]);
    let (built, xml) = build_xml(&meta, &[e0], &[None]);

    assert_eq!(built.ext.as_deref(), Some("xml"));
    assert_eq!(built.output_path.as_deref(), Some("rss.xml"));
    assert!(xml.starts_with("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n"));
    assert!(xml.contains("<rss version=\"2.0\">"));
    assert!(!xml.contains("xmlns:atom"));
    assert!(!xml.contains("xmlns:content"));
    assert!(!xml.contains("xmlns:dc"));
    assert!(xml.contains("<title></title>"));
    assert!(xml.contains("<link>/</link>"));
    assert!(xml.contains("<description></description>"));
    assert!(xml.contains("<author>alice@example.com</author>"));
    assert!(xml.contains("<guid isPermaLink=\"true\">https://example.com/1</guid>"));
}

#[test]
fn rss_full_output_and_namespaces() {
    let mut meta = base_meta(FeedFormat::Rss);
    meta.title = Some(text_content("Example RSS"));
    meta.description = Some(text_content("Latest posts"));
    meta.url = Some("https://example.com/".into());
    meta.self_url = Some("https://example.com/rss.xml".into());
    meta.language = Some("en".into());
    meta.rights = Some(text_content("Copyright 2026"));
    meta.author = Value::Str("Default Name".into());
    meta.timezone_offset_minutes = -300; // -0500

    let e0 = dict([
        ("title", Value::Str("Post One".into())),
        ("url", Value::Str("https://example.com/one/".into())),
        ("id", Value::Str("urn:uuid:post-one".into())),
        (
            "date",
            Value::Datetime(Datetime::from_ymd_hms(2026, 4, 12, 9, 30, 0).unwrap()),
        ),
        ("description", Value::Str("A short summary.".into())),
        (
            "authors",
            Value::Array(Array::from_iter([
                Value::Dict(dict([
                    ("name", Value::Str("Alice".into())),
                    ("email", Value::Str("alice@example.com".into())),
                ])),
                Value::Dict(dict([("email", Value::Str("ops@example.com".into()))])),
                Value::Dict(dict([("name", Value::Str("Carol".into()))])),
            ])),
        ),
        (
            "categories",
            Value::Array(Array::from_iter([
                Value::Str("news".into()),
                Value::Dict(dict([
                    ("term", Value::Str("rust".into())),
                    ("domain", Value::Str("https://example.com/cat".into())),
                ])),
                Value::Dict(dict([
                    ("term", Value::Str("typst".into())),
                    ("scheme", Value::Str("https://example.com/scheme".into())),
                ])),
            ])),
        ),
        (
            "enclosure",
            Value::Dict(dict([
                ("url", Value::Str("https://example.com/audio.mp3".into())),
                ("length", Value::Int(54321)),
                ("type", Value::Str("audio/mpeg".into())),
            ])),
        ),
    ]);

    // Item 1 falls back to meta.author ("Default Name" -> <dc:creator>) and uses `updated` for pubDate
    let e1 = dict([
        ("title", Value::Str("Post Two".into())),
        ("url", Value::Str("/relative/two/".into())),
        (
            "updated",
            Value::Datetime(Datetime::from_ymd(2024, 2, 29).unwrap()),
        ),
    ]);

    let bodies = vec![Some("<p>Hello <b>RSS</b>!</p>".to_owned()), None];
    let (_, xml) = build_xml(&meta, &[e0, e1], &bodies);

    assert!(xml.contains(
        "<rss version=\"2.0\" xmlns:atom=\"http://www.w3.org/2005/Atom\" xmlns:content=\"http://purl.org/rss/1.0/modules/content/\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\">"
    ));
    assert!(xml.contains("<title>Example RSS</title>"));
    assert!(xml.contains("<link>https://example.com/</link>"));
    assert!(xml.contains("<description>Latest posts</description>"));
    assert!(xml.contains("<language>en</language>"));
    assert!(xml.contains("<copyright>Copyright 2026</copyright>"));
    assert!(xml.contains("<lastBuildDate>Sun, 12 Apr 2026 09:30:00 -0500</lastBuildDate>"));
    assert!(xml.contains(
        "<atom:link href=\"https://example.com/rss.xml\" rel=\"self\" type=\"application/rss+xml\"/>"
    ));
    assert!(xml.contains("<generator>twyla</generator>"));

    // Item 0
    assert!(xml.contains("<guid isPermaLink=\"false\">urn:uuid:post-one</guid>"));
    assert!(xml.contains("<pubDate>Sun, 12 Apr 2026 09:30:00 -0500</pubDate>"));
    assert!(xml.contains("<content:encoded><![CDATA[<p>Hello <b>RSS</b>!</p>]]></content:encoded>"));
    assert!(xml.contains("<author>alice@example.com (Alice)</author>"));
    assert!(xml.contains("<author>ops@example.com</author>"));
    assert!(xml.contains("<dc:creator>Carol</dc:creator>"));
    assert!(xml.contains("<category>news</category>"));
    assert!(xml.contains("<category domain=\"https://example.com/cat\">rust</category>"));
    assert!(xml.contains("<category domain=\"https://example.com/scheme\">typst</category>"));
    assert!(xml.contains(
        "<enclosure url=\"https://example.com/audio.mp3\" length=\"54321\" type=\"audio/mpeg\"/>"
    ));

    // Item 1
    assert!(xml.contains("<guid isPermaLink=\"false\">/relative/two/</guid>"));
    assert!(xml.contains("<pubDate>Thu, 29 Feb 2024 00:00:00 -0500</pubDate>"));
    assert!(xml.contains("<dc:creator>Default Name</dc:creator>"));
}

#[test]
fn rss_cdata_splits_closing_sequence_and_roundtrips() {
    let cases = [
        "a]]>b",
        "a]]]>b",
        "]]>]]>",
        "<pre><code>if (arr[idx[0]]>0) { /* ]]> */ }</code></pre>",
        "]]>",
    ];

    for html in cases {
        let meta = base_meta(FeedFormat::Rss);
        let entry = dict([("title", Value::Str("CDATA Test".into()))]);
        let (_, xml) = build_xml(&meta, &[entry], &[Some(html.to_owned())]);

        assert!(xml.contains("]]]]><![CDATA[>"), "expected split CDATA in:\n{xml}");
        let parsed = extract_elem_text(&xml, "content:encoded").expect("content:encoded present");
        assert_eq!(parsed, html, "CDATA roundtrip failed for {html:?}\nXML:\n{xml}");
    }
}

#[test]
fn datetime_formatting_known_dates_and_offsets() {
    let cases = [
        // (y, m, d, h, min, s, offset_min, expected_rfc3339, expected_rfc2822)
        (
            2026,
            4,
            12,
            0,
            0,
            0,
            0,
            "2026-04-12T00:00:00Z",
            "Sun, 12 Apr 2026 00:00:00 +0000",
        ),
        (
            2024,
            2,
            29,
            14,
            5,
            9,
            -300,
            "2024-02-29T14:05:09-05:00",
            "Thu, 29 Feb 2024 14:05:09 -0500",
        ),
        (
            2000,
            1,
            1,
            0,
            0,
            0,
            330,
            "2000-01-01T00:00:00+05:30",
            "Sat, 01 Jan 2000 00:00:00 +0530",
        ),
        (
            1970,
            1,
            1,
            0,
            0,
            0,
            0,
            "1970-01-01T00:00:00Z",
            "Thu, 01 Jan 1970 00:00:00 +0000",
        ),
        (
            2025,
            12,
            31,
            23,
            59,
            59,
            840,
            "2025-12-31T23:59:59+14:00",
            "Wed, 31 Dec 2025 23:59:59 +1400",
        ),
        (
            1900,
            3,
            1,
            8,
            0,
            0,
            -720,
            "1900-03-01T08:00:00-12:00",
            "Thu, 01 Mar 1900 08:00:00 -1200",
        ),
    ];

    for (y, m, d, h, min, s, off, rfc3339, rfc2822) in cases {
        let dt = Datetime::from_ymd_hms(y, m, d, h, min, s).unwrap();
        let validated = validate_datetime(dt, "test", Span::detached()).unwrap();
        assert_eq!(validated.format_rfc3339(off), rfc3339);
        assert_eq!(validated.format_rfc2822(off), rfc2822);
        // Verify fallback weekday algorithm agrees with Typst's Datetime::weekday().
        assert_eq!(Some(iso_weekday(y, m, d)), dt.weekday());
    }
}

#[test]
fn unrecognized_keys_and_none_values_are_silently_ignored() {
    let entry = dict([
        ("title", Value::Str("Clean".into())),
        ("url", Value::Str("https://example.com/clean/".into())),
        ("draft", Value::Bool(false)),
        ("kind", Value::Str("page".into())),
        ("extra", Value::Dict(dict([("rating", Value::Int(5))]))),
        ("output", Value::Str("clean/index.html".into())),
        ("source", Value::Str("content/clean.typ".into())),
        ("redirect-status", Value::Int(301)),
        ("description", Value::None),
        ("date", Value::None),
        ("updated", Value::None),
        ("id", Value::None),
        ("author", Value::None),
        ("authors", Value::None),
        ("categories", Value::None),
        ("enclosure", Value::None),
        ("content", Value::None),
    ]);

    for format in [FeedFormat::Atom, FeedFormat::Rss] {
        let meta = base_meta(format);
        let (_, xml) = build_xml(&meta, std::slice::from_ref(&entry), &[None]);
        assert!(xml.contains("Clean"));
        assert!(!xml.contains("draft"));
        assert!(!xml.contains("redirect-status"));
        assert!(!xml.contains("rating"));
    }
}

#[test]
fn validation_errors_report_clear_diagnostics() {
    let assert_err = |meta: &FeedMeta, entries: &[Dict], bodies: &[Option<String>], needle: &str| {
        let errs = build(meta, entries, bodies, Span::detached()).unwrap_err();
        assert!(!errs.is_empty());
        assert!(
            errs[0].message.contains(needle),
            "expected error containing {needle:?}, got {:?}",
            errs[0].message
        );
    };

    // Mismatched rendered_bodies length
    assert_err(
        &base_meta(FeedFormat::Atom),
        &[dict([])],
        &[],
        "does not match rendered bodies length",
    );

    // Invalid timezone offset
    let mut bad_tz = base_meta(FeedFormat::Atom);
    bad_tz.timezone_offset_minutes = 1440;
    assert_err(&bad_tz, &[], &[], "timezone");

    let mut bad_tz_neg = base_meta(FeedFormat::Rss);
    bad_tz_neg.timezone_offset_minutes = -1440;
    assert_err(&bad_tz_neg, &[], &[], "timezone");

    // Time-only datetime on meta.updated
    let mut time_only_meta = base_meta(FeedFormat::Atom);
    time_only_meta.updated = Some(Datetime::from_hms(12, 0, 0).unwrap());
    assert_err(&time_only_meta, &[], &[], "must include a date");

    // Time-only datetime on entry.date
    assert_err(
        &base_meta(FeedFormat::Atom),
        &[dict([(
            "date",
            Value::Datetime(Datetime::from_hms(8, 30, 0).unwrap()),
        )])],
        &[None],
        "feed entry 0: `date`",
    );

    // Non-datetime entry.date
    assert_err(
        &base_meta(FeedFormat::Rss),
        &[dict([("date", Value::Str("2026-04-12".into()))])],
        &[None],
        "feed entry 0: `date` must be a datetime",
    );

    // Bad entry.title type
    assert_err(
        &base_meta(FeedFormat::Atom),
        &[dict([("title", Value::Int(42))])],
        &[None],
        "feed entry 0: `title` must be a string or content",
    );

    // Bad entry.url type
    assert_err(
        &base_meta(FeedFormat::Atom),
        &[dict([("url", Value::Bool(true))])],
        &[None],
        "feed entry 0: `url` must be a string",
    );

    // Bad entry.content type
    assert_err(
        &base_meta(FeedFormat::Atom),
        &[dict([("content", Value::Int(7))])],
        &[None],
        "feed entry 0: `content` must be a string or content",
    );

    // Bad meta.author type
    let mut bad_author = base_meta(FeedFormat::Atom);
    bad_author.author = Value::Int(1);
    assert_err(&bad_author, &[], &[], "feed `author`");

    // Empty author dict
    assert_err(
        &base_meta(FeedFormat::Atom),
        &[dict([("author", Value::Dict(dict([])))])],
        &[None],
        "at least `name` or `email`",
    );

    // Bad author array element
    assert_err(
        &base_meta(FeedFormat::Atom),
        &[dict([(
            "authors",
            Value::Array(Array::from_iter([Value::Str("Ok".into()), Value::Int(9)])),
        )])],
        &[None],
        "feed entry 0: `authors`[1]",
    );

    // Bad categories (not an array)
    assert_err(
        &base_meta(FeedFormat::Atom),
        &[dict([("categories", Value::Str("rust".into()))])],
        &[None],
        "`categories` must be an array",
    );

    // Category dict missing term
    assert_err(
        &base_meta(FeedFormat::Rss),
        &[dict([(
            "categories",
            Value::Array(Array::from_iter([Value::Dict(dict([(
                "label",
                Value::Str("Rust".into()),
            )]))])),
        )])],
        &[None],
        "missing required `term`",
    );

    // Bad enclosure (not a dict/array)
    assert_err(
        &base_meta(FeedFormat::Rss),
        &[dict([("enclosure", Value::Str("https://a.com/x.mp3".into()))])],
        &[None],
        "`enclosure` must be a dictionary",
    );

    // Enclosure missing url
    assert_err(
        &base_meta(FeedFormat::Atom),
        &[dict([("enclosure", Value::Dict(dict([("length", Value::Int(10))])))])],
        &[None],
        "missing required `url`",
    );

    // Enclosure negative length
    assert_err(
        &base_meta(FeedFormat::Atom),
        &[dict([(
            "enclosure",
            Value::Dict(dict([
                ("url", Value::Str("https://example.com/a.mp3".into())),
                ("length", Value::Int(-5)),
            ])),
        )])],
        &[None],
        "non-negative integer",
    );

    // Out-of-range year
    if let Some(dt) = Datetime::from_ymd(-50, 1, 1) {
        assert_err(
            &base_meta(FeedFormat::Atom),
            &[dict([("date", Value::Datetime(dt))])],
            &[None],
            "year -50 must be between 0 and 9999",
        );
    }
}

#[test]
fn atom_id_fallback_chain_and_explicit_meta_updated() {
    // 1. No id, self_url, or url -> "/"
    let meta = base_meta(FeedFormat::Atom);
    let (_, xml) = build_xml(&meta, &[], &[]);
    assert!(xml.contains("<id>/</id>"));

    // 2. Only url -> url (also check http:// triggers xml:base)
    let mut meta = base_meta(FeedFormat::Atom);
    meta.url = Some("http://localhost:8080/".into());
    let (_, xml) = build_xml(&meta, &[], &[]);
    assert!(xml.contains("<id>http://localhost:8080/</id>"));
    assert!(xml.contains("xml:base=\"http://localhost:8080/\""));

    // 3. Explicit meta.updated overrides newer entry dates in both Atom and RSS
    let mut meta = base_meta(FeedFormat::Atom);
    meta.updated = Some(Datetime::from_ymd(2020, 1, 1).unwrap());
    let entry = dict([
        ("url", Value::Str("https://example.com/post/".into())),
        (
            "date",
            Value::Datetime(Datetime::from_ymd(2026, 4, 12).unwrap()),
        ),
    ]);
    let (_, atom_xml) = build_xml(&meta, std::slice::from_ref(&entry), &[None]);
    assert!(atom_xml.contains("<updated>2020-01-01T00:00:00Z</updated>"));

    meta.format = FeedFormat::Rss;
    let (_, rss_xml) = build_xml(&meta, &[entry], &[None]);
    assert!(rss_xml.contains("<lastBuildDate>Wed, 01 Jan 2020 00:00:00 +0000</lastBuildDate>"));
}

#[test]
fn rss_entry_email_author_overrides_meta_name_without_dc_namespace() {
    let mut meta = base_meta(FeedFormat::Rss);
    meta.author = Value::Str("Site Author".into());
    let entry = dict([
        ("title", Value::Str("Override".into())),
        ("url", Value::Str("http://example.com/post?a=1&b=2".into())),
        ("author", Value::Str("writer@example.com".into())),
        ("content", Value::Str("<p>From dict content</p>".into())),
        (
            "categories",
            Value::Array(Array::from_iter([Value::Dict(dict([
                ("term", Value::Str("a&b".into())),
                ("domain", Value::Str("https://example.com/?x=1&y=2".into())),
            ]))])),
        ),
    ]);

    let (_, xml) = build_xml(&meta, &[entry], &[None]);
    assert!(!xml.contains("xmlns:dc"), "unexpected xmlns:dc in:\n{xml}");
    assert!(xml.contains("xmlns:content=\"http://purl.org/rss/1.0/modules/content/\""));
    assert!(xml.contains("<link>http://example.com/post?a=1&amp;b=2</link>"));
    assert!(xml.contains("<guid isPermaLink=\"true\">http://example.com/post?a=1&amp;b=2</guid>"));
    assert!(xml.contains("<author>writer@example.com</author>"));
    assert!(xml.contains("<content:encoded><![CDATA[<p>From dict content</p>]]></content:encoded>"));
    assert!(xml.contains("<category domain=\"https://example.com/?x=1&amp;y=2\">a&amp;b</category>"));
}

#[test]
fn atom_attribute_escaping_and_email_only_author_dict() {
    let meta = base_meta(FeedFormat::Atom);
    let entry = dict([
        ("title", Value::Str("Special Chars".into())),
        ("url", Value::Str("https://example.com/?a=1&b=2".into())),
        (
            "author",
            Value::Dict(dict([("email", Value::Str("only@example.com".into()))])),
        ),
        (
            "categories",
            Value::Array(Array::from_iter([Value::Dict(dict([
                ("term", Value::Str("c++".into())),
                ("label", Value::Str("C++ & \"Friends\"".into())),
            ]))])),
        ),
    ]);

    let (_, xml) = build_xml(&meta, &[entry], &[None]);
    assert!(xml.contains(
        "<link rel=\"alternate\" type=\"text/html\" href=\"https://example.com/?a=1&amp;b=2\"/>"
    ));
    assert!(xml.contains("<name>only@example.com</name>"));
    assert!(xml.contains("<email>only@example.com</email>"));
    assert!(xml.contains(
        "<category term=\"c++\" label=\"C++ &amp; &quot;Friends&quot;\"/>"
    ));
}

#[test]
fn atom_conformance_defaults_and_missing_id_error() {
    // Empty Atom feed gets deterministic epoch <updated> and fallback <author>.
    let mut meta = base_meta(FeedFormat::Atom);
    meta.title = Some(text_content("My Blog"));
    let (_, empty_xml) = build_xml(&meta, &[], &[]);
    assert!(empty_xml.contains("<updated>1970-01-01T00:00:00Z</updated>"), "{empty_xml}");
    assert!(empty_xml.contains("<author>\n    <name>My Blog</name>\n  </author>"), "{empty_xml}");

    // When every entry provides an author, no fallback feed-level <author> is injected.
    let authored_entry = dict([
        ("id", Value::Str("urn:uuid:1".into())),
        ("author", Value::Str("Entry Author".into())),
    ]);
    let (_, authored_xml) = build_xml(&meta, &[authored_entry], &[None]);
    assert!(!authored_xml.contains("<name>My Blog</name>"), "{authored_xml}");
    assert!(authored_xml.contains("<name>Entry Author</name>"), "{authored_xml}");
    // Entry without title/date still gets mandatory <title/> and inherited <updated>.
    assert!(authored_xml.contains("<title></title>") || authored_xml.contains("<title/>"), "{authored_xml}");
    assert!(authored_xml.contains("<updated>1970-01-01T00:00:00Z</updated>"), "{authored_xml}");

    // Atom entry without id or url is rejected upfront.
    let errs = build(
        &meta,
        &[dict([("title", Value::Str("No ID".into()))])],
        &[None],
        Span::detached(),
    )
    .expect_err("expected missing Atom id/url error");
    assert!(
        errs[0]
            .message
            .contains("Atom entry requires a non-empty `id` or `url`"),
        "unexpected error: {:?}",
        errs[0].message
    );
}

#[test]
fn explicit_body_none_opt_out_beats_content_key_in_atom_and_rss() {
    let entry = dict([
        ("title", Value::Str("Secret".into())),
        ("url", Value::Str("https://example.com/secret/".into())),
        ("body", Value::None),
        ("content", Value::Str("<p>Private</p>".into())),
    ]);

    let atom_meta = base_meta(FeedFormat::Atom);
    let (_, atom_xml) = build_xml(&atom_meta, std::slice::from_ref(&entry), &[None]);
    assert!(!atom_xml.contains("Private"), "{atom_xml}");
    assert!(!atom_xml.contains("<content"), "{atom_xml}");

    let rss_meta = base_meta(FeedFormat::Rss);
    let (_, rss_xml) = build_xml(&rss_meta, &[entry], &[None]);
    assert!(!rss_xml.contains("Private"), "{rss_xml}");
    assert!(!rss_xml.contains("content:encoded"), "{rss_xml}");
    assert!(!rss_xml.contains("xmlns:content"), "{rss_xml}");
}

