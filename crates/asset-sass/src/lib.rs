//! `asset.sass` — compile a Sass/SCSS file to fingerprinted CSS via grass.
//!
//! grass does *all* its file I/O — the entry file, every `@use`/`@import`
//! partial, and every existence probe its import resolution makes — through
//! `RecordingFs`, which forwards to the resolver's
//! [`DepRecorder`]. So the asset's ledger deps hold every file the stylesheet
//! pulled in *and* every candidate path it tried (`_partial.scss`,
//! `partial.sass`, `partial/_index.scss`, …): editing a partial invalidates the
//! CSS, and creating a file that an import would now resolve to — or that a
//! broken `@use` was looking for — does too. Recorded whether or not the
//! compile succeeds.

use std::io;
use std::path::Path;

use ecow::{eco_format, eco_vec};
use twyla_core::asset::{AssetSource, Built, sha256};
use twyla_core::emit::Emit;
use twyla_core::ledger::DepRecorder;
use twyla_core::template::{FileRoots, is_template_vpath};
use typst_library::diag::{SourceDiagnostic, SourceResult};
use typst_library::foundations::{AutoValue, Bytes, Cast, cast};
use typst_syntax::Span;

/// Sass input syntax selection: infer it from a file extension, or specify it
/// explicitly. Inline bytes cannot use [`Auto`](Self::Auto).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Format {
    /// Infer syntax from the source file's extension.
    Auto,
    /// Use an explicit input syntax.
    Explicit(Syntax),
}

cast! {
    Format,
    self => match self {
        Self::Auto => AutoValue.into_value(),
        Self::Explicit(v) => v.into_value(),
    },
    _v: AutoValue => Self::Auto,
    v: Syntax => Self::Explicit(v),
}

impl Format {
    pub fn explicit(self) -> Option<Syntax> {
        match self {
            Self::Auto => None,
            Self::Explicit(syntax) => Some(syntax),
        }
    }
}

/// An explicitly selected Sass input syntax.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Cast, serde::Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Syntax {
    /// Indented Sass syntax (`.sass`).
    Sass,
    /// Brace-and-semicolon SCSS syntax (`.scss`).
    Scss,
}

/// Concrete specification for a Sass/SCSS asset (`asset.sass`).
#[derive(Clone, PartialEq, Eq, Hash, Debug, serde::Serialize)]
pub struct SassSpec {
    pub source: AssetSource,
    pub format: Format,
    pub minify: bool,
}

pub fn build(
    spec: &SassSpec,
    roots: FileRoots<'_>,
    span: Span,
    rec: &DepRecorder,
) -> SourceResult<Built> {
    let style = if spec.minify {
        grass::OutputStyle::Compressed
    } else {
        grass::OutputStyle::Expanded
    };
    let in_template =
        matches!(&spec.source, AssetSource::File(file) if is_template_vpath(file.vpath()));
    let fs = RecordingFs {
        rec,
        roots,
        in_template,
    };
    let options = grass::Options::default().style(style).fs(&fs);
    let sass_err =
        |e: Box<grass::Error>| eco_vec![SourceDiagnostic::error(span, eco_format!("sass: {e}"))];

    let (stem, css) = match &spec.source {
        // The entry is read by grass itself (`from_path`), through the
        // recording fs like every import. Relative imports resolve against
        // the entry's directory; it's also the load path.
        AssetSource::File(file) => {
            let path = roots.resolve_tracked(*file, rec).map_err(|err| {
                eco_vec![SourceDiagnostic::error(span, eco_format!("sass: {err}"))]
            })?;
            let stem = path.file_stem().and_then(|s| s.to_str()).map(str::to_owned);
            let detected = match path.extension().and_then(|e| e.to_str()) {
                Some("sass") => Syntax::Sass,
                _ => Syntax::Scss,
            };
            let mut options =
                options.input_syntax(to_grass_syntax(spec.format.explicit().unwrap_or(detected)));
            if let Some(parent) = path.parent() {
                options = options.load_path(parent);
            }
            (stem, grass::from_path(&path, &options).map_err(sass_err)?)
        }
        // With no filename there is no extension from which to infer syntax.
        // Imports are rooted at the project root, a stable and unsurprising
        // base for an otherwise location-free source.
        AssetSource::Bytes(bytes) => {
            let syntax = to_grass_syntax(spec.format.explicit().ok_or_else(|| {
                eco_vec![
                    SourceDiagnostic::error(span, "sass byte sources require an explicit `format`")
                        .with_hint("set `format: \"scss\"` or `format: \"sass\"`")
                ]
            })?);
            let src = std::str::from_utf8(bytes)
                .map_err(|err| {
                    eco_vec![SourceDiagnostic::error(
                        span,
                        eco_format!("sass source is not valid UTF-8: {err}")
                    )]
                })?
                .to_owned();
            let options = options.input_syntax(syntax).load_path(roots.project);
            (None, grass::from_string(src, &options).map_err(sass_err)?)
        }
    };

    let css = Bytes::new(css.into_bytes());
    Ok(Built {
        sha256: sha256(&css),
        emit: Emit::Bytes(css),
        ext: Some("css".to_string()),
        stem,
        dimensions: None,
        elem_id: None,
        output_path: None,
        companions: Vec::new(),
        preload: Vec::new(),
    })
}

fn to_grass_syntax(value: Syntax) -> grass::InputSyntax {
    match value {
        Syntax::Sass => grass::InputSyntax::Sass,
        Syntax::Scss => grass::InputSyntax::Scss,
    }
}

/// A grass [`Fs`](grass::Fs) that does every access through a
/// [`DepRecorder`]: reads (including failed ones, and the entry file) and the
/// `is_file`/`is_dir` probes of import resolution. `canonicalize` keeps
/// grass's default (the path as-is), so deps are recorded under the paths
/// grass actually touched.
#[derive(Debug)]
struct RecordingFs<'a> {
    rec: &'a DepRecorder,
    roots: FileRoots<'a>,
    in_template: bool,
}

impl RecordingFs<'_> {
    fn allowed(&self, path: &Path) -> bool {
        if self.roots.is_confined_path(path, self.in_template) {
            return true;
        }
        if self.in_template
            && self
                .roots
                .template
                .is_some_and(|root| path.starts_with(root))
            && !path
                .components()
                .any(|part| part == std::path::Component::ParentDir)
        {
            self.rec.stat(path);
        }
        false
    }
}

impl grass::Fs for RecordingFs<'_> {
    fn is_dir(&self, path: &Path) -> bool {
        if !self.allowed(path) {
            return false;
        }
        self.rec.is_dir(path)
    }

    fn is_file(&self, path: &Path) -> bool {
        if !self.allowed(path) {
            return false;
        }
        self.rec.is_file(path)
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        if !self.allowed(path) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "path escapes allowed root",
            ));
        }
        self.rec.read(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use typst_syntax::{FileId, RootedPath, VirtualPath, VirtualRoot};

    fn project(files: &[(&str, &str)]) -> (std::path::PathBuf, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("content")).unwrap();
        for (rel, contents) in files {
            let path = dir.path().join(rel);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, contents).unwrap();
        }
        let root = dir.path().canonicalize().unwrap();
        (root, dir)
    }

    fn file_id(path: &str) -> FileId {
        FileId::new(RootedPath::new(
            VirtualRoot::Project,
            VirtualPath::new(path).unwrap(),
        ))
    }

    #[test]
    fn compiles_scss_file_with_partial_and_records_deps() {
        let (root, _dir) = project(&[
            (
                "styles/main.scss",
                "@use \"colors\";\nbody { a { color: colors.$fg; } }",
            ),
            ("styles/_colors.scss", "$fg: #123456;"),
        ]);
        let rec = DepRecorder::new();
        let built = build(
            &SassSpec {
                source: AssetSource::File(file_id("styles/main.scss")),
                format: Format::Auto,
                minify: true,
            },
            FileRoots::project_only(&root),
            Span::detached(),
            &rec,
        )
        .unwrap();

        assert_eq!(built.ext.as_deref(), Some("css"));
        assert_eq!(built.stem.as_deref(), Some("main"));
        let css = String::from_utf8(built.emit.read().unwrap().to_vec()).unwrap();
        assert!(css.contains("body a{color:#123456}"), "got: {css}");

        let deps = rec.take();
        assert!(deps.iter().any(|d| d.path.ends_with("styles/main.scss")));
        assert!(deps.iter().any(|d| d.path.ends_with("styles/_colors.scss")));
    }

    #[test]
    fn auto_detects_indented_sass_and_respects_minify() {
        let (root, _dir) = project(&[("styles/site.sass", "body\n  a\n    color: red\n")]);
        let rec = DepRecorder::new();
        let expanded = build(
            &SassSpec {
                source: AssetSource::File(file_id("styles/site.sass")),
                format: Format::Auto,
                minify: false,
            },
            FileRoots::project_only(&root),
            Span::detached(),
            &rec,
        )
        .unwrap();
        let css = String::from_utf8(expanded.emit.read().unwrap().to_vec()).unwrap();
        assert!(css.contains("body a {\n  color: red;\n}"), "got: {css}");
    }

    #[test]
    fn byte_source_requires_explicit_format() {
        let (root, _dir) = project(&[]);
        let rec = DepRecorder::new();
        let err = build(
            &SassSpec {
                source: AssetSource::Bytes(Bytes::new(b"a { color: red; }".to_vec())),
                format: Format::Auto,
                minify: true,
            },
            FileRoots::project_only(&root),
            Span::detached(),
            &rec,
        )
        .unwrap_err();
        assert!(err[0].message.contains("explicit `format`"));
    }

    #[test]
    fn byte_source_compiles_with_explicit_syntax_and_root_imports() {
        let (root, _dir) = project(&[("_vars.scss", "$c: blue;")]);
        let rec = DepRecorder::new();
        let built = build(
            &SassSpec {
                source: AssetSource::Bytes(Bytes::new(
                    b"@use \"vars\";\np { color: vars.$c; }".to_vec(),
                )),
                format: Format::Explicit(Syntax::Scss),
                minify: true,
            },
            FileRoots::project_only(&root),
            Span::detached(),
            &rec,
        )
        .unwrap();
        let css = String::from_utf8(built.emit.read().unwrap().to_vec()).unwrap();
        assert!(css.contains("p{color:blue}"), "got: {css}");
        assert!(built.stem.is_none());
    }
}
