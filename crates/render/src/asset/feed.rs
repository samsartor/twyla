//! `asset.feed` — Typst element binding and show rule for Atom 1.0 and RSS 2.0
//! syndication feeds.

use ecow::EcoString;
use typst_library::diag::{HintedStrResult, bail};
use typst_library::foundations::{
    Array, Content, Datetime, Packed, ShowFn, Smart, StyleChain, Value, elem, func, scope,
};
use typst_library::loading::Encoding;

use super::{AssetSpec, FeedFormat, FeedMeta, FeedSpec, OutputReq, show_asset};

/// Generates an Atom 1.0 or RSS 2.0 syndication feed from site pages or custom
/// entry dictionaries.
///
/// When placed directly in content (typically inside `<head>` in
/// `templates/lib.typ`), `#asset.feed(..)` emits the feed XML file and renders
/// a discovery tag:
///
/// ```html
/// <link rel="alternate" type="application/atom+xml" title="..." href="...">
/// ```
///
/// On non-HTML targets (or before resolution), it renders empty content while
/// still emitting the XML file. Use `.url()` inside `#context` to link to the
/// feed manually, or `.read()` to inspect the UTF-8 XML string without emitting
/// a file.
///
/// By default (`entries: auto`), Twyla includes all non-draft pages from
/// #link(<documents>)[`documents()`] that have a `date`, sorted newest-first
/// (tie-breaking by output path), and renders each page's body through the
/// active `template(body, .., feed: "atom" | "rss")` function. Pass a custom
/// array of dictionaries to filter, map, or synthesize entries; see
/// #link(<asset-feeds>)[Feeds] for the complete field mapping table.
///
/// ```example
/// // Zero-config Atom and RSS feeds in <head>:
/// #asset.feed(title: "My Blog", author: "Ada Lovelace", format: "atom")
/// #asset.feed(title: "My Blog", author: "Ada Lovelace", format: "rss")
///
/// // Filtered feed with custom output path:
/// #context asset.feed(
///   documents().filter(d => d.kind == "post" and not d.draft),
///   title: "Blog Posts",
///   output: "/blog/atom.xml",
/// )
/// ```
#[elem(scope, name = "feed")]
pub struct FeedAsset {
    /// Entries to include in the feed.
    ///
    /// When `auto` (the default), selects all non-draft pages from
    /// #link(<documents>)[`documents()`] that have a `date`, sorted
    /// newest-first (tie-breaking ascending by output path). Otherwise pass an
    /// array of dictionaries — either `documents()` rows (optionally mapped
    /// with extra keys such as `author`, `categories`, `enclosure`, or `body`)
    /// or synthetic entries.
    #[positional]
    #[default(Smart::Auto)]
    pub entries: Smart<Array>,

    /// Syndication format: `"atom"` (Atom 1.0, the default) or `"rss"`
    /// (RSS 2.0).
    #[default(FeedFormat::Atom)]
    pub format: FeedFormat,

    /// Output path policy: `auto` (writes `/atom.xml` for Atom or `/rss.xml`
    /// for RSS), an explicit bundle path such as `"/blog/feed.xml"`, or a
    /// `(hash, ext, stem) => str` function. See
    /// #link(<asset-output>)[Output paths].
    #[default(OutputReq::Auto)]
    pub output: OutputReq,

    /// Feed title (`<title>`). Also emitted as the `title` attribute on the
    /// `<link rel="alternate">` tag rendered by a bare `#asset.feed(..)`.
    pub title: Option<Content>,

    /// Feed subtitle (Atom `<subtitle>`) or channel description (RSS
    /// `<description>`).
    pub description: Option<Content>,

    /// Site or channel homepage URL (Atom `<link rel="alternate">` / RSS
    /// `<link>`). Defaults to the site root URL (`--base-url` + `/` when set,
    /// or `/`).
    pub url: Option<EcoString>,

    /// Feed's own URL for `<link rel="self">` (Atom) or `<atom:link rel="self">`
    /// (RSS).
    ///
    /// When `auto` (the default), derived from the resolved default or fixed
    /// output path and `--base-url` (omitted when `output` is a callback
    /// function). Pass `none` to omit the self link, or a URL string to
    /// override it.
    #[default(Smart::Auto)]
    pub self_url: Smart<Option<EcoString>>,

    /// Atom feed `<id>` URI. Defaults to `self-url` if set, otherwise `url`.
    pub id: Option<EcoString>,

    /// Feed-level last-updated timestamp (Atom `<updated>`, RSS
    /// `<lastBuildDate>`). Defaults to the newest entry timestamp.
    pub updated: Option<Datetime>,

    /// Default author(s) for the feed (and entries without their own author):
    /// `none`, a name `str`, a `(name:, email:, uri:)` dictionary, or an
    /// `array` of those.
    #[default(Value::None)]
    pub author: Value,

    /// Language tag (e.g. `"en"` or `"en-US"`), emitted as `xml:lang` on Atom
    /// `<feed>` and `<language>` in RSS.
    pub language: Option<EcoString>,

    /// Copyright or license notice (Atom `<rights>`, RSS `<copyright>`).
    pub rights: Option<Content>,

    /// Feed icon URL (Atom `<icon>`).
    pub icon: Option<EcoString>,

    /// Feed logo or image URL (Atom `<logo>`, RSS `<image><url>`).
    pub logo: Option<EcoString>,

    /// UTC offset in minutes applied to naive Typst `datetime` values
    /// (between `-1439` and `1439`; e.g. `-300` for UTC-5, `60` for UTC+1).
    /// Defaults to `0` (UTC).
    #[default(0)]
    pub timezone: i64,
}

asset_methods!(FeedAsset, spec, output, Some(Encoding::Utf8));

fn spec(elem: &Packed<FeedAsset>, styles: StyleChain) -> HintedStrResult<AssetSpec> {
    let tz = elem.timezone.get(styles);
    if !(-1439..=1439).contains(&tz) {
        bail!(
            "feed `timezone` offset must be between -1439 and 1439 minutes, got {tz}";
            hint: "pass the UTC offset in minutes (for example, -300 for UTC-5 or 60 for UTC+1)";
        );
    }

    let output = elem.output.get_cloned(styles);
    let fixed_output = match output {
        OutputReq::Fixed(raw) => Some(raw),
        OutputReq::Auto | OutputReq::Derive(_) | OutputReq::Read => None,
    };

    let meta = FeedMeta {
        format: elem.format.get(styles),
        title: elem.title.get_cloned(styles),
        description: elem.description.get_cloned(styles),
        url: elem.url.get_cloned(styles),
        // Resolved with `TwylaContext` during `compile_bundle_loop`.
        self_url: None,
        id: elem.id.get_cloned(styles),
        updated: elem.updated.get(styles),
        author: elem.author.get_cloned(styles),
        language: elem.language.get_cloned(styles),
        rights: elem.rights.get_cloned(styles),
        icon: elem.icon.get_cloned(styles),
        logo: elem.logo.get_cloned(styles),
        timezone_offset_minutes: tz as i32,
    };

    Ok(AssetSpec::Feed(FeedSpec {
        meta,
        entries: elem.entries.get_cloned(styles),
        self_url: elem.self_url.get_cloned(styles),
        fixed_output,
    }))
}

fn output(elem: &Packed<FeedAsset>, styles: StyleChain) -> HintedStrResult<OutputReq> {
    Ok(elem.output.get_cloned(styles))
}

/// Default show: emits the feed XML file and renders
/// `<link rel="alternate" type=".." title=".." href="..">` on HTML targets.
pub const SHOW_RULE: ShowFn<FeedAsset> = |elem, engine, styles| {
    show_asset(
        engine,
        styles,
        spec(elem, styles),
        elem.span(),
        output(elem, styles),
    )
};
