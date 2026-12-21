//! `asset.svg` — minify an SVG (via svgm, an svgo port) and optionally inject
//! an `id` attribute on its root `<svg>` element.
//!
//! The root `id` exists for `<use href="url#id">`: cross-document `<use>`
//! requires a fragment naming an element, so referencing a whole SVG needs an
//! id on its root node (see MDN's `<use>` usage notes). `id: auto` derives a
//! stable id from the source content hash; `.elem-id()` resolves it so a
//! template can write `<use href="{url}#{id}">` without repeating itself.
//!
//! We drive svgm's stages directly — `parser::parse` → optimization passes →
//! `serializer::serialize` — rather than `optimize_with_config`, so the id is
//! set on the parsed tree between the passes and serialization (which also
//! guarantees no pass can strip it). A source that svgm cannot parse is passed
//! through verbatim with a *warning* (minification is best-effort), unless an
//! `id` was requested — that contract can't be met without parsing, so it's an
//! error.

use ecow::{EcoString, EcoVec, eco_format, eco_vec};
use svgm_core::ast::{Attribute, Document, NodeKind};
use twyla_core::asset::{AssetSource, Built, sha256};
use twyla_core::emit::Emit;
use twyla_core::ledger::DepRecorder;
use twyla_core::template::FileRoots;
use typst_library::diag::{SourceDiagnostic, SourceResult};
use typst_library::foundations::{AutoValue, Bytes, NoneValue, cast};
use typst_syntax::Span;

/// The `id` field's value: leave the root untouched, derive a stable id from
/// the source content hash, or use a fixed string.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum SvgId {
    None,
    Auto,
    Fixed(EcoString),
}

cast! {
    SvgId,
    self => match self {
        Self::None => NoneValue.into_value(),
        Self::Auto => AutoValue.into_value(),
        Self::Fixed(v) => v.into_value(),
    },
    _v: NoneValue => Self::None,
    _v: AutoValue => Self::Auto,
    v: EcoString => Self::Fixed(v),
}

/// Concrete specification for an SVG asset (`asset.svg`).
#[derive(Clone, PartialEq, Eq, Hash, Debug, serde::Serialize)]
pub struct SvgSpec {
    pub source: AssetSource,
    pub minify: bool,
    /// Root-element `id` request (`none`/`auto`/fixed). Part of the key, so
    /// differently-id'd uses of one file are distinct assets.
    pub id: SvgId,
}

/// Minify the source (unless `minify: false`) and inject the requested root
/// `id`. When neither transformation applies the bytes pass through verbatim —
/// `asset.svg(minify: false)` degenerates to a fingerprinted copy.
pub fn build(
    spec: &SvgSpec,
    roots: FileRoots<'_>,
    span: Span,
    rec: &DepRecorder,
    warnings: &mut Vec<SourceDiagnostic>,
) -> SourceResult<Built> {
    // Read the source bytes from disk (tracking the file) or take the inline
    // bytes directly — same split as `image::build`.
    let (stem, bytes) = match &spec.source {
        AssetSource::File(file) => {
            let on_disk = roots
                .resolve_tracked(*file, rec)
                .map_err(|err| err_at(span, err))?;
            let bytes = rec.read(&on_disk).map_err(|err| err_at(span, err))?;
            let stem = on_disk
                .file_stem()
                .and_then(|s| s.to_str())
                .map(str::to_owned);
            (stem, bytes)
        }
        AssetSource::Bytes(bytes) => (None, bytes.to_vec()),
    };

    let out = process(&bytes, spec.minify, &spec.id, span, warnings)?;
    let elem_id = match &spec.id {
        SvgId::None => None,
        SvgId::Fixed(s) => Some(s.to_string()),
        SvgId::Auto => Some(auto_id(&bytes).to_string()),
    };

    let out = Bytes::new(out);
    Ok(Built {
        sha256: sha256(&out),
        emit: Emit::Bytes(out),
        ext: Some("svg".to_owned()),
        stem,
        dimensions: None,
        elem_id,
        output_path: None,
        companions: Vec::new(),
        preload: Vec::new(),
    })
}

/// Parse → (optionally) minify → inject id → serialize. Returns the output
/// bytes, or the input verbatim when there is nothing to do or the source is
/// unparsable and only best-effort minification was asked for.
fn process(
    bytes: &[u8],
    minify: bool,
    id: &SvgId,
    span: Span,
    warnings: &mut Vec<SourceDiagnostic>,
) -> SourceResult<Vec<u8>> {
    if !minify && matches!(id, SvgId::None) {
        return Ok(bytes.to_vec());
    }

    let text = std::str::from_utf8(bytes)
        .map_err(|err| err_at(span, format_args!("svg source is not valid UTF-8: {err}")))?;

    let mut doc = match svgm_core::parser::parse(text) {
        Ok(doc) => doc,
        // Minification is best-effort, but an id can't be injected into a tree
        // we couldn't parse — passing through silently would break `<use>`.
        Err(err) if matches!(id, SvgId::None) => {
            warnings.push(SourceDiagnostic::warning(
                span,
                eco_format!("could not minify svg: {err}"),
            ));
            return Ok(bytes.to_vec());
        }
        Err(err) => {
            return Err(err_at(
                span,
                format_args!("cannot set an `id` on an svg that failed to parse: {err}"),
            ));
        }
    };

    if minify {
        let passes = svgm_core::config::passes_for_config(&svgm_core::Config::default());
        svgm_core::optimizer::optimize_with_passes(&mut doc, &passes);
    }

    match id {
        SvgId::None => {}
        SvgId::Fixed(value) => set_root_id(&mut doc, value, span)?,
        SvgId::Auto => set_root_id(&mut doc, &auto_id(bytes), span)?,
    }

    Ok(svgm_core::serializer::serialize(&doc).into_bytes())
}

/// Minify an already-generated SVG string (no id handling) — for
/// `asset.typst(format: "svg", minify: true)`. Best-effort: an unparsable
/// input warns and passes through.
pub fn minify_str(svg: String, span: Span, warnings: &mut Vec<SourceDiagnostic>) -> String {
    match svgm_core::parser::parse(&svg) {
        Ok(mut doc) => {
            let passes = svgm_core::config::passes_for_config(&svgm_core::Config::default());
            svgm_core::optimizer::optimize_with_passes(&mut doc, &passes);
            svgm_core::serializer::serialize(&doc)
        }
        Err(err) => {
            warnings.push(SourceDiagnostic::warning(
                span,
                eco_format!("could not minify svg: {err}"),
            ));
            svg
        }
    }
}

/// The `id: auto` value: derived from the *source* bytes (not the minified
/// output), so it's stable under minifier changes and never feeds back into
/// the fingerprint circularly.
fn auto_id(source: &[u8]) -> EcoString {
    eco_format!("svg-{}", &hex::encode(sha256(source))[..8])
}

/// Set (or replace) the `id` attribute on the document's root `<svg>` element.
fn set_root_id(doc: &mut Document, id: &str, span: Span) -> SourceResult<()> {
    let children: Vec<_> = doc.children(doc.root).collect();
    for child in children {
        if let NodeKind::Element(el) = &mut doc.node_mut(child).kind
            && el.name == "svg"
            && el.prefix.is_none()
        {
            match el
                .attributes
                .iter_mut()
                .find(|a| a.prefix.is_none() && a.name == "id")
            {
                Some(attr) => attr.value = id.to_string(),
                None => el.attributes.push(Attribute {
                    prefix: None,
                    name: "id".to_string(),
                    value: id.to_string(),
                }),
            }
            return Ok(());
        }
    }
    Err(err_at(
        span,
        "svg has no root <svg> element to set an `id` on",
    ))
}

/// A spanned error from any `Display` payload.
fn err_at(span: Span, msg: impl std::fmt::Display) -> EcoVec<SourceDiagnostic> {
    eco_vec![SourceDiagnostic::error(
        span,
        EcoString::from(msg.to_string())
    )]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty_root() -> (std::path::PathBuf, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("content")).unwrap();
        let root = dir.path().canonicalize().unwrap();
        (root, dir)
    }

    #[test]
    fn minifies_and_injects_fixed_id() {
        let (root, _dir) = empty_root();
        let rec = DepRecorder::new();
        let mut warnings = Vec::new();
        let raw = b"<!-- comment --><svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 10 10\"><rect x=\"0\" y=\"0\" width=\"10\" height=\"10\"/></svg>";
        let built = build(
            &SvgSpec {
                source: AssetSource::Bytes(Bytes::new(raw.to_vec())),
                minify: true,
                id: SvgId::Fixed("icon".into()),
            },
            FileRoots::project_only(&root),
            Span::detached(),
            &rec,
            &mut warnings,
        )
        .unwrap();

        assert!(warnings.is_empty());
        assert_eq!(built.elem_id.as_deref(), Some("icon"));
        let out = String::from_utf8(built.emit.read().unwrap().to_vec()).unwrap();
        assert!(!out.contains("comment"), "got: {out}");
        assert!(out.contains("id=\"icon\""), "got: {out}");
    }

    #[test]
    fn auto_id_is_derived_from_source_bytes_and_replaces_existing() {
        let (root, _dir) = empty_root();
        let rec = DepRecorder::new();
        let mut warnings = Vec::new();
        let raw = b"<svg id=\"old\" xmlns=\"http://www.w3.org/2000/svg\"/>";
        let built = build(
            &SvgSpec {
                source: AssetSource::Bytes(Bytes::new(raw.to_vec())),
                minify: false,
                id: SvgId::Auto,
            },
            FileRoots::project_only(&root),
            Span::detached(),
            &rec,
            &mut warnings,
        )
        .unwrap();

        let expected_id = auto_id(raw);
        assert_eq!(built.elem_id.as_deref(), Some(expected_id.as_str()));
        let out = String::from_utf8(built.emit.read().unwrap().to_vec()).unwrap();
        assert!(out.contains(&format!("id=\"{expected_id}\"")), "got: {out}");
        assert!(!out.contains("id=\"old\""), "got: {out}");
    }

    #[test]
    fn unparsable_svg_warns_without_id_and_errors_with_id() {
        let (root, _dir) = empty_root();
        let rec = DepRecorder::new();
        let broken = b"<svg><open></svg>";

        let mut warnings = Vec::new();
        let built = build(
            &SvgSpec {
                source: AssetSource::Bytes(Bytes::new(broken.to_vec())),
                minify: true,
                id: SvgId::None,
            },
            FileRoots::project_only(&root),
            Span::detached(),
            &rec,
            &mut warnings,
        )
        .unwrap();
        assert_eq!(warnings.len(), 1);
        assert_eq!(built.emit.read().unwrap().as_slice(), broken);

        let mut warnings = Vec::new();
        let err = build(
            &SvgSpec {
                source: AssetSource::Bytes(Bytes::new(broken.to_vec())),
                minify: true,
                id: SvgId::Auto,
            },
            FileRoots::project_only(&root),
            Span::detached(),
            &rec,
            &mut warnings,
        )
        .unwrap_err();
        assert!(err[0].message.contains("cannot set an `id`"));
    }

    #[test]
    fn minify_str_optimizes_valid_and_warns_on_invalid() {
        let mut warnings = Vec::new();
        let ok = minify_str(
            "<!-- hi --><svg xmlns=\"http://www.w3.org/2000/svg\"></svg>".to_string(),
            Span::detached(),
            &mut warnings,
        );
        assert!(warnings.is_empty());
        assert!(!ok.contains("hi"));

        let bad = minify_str(
            "<svg><open></svg>".to_string(),
            Span::detached(),
            &mut warnings,
        );
        assert_eq!(bad, "<svg><open></svg>");
        assert_eq!(warnings.len(), 1);
    }
}
