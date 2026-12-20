//! Shared resolved document metadata types.

use std::hash::{Hash, Hasher};

use ecow::EcoString;
use iddqd::IdHashItem;
use sha2::{Digest, Sha256};
use typst_library::foundations::{Content, Datetime, Dict, IntoValue as _, Value};
use typst_syntax::{FileId, Span};

use crate::project::{TwylaContext, present_output};
use crate::redirect::{Redirect, RedirectStatus};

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

    /// The `documents()` dictionary form of this row.
    pub fn to_dict(&self, ctx: &TwylaContext) -> Dict {
        let mut d = Dict::new();
        d.insert("url".into(), ctx.document_url(&self.output).into_value());
        // Shown in root-absolute form (user-presentation boundary); the stored
        // `self.output` and every internal comparison stay no-slash.
        d.insert("output".into(), present_output(&self.output).into_value());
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
