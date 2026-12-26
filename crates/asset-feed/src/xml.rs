//! Direct `quick-xml` serializer and field-validation helpers for Atom 1.0 and
//! RSS 2.0 feeds.

use ecow::{EcoString, EcoVec, eco_format, eco_vec};
use quick_xml::Writer;
use quick_xml::events::{BytesCData, BytesDecl, BytesEnd, BytesStart, BytesText, Event};
use typst_library::diag::{SourceDiagnostic, SourceResult};
use typst_library::foundations::{Dict, Str, Value};
use typst_syntax::Span;

use crate::datetime::{ValidatedDatetime, validate_datetime, validate_timezone_offset};
use crate::{FeedFormat, FeedMeta};

/// A validated author parsed from a Typst `str` or `(name:, email:, uri:)` dict.
enum Author {
    Str(EcoString),
    Dict {
        name: Option<EcoString>,
        email: Option<EcoString>,
        uri: Option<EcoString>,
    },
}

impl Author {
    /// Whether this author lacks an email address and should therefore be
    /// emitted as `<dc:creator>` in RSS 2.0 rather than `<author>`.
    fn uses_dc_creator(&self) -> bool {
        match self {
            Self::Str(s) => !s.contains('@'),
            Self::Dict { email, .. } => email.is_none(),
        }
    }
}

/// A validated category parsed from a `str` or `(term:, label:, scheme:, domain:)` dict.
struct Category {
    term: EcoString,
    label: Option<EcoString>,
    scheme: Option<EcoString>,
    domain: Option<EcoString>,
}

/// A validated enclosure parsed from `(url:, length:, type:)`.
struct Enclosure {
    url: EcoString,
    length: Option<u64>,
    mime_type: Option<EcoString>,
}

/// Summary collected during the pre-validation pass over `meta` and `entries`.
struct PreScan {
    meta_updated: Option<ValidatedDatetime>,
    meta_authors: Vec<Author>,
    max_updated: Option<ValidatedDatetime>,
    /// True when Atom 1.0 requires a feed-level `<author>` (no feed-level
    /// author was supplied and either there are no entries or at least one
    /// entry has no author of its own).
    needs_atom_fallback_author: bool,
    needs_content_ns: bool,
    needs_dc_ns: bool,
}

/// Validate `meta` and `entries`, then serialize directly to Atom 1.0 or RSS 2.0 XML.
pub(crate) fn serialize(
    meta: &FeedMeta,
    entries: &[Dict],
    rendered_bodies: &[Option<String>],
    span: Span,
) -> SourceResult<Vec<u8>> {
    if rendered_bodies.len() != entries.len() {
        return Err(err(
            span,
            eco_format!(
                "internal error: feed entries length ({}) does not match rendered bodies length ({})",
                entries.len(),
                rendered_bodies.len()
            ),
        ));
    }

    let scan = prescan(meta, entries, rendered_bodies, span)?;

    let mut writer = Writer::new_with_indent(Vec::new(), b' ', 2);
    write_xml_decl(&mut writer, span)?;

    match meta.format {
        FeedFormat::Atom => write_atom(&mut writer, meta, entries, rendered_bodies, &scan, span)?,
        FeedFormat::Rss => write_rss(&mut writer, meta, entries, rendered_bodies, &scan, span)?,
    }

    let mut out = writer.into_inner();
    if !out.ends_with(b"\n") {
        out.push(b'\n');
    }
    Ok(out)
}

/// Pre-pass: validate feed metadata and every recognized entry field upfront,
/// compute `max_updated`, and determine which optional RSS XML namespaces are
/// needed.
fn prescan(
    meta: &FeedMeta,
    entries: &[Dict],
    rendered_bodies: &[Option<String>],
    span: Span,
) -> SourceResult<PreScan> {
    validate_timezone_offset(meta.timezone_offset_minutes, span)?;

    let meta_updated = meta
        .updated
        .map(|dt| validate_datetime(dt, "feed `updated`", span))
        .transpose()?;

    let meta_authors = parse_authors(&meta.author, "feed `author`", span)?;

    let mut max_updated: Option<ValidatedDatetime> = None;
    let mut any_entry_missing_author = false;
    let mut needs_content_ns = false;
    let mut needs_dc_ns = false;

    for (idx, (entry, rendered_body)) in entries.iter().zip(rendered_bodies.iter()).enumerate() {
        let _title = get_opt_text(entry, "title", idx, span)?;
        let url = get_opt_str(entry, "url", idx, span)?;
        let id = get_opt_str(entry, "id", idx, span)?;
        let date = get_opt_datetime(entry, "date", idx, span)?;
        let updated = get_opt_datetime(entry, "updated", idx, span)?;
        let _description = get_opt_text(entry, "description", idx, span)?;
        let content_str = get_opt_content_str(entry, idx, span)?;
        let entry_authors = get_entry_authors(entry, idx, span)?;
        let _categories = get_entry_categories(entry, idx, span)?;
        let _enclosures = get_entry_enclosures(entry, idx, span)?;

        if meta.format == FeedFormat::Atom {
            let has_id = id.as_deref().is_some_and(|s| !s.is_empty())
                || url.as_deref().is_some_and(|s| !s.is_empty());
            if !has_id {
                return Err(err(
                    span,
                    eco_format!("feed entry {idx}: Atom entry requires a non-empty `id` or `url`"),
                ));
            }
            if entry_authors.is_empty() {
                any_entry_missing_author = true;
            }
        }

        if let Some(ts) = updated.or(date) {
            max_updated = Some(match max_updated {
                Some(prev) => prev.max(ts),
                None => ts,
            });
        }

        if rendered_body.is_some() || content_str.is_some() {
            needs_content_ns = true;
        }

        if meta.format == FeedFormat::Rss {
            let effective_authors = if entry_authors.is_empty() {
                &meta_authors
            } else {
                &entry_authors
            };
            if effective_authors.iter().any(Author::uses_dc_creator) {
                needs_dc_ns = true;
            }
        }
    }

    let needs_atom_fallback_author = meta.format == FeedFormat::Atom
        && meta_authors.is_empty()
        && (entries.is_empty() || any_entry_missing_author);

    Ok(PreScan {
        meta_updated,
        meta_authors,
        max_updated,
        needs_atom_fallback_author,
        needs_content_ns,
        needs_dc_ns,
    })
}

fn write_atom(
    writer: &mut Writer<Vec<u8>>,
    meta: &FeedMeta,
    entries: &[Dict],
    rendered_bodies: &[Option<String>],
    scan: &PreScan,
    span: Span,
) -> SourceResult<()> {
    let mut feed_start = BytesStart::new("feed");
    feed_start.push_attribute(("xmlns", "http://www.w3.org/2005/Atom"));
    if let Some(lang) = meta.language.as_deref().filter(|s| !s.is_empty()) {
        feed_start.push_attribute(("xml:lang", lang));
    }
    if let Some(url) = meta.url.as_deref().filter(|u| is_http_url(u)) {
        feed_start.push_attribute(("xml:base", url));
    }
    write_event(writer, Event::Start(feed_start), span)?;

    let feed_id = meta
        .id
        .as_deref()
        .or(meta.self_url.as_deref())
        .or(meta.url.as_deref())
        .unwrap_or("/");
    write_text_elem(writer, "id", feed_id, span)?;

    let title = meta
        .title
        .as_ref()
        .map(|c| c.plain_text())
        .unwrap_or_default();
    write_text_elem(writer, "title", &title, span)?;

    if let Some(desc) = &meta.description {
        write_text_elem(writer, "subtitle", &desc.plain_text(), span)?;
    }

    let feed_updated = match scan.meta_updated.or(scan.max_updated) {
        Some(updated) => updated.format_rfc3339(meta.timezone_offset_minutes),
        None => EcoString::from("1970-01-01T00:00:00Z"),
    };
    write_text_elem(writer, "updated", &feed_updated, span)?;

    if let Some(self_url) = meta.self_url.as_deref() {
        let mut link = BytesStart::new("link");
        link.push_attribute(("rel", "self"));
        link.push_attribute(("type", FeedFormat::Atom.mime_type()));
        link.push_attribute(("href", self_url));
        write_event(writer, Event::Empty(link), span)?;
    }

    if let Some(url) = meta.url.as_deref() {
        let mut link = BytesStart::new("link");
        link.push_attribute(("rel", "alternate"));
        link.push_attribute(("type", "text/html"));
        link.push_attribute(("href", url));
        write_event(writer, Event::Empty(link), span)?;
    }

    for author in &scan.meta_authors {
        write_atom_author(writer, author, span)?;
    }
    if scan.needs_atom_fallback_author {
        let fallback_name = if title.trim().is_empty() {
            "Unknown"
        } else {
            title.as_str()
        };
        write_atom_author(writer, &Author::Str(fallback_name.into()), span)?;
    }

    if let Some(rights) = &meta.rights {
        write_text_elem(writer, "rights", &rights.plain_text(), span)?;
    }
    if let Some(icon) = meta.icon.as_deref() {
        write_text_elem(writer, "icon", icon, span)?;
    }
    if let Some(logo) = meta.logo.as_deref() {
        write_text_elem(writer, "logo", logo, span)?;
    }

    write_text_elem(writer, "generator", "twyla", span)?;

    for (idx, (entry, rendered_body)) in entries.iter().zip(rendered_bodies.iter()).enumerate() {
        write_atom_entry(
            writer,
            entry,
            rendered_body.as_deref(),
            idx,
            &feed_updated,
            meta.timezone_offset_minutes,
            span,
        )?;
    }

    write_event(writer, Event::End(BytesEnd::new("feed")), span)?;
    Ok(())
}

fn write_atom_entry(
    writer: &mut Writer<Vec<u8>>,
    entry: &Dict,
    rendered_body: Option<&str>,
    idx: usize,
    feed_updated: &str,
    offset_minutes: i32,
    span: Span,
) -> SourceResult<()> {
    write_event(writer, Event::Start(BytesStart::new("entry")), span)?;

    let url = get_opt_str(entry, "url", idx, span)?;
    let id = get_opt_str(entry, "id", idx, span)?;
    let entry_id = id
        .as_deref()
        .filter(|s| !s.is_empty())
        .or_else(|| url.as_deref().filter(|s| !s.is_empty()))
        .expect("prescan validated non-empty Atom entry id/url");
    write_text_elem(writer, "id", entry_id, span)?;

    let title = get_opt_text(entry, "title", idx, span)?.unwrap_or_default();
    write_text_elem(writer, "title", &title, span)?;

    if let Some(href) = url.as_deref() {
        let mut link = BytesStart::new("link");
        link.push_attribute(("rel", "alternate"));
        link.push_attribute(("type", "text/html"));
        link.push_attribute(("href", href));
        write_event(writer, Event::Empty(link), span)?;
    }

    let date = get_opt_datetime(entry, "date", idx, span)?;
    let updated = get_opt_datetime(entry, "updated", idx, span)?;
    match updated.or(date) {
        Some(ts) => write_text_elem(writer, "updated", &ts.format_rfc3339(offset_minutes), span)?,
        None => write_text_elem(writer, "updated", feed_updated, span)?,
    }
    if let Some(published) = date {
        write_text_elem(
            writer,
            "published",
            &published.format_rfc3339(offset_minutes),
            span,
        )?;
    }

    if let Some(summary) = get_opt_text(entry, "description", idx, span)? {
        write_text_elem(writer, "summary", &summary, span)?;
    }

    let fallback_content = get_opt_content_str(entry, idx, span)?;
    if let Some(html) = rendered_body.or(fallback_content) {
        let mut start = BytesStart::new("content");
        start.push_attribute(("type", "html"));
        write_event(writer, Event::Start(start), span)?;
        write_event(writer, Event::Text(BytesText::new(html)), span)?;
        write_event(writer, Event::End(BytesEnd::new("content")), span)?;
    }

    for author in get_entry_authors(entry, idx, span)? {
        write_atom_author(writer, &author, span)?;
    }

    for cat in get_entry_categories(entry, idx, span)? {
        let mut elem = BytesStart::new("category");
        elem.push_attribute(("term", cat.term.as_str()));
        if let Some(label) = cat.label.as_deref() {
            elem.push_attribute(("label", label));
        }
        if let Some(scheme) = cat.scheme.as_deref().or(cat.domain.as_deref()) {
            elem.push_attribute(("scheme", scheme));
        }
        write_event(writer, Event::Empty(elem), span)?;
    }

    for enc in get_entry_enclosures(entry, idx, span)? {
        let mut elem = BytesStart::new("link");
        elem.push_attribute(("rel", "enclosure"));
        elem.push_attribute(("href", enc.url.as_str()));
        if let Some(length) = enc.length {
            let len_str = length.to_string();
            elem.push_attribute(("length", len_str.as_str()));
        }
        if let Some(mime) = enc.mime_type.as_deref() {
            elem.push_attribute(("type", mime));
        }
        write_event(writer, Event::Empty(elem), span)?;
    }

    write_event(writer, Event::End(BytesEnd::new("entry")), span)?;
    Ok(())
}

fn write_atom_author(
    writer: &mut Writer<Vec<u8>>,
    author: &Author,
    span: Span,
) -> SourceResult<()> {
    write_event(writer, Event::Start(BytesStart::new("author")), span)?;
    match author {
        Author::Str(name) => {
            write_text_elem(writer, "name", name, span)?;
        }
        Author::Dict { name, email, uri } => {
            let display = name
                .as_deref()
                .or(email.as_deref())
                .unwrap_or_default();
            write_text_elem(writer, "name", display, span)?;
            if let Some(email) = email.as_deref() {
                write_text_elem(writer, "email", email, span)?;
            }
            if let Some(uri) = uri.as_deref() {
                write_text_elem(writer, "uri", uri, span)?;
            }
        }
    }
    write_event(writer, Event::End(BytesEnd::new("author")), span)?;
    Ok(())
}

fn write_rss(
    writer: &mut Writer<Vec<u8>>,
    meta: &FeedMeta,
    entries: &[Dict],
    rendered_bodies: &[Option<String>],
    scan: &PreScan,
    span: Span,
) -> SourceResult<()> {
    let mut rss_start = BytesStart::new("rss");
    rss_start.push_attribute(("version", "2.0"));
    if meta.self_url.is_some() {
        rss_start.push_attribute(("xmlns:atom", "http://www.w3.org/2005/Atom"));
    }
    if scan.needs_content_ns {
        rss_start.push_attribute(("xmlns:content", "http://purl.org/rss/1.0/modules/content/"));
    }
    if scan.needs_dc_ns {
        rss_start.push_attribute(("xmlns:dc", "http://purl.org/dc/elements/1.1/"));
    }
    write_event(writer, Event::Start(rss_start), span)?;
    write_event(writer, Event::Start(BytesStart::new("channel")), span)?;

    let title = meta
        .title
        .as_ref()
        .map(|c| c.plain_text())
        .unwrap_or_default();
    write_text_elem(writer, "title", &title, span)?;

    let link = meta.url.as_deref().unwrap_or("/");
    write_text_elem(writer, "link", link, span)?;

    let description = meta
        .description
        .as_ref()
        .map(|c| c.plain_text())
        .unwrap_or_default();
    write_text_elem(writer, "description", &description, span)?;

    if let Some(lang) = meta.language.as_deref().filter(|s| !s.is_empty()) {
        write_text_elem(writer, "language", lang, span)?;
    }

    if let Some(rights) = &meta.rights {
        write_text_elem(writer, "copyright", &rights.plain_text(), span)?;
    }

    if let Some(updated) = scan.meta_updated.or(scan.max_updated) {
        let formatted = updated.format_rfc2822(meta.timezone_offset_minutes);
        write_text_elem(writer, "lastBuildDate", &formatted, span)?;
    }

    if let Some(self_url) = meta.self_url.as_deref() {
        let mut atom_link = BytesStart::new("atom:link");
        atom_link.push_attribute(("href", self_url));
        atom_link.push_attribute(("rel", "self"));
        atom_link.push_attribute(("type", FeedFormat::Rss.mime_type()));
        write_event(writer, Event::Empty(atom_link), span)?;
    }

    write_text_elem(writer, "generator", "twyla", span)?;

    for (idx, (entry, rendered_body)) in entries.iter().zip(rendered_bodies.iter()).enumerate() {
        write_rss_item(
            writer,
            entry,
            rendered_body.as_deref(),
            idx,
            &scan.meta_authors,
            meta.timezone_offset_minutes,
            span,
        )?;
    }

    write_event(writer, Event::End(BytesEnd::new("channel")), span)?;
    write_event(writer, Event::End(BytesEnd::new("rss")), span)?;
    Ok(())
}

fn write_rss_item(
    writer: &mut Writer<Vec<u8>>,
    entry: &Dict,
    rendered_body: Option<&str>,
    idx: usize,
    default_authors: &[Author],
    offset_minutes: i32,
    span: Span,
) -> SourceResult<()> {
    write_event(writer, Event::Start(BytesStart::new("item")), span)?;

    if let Some(title) = get_opt_text(entry, "title", idx, span)? {
        write_text_elem(writer, "title", &title, span)?;
    }

    let url = get_opt_str(entry, "url", idx, span)?;
    if let Some(link) = url.as_deref() {
        write_text_elem(writer, "link", link, span)?;
    }

    let id = get_opt_str(entry, "id", idx, span)?;
    if let Some(guid) = id.as_deref().or(url.as_deref()) {
        let mut start = BytesStart::new("guid");
        start.push_attribute(("isPermaLink", if is_http_url(guid) { "true" } else { "false" }));
        write_event(writer, Event::Start(start), span)?;
        write_event(writer, Event::Text(BytesText::new(guid)), span)?;
        write_event(writer, Event::End(BytesEnd::new("guid")), span)?;
    }

    let date = get_opt_datetime(entry, "date", idx, span)?;
    let updated = get_opt_datetime(entry, "updated", idx, span)?;
    if let Some(pub_date) = date.or(updated) {
        write_text_elem(
            writer,
            "pubDate",
            &pub_date.format_rfc2822(offset_minutes),
            span,
        )?;
    }

    if let Some(desc) = get_opt_text(entry, "description", idx, span)? {
        write_text_elem(writer, "description", &desc, span)?;
    }

    let fallback_content = get_opt_content_str(entry, idx, span)?;
    if let Some(html) = rendered_body.or(fallback_content) {
        write_cdata_elem(writer, "content:encoded", html, span)?;
    }

    let entry_authors = get_entry_authors(entry, idx, span)?;
    let authors = if entry_authors.is_empty() {
        default_authors
    } else {
        &entry_authors
    };
    for author in authors {
        write_rss_author(writer, author, span)?;
    }

    for cat in get_entry_categories(entry, idx, span)? {
        let mut start = BytesStart::new("category");
        if let Some(domain) = cat.domain.as_deref().or(cat.scheme.as_deref()) {
            start.push_attribute(("domain", domain));
        }
        write_event(writer, Event::Start(start), span)?;
        write_event(writer, Event::Text(BytesText::new(&cat.term)), span)?;
        write_event(writer, Event::End(BytesEnd::new("category")), span)?;
    }

    for enc in get_entry_enclosures(entry, idx, span)? {
        let mut elem = BytesStart::new("enclosure");
        elem.push_attribute(("url", enc.url.as_str()));
        if let Some(length) = enc.length {
            let len_str = length.to_string();
            elem.push_attribute(("length", len_str.as_str()));
        }
        if let Some(mime) = enc.mime_type.as_deref() {
            elem.push_attribute(("type", mime));
        }
        write_event(writer, Event::Empty(elem), span)?;
    }

    write_event(writer, Event::End(BytesEnd::new("item")), span)?;
    Ok(())
}

fn write_rss_author(
    writer: &mut Writer<Vec<u8>>,
    author: &Author,
    span: Span,
) -> SourceResult<()> {
    match author {
        Author::Str(s) => {
            if s.contains('@') {
                write_text_elem(writer, "author", s, span)?;
            } else {
                write_text_elem(writer, "dc:creator", s, span)?;
            }
        }
        Author::Dict { name, email, .. } => {
            if let Some(email) = email.as_deref() {
                if let Some(name) = name.as_deref().filter(|n| !n.is_empty()) {
                    let formatted = eco_format!("{email} ({name})");
                    write_text_elem(writer, "author", &formatted, span)?;
                } else {
                    write_text_elem(writer, "author", email, span)?;
                }
            } else if let Some(name) = name.as_deref() {
                write_text_elem(writer, "dc:creator", name, span)?;
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Low-level quick-xml helpers
// ---------------------------------------------------------------------------

fn write_xml_decl(writer: &mut Writer<Vec<u8>>, span: Span) -> SourceResult<()> {
    write_event(
        writer,
        Event::Decl(BytesDecl::new("1.0", Some("utf-8"), None)),
        span,
    )
}

fn write_text_elem(
    writer: &mut Writer<Vec<u8>>,
    tag: &str,
    text: &str,
    span: Span,
) -> SourceResult<()> {
    write_event(writer, Event::Start(BytesStart::new(tag)), span)?;
    write_event(writer, Event::Text(BytesText::new(text)), span)?;
    write_event(writer, Event::End(BytesEnd::new(tag)), span)
}

/// Write `<tag><![CDATA[...]]></tag>`, splitting any `]]>` sequence across
/// adjacent CDATA sections (`]]]]><![CDATA[>`) without inserting indentation
/// whitespace inside the element payload.
fn write_cdata_elem(
    writer: &mut Writer<Vec<u8>>,
    tag: &str,
    content: &str,
    span: Span,
) -> SourceResult<()> {
    write_event(writer, Event::Start(BytesStart::new(tag)), span)?;
    if !content.contains("]]>") {
        write_event(writer, Event::CData(BytesCData::new(content)), span)?;
    } else {
        let mut parts = content.split("]]>").peekable();
        let mut first = true;
        while let Some(part) = parts.next() {
            let is_last = parts.peek().is_none();
            let mut chunk = String::with_capacity(part.len() + 3);
            if !first {
                chunk.push('>');
            }
            chunk.push_str(part);
            if !is_last {
                chunk.push_str("]]");
            }
            write_event(writer, Event::CData(BytesCData::new(&chunk)), span)?;
            first = false;
        }
    }
    write_event(writer, Event::End(BytesEnd::new(tag)), span)
}

fn write_event(writer: &mut Writer<Vec<u8>>, event: Event<'_>, span: Span) -> SourceResult<()> {
    writer.write_event(event).map_err(|e| xml_err(span, e))
}

fn xml_err(span: Span, err: impl std::fmt::Display) -> EcoVec<SourceDiagnostic> {
    eco_vec![SourceDiagnostic::error(
        span,
        eco_format!("failed to serialize feed XML: {err}")
    )]
}

fn is_http_url(s: &str) -> bool {
    s.starts_with("http://") || s.starts_with("https://")
}

// ---------------------------------------------------------------------------
// Typst Dict / Value extraction & validation helpers
// ---------------------------------------------------------------------------

fn dict_get<'a>(dict: &'a Dict, key: &str) -> Option<&'a Value> {
    dict.get(&Str::from(key)).ok()
}

fn get_opt_text(
    entry: &Dict,
    key: &str,
    idx: usize,
    span: Span,
) -> SourceResult<Option<EcoString>> {
    match dict_get(entry, key) {
        None | Some(Value::None) => Ok(None),
        Some(v) => extract_text(v, &eco_format!("feed entry {idx}: `{key}`"), span).map(Some),
    }
}

fn extract_text(val: &Value, context: &str, span: Span) -> SourceResult<EcoString> {
    match val {
        Value::Str(s) => Ok(s.as_str().into()),
        Value::Content(c) => Ok(c.plain_text()),
        other => Err(err(
            span,
            eco_format!(
                "{context} must be a string or content, found {}",
                other.ty()
            ),
        )),
    }
}

fn get_opt_str(
    entry: &Dict,
    key: &str,
    idx: usize,
    span: Span,
) -> SourceResult<Option<EcoString>> {
    match dict_get(entry, key) {
        None | Some(Value::None) => Ok(None),
        Some(Value::Str(s)) => Ok(Some(s.as_str().into())),
        Some(other) => Err(err(
            span,
            eco_format!(
                "feed entry {idx}: `{key}` must be a string, found {}",
                other.ty()
            ),
        )),
    }
}

fn get_opt_datetime(
    entry: &Dict,
    key: &str,
    idx: usize,
    span: Span,
) -> SourceResult<Option<ValidatedDatetime>> {
    match dict_get(entry, key) {
        None | Some(Value::None) => Ok(None),
        Some(Value::Datetime(dt)) => {
            let ctx = eco_format!("feed entry {idx}: `{key}`");
            validate_datetime(*dt, &ctx, span).map(Some)
        }
        Some(other) => Err(err(
            span,
            eco_format!(
                "feed entry {idx}: `{key}` must be a datetime, found {}",
                other.ty()
            ),
        )),
    }
}

fn get_opt_content_str(entry: &Dict, idx: usize, span: Span) -> SourceResult<Option<&str>> {
    // An explicit `body` key (including `body: none` to opt out of full-content
    // HTML) is authoritative and must never fall back to `content`.
    if dict_get(entry, "body").is_some() {
        return Ok(None);
    }
    match dict_get(entry, "content") {
        None | Some(Value::None) | Some(Value::Content(_)) => Ok(None),
        Some(Value::Str(s)) => Ok(Some(s.as_str())),
        Some(other) => Err(err(
            span,
            eco_format!(
                "feed entry {idx}: `content` must be a string or content, found {}",
                other.ty()
            ),
        )),
    }
}

fn get_entry_authors(entry: &Dict, idx: usize, span: Span) -> SourceResult<Vec<Author>> {
    let mut out = Vec::new();
    if let Some(val) = dict_get(entry, "author") {
        let ctx = eco_format!("feed entry {idx}: `author`");
        out.extend(parse_authors(val, &ctx, span)?);
    }
    if let Some(val) = dict_get(entry, "authors") {
        let ctx = eco_format!("feed entry {idx}: `authors`");
        out.extend(parse_authors(val, &ctx, span)?);
    }
    Ok(out)
}

fn parse_authors(val: &Value, context: &str, span: Span) -> SourceResult<Vec<Author>> {
    match val {
        Value::None => Ok(Vec::new()),
        Value::Str(s) => Ok(vec![Author::Str(s.as_str().into())]),
        Value::Dict(d) => Ok(vec![parse_author_dict(d, context, span)?]),
        Value::Array(arr) => {
            let mut out = Vec::with_capacity(arr.len());
            for (i, item) in arr.iter().enumerate() {
                let item_ctx = eco_format!("{context}[{i}]");
                match item {
                    Value::Str(s) => out.push(Author::Str(s.as_str().into())),
                    Value::Dict(d) => out.push(parse_author_dict(d, &item_ctx, span)?),
                    other => {
                        return Err(err(
                            span,
                            eco_format!(
                                "{item_ctx} must be a string or author dictionary, found {}",
                                other.ty()
                            ),
                        ));
                    }
                }
            }
            Ok(out)
        }
        other => Err(err(
            span,
            eco_format!(
                "{context} must be a string, dictionary, array, or none, found {}",
                other.ty()
            ),
        )),
    }
}

fn parse_author_dict(dict: &Dict, context: &str, span: Span) -> SourceResult<Author> {
    let name = match dict_get(dict, "name") {
        None | Some(Value::None) => None,
        Some(v) => Some(extract_text(v, &eco_format!("{context}.name"), span)?),
    };
    let email = match dict_get(dict, "email") {
        None | Some(Value::None) => None,
        Some(Value::Str(s)) => Some(EcoString::from(s.as_str())),
        Some(other) => {
            return Err(err(
                span,
                eco_format!("{context}.email must be a string, found {}", other.ty()),
            ));
        }
    };
    let uri = match dict_get(dict, "uri") {
        None | Some(Value::None) => None,
        Some(Value::Str(s)) => Some(EcoString::from(s.as_str())),
        Some(other) => {
            return Err(err(
                span,
                eco_format!("{context}.uri must be a string, found {}", other.ty()),
            ));
        }
    };

    if name.is_none() && email.is_none() {
        return Err(err(
            span,
            eco_format!("{context} dictionary must specify at least `name` or `email`"),
        ));
    }

    Ok(Author::Dict { name, email, uri })
}

fn get_entry_categories(entry: &Dict, idx: usize, span: Span) -> SourceResult<Vec<Category>> {
    match dict_get(entry, "categories") {
        None | Some(Value::None) => Ok(Vec::new()),
        Some(Value::Array(arr)) => {
            let mut out = Vec::with_capacity(arr.len());
            for (i, item) in arr.iter().enumerate() {
                let ctx = eco_format!("feed entry {idx}: `categories`[{i}]");
                match item {
                    Value::Str(s) => out.push(Category {
                        term: s.as_str().into(),
                        label: None,
                        scheme: None,
                        domain: None,
                    }),
                    Value::Dict(d) => out.push(parse_category_dict(d, &ctx, span)?),
                    other => {
                        return Err(err(
                            span,
                            eco_format!(
                                "{ctx} must be a string or category dictionary, found {}",
                                other.ty()
                            ),
                        ));
                    }
                }
            }
            Ok(out)
        }
        Some(other) => Err(err(
            span,
            eco_format!(
                "feed entry {idx}: `categories` must be an array, found {}",
                other.ty()
            ),
        )),
    }
}

fn parse_category_dict(dict: &Dict, context: &str, span: Span) -> SourceResult<Category> {
    let term = match dict_get(dict, "term") {
        Some(Value::Str(s)) => EcoString::from(s.as_str()),
        None | Some(Value::None) => {
            return Err(err(
                span,
                eco_format!("{context} dictionary is missing required `term` string"),
            ));
        }
        Some(other) => {
            return Err(err(
                span,
                eco_format!("{context}.term must be a string, found {}", other.ty()),
            ));
        }
    };
    let label = opt_dict_str(dict, "label", context, span)?;
    let scheme = opt_dict_str(dict, "scheme", context, span)?;
    let domain = opt_dict_str(dict, "domain", context, span)?;
    Ok(Category {
        term,
        label,
        scheme,
        domain,
    })
}

fn get_entry_enclosures(entry: &Dict, idx: usize, span: Span) -> SourceResult<Vec<Enclosure>> {
    match dict_get(entry, "enclosure") {
        None | Some(Value::None) => Ok(Vec::new()),
        Some(Value::Dict(d)) => {
            let ctx = eco_format!("feed entry {idx}: `enclosure`");
            Ok(vec![parse_enclosure_dict(d, &ctx, span)?])
        }
        Some(Value::Array(arr)) => {
            let mut out = Vec::with_capacity(arr.len());
            for (i, item) in arr.iter().enumerate() {
                let ctx = eco_format!("feed entry {idx}: `enclosure`[{i}]");
                match item {
                    Value::Dict(d) => out.push(parse_enclosure_dict(d, &ctx, span)?),
                    other => {
                        return Err(err(
                            span,
                            eco_format!(
                                "{ctx} must be an enclosure dictionary, found {}",
                                other.ty()
                            ),
                        ));
                    }
                }
            }
            Ok(out)
        }
        Some(other) => Err(err(
            span,
            eco_format!(
                "feed entry {idx}: `enclosure` must be a dictionary or array of dictionaries, found {}",
                other.ty()
            ),
        )),
    }
}

fn parse_enclosure_dict(dict: &Dict, context: &str, span: Span) -> SourceResult<Enclosure> {
    let url = match dict_get(dict, "url") {
        Some(Value::Str(s)) => EcoString::from(s.as_str()),
        None | Some(Value::None) => {
            return Err(err(
                span,
                eco_format!("{context} dictionary is missing required `url` string"),
            ));
        }
        Some(other) => {
            return Err(err(
                span,
                eco_format!("{context}.url must be a string, found {}", other.ty()),
            ));
        }
    };

    let length = match dict_get(dict, "length") {
        None | Some(Value::None) => None,
        Some(Value::Int(n)) => {
            if *n < 0 {
                return Err(err(
                    span,
                    eco_format!("{context}.length must be a non-negative integer, found {n}"),
                ));
            }
            Some(*n as u64)
        }
        Some(other) => {
            return Err(err(
                span,
                eco_format!("{context}.length must be an integer, found {}", other.ty()),
            ));
        }
    };

    let mime_type = opt_dict_str(dict, "type", context, span)?;

    Ok(Enclosure {
        url,
        length,
        mime_type,
    })
}

fn opt_dict_str(
    dict: &Dict,
    key: &str,
    context: &str,
    span: Span,
) -> SourceResult<Option<EcoString>> {
    match dict_get(dict, key) {
        None | Some(Value::None) => Ok(None),
        Some(Value::Str(s)) => Ok(Some(EcoString::from(s.as_str()))),
        Some(other) => Err(err(
            span,
            eco_format!("{context}.{key} must be a string, found {}", other.ty()),
        )),
    }
}

fn err(span: Span, msg: EcoString) -> EcoVec<SourceDiagnostic> {
    eco_vec![SourceDiagnostic::error(span, msg)]
}
