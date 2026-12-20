//! `asset.file` — build a verbatim, fingerprinted project file asset.

use std::path::{Path, PathBuf};

use ecow::{EcoString, eco_vec};
use twyla_watch::ledger::{DepRecorder, annotate};
use typst_library::diag::{SourceDiagnostic, SourceResult};
use typst_syntax::{FileId, Span};

use super::Built;
use crate::emit::Emit;

/// Fingerprint the file by streaming it through the recorder (never holding
/// it in memory) and emit it as a copy of the source path.
pub fn build(file: FileId, root: &Path, span: Span, rec: &DepRecorder) -> SourceResult<Built> {
    let path = root.join(file.vpath().get_without_slash());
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
