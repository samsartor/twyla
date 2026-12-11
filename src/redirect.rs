//! Redirect page markup: the `redirect-head` and `redirect-page` builtins.
//!
//! A page that sets [`document(redirect: ..)`](crate::document::TwylaDocument::redirect)
//! keeps its own template. Twyla never rewrites a template's HTML; instead it
//! offers these two helpers:
//!
//! - `#redirect-head()` puts the redirect tags (an instant
//!   `<meta http-equiv="refresh">`, a canonical link and a `noindex` robots
//!   meta) in a template's own `<head>`. It renders nothing on a page without a
//!   redirect, so a template can call it unconditionally.
//! - `#redirect-page()` is a complete, minimal redirect page: the tags above,
//!   the page title, and a plain fallback link.
//!
//! A page *without* a template of its own (its body doesn't realize to an
//! `<html>` root, so typst would wrap it in a default one) gets
//! `redirect-page()` as its default template. See
//! [`crate::compile`]'s `build_content`.
//!
//! [`crate::lint`] warns when a redirecting page's HTML lacks these tags.

use comemo::Tracked;
use ecow::{EcoString, eco_format};
use typst::diag::{At as _, SourceResult};
use typst::foundations::{Content, Context, NativeElement, Scope, func};
use typst::syntax::Span;
use typst::text::TextElem;
use typst_html::{HtmlElem, attr, tag};

use crate::document::TwylaDocument;

/// The `<head>` tags that make a page redirect to `target`: an instant meta
/// refresh, a canonical link for crawlers, and `noindex`.
pub fn head_tags(target: &str) -> Content {
    Content::sequence([
        HtmlElem::new(tag::meta)
            .with_attr(attr::name, "robots")
            .with_attr(attr::content, "noindex")
            .pack(),
        HtmlElem::new(tag::link)
            .with_attr(attr::rel, "canonical")
            .with_attr(attr::href, target)
            .pack(),
        HtmlElem::new(tag::meta)
            .with_attr(attr::http_equiv, "refresh")
            .with_attr(attr::content, eco_format!("0; url={target}"))
            .pack(),
    ])
}

/// A complete redirect page: `<html>` with the [`head_tags`], a `<title>`
/// (the page title, or "Redirecting to …"), and a plain fallback link for
/// browsers that don't follow the refresh.
pub fn page(target: &str, title: Option<&Content>) -> Content {
    let title: EcoString = match title {
        Some(title) => title.plain_text(),
        None => eco_format!("Redirecting to {target}"),
    };
    let text = |s: &str| TextElem::packed(s);
    let head = HtmlElem::new(tag::head).with_body(Some(Content::sequence([
        HtmlElem::new(tag::meta)
            .with_attr(attr::charset, "utf-8")
            .pack(),
        HtmlElem::new(tag::title)
            .with_body(Some(text(&title)))
            .pack(),
        head_tags(target),
    ])));
    let link = HtmlElem::new(tag::a)
        .with_attr(attr::href, target)
        .with_body(Some(text(target)));
    let body = HtmlElem::new(tag::body).with_body(Some(
        HtmlElem::new(tag::p)
            .with_body(Some(Content::sequence([
                text("This page has moved to "),
                link.pack(),
                text("."),
            ])))
            .pack(),
    ));
    HtmlElem::new(tag::html)
        .with_body(Some(Content::sequence([head.pack(), body.pack()])))
        .pack()
}

/// The redirect tags for the current page's `<head>`: a
/// `<meta http-equiv="refresh">` to its [`redirect`]($document.redirect)
/// target, a `<link rel="canonical">` to the same URL, and
/// `<meta name="robots" content="noindex">`. Produces nothing when the page
/// doesn't redirect, so a template can call it unconditionally:
///
/// ```typ
/// #let page-template(body) = context html.html({
///   html.head({
///     html.title(document.title)
///     redirect-head()
///   })
///   html.body(body)
/// })
/// ```
///
/// Contextual — call it inside `#context`.
#[func(contextual)]
pub fn redirect_head(context: Tracked<Context>) -> SourceResult<Content> {
    let styles = context.styles().at(Span::detached())?;
    Ok(match styles.get_cloned(TwylaDocument::redirect) {
        Some(target) => head_tags(&target.0),
        None => Content::empty(),
    })
}

/// A complete, minimal redirect page for the current page: the
/// [`redirect-head`] tags, the page's `<title>`, and a plain link to the
/// target for browsers that don't follow the refresh. This is what a
/// redirecting page without a template of its own renders as. A template can
/// opt into it for redirecting pages:
///
/// ```typ
/// #let page-template(body) = context if document.redirect != none {
///   redirect-page()
/// } else {
///   html.html(..)
/// }
/// ```
///
/// Fails on a page that doesn't redirect. Contextual — call it inside
/// `#context`.
#[func(contextual)]
pub fn redirect_page(context: Tracked<Context>) -> SourceResult<Content> {
    let styles = context.styles().at(Span::detached())?;
    let Some(target) = styles.get_cloned(TwylaDocument::redirect) else {
        return Err(EcoString::from(
            "`redirect-page` needs a page that sets `document(redirect: ..)`",
        ))
        .at(Span::detached());
    };
    let title = styles.get_cloned(TwylaDocument::title);
    Ok(page(&target.0, title.as_ref()))
}

/// Bind `redirect-head` and `redirect-page` into the global scope.
pub fn install(global: &mut Scope) {
    global.define_func::<redirect_head>();
    global.define_func::<redirect_page>();
}
