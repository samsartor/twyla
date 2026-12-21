//! `asset.file` — build a verbatim, fingerprinted project file asset.

use std::path::PathBuf;

use crate::ledger::{DepRecorder, annotate};
use crate::template::FileRoots;
use ecow::{EcoString, eco_vec};
use typst_library::diag::{SourceDiagnostic, SourceResult};
use typst_syntax::{FileId, Span};

use super::{Built, ser_file_id};
use crate::emit::Emit;

/// Spec for a verbatim project-file asset (`asset.file`).
#[derive(Clone, PartialEq, Eq, Hash, Debug, serde::Serialize)]
pub struct FileSpec {
    #[serde(serialize_with = "ser_file_id")]
    pub file: FileId,
}

/// Fingerprint the file by streaming it through the recorder (never holding
/// it in memory) and emit it as a copy of the source path.
pub fn build(
    spec: &FileSpec,
    roots: FileRoots<'_>,
    span: Span,
    rec: &DepRecorder,
) -> SourceResult<Built> {
    let path = roots
        .resolve_tracked(spec.file, rec)
        .map_err(|err| eco_vec![SourceDiagnostic::error(span, EcoString::from(err))])?;
    let err = |err: std::io::Error| {
        eco_vec![SourceDiagnostic::error(
            span,
            EcoString::from(annotate(&path, err).to_string())
        )]
    };
    let hash = rec.open(&path).map_err(err)?.finish().map_err(err)?;
    Ok(copied(path, hash))
}

/// The [`Built`] of a verbatim copy of `path`, whose contents hash to
/// `hash`. Shared with `asset.js`'s `?url` imports, so a file imported that
/// way gets exactly the output path (and URL) `asset.file` gives it.
pub fn copied(path: PathBuf, hash: [u8; 32]) -> Built {
    Built {
        sha256: hash,
        stem: path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .map(str::to_owned),
        ext: path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase()),
        emit: Emit::Copy(path),
        dimensions: None,
        elem_id: None,
        output_path: None,
        companions: Vec::new(),
        preload: Vec::new(),
    }
}
