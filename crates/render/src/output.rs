//! Site output item types ([`Output`] and [`OutputDoc`]).

use std::fs;
use std::io::{self, Write};
use std::path::Path;
use std::sync::Arc;
use twyla_core::StaticFile;

use iddqd::{IdHashItem, IdHashMap, id_upcast};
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

/// An asset may be emitted at several paths while sharing one build.
#[derive(Debug)]
pub struct OutputAsset {
    pub path: String,
    pub asset: Arc<ResolvedAsset>,
}

/// A file emitted alongside an asset, such as a shared JS chunk or sourcemap.
#[derive(Debug)]
pub struct OutputCompanion {
    pub path: String,
    pub emit: Emit,
    pub sha256: [u8; 32],
}

/// A file generated for the whole site, such as `_redirects`.
#[derive(Debug)]
pub struct OutputGenerated {
    pub path: String,
    pub bytes: Bytes,
}

/// One file in the site's output namespace.
#[derive(Debug)]
pub enum Output {
    Doc(OutputDoc),
    Asset(OutputAsset),
    Companion(OutputCompanion),
    Static(StaticFile),
    Generated(OutputGenerated),
}

impl Output {
    /// The root-relative `/`-separated output path — this output's key in
    /// `Outputs` and its destination under the build dir.
    pub fn key(&self) -> &str {
        match self {
            Output::Doc(d) => d.output_path.as_str(),
            Output::Asset(OutputAsset { path, .. }) => path,
            Output::Companion(OutputCompanion { path, .. }) => path,
            Output::Static(file) => &file.key,
            Output::Generated(OutputGenerated { path, .. }) => path,
        }
    }

    /// SHA-256 of a built output's bytes (an asset or companion), used to tell
    /// a harmless duplicate from a conflict.
    pub fn digest(&self) -> Option<[u8; 32]> {
        match self {
            Output::Asset(OutputAsset { asset, .. }) => Some(asset.built.sha256),
            Output::Companion(OutputCompanion { sha256, .. }) => Some(*sha256),
            Output::Doc(_) | Output::Static(..) | Output::Generated(_) => None,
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
            Output::Asset(OutputAsset { asset, .. }) => asset.built.emit.write_to(dest),
            Output::Companion(OutputCompanion { emit, .. }) => emit.write_to(dest),
            Output::Static(file) => replace_via_temp(dest, |tmp| copy_new(&file.path, tmp)),
            Output::Generated(OutputGenerated { bytes, .. }) => {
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

/// Everything one compile produces, keyed by output path: compiled pages
/// (with their harvested metadata), processed assets, and static files. The
/// single object `build` writes, the manifest enumerates, and `serve` answers
/// requests from — so they can't disagree about what the site contains.
pub struct Outputs {
    all: IdHashMap<Output>,
}

impl From<IdHashMap<Output>> for Outputs {
    fn from(all: IdHashMap<Output>) -> Self {
        Self { all }
    }
}

impl Outputs {
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    pub fn set_redirect_status(&mut self, key: &str, status: crate::redirect::RedirectStatus) {
        let mut item = self.all.get_mut(key).expect("missing test output");
        let Output::Doc(doc) = &mut *item else {
            panic!("not a doc")
        };
        doc.meta.as_mut().unwrap().redirect_status = status;
    }

    /// Look up an output by its root-relative key (e.g. `guis-1/index.html`).
    pub fn get(&self, key: &str) -> Option<&Output> {
        self.all.get(key)
    }

    /// Every output, in unspecified order.
    pub fn iter(&self) -> impl Iterator<Item = &Output> {
        self.all.iter()
    }

    /// Just the compiled pages (with their harvested metadata).
    pub fn docs(&self) -> impl Iterator<Item = &OutputDoc> {
        self.all.iter().filter_map(|o| match o {
            Output::Doc(d) => Some(d),
            _ => None,
        })
    }

    /// Just the processed assets.
    pub fn assets(&self) -> impl Iterator<Item = &ResolvedAsset> {
        self.all.iter().filter_map(|o| match o {
            Output::Asset(OutputAsset { asset, .. }) => Some(Arc::as_ref(asset)),
            _ => None,
        })
    }

    /// Write every output under `dir`, creating `dir` and each parent directory
    /// as needed. IO errors are annotated with the offending path. This is the
    /// whole of `twyla build`'s disk work.
    pub fn emit_to_fs(&self, dir: &Path) -> io::Result<()> {
        fs::create_dir_all(dir)
            .map_err(|e| io::Error::new(e.kind(), format!("creating {}: {e}", dir.display())))?;
        for output in self.iter() {
            let dest = dir.join(output.key());
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent).map_err(|e| {
                    io::Error::new(e.kind(), format!("creating {}: {e}", parent.display()))
                })?;
            }
            output.write_to(&dest).map_err(|e| {
                io::Error::new(e.kind(), format!("writing {}: {e}", dest.display()))
            })?;
        }
        Ok(())
    }
}
