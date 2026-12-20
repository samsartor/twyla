//! Site output item types ([`Output`] and [`OutputDoc`]).

use std::io::{self, Write};
use std::path::Path;
use std::sync::Arc;
use twyla_core::StaticFile;

use iddqd::{IdHashItem, id_upcast};
use twyla_core::emit::{Emit, copy_new, create_new, replace_via_temp};
use typst_library::foundations::Bytes;

use crate::asset::ResolvedAsset;
use crate::document::ResolvedDocument;

/// One routed page emerging from the bundle compile.
#[derive(Debug, Clone)]
pub struct OutputDoc {
    pub output_path: String,
    pub html: String,
    /// The page's twyla `document` metadata. Only `None` if the user produced a
    /// raw Typst document without going through twyla somehow.
    pub meta: Option<ResolvedDocument>,
}

#[derive(Debug)]
pub enum Output {
    Doc(OutputDoc),
    Asset {
        path: String,
        asset: Arc<ResolvedAsset>,
    },
    /// A file emitted alongside an asset ([`Companion`](crate::asset::Companion)):
    /// an `asset.js` chunk or sourcemap. Several entries can share one (a
    /// common chunk); it's still one output.
    Companion {
        path: String,
        emit: Emit,
        sha256: [u8; 32],
    },
    Static(StaticFile),
    /// A file twyla generates from the whole site rather than from one page or
    /// asset — today only `_redirects`.
    Generated {
        path: String,
        bytes: Bytes,
    },
}

impl Output {
    /// The root-relative `/`-separated output path — this output's key in
    /// `Outputs` and its destination under the build dir.
    pub fn key(&self) -> &str {
        match self {
            Output::Doc(d) => d.output_path.as_str(),
            Output::Asset { path, .. } => path,
            Output::Companion { path, .. } => path,
            Output::Static(file) => &file.key,
            Output::Generated { path, .. } => path,
        }
    }

    /// SHA-256 of a built output's bytes (an asset or companion), used to tell
    /// a harmless duplicate from a conflict.
    pub fn digest(&self) -> Option<[u8; 32]> {
        match self {
            Output::Asset { asset, .. } => Some(asset.built.sha256),
            Output::Companion { sha256, .. } => Some(*sha256),
            Output::Doc(_) | Output::Static(..) | Output::Generated { .. } => None,
        }
    }

    /// Write this output to `dest`, replacing whatever is there: page HTML
    /// is written, assets are linked from the cache (see [`Emit::write_to`]),
    /// static files are copied.
    pub fn write_to(&self, dest: &Path) -> io::Result<()> {
        match self {
            Output::Doc(d) => {
                replace_via_temp(dest, |tmp| create_new(tmp)?.write_all(d.html.as_bytes()))
            }
            Output::Asset { asset, .. } => asset.built.emit.write_to(dest),
            Output::Companion { emit, .. } => emit.write_to(dest),
            Output::Static(file) => replace_via_temp(dest, |tmp| copy_new(&file.path, tmp)),
            Output::Generated { bytes, .. } => {
                replace_via_temp(dest, |tmp| create_new(tmp)?.write_all(bytes))
            }
        }
    }
}

impl IdHashItem for Output {
    type Key<'a> = &'a str;

    fn key(&self) -> &str {
        Output::key(self)
    }

    id_upcast!();
}

impl From<StaticFile> for Output {
    fn from(file: StaticFile) -> Self {
        Self::Static(file)
    }
}
