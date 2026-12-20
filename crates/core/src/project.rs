//! Pure project path, URL, and asset-naming helpers shared across crates.
//!
//! Full project configuration (`TwylaContext`) lives in `twyla-render` so its
//! inherent `static_output(s)` methods can return `Output` without introducing
//! a dependency cycle through `ResolvedAsset` and `AssetSpec`.

use std::path::{Path, PathBuf};

use crate::asset::Built;

/// Minimal project coordinates needed by asset builds that resolve files
/// relative to the project root and construct public asset URLs (e.g.
/// `asset.js`).
#[derive(Debug, Clone)]
pub struct AssetContext {
    /// Project root directory (canonicalized).
    pub root: PathBuf,
    /// Optional base URL, without a trailing slash.
    pub base_url: Option<String>,
}

impl AssetContext {
    /// Build an asset context from a project root and optional base URL.
    /// Trims trailing slashes from `base_url` so URL concatenation never
    /// produces `//`.
    pub fn new(root: impl Into<PathBuf>, base_url: Option<String>) -> Self {
        Self {
            root: root.into(),
            base_url: base_url.map(|s| s.trim_end_matches('/').to_string()),
        }
    }

    /// Bundle-relative default output path for a built asset (see
    /// [`default_asset_output`]).
    pub fn default_asset_output(&self, built: &Built) -> String {
        default_asset_output(built)
    }

    /// Public URL for an emitted asset output path (see [`asset_url`]).
    pub fn asset_url(&self, output: &str) -> String {
        asset_url(self.base_url.as_deref(), output)
    }
}

/// Build a document's public URL from the site `base_url` and its bundle output
/// path: strip a trailing `index.html` (directory-style URLs), then join under
/// `base_url` (absolute) or `/` (relative). Pure function of its inputs, so it
/// backs both `TwylaContext::document_url` and `document.url()`'s on-chain
/// computation (which has `base_url` but no `TwylaContext`).
pub fn build_document_url(base_url: Option<&str>, output: &str) -> String {
    let path = output.strip_suffix("index.html").unwrap_or(output);
    match base_url {
        Some(base) => format!(
            "{}/{}",
            base.trim_end_matches('/'),
            path.trim_start_matches('/')
        ),
        None => format!("/{}", path.trim_start_matches('/')),
    }
}

/// Build a public asset URL from the site `base_url` and its bundle output path.
pub fn asset_url(base_url: Option<&str>, output: &str) -> String {
    build_document_url(base_url, output)
}

/// Bundle-relative directory processed assets are emitted into, e.g.
/// `assets/main-<hash>.css`. Joined under the build output dir on disk and
/// exposed at the matching root-relative URL ([`asset_url`]).
pub fn default_asset_output(built: &Built) -> String {
    // The build named its own output (`asset.js`: rolldown's chunk
    // names are baked into the code). See `Built::output_path`.
    if let Some(path) = &built.output_path {
        return path.clone();
    }
    let hex = built.sha256_hex();
    let fingerprint = &hex[..32];
    match &built.stem {
        Some(stem) => format!(
            "assets/{}-{}.{}",
            stem,
            fingerprint,
            built.ext.as_deref().unwrap_or("bin")
        ),
        None => format!(
            "assets/{}.{}",
            fingerprint,
            built.ext.as_deref().unwrap_or("bin")
        ),
    }
}

/// Present a stored (no-leading-slash) output path to user typst as a
/// root-absolute string (`blog/index.html` → `/blog/index.html`). Internally
/// every output path is stored, compared, routed, and written without a leading
/// slash (a leading `/` makes `Path::join`/`strip_prefix` treat it as
/// OS-absolute); the slash is re-attached *only* at the user-presentation
/// boundary — the `document.output` field and the `output` field of each
/// `documents()` entry — mirroring how a URL is root-absolute. Idempotent if a
/// slash is already present.
pub fn present_output(output: &str) -> String {
    format!("/{}", output.trim_start_matches('/'))
}

/// Normalize a relative path into a `/`-separated, no-leading-slash manifest
/// key — the form HTML link resolution and the output manifests share.
pub fn path_key(p: &Path) -> String {
    p.components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}
