//! The `document` element and `documents()` builtin.

use std::hash::{Hash, Hasher};

use comemo::{Track, Tracked};
use ecow::{EcoString, eco_format, eco_vec};
use iddqd::IdHashItem;
use sha2::{Digest, Sha256};
use typst::diag::{At as _, SourceDiagnostic, SourceResult};
use typst::engine::Engine;
use typst::foundations::{
    Args, Array, AutoValue, Binding, Construct, Content, Context, Datetime, Dict, Func,
    IntoValue as _, NativeElement as _, Packed, Scope, Settable, ShowFn, Smart, Str, StyleChain,
    Value, cast, elem, func, scope,
};
use typst::introspection::{History, Introspect, Introspector, Location};
use typst::syntax::{FileId, Span, VirtualRoot};

use crate::redirect::{Redirect, RedirectStatus};
use twyla_core::project::{TwylaContext, present_output};

/// One resolved page of the site: its `document` metadata plus its body and
/// originating source. The single page type, produced two ways — harvested from
/// a `content/*.typ` file or discovered from an inline `document(..)` (the
/// discovery scan collects it into the resolver, deduped by `output`). A
/// document is "resolved" the moment it is discovered (unlike an asset, which
/// must first be built), so there is no separate request type — this *is* the
/// resolved record. It still has to be compiled to HTML, which produces an
/// [`OutputDoc`](crate::output::OutputDoc) wrapping it.
///
/// Keyed by `output` (its [`IdHashItem`] key), the same way a
/// [`ResolvedAsset`](crate::asset::ResolvedAsset) is keyed by its spec.
#[derive(Clone, PartialEq, Hash, Debug)]
pub struct ResolvedDocument {
    pub output: String,
    pub title: Option<Content>,
    pub date: Option<Datetime>,
    pub description: Option<Content>,
    pub kind: EcoString,
    pub extra: Value,
    pub draft: bool,
    /// Where this page redirects to, if anywhere (`document(redirect: ..)`).
    pub redirect: Option<Redirect>,
    /// The redirect's HTTP status; meaningless when `redirect` is `None`.
    pub redirect_status: RedirectStatus,
    pub body: Content,
    /// The file this page came from — for the duplicate-output diagnostic.
    /// `None` for a document built from a detached span. Documents are
    /// re-discovered every compile (cheap, unlike assets), and their source
    /// `.typ` files are already typst dependencies, so no mtime tracking is
    /// needed here.
    pub source: Option<FileId>,
    /// Where the document was declared, for diagnostics about it (e.g. lint
    /// warnings): an inline `#document(..)[..]`'s own span. Detached for a
    /// file page, whose diagnostics point into `source`.
    pub span: DeclSpan,
}

/// A [`ResolvedDocument::span`]: for diagnostics only, so it never makes two
/// documents differ. Every `DeclSpan` equals every other and hashes to
/// nothing, so the same document declared twice (shown and `.url()`ed) still
/// dedups to one.
#[derive(Clone, Copy, Debug)]
pub struct DeclSpan(pub Span);

impl PartialEq for DeclSpan {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Hash for DeclSpan {
    fn hash<H: Hasher>(&self, _: &mut H) {}
}

impl IdHashItem for ResolvedDocument {
    type Key<'a> = &'a str;

    fn key(&self) -> &str {
        &self.output
    }

    iddqd::id_upcast!();
}

impl ResolvedDocument {
    /// A stable SHA-256 over the inputs that define this document, excluding
    /// its output path and source location. The first half names `auto`
    /// documents; the full value is passed to output callbacks.
    pub fn sha256_hex(&self) -> EcoString {
        let mut hasher = Sha256Hasher::default();
        (
            "twyla-document-v1",
            &self.title,
            &self.date,
            &self.description,
            &self.kind,
            &self.extra,
            &self.draft,
            &self.body,
        )
            .hash(&mut hasher);
        // Only hashed when set, so adding the field didn't change the
        // fingerprint (and `auto` output path) of every existing document.
        if let Some(redirect) = &self.redirect {
            (redirect, self.redirect_status).hash(&mut hasher);
        }
        EcoString::from(hex::encode(hasher.finalize()))
    }

    /// Short fingerprint naming `auto` inline documents.
    pub fn fingerprint(&self) -> EcoString {
        let hash = self.sha256_hex();
        EcoString::from(&hash[..32])
    }

    /// Project-root-relative source path (e.g. `"/content/blog/post.typ"`),
    /// or `None` for detached documents and sources outside the project
    /// (packages or external `--template` directories).
    pub fn source_path(&self) -> Option<EcoString> {
        let id = self.source?;
        match id.root() {
            VirtualRoot::Project if !twyla_core::template::is_template_vpath(id.vpath()) => {
                Some(id.vpath().get_with_slash().into())
            }
            _ => None,
        }
    }

    /// The `documents()` dictionary form of this row.
    pub fn to_dict(&self, ctx: &TwylaContext) -> Dict {
        let mut d = Dict::new();
        d.insert("url".into(), ctx.document_url(&self.output).into_value());
        // Shown in root-absolute form (user-presentation boundary); the stored
        // `self.output` and every internal comparison stay no-slash.
        d.insert("output".into(), present_output(&self.output).into_value());
        d.insert("source".into(), self.source_path().into_value());
        d.insert("title".into(), self.title.clone().into_value());
        d.insert("date".into(), self.date.into_value());
        d.insert("description".into(), self.description.clone().into_value());
        d.insert("draft".into(), self.draft.into_value());
        d.insert("kind".into(), self.kind.clone().into_value());
        d.insert("extra".into(), self.extra.clone());
        d.insert("redirect".into(), self.redirect.clone().into_value());
        d.insert("redirect-status".into(), self.redirect_status.into_value());
        d
    }
}

#[derive(Default)]
struct Sha256Hasher(Sha256);

impl Sha256Hasher {
    fn finalize(self) -> [u8; 32] {
        self.0.finalize().into()
    }
}

impl Hasher for Sha256Hasher {
    fn finish(&self) -> u64 {
        let digest = self.0.clone().finalize();
        u64::from_le_bytes(digest[..8].try_into().unwrap())
    }

    fn write(&mut self, bytes: &[u8]) {
        self.0.update(bytes);
    }
}

/// Defines a page of the site and its metadata.
///
/// `document` serves two roles:
///
/// - *Page metadata (`#set document(..)`)*: placed near the top of a file under
///   `content/` to attach metadata to that page. Read any field back on the
///   page inside `#context` via `document.<field>` (e.g. `document.title`,
///   `document.output`, `document.extra`), or query every page in the site with
///   #link(<documents>)[`documents()`].
/// - *Inline pages (`#document(..)[body]`)*: called as a constructor inside
///   another page or loop to emit an additional HTML page. The element renders
///   nothing where it sits; Twyla hoists its body to its own output path and
///   wraps it with the active template's `template(body, ..)` like any file
///   page.
///
/// See #link(<documents-concept>)[Documents & pages] for routing and redirects,
/// and #link(<document-methods>)[Document methods] for how `.url()`,
/// `.source()`, `.loc()`, and `.body()` target pages.
///
/// Setting metadata on a content file:
///
/// ```example
/// #set document(
///   title: "Rewriting My Blog",
///   date: datetime(year: 2026, month: 4, day: 12),
///   description: [Why I moved off Markdown.],
///   kind: "post",
///   extra: (tags: ("typst", "web")),
/// )
/// ```
///
/// Creating an inline page and linking to its URL:
///
/// ```example
/// #context {
///   let note = document(
///     title: "Page within a page",
///     output: auto,
///   )[Hello from a page within a page!]
///
///   link(note.url())[Read the inline note]
/// }
/// ```
#[elem(scope, name = "document", Construct)]
pub struct TwylaDocument {
    /// Where to write the page in the output directory, as a bundle path such
    /// as `"about/index.html"` or `"/feed.xml"`.
    ///
    /// - `auto` (the default): file pages derive their path from their location
    ///   under `content/` (see #link(<project-layout>)[Project layout]); inline
    ///   documents get a content-fingerprinted `/assets/document-<hash>.html`.
    /// - A string: leading `/` is bundle-root-absolute (`"/404.html"`). A
    ///   relative path resolves against the source file's folder under
    ///   `content/` for file pages (`content/blog/post.typ` with
    ///   `output: "extra.html"` writes `blog/extra.html`), or against the
    ///   enclosing page's output directory for inline documents.
    /// - A function `(hash, ext, stem) => str`: receives the 64-character
    ///   SHA-256 hex digest of the document's inputs, `"html"`, and the source
    ///   filename stem (`""` for inline documents), and returns a bundle path.
    ///
    /// When read back via `#context document.output` or
    /// #link(<documents>)[`documents()`], the resolved path is always
    /// root-absolute (e.g. `"/blog/post/index.html"`).
    #[default(DocumentOutput::Auto)]
    pub output: DocumentOutput,

    /// The page's title, used in templates, `<title>` tags, and listings.
    pub title: Option<Content>,

    /// The page's publication date.
    pub date: Option<Datetime>,

    /// A short description or summary of the page. Use
    /// #link(<plain-text>)[`plain-text()`] when placing rich content inside an
    /// HTML attribute such as `<meta name="description">`.
    pub description: Option<Content>,

    /// Classifies the page for listings and template branching. Passed as the
    /// `kind:` named argument to `template(body, ..)` (see
    /// #link(<templates>)[Templates & themes]).
    ///
    /// When `auto`, defaults from the source filename (or `"page"` for an
    /// inline `document(..)`):
    ///
    /// #table(
    ///   columns: 2,
    ///   table.header[Kind][Default for],
    ///   [`"root"`], [`content/main.typ` (the site index)],
    ///   [`"dir"`], [`content/<dir>/main.typ` (a section index)],
    ///   [`"page"`], [any other file or inline `document(..)`],
    /// )
    pub kind: Smart<EcoString>,

    /// Arbitrary author-defined metadata (commonly a dictionary of tags,
    /// categories, or theme options).
    ///
    /// On the page itself (and in the `extra:` named argument passed to
    /// `template(body, ..)`), `extra` defaults to an empty dictionary `(:)`, so
    /// templates can call `extra.at("tags", default: ())` without checking for
    /// `none`. In #link(<documents>)[`documents()`], file pages that did not
    /// set `extra` report `none`.
    #[default(Value::Dict(Dict::new()))]
    pub extra: Value,

    /// Marks the page as a draft. Draft pages are still built and served, so
    /// you can preview them directly; listings and feeds conventionally filter
    /// on `not doc.draft`.
    #[default(false)]
    pub draft: bool,

    /// Redirects visitors from this page's URL to another location while
    /// keeping the page and its metadata in #link(<documents>)[`documents()`].
    ///
    /// Accepts an absolute URL with scheme and host
    /// (`"https://example.org/notes/"`) or a root-relative path
    /// (`"/new-home/"`); relative paths, protocol-relative URLs, whitespace,
    /// and control characters are rejected. Targets are normalized and
    /// percent-encoded once, and `document.redirect` reads back that form.
    /// See #link(<redirects>)[Redirects] for `_redirects` generation and
    /// template `<head>` tags.
    pub redirect: Option<Redirect>,

    /// HTTP status code for `redirect`: `302` (temporary, default), `301`
    /// (permanent), `307`, or `308` (method-preserving temporary and permanent).
    /// Ignored unless `redirect` is set.
    #[default(RedirectStatus(302))]
    pub redirect_status: RedirectStatus,

    /// The content body of an _inline_ document created with
    /// `#document(..)[body]`.
    ///
    /// Required positional argument when constructing an inline document; never
    /// used in `#set document(..)` rules.
    #[required]
    pub body: Content,
}

impl Construct for TwylaDocument {
    /// Construct an inline `#document(..)[body]` element.
    ///
    /// Pins an omitted `kind:` to `auto` right at construction so Typst's
    /// `elem.materialize(styles)` never overwrites it with the enclosing page's
    /// `metadata_styles` `kind` (for example, `"root"` on `content/main.typ`).
    /// Inline documents therefore default to `"page"` unless `kind:` is passed
    /// explicitly, while `#context document.kind` still reads the enclosing
    /// page's resolved kind off the style chain.
    fn construct(_engine: &mut Engine, args: &mut Args) -> SourceResult<Content> {
        let output = args.named::<DocumentOutput>("output")?;
        let title = args.named::<Option<Content>>("title")?;
        let date = args.named::<Option<Datetime>>("date")?;
        let description = args.named::<Option<Content>>("description")?;
        let kind = Some(
            args.named::<Smart<EcoString>>("kind")?
                .unwrap_or(Smart::Auto),
        );
        let extra = args.named::<Value>("extra")?;
        let draft = args.named::<bool>("draft")?;
        let redirect = args.named::<Option<Redirect>>("redirect")?;
        let redirect_status = args.named::<RedirectStatus>("redirect-status")?;
        let body = args.expect::<Content>("body")?;
        Ok(Content::new(Self {
            output: Settable::from(output),
            title: Settable::from(title),
            date: Settable::from(date),
            description: Settable::from(description),
            kind: Settable::from(kind),
            extra: Settable::from(extra),
            draft: Settable::from(draft),
            redirect: Settable::from(redirect),
            redirect_status: Settable::from(redirect_status),
            body,
        }))
    }
}

#[scope]
impl TwylaDocument {
    /// Returns a page's public URL, or `none` if an explicit target matches no
    /// emitted page.
    ///
    /// Public URLs strip trailing `index.html` and prefix `--base-url` when
    /// configured.
    ///
    /// ```example
    /// #context [This page is served at #document.url().]
    /// ```
    #[func(contextual)]
    fn url(
        engine: &mut Engine,
        context: Tracked<Context>,
        span: Span,
        /// The target page. See #link(<document-methods>)[Document methods].
        #[default]
        target: Option<DocumentTarget>,
    ) -> SourceResult<Option<Str>> {
        let styles = context.styles().at(span)?;
        let pending_fallback = matches!(target, None | Some(DocumentTarget::Elem(_)));
        let meta = lookup_meta(engine, context, styles, span, target)?;
        match meta.as_ref().and_then(|m| m.get("url").ok()) {
            Some(Value::Str(url)) => Ok(Some(url.clone())),
            _ if pending_fallback => Ok(Some(Str::from(DOC_PENDING))),
            _ => Ok(None),
        }
    }

    /// Returns the project-root-relative `.typ` source path that defined a page
    /// (such as `"/content/blog/post.typ"`), or `none` if no matching page or
    /// project source exists.
    ///
    /// Returns `none` for pages declared outside the project root, such as
    /// inline documents created by an external `--template` or package.
    ///
    /// ```example
    /// #context [Source file: #document.source()]
    /// ```
    #[func(contextual)]
    fn source(
        engine: &mut Engine,
        context: Tracked<Context>,
        span: Span,
        /// The target page. See #link(<document-methods>)[Document methods].
        #[default]
        target: Option<DocumentTarget>,
    ) -> SourceResult<Option<Str>> {
        let styles = context.styles().at(span)?;
        let meta = lookup_meta(engine, context, styles, span, target)?;
        match meta.as_ref().and_then(|m| m.get("source").ok()) {
            Some(Value::Str(source)) => Ok(Some(source.clone())),
            _ => Ok(None),
        }
    }

    /// Returns a page's bundle `location` for scoping Typst queries with
    /// `selector(..).within(..)`, or `none` if an explicit target matches no
    /// emitted page.
    ///
    /// Unlike `here()`, `document.loc()` points to the enclosing page's root
    /// document element, so `query(selector(heading).within(document.loc()))`
    /// selects headings on that page only.
    ///
    /// ```example
    /// #context {
    ///   let headings = query(selector(heading).within(document.loc()))
    ///   for h in headings [
    ///     - #link(h.location(), h.body)
    ///   ]
    /// }
    /// ```
    #[func(contextual, name = "loc")]
    fn get_loc(
        engine: &mut Engine,
        context: Tracked<Context>,
        span: Span,
        /// The target page. See #link(<document-methods>)[Document methods].
        #[default]
        target: Option<DocumentTarget>,
    ) -> SourceResult<Option<Location>> {
        let styles = context.styles().at(span)?;
        match target {
            None => {
                let location = context.location().at(span)?;
                let fallback_output = styles.get_cloned(TwylaCurrentDocument::output);
                Ok(Some(
                    engine
                        .introspect(DocumentLocationAtIntrospect {
                            location,
                            fallback_output,
                        })
                        .unwrap_or_else(pending_document_location),
                ))
            }
            Some(DocumentTarget::Dict(dict)) => {
                let key = dictionary_output(&dict, span, "`output`")?;
                Ok(engine.introspect(DocumentLocationIntrospect(key)))
            }
            Some(DocumentTarget::Path(path)) => {
                let key = path.trim_start_matches('/').to_string();
                Ok(engine.introspect(DocumentLocationIntrospect(key)))
            }
            Some(DocumentTarget::Elem(content)) => {
                let doc = request_element(engine, styles, &content, span)?;
                Ok(engine.introspect(ResolvedDocumentLocationIntrospect(doc)))
            }
        }
    }

    /// Returns a page's raw evaluated Typst `content` body without template
    /// wrapping, or `none` if no matching page exists.
    ///
    /// If a dictionary target already has a `body` key, that value (`content`
    /// or `none`) is returned directly, which allows per-entry overrides such
    /// as `(..doc, body: none)`. Transcluding another routed page's body
    /// directly into HTML can cause duplicate `<label>` errors if that page
    /// defines labels. Prefer inspecting it with
    /// #link(<plain-text>)[`plain-text()`] when you only need derived text.
    ///
    /// ```example
    /// #context {
    ///   for post in documents().filter(d => d.kind == "post") {
    ///     let body = document.body(post)
    ///     if body != none {
    ///       let words = plain-text(body).split().len()
    ///       [#post.title (#words words)]
    ///     }
    ///   }
    /// }
    /// ```
    #[func(contextual, name = "body")]
    fn get_body(
        engine: &mut Engine,
        context: Tracked<Context>,
        span: Span,
        /// The target page. See #link(<document-methods>)[Document methods].
        #[default]
        target: Option<DocumentTarget>,
    ) -> SourceResult<Option<Content>> {
        let styles = context.styles().at(span)?;
        match target {
            None => {
                let location = context.location().at(span)?;
                let fallback_output = styles.get_cloned(TwylaCurrentDocument::output);
                Ok(engine.introspect(DocumentBodyAtIntrospect {
                    location,
                    fallback_output,
                }))
            }
            Some(DocumentTarget::Dict(dict)) => {
                if let Ok(val) = dict.get("body") {
                    return match val {
                        Value::None => Ok(None),
                        Value::Content(content) => Ok(Some(content.clone())),
                        other => Err(eco_vec![SourceDiagnostic::error(
                            span,
                            eco_format!(
                                "expected `body` in document dictionary to be content or none, found {}",
                                other.ty()
                            ),
                        )]),
                    };
                }
                let key = dictionary_output(&dict, span, "`body` or `output`")?;
                Ok(engine.introspect(DocumentBodyIntrospect(key)))
            }
            Some(DocumentTarget::Path(path)) => {
                let key = path.trim_start_matches('/').to_string();
                Ok(engine.introspect(DocumentBodyIntrospect(key)))
            }
            Some(DocumentTarget::Elem(content)) => {
                let doc = request_element(engine, styles, &content, span)?;
                let body = doc.body.clone();
                engine.introspect(ResolvedDocumentIntrospect(doc));
                Ok(Some(body))
            }
        }
    }
}

fn dictionary_output(dict: &Dict, span: Span, keys: &str) -> SourceResult<String> {
    match dict.get("output") {
        Ok(Value::Str(output)) => Ok(output.trim_start_matches('/').to_string()),
        Ok(other) => Err(eco_vec![SourceDiagnostic::error(
            span,
            eco_format!(
                "expected `output` in document dictionary to be a string, found {}",
                other.ty()
            ),
        )]),
        Err(_) => Err(eco_vec![SourceDiagnostic::error(
            span,
            eco_format!("expected a document dictionary with {keys}"),
        )]),
    }
}

fn request_element(
    engine: &mut Engine,
    styles: StyleChain,
    content: &Content,
    span: Span,
) -> SourceResult<ResolvedDocument> {
    let Some(elem) = content.to_packed::<TwylaDocument>() else {
        return Err(eco_vec![SourceDiagnostic::error(
            span,
            "expected a `document(..)` element, a document dictionary, or an output path",
        )]);
    };
    request(engine, styles, elem)
}

/// Target accepted by `document` methods (`url`, `source`, `loc`, `body`).
#[derive(Debug, Clone)]
pub enum DocumentTarget {
    Dict(Dict),
    Path(Str),
    Elem(Content),
}

cast! {
    DocumentTarget,
    self => match self {
        Self::Dict(v) => v.into_value(),
        Self::Path(v) => v.into_value(),
        Self::Elem(v) => v.into_value(),
    },
    v: Dict => Self::Dict(v),
    v: Str => Self::Path(v),
    v: Content => Self::Elem(v),
}

fn lookup_meta(
    engine: &mut Engine,
    context: Tracked<Context>,
    styles: StyleChain,
    span: Span,
    target: Option<DocumentTarget>,
) -> SourceResult<Option<Dict>> {
    Ok(match target {
        None => {
            let location = context.location().at(span)?;
            let fallback_output = styles.get_cloned(TwylaCurrentDocument::output);
            let meta = engine.introspect(DocumentAtIntrospect {
                location,
                fallback_output,
            });
            (!meta.is_empty()).then_some(meta)
        }
        Some(DocumentTarget::Dict(dict)) => {
            let key = dictionary_output(&dict, span, "`output`")?;
            engine.introspect(DocumentMetaIntrospect(key))
        }
        Some(DocumentTarget::Path(path)) => {
            let key = path.trim_start_matches('/').to_string();
            engine.introspect(DocumentMetaIntrospect(key))
        }
        Some(DocumentTarget::Elem(content)) => {
            let doc = request_element(engine, styles, &content, span)?;
            let meta = engine.introspect(ResolvedDocumentIntrospect(doc));
            (!meta.is_empty()).then_some(meta)
        }
    })
}

pub fn request(
    engine: &mut Engine,
    styles: StyleChain,
    elem: &Packed<TwylaDocument>,
) -> SourceResult<ResolvedDocument> {
    let mut doc = ResolvedDocument {
        output: String::new(),
        title: elem.title.get_cloned(styles),
        date: elem.date.get_cloned(styles),
        description: elem.description.get_cloned(styles),
        // Resolve inline `kind` from the element itself rather than the
        // enclosing page's `metadata_styles` chain so an inline `document(..)`
        // declared on `content/main.typ` defaults to `"page"`, not `"root"`.
        kind: elem
            .kind
            .get_cloned(StyleChain::default())
            .custom()
            .unwrap_or_else(|| EcoString::from("page")),
        extra: elem.extra.get_cloned(styles),
        draft: elem.draft.get(styles),
        redirect: elem.redirect.get_cloned(styles),
        redirect_status: elem.redirect_status.get(styles),
        body: elem.body.clone(),
        source: elem.span().id(),
        span: DeclSpan(elem.span()),
    };

    let policy = elem.output.get_cloned(styles);
    let raw = match policy {
        DocumentOutput::Auto => {
            EcoString::from(format!("/assets/document-{}.html", doc.fingerprint()))
        }
        DocumentOutput::Fixed(out) => out,
        DocumentOutput::Derive(func) => derive_output(engine, elem.span(), &func, &doc, "")?,
    };
    // A *relative* `output:` resolves against the enclosing page's output
    // *directory* — the parent output (carried on the chain by `metadata_styles`
    // via `TwylaCurrentDocument`) minus its filename. An absolute (`/`-prefixed)
    // output ignores the anchor. The anchor is absent only during the discarded
    // metadata-harvest pass, where a relative output yields `Ok(None)`; we keep
    // `raw` there and the main loop re-resolves it once the parent output is on
    // the chain.
    let parent = styles.get_cloned(TwylaCurrentDocument::output);
    let anchor = parent.as_deref().map(parent_dir);
    let output = match TwylaContext::resolve_output(anchor, raw.as_str()) {
        Ok(Some(out)) => out,
        Ok(None) => raw.to_string(),
        Err(msg) => {
            return Err(eco_vec![SourceDiagnostic::error(
                elem.span(),
                EcoString::from(msg),
            )]);
        }
    };
    doc.output = output;
    Ok(doc)
}

/// Output policy for a document.
#[derive(Debug, Clone, PartialEq, Hash)]
pub enum DocumentOutput {
    /// Derive the conventional source path for a full-file page, or a
    /// fingerprinted path for an inline document.
    Auto,
    /// Write to this document-relative path.
    Fixed(EcoString),
    /// Derive a path from `(full-hash, "html", source-stem)`.
    Derive(Func),
}

cast! {
    DocumentOutput,
    self => match self {
        Self::Auto => AutoValue.into_value(),
        Self::Fixed(v) => v.into_value(),
        Self::Derive(v) => v.into_value(),
    },
    v: AutoValue => {
        let _ = v;
        Self::Auto
    },
    v: EcoString => Self::Fixed(v),
    v: Func => Self::Derive(v),
}

/// The directory portion of an output path — everything before the last `/`, or
/// `""` for a root-level output. Anchors a relative child `output:` on the
/// enclosing page's directory.
fn parent_dir(output: &str) -> &str {
    match output.rfind('/') {
        Some(i) => &output[..i],
        None => "",
    }
}

/// Placeholder returned by the static `document.url()` when no current-page
/// output is on the chain (the metadata-harvest render, which is discarded). A
/// real compile injects the output, so this never reaches emitted HTML — a leak
/// would signal that injection regressed.
const DOC_PENDING: &str = "/__twyla-doc-pending__";

/// Placeholder returned by `document.loc()` when no current-page output is
/// on the chain (the discarded metadata-harvest render or standalone doc
/// examples). Distinct from every real page's [`document_location_for`] and
/// from `here()`, so `selector(..).within(document.loc())` compiles
/// cleanly while matching nothing.
fn pending_document_location() -> Location {
    Location::new(typst_utils::hash128(&"__twyla_doc_loc_pending__"))
}

/// Internal host carrying the current page's resolved bundle output path
/// (normalized, no leading slash) on the style chain, injected by
/// [`crate::compile`] via `metadata_styles`. Not user-constructible and not
/// bound in the global scope, so user `#set document(output: ..)` rules can
/// never overwrite it, and during `harvest_metadata` it remains `None`.
#[elem]
pub struct TwylaCurrentDocument {
    /// Normalized (no-leading-slash) bundle output path of the current page.
    pub output: Option<EcoString>,
}

pub const RENDER_INTROSPECTION: ShowFn<TwylaDocument> = |elem, engine, styles| {
    let doc = request(engine, styles, elem)?;
    engine.introspect(ResolvedDocumentIntrospect(doc));
    Ok(Content::empty())
};

/// Evaluate a document output callback with the same arguments assets expose.
pub(crate) fn derive_output(
    engine: &mut Engine,
    span: Span,
    func: &Func,
    doc: &ResolvedDocument,
    stem: &str,
) -> SourceResult<EcoString> {
    let value = func.call(
        engine,
        Context::none().track(),
        [
            Str::from(doc.sha256_hex().as_str()),
            Str::from("html"),
            Str::from(stem),
        ],
    )?;
    value.cast().map_err(|err| {
        let mut diag = SourceDiagnostic::error(span, err.message().clone());
        for hint in err.hints() {
            diag = diag.with_hint(hint.clone());
        }
        eco_vec![diag]
    })
}

pub const DOCUMENTS_LIST_KEY: u128 = 0xdb18a2675fe9365ff4f5e2734237ff5c;

/// Introspector value key for a single page's `documents()` metadata
/// dictionary, keyed by its normalized (no-leading-slash) bundle output path.
pub fn document_meta_key(output: &str) -> u128 {
    typst_utils::hash128(&("__twyla_doc_meta__", output.trim_start_matches('/')))
}

/// Introspector value key for a single page's raw evaluated `Content` body,
/// keyed by its normalized (no-leading-slash) bundle output path.
pub fn document_body_key(output: &str) -> u128 {
    typst_utils::hash128(&("__twyla_doc_body__", output.trim_start_matches('/')))
}

/// Introspector value key for whether a page exists at a normalized
/// (no-leading-slash) bundle output path, tracked independently from its
/// metadata dictionary and raw body.
pub fn document_location_key(output: &str) -> u128 {
    typst_utils::hash128(&("__twyla_doc_loc_key__", output.trim_start_matches('/')))
}

/// Deterministic [`Location`] pre-assigned to each page's native
/// `DocumentElem` (in [`crate::compile`]), keyed by its normalized
/// (no-leading-slash) bundle output path.
pub fn document_location_for(output: &str) -> Location {
    Location::new(typst_utils::hash128(&(
        "__twyla_doc_loc__",
        output.trim_start_matches('/'),
    )))
}

#[derive(Clone, PartialEq, Hash, Debug)]
pub struct DocumentLocationIntrospect(pub String);

impl Introspect for DocumentLocationIntrospect {
    type Output = Option<Location>;

    fn introspect(
        &self,
        _engine: &mut Engine,
        introspector: Tracked<dyn Introspector + '_>,
    ) -> Self::Output {
        introspector
            .value(document_location_key(&self.0))
            .is_some()
            .then(|| document_location_for(&self.0))
    }

    fn diagnose(&self, _history: &History<Self::Output>) -> SourceDiagnostic {
        SourceDiagnostic::warning(Span::detached(), "page location did not stabilize").with_hint(
            eco_format!(
                "`document.loc(\"/{}\")` resolves differently each pass",
                self.0.trim_start_matches('/')
            ),
        )
    }
}

#[derive(Clone, PartialEq, Hash, Debug)]
pub struct ResolvedDocumentLocationIntrospect(pub ResolvedDocument);

impl Introspect for ResolvedDocumentLocationIntrospect {
    type Output = Option<Location>;

    fn introspect(
        &self,
        _engine: &mut Engine,
        introspector: Tracked<dyn Introspector + '_>,
    ) -> Self::Output {
        introspector
            .value(document_location_key(&self.0.output))
            .is_some()
            .then(|| document_location_for(&self.0.output))
    }

    fn diagnose(&self, _history: &History<Self::Output>) -> SourceDiagnostic {
        SourceDiagnostic::warning(self.0.body.span(), "this page's location did not stabilize")
            .with_hint("its `document(..)` output resolves differently each pass")
    }
}

#[derive(Clone, PartialEq, Hash, Debug)]
pub struct DocumentLocationAtIntrospect {
    pub location: Location,
    /// Enclosing page's normalized output path (from
    /// [`TwylaCurrentDocument::output`]), used on the first pass when
    /// `introspector.document(location)` is not yet populated. Checking
    /// `introspector.document(location)` first preserves explicitly relocated
    /// contexts (e.g. `counter.display(..., at: <other-page>)`).
    pub fallback_output: Option<EcoString>,
}

impl Introspect for DocumentLocationAtIntrospect {
    type Output = Option<Location>;

    fn introspect(
        &self,
        _engine: &mut Engine,
        introspector: Tracked<dyn Introspector + '_>,
    ) -> Self::Output {
        introspector
            .document(self.location)
            .or_else(|| self.fallback_output.as_deref().map(document_location_for))
    }

    fn diagnose(&self, _history: &History<Self::Output>) -> SourceDiagnostic {
        SourceDiagnostic::warning(Span::detached(), "this page's location did not stabilize")
            .with_hint("`document.loc()` for the current page resolves differently each pass")
    }
}

#[derive(Clone, PartialEq, Hash, Debug)]
pub struct DocumentBodyIntrospect(pub String);

impl Introspect for DocumentBodyIntrospect {
    type Output = Option<Content>;

    fn introspect(
        &self,
        _engine: &mut Engine,
        introspector: Tracked<dyn Introspector + '_>,
    ) -> Self::Output {
        match introspector.value(document_body_key(&self.0)) {
            Some(Value::Content(content)) => Some(content),
            _ => None,
        }
    }

    fn diagnose(&self, _history: &History<Self::Output>) -> SourceDiagnostic {
        SourceDiagnostic::warning(Span::detached(), "page body did not stabilize").with_hint(
            eco_format!(
                "`document.body(\"/{}\")` resolves differently each pass",
                self.0.trim_start_matches('/')
            ),
        )
    }
}

#[derive(Clone, PartialEq, Hash, Debug)]
pub struct DocumentBodyAtIntrospect {
    pub location: Location,
    /// Enclosing page's normalized output path (from
    /// [`TwylaCurrentDocument::output`]), used on the first pass when
    /// `introspector.path(location)` is not yet populated. Checking
    /// `introspector.path(location)` first preserves explicitly relocated
    /// contexts (e.g. `counter.display(..., at: <other-page>)`).
    pub fallback_output: Option<EcoString>,
}

impl Introspect for DocumentBodyAtIntrospect {
    type Output = Option<Content>;

    fn introspect(
        &self,
        _engine: &mut Engine,
        introspector: Tracked<dyn Introspector + '_>,
    ) -> Self::Output {
        let output = introspector
            .path(self.location)
            .map(|p| p.get_without_slash())
            .or(self.fallback_output.as_deref())?;
        match introspector.value(document_body_key(output)) {
            Some(Value::Content(content)) => Some(content),
            _ => None,
        }
    }

    fn diagnose(&self, _history: &History<Self::Output>) -> SourceDiagnostic {
        SourceDiagnostic::warning(Span::detached(), "this page's body did not stabilize")
            .with_hint("`document.body()` for the current page resolves differently each pass")
    }
}

#[derive(Clone, PartialEq, Hash, Debug)]
pub struct DocumentMetaIntrospect(pub String);

impl Introspect for DocumentMetaIntrospect {
    type Output = Option<Dict>;

    fn introspect(
        &self,
        _engine: &mut Engine,
        introspector: Tracked<dyn Introspector + '_>,
    ) -> Self::Output {
        match introspector.value(document_meta_key(&self.0)) {
            Some(Value::Dict(doc)) => Some(doc),
            _ => None,
        }
    }

    fn diagnose(&self, _history: &History<Self::Output>) -> SourceDiagnostic {
        SourceDiagnostic::warning(Span::detached(), "page metadata did not stabilize").with_hint(
            eco_format!(
                "`document` metadata lookup for `/{}` resolves differently each pass",
                self.0.trim_start_matches('/')
            ),
        )
    }
}

#[derive(Clone, PartialEq, Hash, Debug)]
pub struct ResolvedDocumentIntrospect(pub ResolvedDocument);

impl Introspect for ResolvedDocumentIntrospect {
    type Output = Dict;

    fn introspect(
        &self,
        _engine: &mut Engine,
        introspector: Tracked<dyn Introspector + '_>,
    ) -> Self::Output {
        match introspector.value(document_meta_key(&self.0.output)) {
            Some(Value::Dict(doc)) => doc,
            _ => Dict::new(),
        }
    }

    fn diagnose(&self, _history: &History<Self::Output>) -> SourceDiagnostic {
        SourceDiagnostic::warning(self.0.body.span(), "this page's metadata did not stabilize")
            .with_hint("its `document(..)` fields resolve differently each pass")
    }
}

#[derive(Clone, PartialEq, Hash, Debug)]
pub struct DocumentAtIntrospect {
    pub location: Location,
    /// Enclosing page's normalized output path (from
    /// [`TwylaCurrentDocument::output`]), used on the first pass when
    /// `introspector.path(location)` is not yet populated. Checking
    /// `introspector.path(location)` first preserves explicitly relocated
    /// contexts (e.g. `counter.display(..., at: <other-page>)`).
    pub fallback_output: Option<EcoString>,
}

impl Introspect for DocumentAtIntrospect {
    type Output = Dict;

    fn introspect(
        &self,
        _engine: &mut Engine,
        introspector: Tracked<dyn Introspector + '_>,
    ) -> Self::Output {
        let Some(output) = introspector
            .path(self.location)
            .map(|p| p.get_without_slash())
            .or(self.fallback_output.as_deref())
        else {
            return Dict::new();
        };
        match introspector.value(document_meta_key(output)) {
            Some(Value::Dict(doc)) => doc,
            _ => Dict::new(),
        }
    }

    fn diagnose(&self, _history: &History<Self::Output>) -> SourceDiagnostic {
        SourceDiagnostic::warning(Span::detached(), "this page's metadata did not stabilize")
            .with_hint("`document.*` for the current page resolves differently each pass")
    }
}

#[derive(Clone, PartialEq, Hash, Debug)]
pub struct DocumentsArrayIntrospect;

impl Introspect for DocumentsArrayIntrospect {
    type Output = Array;

    fn introspect(
        &self,
        _engine: &mut Engine,
        introspector: Tracked<dyn Introspector + '_>,
    ) -> Self::Output {
        let Some(Value::Array(array)) = introspector.value(DOCUMENTS_LIST_KEY) else {
            return Array::new();
        };
        array.clone()
    }

    fn diagnose(&self, _history: &History<Self::Output>) -> SourceDiagnostic {
        SourceDiagnostic::warning(Span::detached(), "the set of pages did not stabilize").with_hint(
            "a `#context`-generated `document(..)` is likely emitting a new page every pass \
             (e.g. deriving its `output` from `documents()` itself)",
        )
    }
}

/// Returns metadata for every page in the site, including both file pages under
/// `content/` and discovered inline `document(..)` pages.
///
/// Must be called inside `#context` (outside `#context`, site pages have not
/// been collected yet and the array is empty). Each element is a dictionary
/// with the following keys:
///
/// #table(
///   columns: 3,
///   table.header[Key][Type][Description],
///   [`url`], [`str`], [Public URL (trailing `index.html` stripped, with `--base-url` if set).],
///   [`output`], [`str`], [Root-absolute bundle output path, e.g. `"/blog/post/index.html"`.],
///   [`source`], [`str` or `none`], [Project-root-relative source path, e.g. `"/content/blog/post.typ"`, or `none` if outside the project.],
///   [`title`], [`content` or `none`], [Page title from `document(title: ..)`.],
///   [`date`], [`datetime` or `none`], [Publication date from `document(date: ..)`.],
///   [`description`], [`content` or `none`], [Summary from `document(description: ..)`.],
///   [`kind`], [`str`], [Resolved page kind (`"root"`, `"dir"`, `"page"`, or custom).],
///   [`draft`], [`bool`], [Whether the page is marked as a draft.],
///   [`extra`], [`any`], [Author-defined data from `document(extra: ..)`, or `none` if omitted on a file page.],
///   [`redirect`], [`str` or `none`], [Normalized redirect target, or `none`.],
///   [`redirect-status`], [`int`], [Configured HTTP redirect status (`301`, `302`, `307`, or `308`).],
/// )
///
/// Filtering, sorting, and linking to posts (sending redirecting posts directly
/// to their target):
///
/// ```example
/// #context {
///   let posts = documents()
///     .filter(d => d.kind == "post" and not d.draft)
///     .sorted(key: d => d.date)
///     .rev()
///
///   for post in posts [
///     #let href = if post.redirect != none { post.redirect } else { post.url }
///     == #link(href, post.title)
///     #if post.date != none [#post.date.display()]
///     #post.description
///   ]
/// }
/// ```
#[func]
pub fn documents(engine: &mut Engine) -> Array {
    engine.introspect(DocumentsArrayIntrospect)
}

pub fn install(global: &mut Scope) {
    global.bind(
        "document".into(),
        Binding::detached(crate::document::TwylaDocument::ELEM),
    );
    global.define_func::<crate::document::documents>();
}
