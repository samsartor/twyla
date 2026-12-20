//! `twyla build` — compile every page and write a static site to disk.
//!
//! Output layout matches what the dev server serves at runtime:
//!
//! - One `<slug>/index.html` per routed page.
//! - Every processed (`asset.*`) asset under `assets/`.
//! - Every `static/` file, verbatim.
//!
//! All three come from one [`Outputs`](crate::render::Outputs) map — the same
//! object the twyla manifest enumerates and the dev server serves from — so
//! the build can't disagree with them about what ships.
//!
//! Processed assets are hard-linked from the [object store](crate::cache)
//! when the output dir shares its filesystem, so they're read-only (they're
//! copied on another filesystem, and on Windows). Every output replaces its
//! file by renaming a fresh one over it, never by writing in place, which
//! would write through such a link.
//!
//! With `TWYLA_TIMING=<path>` set, the build (compile and writing files) is
//! recorded with [`typst_timing`] and written to `<path>` as a Chrome trace
//! (open it in Perfetto or `chrome://tracing`), like `typst compile
//! --timings`: typst's own eval/layout/introspection scopes, plus twyla's
//! asset builds (per `asset.*` call site), asset resolution passes, HTML
//! serialization and emit.
//!
//! No cleaning of the output dir, no dependency tracking. Stale files from
//! prior builds remain unless you `rm -rf` first, with one exception: a
//! `_redirects` that twyla generated (see [`crate::redirect::remove_stale`])
//! is removed once the site has no redirects left. Revisit once we're confident
//! about a stable dir layout.

use std::io;
use std::path::PathBuf;

use typst_kit::timer::Timer;

use crate::project::TwylaContext;
use crate::render::{Output, Outputs, RenderError, RenderWorld};
use crate::resolver::Resolver;

pub struct Build {
    pub ctx: TwylaContext,
    pub output_dir: PathBuf,
    /// Draw a progress line on stderr while compiling (if it's a terminal).
    pub progress: bool,
}

#[derive(Debug)]
pub enum BuildError {
    Render(RenderError),
    Io { context: String, source: io::Error },
}

impl std::fmt::Display for BuildError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Render(e) => write!(f, "{e}"),
            Self::Io { context, source } => write!(f, "{context}: {source}"),
        }
    }
}

impl std::error::Error for BuildError {}

pub fn run(build: Build) -> Result<BuildSummary, BuildError> {
    let mut world = RenderWorld::new(&build.ctx).map_err(BuildError::Render)?;
    if build.progress {
        world.progress = crate::progress::stderr();
    }
    let mut timer = Timer::new_or_placeholder(std::env::var_os("TWYLA_TIMING").map(PathBuf::from));
    let outputs = timer
        .record(&mut world, |world| {
            let outputs = world
                .compile_bundle(&mut Resolver::new(&build.ctx))
                .map_err(BuildError::Render)?;
            let _scope = typst_timing::TimingScope::new("emit to disk");
            outputs
                .emit_to_fs(&build.output_dir)
                .map_err(|e| BuildError::Io {
                    context: "writing site outputs".to_string(),
                    source: e,
                })?;
            crate::redirect::remove_stale(
                &build.output_dir,
                outputs.get(crate::redirect::REDIRECTS_PATH).is_some(),
            )
            .map_err(|e| BuildError::Io {
                context: "removing a stale generated _redirects".to_string(),
                source: e,
            })?;
            Ok(outputs)
        })
        .map_err(|e| BuildError::Io {
            context: "writing the TWYLA_TIMING trace".to_string(),
            source: io::Error::other(e.to_string()),
        })??;
    Ok(BuildSummary::of(&outputs))
}

#[derive(Debug, Clone, Copy, Default)]
pub struct BuildSummary {
    pub pages: usize,
    pub assets: usize,
    pub static_files: usize,
}

impl BuildSummary {
    /// Tally the outputs by kind for the post-build report line.
    fn of(outputs: &Outputs) -> Self {
        let mut s = Self::default();
        for output in outputs.iter() {
            match output {
                Output::Doc(_) => s.pages += 1,
                Output::Asset { .. } | Output::Companion { .. } => s.assets += 1,
                Output::Static(..) | Output::Generated { .. } => s.static_files += 1,
            }
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn build_links_objects_and_rebuilds_over_them() {
        use std::os::unix::fs::MetadataExt;
        use std::path::Path;

        use crate::cache::Cache;

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir(root.join("content")).unwrap();
        // The page links the stylesheet at a fixed path, so both builds write
        // the same output file.
        std::fs::write(
            root.join("content/main.typ"),
            "#context asset.sass(\"main.scss\", output: \"main.css\").url()",
        )
        .unwrap();
        std::fs::write(root.join("content/main.scss"), "a { b: c }").unwrap();
        let ctx = crate::project::TwylaContext::new(root, None).unwrap();
        let out = root.join("public");
        let build = || {
            run(Build {
                ctx: ctx.clone(),
                output_dir: out.clone(),
                progress: false,
            })
            .unwrap()
        };
        let store = Cache::new(&ctx.root, ctx.cache_dir.clone());
        let digest = |bytes: &[u8]| crate::ledger::sha256(bytes);

        build();
        let css = std::fs::read(out.join("main.css")).unwrap();
        let object = store.object_path(&digest(&css));
        let ino = |p: &Path| std::fs::metadata(p).unwrap().ino();
        assert_eq!(ino(&out.join("main.css")), ino(&object), "hard-linked");
        // Rebuilding unchanged is a no-op for the link.
        build();
        assert_eq!(ino(&out.join("main.css")), ino(&object));

        // A changed stylesheet replaces the output by rename: writing through
        // the link would have changed the old object.
        std::fs::write(root.join("content/main.scss"), "a { b: d }").unwrap();
        build();
        let css2 = std::fs::read(out.join("main.css")).unwrap();
        assert_ne!(css2, css);
        assert_eq!(std::fs::read(&object).unwrap(), css);
        assert_eq!(
            ino(&out.join("main.css")),
            ino(&store.object_path(&digest(&css2)))
        );
        // No temporaries left in the output dir.
        let litter: Vec<_> = std::fs::read_dir(&out)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .filter(|name| name.starts_with(".tmp-"))
            .collect();
        assert!(litter.is_empty(), "{litter:?}");
    }
}
