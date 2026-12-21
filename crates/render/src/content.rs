//! Twyla content builtins: `raw-html` and `plain-text`.
//!
//! Registered into the global scope by [`install`], so user typst calls them
//! bare: `#raw-html("<svg/>")`, `#plain-text(heading)`.

use ecow::{EcoString, eco_format};
use typst::diag::{At, SourceResult};
use typst::foundations::{Content, NativeElement, Scope, Str, func};
use typst::loading::Readable;
use typst::syntax::Spanned;
use typst_html::RawHtmlElem;

/// Splices raw HTML verbatim into the serialized output without escaping.
///
/// Unlike ordinary text, the payload is opaque to text show rules, case
/// transforms, and HTML entity escaping. Element-level show rules such as
/// `#show <label>` still apply to the element itself, and
/// #link(<plain-text>)[`plain-text()`] returns `""` for it.
///
/// `raw-html` has neutral paragraph-grouping semantics:
///
/// - At block level (standalone or between paragraphs), it emits bare without a
///   `<p>` wrapper.
/// - To keep it inline inside a paragraph, wrap it in `box(raw-html(..))` or
///   place it inside an explicit `html.p[..]`.
/// - Raw-text HTML elements (`html.script`, `html.style`) take plain string
///   children directly rather than `raw-html`.
///
/// Callers are responsible for producing valid HTML and avoiding duplicate
/// element IDs.
///
/// ```example
/// // Inline an SVG asset verbatim at block level:
/// #context raw-html(asset.svg("icon.svg").read())
///
/// // Keep raw markup inline inside prose:
/// Press #box(raw-html("<kbd>Ctrl</kbd>")) to continue.
/// ```
#[func]
pub fn raw_html(
    /// Unescaped HTML markup as a `str`, or UTF-8 `bytes` (for example from
    /// `asset.file("icon.svg").read(encoding: none)`). Invalid UTF-8 bytes
    /// raise a compile error.
    html: Spanned<Readable>,
) -> SourceResult<Content> {
    let markup: EcoString = match html.v {
        Readable::Str(s) => s.into(),
        Readable::Bytes(b) => b
            .to_str()
            .map_err(|err| eco_format!("raw-html bytes are not valid UTF-8: {err}"))
            .at(html.span)?
            .into(),
    };
    Ok(RawHtmlElem::new(markup).pack())
}

/// Flattens Typst content into a plain string.
///
/// Uses the same text extraction Typst applies to derive `<title>` text,
/// stripping formatting and returning `""` for #link(<raw-html>)[`raw-html`].
/// Useful anywhere HTML attributes need plain text, such as
/// `<meta name="description">`, `alt` text, or URL slugs.
///
/// ```example
/// #let desc = [A _short_ guide to *Twyla*.]
/// #html.meta(name: "description", content: plain-text(desc))
/// ```
#[func]
pub fn plain_text(
    /// The content value to flatten to plain text.
    content: Content,
) -> Str {
    content.plain_text().into()
}

/// Bind `raw-html` and `plain-text` into the global scope.
pub fn install(global: &mut Scope) {
    global.define_func::<raw_html>();
    global.define_func::<plain_text>();
}

#[cfg(test)]
mod tests {
    use crate::render::{Output, render_site};
    use twyla_core::project::TwylaContext;

    fn compile_main(body: &str) -> String {
        let dir = tempfile::tempdir().unwrap();
        let content_dir = dir.path().join("content");
        std::fs::create_dir(&content_dir).unwrap();
        std::fs::write(content_dir.join("main.typ"), body).unwrap();
        let ctx = TwylaContext::new(dir.path(), Some("https://example.com".into())).unwrap();
        let outputs = render_site(&ctx).unwrap_or_else(|e| panic!("compile failed:\n{e}"));
        match outputs.get("index.html") {
            Some(Output::Doc(d)) => d.html.clone(),
            other => panic!("expected index.html doc, got {other:?}"),
        }
    }

    #[test]
    fn raw_html_allows_scripts_and_comments() {
        let valid = compile_main(
            "#raw-html(\"<!-- banner\nline 2 -->\\n<script>console.log(1)</script>\")",
        );
        assert!(
            valid.contains("<!-- banner\nline 2 -->\n<script>console.log(1)</script>"),
            "valid script/comment not spliced verbatim:\n{valid}",
        );

        // Also verify literal closing script sequences aren't rejected or truncated.
        let hostile =
            compile_main(r#"#raw-html("<!-- ok --><script>const x = '</script>';</script>")"#);
        assert!(
            hostile.contains("<!-- ok --><script>const x = '</script>';</script>"),
            "raw closing script sequence not spliced verbatim:\n{hostile}",
        );
    }

    #[test]
    fn raw_html_is_not_mutated_by_show_rules_or_upper() {
        let html = compile_main(
            "#show \"foo\": \"BAR\"\n\
             #show: upper\n\
             foo baz\n\n\
             #raw-html(\"<div data-k=\\\"foo\\\">foo baz</div>\")",
        );
        assert!(
            html.contains("<p>BAR BAZ</p>"),
            "normal text rule failed:\n{html}",
        );
        assert!(
            html.contains("<div data-k=\"foo\">foo baz</div>"),
            "raw-html was mutated by show/upper rules:\n{html}",
        );
    }

    #[test]
    fn raw_html_plain_text_is_empty() {
        let html = compile_main(r#"#("[" + plain-text(raw-html("<b>hi</b>")) + "]")"#);
        assert!(html.contains("[]"), "plain-text leaked raw markup:\n{html}");
    }

    #[test]
    fn raw_html_standalone_is_not_paragraph_wrapped() {
        let html = compile_main(
            "#raw-html(\"<span class=\\\"tagline\\\">hello</span>\")\n\n\
             #raw-html(\"<br>\")",
        );
        assert!(
            !html.contains("<p>"),
            "standalone raw-html was wrapped in <p>:\n{html}",
        );
        assert!(
            html.contains("<span class=\"tagline\">hello</span>") && html.contains("<br>"),
            "standalone raw-html missing:\n{html}",
        );
    }

    #[test]
    fn raw_html_boxed_inline_stays_in_paragraph_with_clean_spaces() {
        let html = compile_main(r#"Hello #box(raw-html("<b>world</b>")) there!"#);
        assert!(
            html.contains("<p>Hello <b>world</b> there!</p>"),
            "boxed inline raw-html did not render cleanly inside <p>:\n{html}",
        );
    }

    #[test]
    fn raw_html_in_explicit_p_stays_inline_without_extra_newlines() {
        let html = compile_main(r#"#html.p[Hello #raw-html("<b>world</b>") there!]"#);
        assert!(
            html.contains("<p>Hello <b>world</b> there!</p>"),
            "inline raw-html inside html.p had unexpected formatting:\n{html}",
        );
    }

    #[test]
    fn raw_html_accepts_utf8_bytes_and_rejects_invalid_utf8() {
        let html = compile_main(r##"#raw-html(bytes("<svg><use href=\"#i\"/></svg>"))"##);
        assert!(
            html.contains(r##"<svg><use href="#i"/></svg>"##),
            "bytes raw-html missing:\n{html}",
        );

        let dir = tempfile::tempdir().unwrap();
        let content_dir = dir.path().join("content");
        std::fs::create_dir(&content_dir).unwrap();
        std::fs::write(
            content_dir.join("main.typ"),
            "#raw-html(bytes((0xff, 0xfe)))",
        )
        .unwrap();
        let ctx = TwylaContext::new(dir.path(), None).unwrap();
        let err = render_site(&ctx)
            .err()
            .expect("invalid UTF-8 bytes should fail");
        assert!(
            err.to_string().contains("not valid UTF-8"),
            "unexpected error:\n{err}",
        );
    }

    #[test]
    fn raw_html_works_in_asset_typst_html() {
        let dir = tempfile::tempdir().unwrap();
        let content_dir = dir.path().join("content");
        std::fs::create_dir(&content_dir).unwrap();
        std::fs::write(
            content_dir.join("main.typ"),
            "#context asset.typst(raw-html(\"<svg><path/></svg>\"), format: \"html\").url()",
        )
        .unwrap();
        let ctx = TwylaContext::new(dir.path(), None).unwrap();
        let outputs = render_site(&ctx).unwrap();
        let asset = outputs.assets().next().expect("expected html asset");
        let bytes = asset.built.emit.read().unwrap();
        let body = std::str::from_utf8(bytes.as_slice()).unwrap();
        assert!(
            body.contains("<svg><path/></svg>"),
            "asset.typst html missing raw-html output:\n{body}",
        );
    }

    #[test]
    fn raw_html_can_be_labelled_and_linked() {
        let html = compile_main(
            "#link(<my-svg>)[jump]\n\n\
             #raw-html(\"<svg/>\") <my-svg>",
        );
        assert!(
            html.contains("href=\"#my-svg\""),
            "missing link href:\n{html}"
        );
        assert!(
            html.contains("<span id=\"my-svg\"><svg/></span>"),
            "labelled raw-html anchor missing:\n{html}",
        );
    }

    #[test]
    fn raw_html_preserves_leading_newline_in_pre() {
        let html = compile_main("#html.pre(raw-html(\"\\nfirst\\nsecond\"))");
        assert!(
            html.contains("<pre>\n\nfirst\nsecond</pre>"),
            "leading newline inside <pre> was not preserved:\n{html}",
        );
    }

    #[test]
    fn raw_html_empty_is_transparent_to_whitespace_protection() {
        let html = compile_main(r#"#html.div[#("a ")#raw-html("")#(" b")]"#);
        assert!(
            html.contains("white-space: pre-wrap"),
            "empty raw-html broke double-space protection:\n{html}",
        );
    }

    #[test]
    fn raw_html_unboxed_between_prose_segments_paragraphs() {
        let html = compile_main("Hello #raw-html(\"<hr>\") world");
        assert!(
            html.contains("<p>Hello</p>") && html.contains("<hr>") && html.contains("<p>world</p>"),
            "unboxed raw-html did not segment paragraphs neutrally:\n{html}",
        );
    }

    #[test]
    fn raw_html_in_block_wraps_in_div() {
        let html = compile_main(r#"#block(raw-html("<span>hi</span>"))"#);
        assert!(
            html.contains("<div><span>hi</span></div>"),
            "block(raw-html(..)) did not wrap in <div>:\n{html}",
        );
    }

    #[test]
    fn raw_html_inside_raw_text_element_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let content_dir = dir.path().join("content");
        std::fs::create_dir(&content_dir).unwrap();
        std::fs::write(
            content_dir.join("main.typ"),
            r#"#html.elem("script", raw-html("console.log(1)"))"#,
        )
        .unwrap();
        let ctx = TwylaContext::new(dir.path(), None).unwrap();
        let err = render_site(&ctx)
            .err()
            .expect("raw-html inside html.script should fail");
        assert!(
            err.to_string().contains("cannot have non-text children"),
            "unexpected error:\n{err}",
        );
    }

    #[test]
    fn raw_html_still_supports_label_show_rules() {
        let html = compile_main(
            "#show <widget>: _ => [replaced]\n\
             #raw-html(\"<b>original</b>\") <widget>",
        );
        assert!(
            html.contains("<p>replaced</p>") && !html.contains("<b>original</b>"),
            "label show rule did not apply to raw-html:\n{html}",
        );
    }

    #[test]
    fn raw_html_distinct_payloads_produce_distinct_asset_typst_hashes() {
        let dir = tempfile::tempdir().unwrap();
        let content_dir = dir.path().join("content");
        std::fs::create_dir(&content_dir).unwrap();
        std::fs::write(
            content_dir.join("main.typ"),
            "#context asset.typst(raw-html(\"<svg><rect/></svg>\"), format: \"html\").url()\n\
             #context asset.typst(raw-html(\"<svg><circle/></svg>\"), format: \"html\").url()",
        )
        .unwrap();
        let ctx = TwylaContext::new(dir.path(), None).unwrap();
        let outputs = render_site(&ctx).unwrap();
        let urls: Vec<_> = outputs.assets().map(|a| a.url.clone()).collect();
        assert_eq!(urls.len(), 2, "expected 2 distinct assets, got {urls:?}");
        assert_ne!(urls[0], urls[1], "distinct raw-html assets collided");
    }

    #[test]
    fn legacy_script_sentinel_is_not_stripped() {
        let html =
            compile_main(r#"#html.elem("script", attrs: (type: "x-twyla-raw-html"), "kept")"#);
        assert!(
            html.contains(r#"<script type="x-twyla-raw-html">kept</script>"#),
            "legacy script sentinel should no longer be post-processed:\n{html}",
        );
    }
}
