//! `asset.feed` — Atom 1.0 and RSS 2.0 XML feed serializer.
//!
//! Pure XML generation: walks Typst `Dict` entries directly with `quick-xml`
//! (no `serde` / typed RSS/Atom DOM structs), using parallel pre-rendered HTML
//! strings supplied by `twyla-render`.

mod datetime;
mod xml;

#[cfg(test)]
mod tests;

use std::hash::{Hash, Hasher};

use ecow::EcoString;
use twyla_core::asset::{Built, sha256};
use twyla_core::emit::Emit;
use typst_library::diag::SourceResult;
use typst_library::foundations::{Array, Bytes, Cast, Content, Datetime, Dict, Smart, Value};
use typst_syntax::Span;

/// Syndication feed format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Cast, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum FeedFormat {
    /// Atom 1.0 (RFC 4287).
    Atom,
    /// RSS 2.0.
    Rss,
}

impl FeedFormat {
    /// Output file extension without leading dot.
    pub fn ext(self) -> &'static str {
        "xml"
    }

    /// Default bundle-relative output path when `output: auto`.
    pub fn default_output(self) -> &'static str {
        match self {
            Self::Atom => "atom.xml",
            Self::Rss => "rss.xml",
        }
    }

    /// MIME type used in `<link rel="alternate" type="..">`.
    pub fn mime_type(self) -> &'static str {
        match self {
            Self::Atom => "application/atom+xml",
            Self::Rss => "application/rss+xml",
        }
    }

    /// String name passed as the `feed:` argument to `template(body, .., feed: ..)`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Atom => "atom",
            Self::Rss => "rss",
        }
    }
}

/// Feed-level metadata passed to [`build`].
#[derive(Debug, Clone)]
pub struct FeedMeta {
    pub format: FeedFormat,
    pub title: Option<Content>,
    pub description: Option<Content>,
    /// Site/channel link (defaults to `base_url` + `/` when omitted).
    pub url: Option<EcoString>,
    /// Feed's own URL for `<link rel="self">` / `<atom:link rel="self">`.
    pub self_url: Option<EcoString>,
    /// Atom `<id>` (defaults to `self_url` or `url`).
    pub id: Option<EcoString>,
    /// Feed updated timestamp (defaults to max entry date).
    pub updated: Option<Datetime>,
    /// Default author(s): `none`, `str`, dict `(name:, email:, uri:)`, or `array`.
    pub author: Value,
    pub language: Option<EcoString>,
    pub rights: Option<Content>,
    pub icon: Option<EcoString>,
    pub logo: Option<EcoString>,
    /// UTC offset in minutes for naive Typst `Datetime` values (default `0`).
    pub timezone_offset_minutes: i32,
}

impl Hash for FeedMeta {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.format.hash(state);
        self.title.hash(state);
        self.description.hash(state);
        self.url.hash(state);
        self.self_url.hash(state);
        self.id.hash(state);
        self.updated.hash(state);
        self.author.hash(state);
        self.language.hash(state);
        self.rights.hash(state);
        self.icon.hash(state);
        self.logo.hash(state);
        self.timezone_offset_minutes.hash(state);
    }
}

impl PartialEq for FeedMeta {
    fn eq(&self, other: &Self) -> bool {
        typst_utils::hash128(self) == typst_utils::hash128(other)
    }
}

impl Eq for FeedMeta {}

/// Specification for a feed asset (`asset.feed`).
///
/// Always unstable for the on-disk cache ([`Self::is_stable`] is `false`):
/// feeds depend on live site documents and templates tracked by Typst's
/// `FileStore` and comemo, and are built inside `compile_bundle_loop`.
#[derive(Debug, Clone)]
pub struct FeedSpec {
    pub meta: FeedMeta,
    /// `Smart::Auto` selects non-draft dated pages sorted newest-first;
    /// `Smart::Custom(array)` uses the caller-provided array of dicts.
    pub entries: Smart<Array>,
    /// `Smart::Auto` derives `<link rel="self">` from the resolved fixed or
    /// default output path + `base_url`; `Smart::Custom(Some(url))` forces an
    /// explicit self URL; `Smart::Custom(None)` omits `<link rel="self">`.
    pub self_url: Smart<Option<EcoString>>,
    /// Normalized bundle-relative output path when `output:` is a fixed string
    /// (or `None` for `auto` / derive callbacks), kept in the spec so feeds
    /// targeting different explicit paths don't collide on `<link rel="self">`.
    pub fixed_output: Option<EcoString>,
}

impl FeedSpec {
    /// Feeds are rebuilt in `compile_bundle_loop` and never loaded from disk
    /// cache entries.
    pub fn is_stable(&self) -> bool {
        false
    }
}

impl Hash for FeedSpec {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.meta.hash(state);
        self.entries.hash(state);
        self.self_url.hash(state);
        self.fixed_output.hash(state);
    }
}

impl PartialEq for FeedSpec {
    fn eq(&self, other: &Self) -> bool {
        typst_utils::hash128(self) == typst_utils::hash128(other)
    }
}

impl Eq for FeedSpec {}

impl serde::Serialize for FeedSpec {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut map = s.serialize_map(Some(2))?;
        map.serialize_entry("format", &self.meta.format)?;
        map.serialize_entry(
            "unstable-hash",
            &format!("{:032x}", typst_utils::hash128(self)),
        )?;
        map.end()
    }
}

/// Serialize `entries` (Typst `Dict`s) with parallel pre-rendered entry HTML
/// (`rendered_bodies.len() == entries.len()`) into Atom 1.0 or RSS 2.0 XML.
///
/// `meta.self_url` and `meta.url` should already be resolved by the caller
/// (incorporating `base_url` and any fixed/default output path).
pub fn build(
    meta: &FeedMeta,
    entries: &[Dict],
    rendered_bodies: &[Option<String>],
    span: Span,
) -> SourceResult<Built> {
    let xml = xml::serialize(meta, entries, rendered_bodies, span)?;
    let bytes = Bytes::new(xml);
    Ok(Built {
        sha256: sha256(&bytes),
        emit: Emit::Bytes(bytes),
        ext: Some(meta.format.ext().to_owned()),
        stem: None,
        dimensions: None,
        elem_id: None,
        output_path: Some(meta.format.default_output().to_owned()),
        companions: Vec::new(),
        preload: Vec::new(),
    })
}
