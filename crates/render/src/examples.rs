//! `twyla-examples`: validate ` ```example ` blocks and build full inline
//! multi-file example sites (`twyla-examples.project`).
//!
//! Gated like [`crate::reflect`] — installed only under `--test-examples` /
//! `TWYLA_TEST_EXAMPLES`.
//!
//! - [`compile_example`] (`show raw.where(lang: "example"): twyla-examples.compile-example`)
//!   compiles a single snippet as a throwaway one-page HTML document and fails
//!   the build if it doesn't compile, then re-emits it tagged `typ` for syntax
//!   highlighting.
//! - [`project`] (`twyla-examples.project(files, template: none, entry: "index.html")`)
//!   builds a complete mini Twyla site from an inline file map (with optional
//!   local or remote `--template`), caches it through the asset resolver/cache,
//!   emits its pages and assets under `examples/<hash>/`, and returns the
//!   iframe-ready public URL of `entry`.

// `ProjectExampleSpec` carries `Bytes`, whose `Arc` refcount reads to clippy as
// interior mutability — but its `Hash`/`Eq` are purely content-based.
#![allow(clippy::mutable_key_type)]

use std::fs;
use std::path::{Component, Path};

use comemo::Tracked;
use ecow::{EcoString, EcoVec, eco_format, eco_vec};
use sha2::{Digest, Sha256};
use typst::diag::{At, FileResult, SourceDiagnostic, SourceResult, Trace, Tracepoint};
use typst::engine::Engine;
use typst::foundations::{
    Bytes, Content, Context, Datetime, Dict, Duration, IntoValue, Module, NativeElement, Packed,
    Scope, Str, Value, func,
};
use typst::syntax::{FileId, RootedPath, Source, Span, VirtualPath, VirtualRoot};
use typst::text::{Font, FontBook, RawContent, RawElem};
use typst::utils::LazyHash;
use typst::{Library, World};
use typst_html::HtmlDocument;

use twyla_core::asset::{Built, Companion, CompanionKind, ser_bytes, sha256};
use twyla_core::emit::Emit;
use twyla_core::ledger::DepRecorder;
use twyla_core::project::TwylaContext;
use twyla_core::template::{
    TemplateSpec, parse_template_spec, resolve_confined, resolve_template,
    validate_local_template_dir,
};

use crate::asset::{AssetSpec, OutputReq, introspect_asset, resolve_or_request};
use crate::output::Output;
use crate::render::RenderWorld;
use crate::resolver::Resolver;

/// Specification for loading a standalone example project directory from disk
/// (relative to the parent project root).
#[derive(Clone, PartialEq, Eq, Hash, Debug, serde::Serialize)]
pub struct DirTreeSpec {
    pub dir: EcoString,
}

/// One virtual file inside a [`ProjectExampleSpec`].
#[derive(Clone, PartialEq, Eq, Hash, Debug, serde::Serialize)]
pub struct ProjectExampleFile {
    pub path: EcoString,
    #[serde(serialize_with = "ser_bytes")]
    pub bytes: Bytes,
}

/// Specification for a full mini Twyla site built via `twyla-examples.project`.
#[derive(Clone, PartialEq, Eq, Hash, Debug, serde::Serialize)]
pub struct ProjectExampleSpec {
    /// Sorted `(relative_path, bytes)` entries making up the virtual project.
    pub files: Vec<ProjectExampleFile>,
    /// Optional `--template` source string (local path relative to the parent
    /// project root or remote Git spec).
    pub template: Option<EcoString>,
    /// Entry output path inside the example site (no leading slash), e.g.
    /// `"index.html"`.
    pub entry: EcoString,
    /// Parent site's `base_url` (if configured), because the example's emitted
    /// links and asset URLs embed it.
    pub parent_base_url: Option<EcoString>,
    /// Deterministic bundle-relative mount prefix (`examples/<hash16>`).
    pub mount_prefix: EcoString,
}

/// Install the `twyla-examples` module into the global scope. Called from
/// [`crate::render::install_stdlib`] only under the `--test-examples` opt-in.
pub fn install(global: &mut Scope) {
    let mut scope = Scope::new();
    scope.define_func::<compile_example>();
    scope.define_func::<project>();
    scope.define_func::<dir>();
    global.define("twyla-examples", Module::new("twyla-examples", scope));
}

/// Load a standalone Twyla project directory from disk (relative to the parent
/// project root, e.g. `"../cookbook/procedural-icons"`), compile it as an
/// embedded example site under `/examples/<hash>/`, and return a dictionary:
/// `(url: str, favicon: str | none, files: dict)`.
///
/// - `url`: public URL of `entry` (default `"index.html"`).
/// - `favicon`: URL of the entry page's `<link rel="icon" href="..">`, or
///   `none` if the example defines no favicon.
/// - `files`: sorted dictionary mapping project-relative file paths to UTF-8
///   strings (or raw `bytes` for binary files).
#[func(contextual)]
pub fn dir(
    engine: &mut Engine,
    context: Tracked<Context>,
    span: Span,
    /// Path to the example project directory, relative to the parent project
    /// root (may traverse `..`, e.g. `"../cookbook/procedural-icons"`).
    path: EcoString,
    /// Optional template source passed like `--template`.
    #[named]
    #[default]
    template: Option<EcoString>,
    /// Output path inside the compiled example site to link to.
    #[named]
    #[default(EcoString::inline("index.html"))]
    entry: EcoString,
) -> SourceResult<Dict> {
    let _ = context.styles().at(span)?;

    let trimmed = path.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        return Err(eco_vec![SourceDiagnostic::error(
            span,
            eco_format!("twyla-examples.dir: invalid directory path `{path}`"),
        )]);
    }

    let entry = normalize_rel_path(entry.as_str()).map_err(|msg| {
        eco_vec![SourceDiagnostic::error(
            span,
            eco_format!("twyla-examples.dir: invalid entry path: {msg}"),
        )]
    })?;

    let tree_spec = DirTreeSpec {
        dir: EcoString::from(trimmed),
    };
    let Some(tree_asset) = introspect_asset(
        engine,
        AssetSpec::DirTree(tree_spec),
        span,
        vec![OutputReq::Read],
    ) else {
        let mut out = Dict::new();
        out.insert("url".into(), twyla_core::asset::ASSET_PENDING.into_value());
        out.insert("favicon".into(), Value::None);
        out.insert("files".into(), Dict::new().into_value());
        return Ok(out);
    };

    let tree_bytes = tree_asset.built.emit.read().map_err(|err| {
        eco_vec![SourceDiagnostic::error(
            span,
            eco_format!("twyla-examples.dir: failed to read directory bundle: {err}"),
        )]
    })?;
    let parsed = decode_dir_tree(tree_bytes.as_slice()).map_err(|err| {
        eco_vec![SourceDiagnostic::error(
            span,
            eco_format!("twyla-examples.dir: failed to decode directory bundle: {err}"),
        )]
    })?;

    let mut files_dict = Dict::new();
    for file in &parsed {
        let value = match std::str::from_utf8(file.bytes.as_slice()) {
            Ok(text) => Value::Str(Str::from(text)),
            Err(_) => Value::Bytes(file.bytes.clone()),
        };
        files_dict.insert(file.path.clone().into(), value);
    }

    let parent_base_url = read_parent_base_url(engine);
    let mount_prefix = compute_mount_prefix(&parsed, template.as_deref(), &entry);
    let spec = ProjectExampleSpec {
        files: parsed,
        template,
        entry,
        parent_base_url,
        mount_prefix,
    };

    let mut out = Dict::new();
    match introspect_asset(
        engine,
        AssetSpec::ProjectExample(spec),
        span,
        vec![OutputReq::Auto],
    ) {
        Some(asset) => {
            let entry_url = asset.url_for(&OutputReq::Auto).to_owned();
            let favicon = asset
                .built
                .emit
                .read()
                .ok()
                .and_then(|bytes| std::str::from_utf8(bytes.as_slice()).ok().map(str::to_owned))
                .and_then(|html| extract_favicon(&html, &entry_url));
            out.insert("url".into(), entry_url.into_value());
            out.insert(
                "favicon".into(),
                match favicon {
                    Some(href) => Value::Str(Str::from(href)),
                    None => Value::None,
                },
            );
        }
        None => {
            out.insert("url".into(), twyla_core::asset::ASSET_PENDING.into_value());
            out.insert("favicon".into(), Value::None);
        }
    }
    out.insert("files".into(), files_dict.into_value());
    Ok(out)
}

/// Walk a standalone example directory through [`DepRecorder`] so edits,
/// additions, and deletions invalidate the cache and trigger live reload.
pub(crate) fn build_dir_tree(
    parent_ctx: &TwylaContext,
    spec: &DirTreeSpec,
    span: Span,
    rec: &DepRecorder,
) -> SourceResult<Built> {
    let dir_path = parent_ctx.root.join(spec.dir.as_str());
    let Some(meta) = rec.metadata(&dir_path) else {
        return Err(eco_vec![SourceDiagnostic::error(
            span,
            eco_format!(
                "twyla-examples.dir: directory `{}` does not exist",
                spec.dir
            ),
        )]);
    };
    if !meta.is_dir() {
        return Err(eco_vec![SourceDiagnostic::error(
            span,
            eco_format!("twyla-examples.dir: `{}` is not a directory", spec.dir),
        )]);
    }

    let mut files = Vec::new();
    walk_example_dir(&dir_path, "", rec, &mut files, span)?;
    files.sort_by(|a, b| a.path.cmp(&b.path));

    let encoded = encode_dir_tree(&files);
    let digest = sha256(&encoded);
    Ok(Built {
        emit: Emit::Bytes(Bytes::new(encoded)),
        sha256: digest,
        ext: None,
        stem: None,
        dimensions: None,
        elem_id: None,
        output_path: None,
        companions: Vec::new(),
        preload: Vec::new(),
    })
}

fn walk_example_dir(
    dir: &Path,
    prefix: &str,
    rec: &DepRecorder,
    out: &mut Vec<ProjectExampleFile>,
    span: Span,
) -> SourceResult<()> {
    let mut names = rec.list_dir(dir).map_err(|err| {
        eco_vec![SourceDiagnostic::error(
            span,
            eco_format!(
                "twyla-examples.dir: failed to list `{}`: {err}",
                dir.display()
            ),
        )]
    })?;
    names.sort();

    for name in names {
        let Some(name_str) = name.to_str() else {
            continue;
        };
        if should_skip_entry(name_str) {
            continue;
        }
        let child = dir.join(&name);
        let rel = if prefix.is_empty() {
            EcoString::from(name_str)
        } else {
            eco_format!("{prefix}/{name_str}")
        };
        let Some(meta) = rec.metadata(&child) else {
            continue;
        };
        if meta.is_dir() {
            walk_example_dir(&child, &rel, rec, out, span)?;
        } else if meta.is_file() {
            let bytes = rec.read(&child).map_err(|err| {
                eco_vec![SourceDiagnostic::error(
                    span,
                    eco_format!(
                        "twyla-examples.dir: failed to read `{}`: {err}",
                        child.display()
                    ),
                )]
            })?;
            out.push(ProjectExampleFile {
                path: rel,
                bytes: Bytes::new(bytes),
            });
        }
    }
    Ok(())
}

fn should_skip_entry(name: &str) -> bool {
    name.starts_with('.')
        || matches!(name, "public" | "node_modules" | "target")
}

fn encode_dir_tree(files: &[ProjectExampleFile]) -> Vec<u8> {
    let mut buf = Vec::new();
    buf.extend_from_slice(&(files.len() as u32).to_le_bytes());
    for file in files {
        let p = file.path.as_bytes();
        let d = file.bytes.as_slice();
        buf.extend_from_slice(&(p.len() as u32).to_le_bytes());
        buf.extend_from_slice(p);
        buf.extend_from_slice(&(d.len() as u32).to_le_bytes());
        buf.extend_from_slice(d);
    }
    buf
}

fn decode_dir_tree(mut data: &[u8]) -> Result<Vec<ProjectExampleFile>, &'static str> {
    let read_u32 = |buf: &mut &[u8]| -> Result<usize, &'static str> {
        if buf.len() < 4 {
            return Err("unexpected EOF");
        }
        let n = u32::from_le_bytes([buf[0], buf[1], buf[2], buf[3]]) as usize;
        *buf = &buf[4..];
        Ok(n)
    };
    let count = read_u32(&mut data)?;
    let mut files = Vec::with_capacity(count);
    for _ in 0..count {
        let p_len = read_u32(&mut data)?;
        if data.len() < p_len {
            return Err("truncated path");
        }
        let path = std::str::from_utf8(&data[..p_len])
            .map_err(|_| "invalid UTF-8 path")?
            .into();
        data = &data[p_len..];
        let d_len = read_u32(&mut data)?;
        if data.len() < d_len {
            return Err("truncated file bytes");
        }
        let bytes = Bytes::new(data[..d_len].to_vec());
        data = &data[d_len..];
        files.push(ProjectExampleFile { path, bytes });
    }
    if !data.is_empty() {
        return Err("trailing bytes");
    }
    Ok(files)
}

/// Extract the first `<link rel="icon" href="..">` (or `shortcut icon`) URL
/// from a compiled example page's HTML.
fn extract_favicon(html: &str, entry_url: &str) -> Option<String> {
    let doc = twyla_html::parse_html(html);
    let raw_href = find_favicon_href(&doc)?;
    if raw_href.starts_with("http://")
        || raw_href.starts_with("https://")
        || raw_href.starts_with("data:")
        || raw_href.starts_with('/')
    {
        return Some(raw_href);
    }
    let base = match entry_url.rfind('/') {
        Some(idx) => &entry_url[..=idx],
        None => "/",
    };
    Some(format!("{base}{raw_href}"))
}

fn find_favicon_href(node: &twyla_html::Node) -> Option<String> {
    match node {
        twyla_html::Node::Document(children) => children.iter().find_map(find_favicon_href),
        twyla_html::Node::Element(el) => {
            if el.name == "link"
                && let Some(rel) = el.attrs.get("rel")
                && rel.split_whitespace().any(|tok| tok.eq_ignore_ascii_case("icon"))
                && let Some(href) = el.attrs.get("href")
                && !href.trim().is_empty()
            {
                return Some(href.trim().to_owned());
            }
            el.children.iter().find_map(find_favicon_href)
        }
        _ => None,
    }
}

/// Build an inline mini Twyla site from a dictionary mapping project-relative
/// file paths to their contents (`str`, `bytes`, or a `raw` code block), emit
/// its compiled pages and assets under `/examples/<hash>/`, and return the
/// public URL of `entry` (default `"index.html"`).
#[func(contextual)]
pub fn project(
    engine: &mut Engine,
    context: Tracked<Context>,
    span: Span,
    /// Dictionary of `"path/to/file": content` pairs (where content is a
    /// string, bytes, or a raw block).
    files: Dict,
    /// Optional template source passed like `--template` (a local directory
    /// relative to the parent project root or a remote Git spec).
    #[named]
    #[default]
    template: Option<EcoString>,
    /// Output path inside the compiled example site to link to.
    #[named]
    #[default(EcoString::inline("index.html"))]
    entry: EcoString,
) -> SourceResult<Str> {
    let _ = context.styles().at(span)?;

    let mut parsed = Vec::with_capacity(files.len());
    for (raw_path, value) in files.iter() {
        let path = normalize_rel_path(raw_path.as_str()).map_err(|msg| {
            eco_vec![SourceDiagnostic::error(
                span,
                eco_format!("twyla-examples.project: {msg}"),
            )]
        })?;
        let bytes = match value {
            Value::Str(s) => Bytes::from_string(s.as_str().to_owned()),
            Value::Bytes(b) => b.clone(),
            Value::Content(c) => {
                if let Some(raw) = c.to_packed::<RawElem>() {
                    Bytes::from_string(raw_text(&raw.text))
                } else {
                    return Err(eco_vec![SourceDiagnostic::error(
                        span,
                        eco_format!(
                            "twyla-examples.project: expected string, bytes, or raw block for `{path}`"
                        ),
                    )]);
                }
            }
            other => {
                return Err(eco_vec![SourceDiagnostic::error(
                    span,
                    eco_format!(
                        "twyla-examples.project: expected string, bytes, or raw block for `{path}`, found {}",
                        other.ty()
                    ),
                )]);
            }
        };
        parsed.push(ProjectExampleFile { path, bytes });
    }
    parsed.sort_by(|a, b| a.path.cmp(&b.path));
    for pair in parsed.windows(2) {
        if pair[0].path == pair[1].path {
            return Err(eco_vec![SourceDiagnostic::error(
                span,
                eco_format!(
                    "twyla-examples.project: duplicate file path `{}`",
                    pair[0].path
                ),
            )]);
        }
    }

    let entry = normalize_rel_path(entry.as_str()).map_err(|msg| {
        eco_vec![SourceDiagnostic::error(
            span,
            eco_format!("twyla-examples.project: invalid entry path: {msg}"),
        )]
    })?;

    let parent_base_url = read_parent_base_url(engine);
    let mount_prefix = compute_mount_prefix(&parsed, template.as_deref(), &entry);

    let spec = ProjectExampleSpec {
        files: parsed,
        template,
        entry,
        parent_base_url,
        mount_prefix,
    };

    Ok(resolve_or_request(
        engine,
        AssetSpec::ProjectExample(spec),
        span,
        OutputReq::Auto,
    ))
}

/// Build a [`ProjectExampleSpec`] by materializing its virtual files into a
/// temporary project directory and running Twyla's full site renderer on it.
pub(crate) fn build_project_example(
    parent_ctx: &TwylaContext,
    spec: &ProjectExampleSpec,
    span: Span,
    rec: &DepRecorder,
) -> SourceResult<Built> {
    let temp_dir = tempfile::tempdir().map_err(|err| {
        eco_vec![SourceDiagnostic::error(
            span,
            eco_format!("twyla-examples.project: failed to create temp dir: {err}"),
        )]
    })?;

    for file in &spec.files {
        let dest = temp_dir.path().join(file.path.as_str());
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(|err| {
                eco_vec![SourceDiagnostic::error(
                    span,
                    eco_format!(
                        "twyla-examples.project: failed to create directory for `{}`: {err}",
                        file.path
                    ),
                )]
            })?;
        }
        fs::write(&dest, file.bytes.as_slice()).map_err(|err| {
            eco_vec![SourceDiagnostic::error(
                span,
                eco_format!(
                    "twyla-examples.project: failed to write `{}`: {err}",
                    file.path
                ),
            )]
        })?;
    }

    let sub_base_url = match spec.parent_base_url.as_deref() {
        Some(base) if !base.is_empty() => {
            format!("{}/{}", base.trim_end_matches('/'), spec.mount_prefix)
        }
        _ => format!("/{}", spec.mount_prefix),
    };

    let mut sub_ctx = TwylaContext::new(temp_dir.path(), Some(sub_base_url)).map_err(|err| {
        eco_vec![SourceDiagnostic::error(
            span,
            eco_format!("twyla-examples.project: {err}"),
        )]
    })?;
    sub_ctx.package_dir = parent_ctx.package_dir.clone();

    if let Some(raw_template) = &spec.template {
        let resolved = resolve_example_template(parent_ctx, raw_template.as_str()).map_err(
            |err| {
                eco_vec![SourceDiagnostic::error(
                    span,
                    eco_format!(
                        "twyla-examples.project: failed to resolve template `{raw_template}`: {err}"
                    ),
                )]
            },
        )?;
        sub_ctx.template = Some(resolved);
    }

    let sub_world = RenderWorld::new(&sub_ctx).map_err(|err| {
        eco_vec![SourceDiagnostic::error(
            span,
            eco_format!("twyla-examples.project: {err}"),
        )]
    })?;
    let mut sub_resolver = Resolver::new(&sub_ctx);
    let sub_outputs = sub_world.compile_bundle(&mut sub_resolver);

    // Record any external dependencies (e.g. a local template directory or
    // local package) outside the ephemeral temp dir so edits invalidate the
    // cached example and trigger live reload.
    let temp_root = &sub_ctx.root;
    rec.ingest(
        sub_world
            .take_loads()
            .into_iter()
            .chain(sub_resolver.asset_deps().cloned())
            .filter(|dep| !dep.path.starts_with(temp_root)),
    );

    let sub_outputs = sub_outputs.map_err(|err| {
        eco_vec![SourceDiagnostic::error(
            span,
            eco_format!("twyla-examples.project failed to compile:\n{err}"),
        )]
    })?;

    let mut entry_bytes: Option<Vec<u8>> = None;
    let mut companions: Vec<Companion> = Vec::new();
    let mut available_docs: Vec<String> = Vec::new();

    for output in sub_outputs.iter() {
        let key = output.key();
        if matches!(output, Output::Doc(_)) {
            available_docs.push(key.to_string());
        }
        let bytes = read_output_bytes(output).map_err(|err| {
            eco_vec![SourceDiagnostic::error(
                span,
                eco_format!("twyla-examples.project: failed to read `{key}`: {err}"),
            )]
        })?;
        if key == spec.entry.as_str() {
            entry_bytes = Some(bytes);
        } else {
            let digest = sha256(&bytes);
            companions.push(Companion {
                path: format!("{}/{key}", spec.mount_prefix),
                emit: Emit::Bytes(Bytes::new(bytes)),
                sha256: digest,
                kind: CompanionKind::File,
            });
        }
    }

    let Some(entry_bytes) = entry_bytes else {
        available_docs.sort();
        return Err(eco_vec![SourceDiagnostic::error(
            span,
            eco_format!(
                "twyla-examples.project: entry `{}` was not produced (available pages: {})",
                spec.entry,
                available_docs.join(", "),
            ),
        )]);
    };

    companions.sort_by(|a, b| a.path.cmp(&b.path));
    let digest = sha256(&entry_bytes);
    let ext = Path::new(spec.entry.as_str())
        .extension()
        .map(|e| e.to_string_lossy().into_owned());

    Ok(Built {
        emit: Emit::Bytes(Bytes::new(entry_bytes)),
        sha256: digest,
        ext,
        stem: None,
        dimensions: None,
        elem_id: None,
        output_path: Some(format!("{}/{}", spec.mount_prefix, spec.entry)),
        companions,
        preload: Vec::new(),
    })
}

/// Resolve a `template:` string passed to `twyla-examples.project`:
/// - Remote Git specs (e.g. `github.com/samsartor/twyla-templates:paper`) go
///   through the standard CLI resolver and cache under `.twyla/templates/`.
/// - Local paths are confined inside `parent_ctx.root` (no `..` escape outside
///   the project root).
fn resolve_example_template(parent_ctx: &TwylaContext, raw: &str) -> Result<std::path::PathBuf, String> {
    match parse_template_spec(raw)? {
        TemplateSpec::Remote(_) => resolve_template(parent_ctx, raw, &parent_ctx.root, false),
        TemplateSpec::Local(_) => {
            let trimmed = raw.trim_start_matches('/');
            let confined = resolve_confined(&parent_ctx.root, trimmed).map_err(|_| {
                format!(
                    "local template `{raw}` must stay within the project root (or use a remote Git template spec)"
                )
            })?;
            validate_local_template_dir(&confined, raw)
        }
    }
}

fn read_output_bytes(output: &Output) -> Result<Vec<u8>, String> {
    match output {
        Output::Doc(d) => Ok(d.html.as_bytes().to_vec()),
        Output::Asset(a) => a
            .asset
            .built
            .emit
            .read()
            .map(|b| b.as_slice().to_vec())
            .map_err(|e| e.to_string()),
        Output::Companion(c) => c
            .emit
            .read()
            .map(|b| b.as_slice().to_vec())
            .map_err(|e| e.to_string()),
        Output::Static(s) => fs::read(&s.path).map_err(|e| e.to_string()),
        Output::Generated(g) => Ok(g.bytes.as_slice().to_vec()),
    }
}

fn normalize_rel_path(raw: &str) -> Result<EcoString, EcoString> {
    let trimmed = raw.trim_start_matches('/');
    if trimmed.is_empty() {
        return Err(EcoString::inline("path cannot be empty"));
    }
    if trimmed.contains('\\') || trimmed.contains('\0') {
        return Err(eco_format!("invalid path `{raw}`"));
    }
    let mut parts: EcoVec<&str> = EcoVec::new();
    for comp in Path::new(trimmed).components() {
        match comp {
            Component::Normal(seg) => {
                let s = seg
                    .to_str()
                    .ok_or_else(|| eco_format!("non-UTF-8 path `{raw}`"))?;
                parts.push(s);
            }
            _ => {
                return Err(eco_format!(
                    "path `{raw}` must be a clean relative path without `.` or `..`"
                ));
            }
        }
    }
    if parts.is_empty() {
        return Err(EcoString::inline("path cannot be empty"));
    }
    Ok(EcoString::from(parts.join("/")))
}

fn read_parent_base_url(engine: &Engine) -> Option<EcoString> {
    let sys = engine.library.global.scope().get("sys")?.read().clone();
    let sys = sys.cast::<Module>().ok()?;
    let inputs = sys.field("inputs", ()).ok()?.clone();
    let inputs = inputs.cast::<Dict>().ok()?;
    let base = inputs.get("base_url").ok()?.clone().cast::<EcoString>().ok()?;
    (!base.is_empty()).then_some(base)
}

fn compute_mount_prefix(
    files: &[ProjectExampleFile],
    template: Option<&str>,
    entry: &str,
) -> EcoString {
    let mut hasher = Sha256::new();
    hasher.update(b"twyla-project-example-v1\0");
    if let Some(tpl) = template {
        hasher.update(b"T");
        hasher.update(tpl.as_bytes());
    }
    hasher.update(b"\0E");
    hasher.update(entry.as_bytes());
    hasher.update(b"\0");
    for file in files {
        hasher.update(b"F");
        hasher.update(file.path.as_bytes());
        hasher.update(b"\0");
        hasher.update(sha256(file.bytes.as_slice()));
    }
    let digest = hasher.finalize();
    eco_format!("examples/{}", hex::encode(&digest[..8]))
}

/// Compile a `raw` example block as a throwaway one-page site, erroring (and so
/// failing the build) if it doesn't compile, and return the source re-tagged as
/// `typ` for syntax highlighting.
///
/// Wire it up with `show raw.where(lang: "example"): twyla-examples.compile-example`.
#[func]
pub fn compile_example(
    engine: &mut Engine,
    /// The `raw` block to compile and re-display. Passed whole (not just its
    /// text) so diagnostics can point into the example.
    raw: Packed<RawElem>,
) -> SourceResult<Content> {
    let code = raw_text(&raw.text);

    // A throwaway page under `content/` (so output derivation is happy); the
    // compiled document is discarded — only the pass/fail matters. The id is
    // *stable* (not `FileId::unique`) so the nested compile stays deterministic
    // for comemo; distinct examples differ by source content, not id.
    let id = FileId::new(RootedPath::new(
        VirtualRoot::Project,
        VirtualPath::new("content/__twyla_example__.typ").unwrap(),
    ));
    let world = SnippetWorld::new(engine.world, id, Source::new(id, code.clone()));

    let warned = typst::compile::<HtmlDocument>(&world);
    for warning in warned.warnings {
        engine.sink.warn(warning);
    }
    warned
        .output
        .trace(engine.world, || Tracepoint::Call(None), raw.span())?;

    Ok(RawElem::new(RawContent::Text(code.into()))
        .with_lang(Some(EcoString::inline("typ")))
        .with_block(true)
        .pack())
}

/// Reconstruct a raw block's source text.
fn raw_text(content: &RawContent) -> String {
    match content {
        RawContent::Text(s) => s.to_string(),
        RawContent::Lines(lines) => lines
            .iter()
            .map(|(line, _)| line.as_str())
            .collect::<Vec<_>>()
            .join("\n"),
    }
}

/// A [`World`] serving a single in-memory snippet as `main`. Owns a clone of the
/// build's library + font book (those return references, so can't be borrowed
/// across the `Tracked` boundary) and delegates everything else — files,
/// fonts, `today` — to the live world, so the snippet sees the real project.
struct SnippetWorld<'a> {
    world: Tracked<'a, dyn World + 'a>,
    library: LazyHash<Library>,
    book: LazyHash<FontBook>,
    id: FileId,
    source: Source,
}

impl<'a> SnippetWorld<'a> {
    fn new(world: Tracked<'a, dyn World + 'a>, id: FileId, source: Source) -> Self {
        Self {
            library: world.library().clone(),
            book: world.book().clone(),
            world,
            id,
            source,
        }
    }
}

impl World for SnippetWorld<'_> {
    fn library(&self) -> &LazyHash<Library> {
        &self.library
    }
    fn book(&self) -> &LazyHash<FontBook> {
        &self.book
    }
    fn main(&self) -> FileId {
        self.id
    }
    fn source(&self, id: FileId) -> FileResult<Source> {
        if id == self.id {
            Ok(self.source.clone())
        } else {
            self.world.source(id)
        }
    }
    fn file(&self, id: FileId) -> FileResult<Bytes> {
        if id == self.id {
            Ok(Bytes::new(self.source.text().as_bytes().to_vec()))
        } else {
            self.world.file(id)
        }
    }
    fn font(&self, index: usize) -> Option<Font> {
        self.world.font(index)
    }
    fn today(&self, offset: Option<Duration>) -> Option<Datetime> {
        self.world.today(offset)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::render_site;

    #[test]
    fn project_example_builds_multifile_site_with_template_sass_and_js() {
        let dir = tempfile::tempdir().unwrap();
        let content = dir.path().join("content");
        fs::create_dir_all(&content).unwrap();

        fs::write(
            content.join("main.typ"),
            r#"
#let files = (
  "content/main.typ": ```typ
  #asset.js("app.ts")
  #context for d in documents() {
    if d.kind == "post" [
      #html.div(class: "card", html.a(href: d.url, d.title))
    ]
  }
  ```,
  "content/hello.typ": ```typ
  #set document(title: "Hello", kind: "post")
  Hello world.
  ```,
  "content/app.ts": ```ts
  const answer: number = 42;
  console.log(answer);
  ```,
  "templates/lib.typ": ```typ
  #let template(body) = [
    #asset.sass("/sass/site.sass")
    #body
  ]
  ```,
  "sass/site.sass": ```sass
  .card
    color: teal
  ```,
)

#context html.iframe(src: twyla-examples.project(files))
"#,
        )
        .unwrap();

        let mut ctx =
            TwylaContext::new(dir.path(), Some("https://example.com".to_string())).unwrap();
        ctx.test_examples = true;

        let outputs = render_site(&ctx).expect("outer site with project example should build");
        let main_html = outputs
            .docs()
            .find(|d| d.output_path == "index.html")
            .expect("index.html")
            .html
            .clone();

        // Outer page embeds an iframe pointing at https://example.com/examples/<hash>/.
        let prefix = "https://example.com/examples/";
        let start = main_html
            .find(prefix)
            .expect("iframe src should contain examples URL");
        let rest = &main_html[start + prefix.len()..];
        let hash = rest.split('/').next().unwrap();
        assert_eq!(hash.len(), 16, "expected 16-char hex hash, got {hash:?}");

        // Entry HTML, subpage HTML, compiled CSS, and bundled JS companion all exist.
        let entry_key = format!("examples/{hash}/index.html");
        let subpage_key = format!("examples/{hash}/hello/index.html");
        let entry_out = outputs
            .get(&entry_key)
            .expect("example entry output must be emitted");
        assert!(
            outputs.get(&subpage_key).is_some(),
            "example subpage companion must be emitted"
        );
        assert!(
            outputs
                .iter()
                .any(|o| o.key().starts_with(&format!("examples/{hash}/assets/app-"))
                    && o.key().ends_with(".js")),
            "example JS bundle companion must be emitted"
        );

        let entry_html = String::from_utf8(read_output_bytes(entry_out).unwrap()).unwrap();
        assert!(
            entry_html.contains("color:teal"),
            "compiled Sass should appear in example HTML: {entry_html}"
        );
        assert!(
            entry_html.contains(&format!("https://example.com/examples/{hash}/hello/")),
            "subpage link should carry the mounted base_url: {entry_html}"
        );
        assert!(
            entry_html.contains(&format!("https://example.com/examples/{hash}/assets/app-")),
            "JS script src should carry the mounted base_url: {entry_html}"
        );
    }

    #[test]
    fn dir_example_loads_sibling_directory_and_extracts_favicon() {
        let workspace = tempfile::tempdir().unwrap();
        let doc_root = workspace.path().join("doc");
        let cookbook_ex = workspace.path().join("cookbook").join("demo");
        fs::create_dir_all(doc_root.join("content")).unwrap();
        fs::create_dir_all(cookbook_ex.join("content")).unwrap();
        fs::create_dir_all(cookbook_ex.join("templates")).unwrap();
        fs::create_dir_all(cookbook_ex.join("public")).unwrap();
        fs::write(cookbook_ex.join("public/stale.html"), "ignored").unwrap();

        fs::write(
            cookbook_ex.join("templates/lib.typ"),
            r#"
#let template(body) = html.html({
  html.head({
    context html.link(
      rel: "icon",
      type: "image/svg+xml",
      href: asset.typst([
        #set page(width: 16pt, height: 16pt, margin: 0pt, fill: teal)
      ], format: "svg", output: "/favicon.svg").url(),
    )
  })
  html.body(body)
})
"#,
        )
        .unwrap();
        fs::write(
            cookbook_ex.join("content/main.typ"),
            "= Demo\n\nHello from cookbook.",
        )
        .unwrap();

        fs::write(
            doc_root.join("content/main.typ"),
            r#"
#context {
  let ex = twyla-examples.dir("../cookbook/demo")
  html.elem(
    "div",
    attrs: (
      "data-url": ex.url,
      "data-favicon": if ex.favicon != none { ex.favicon } else { "" },
      "data-files": ex.files.keys().join(","),
    ),
    [],
  )
}
"#,
        )
        .unwrap();

        let mut ctx =
            TwylaContext::new(&doc_root, Some("https://twyla.dev".to_string())).unwrap();
        ctx.test_examples = true;

        let outputs = render_site(&ctx).expect("outer site with dir example should build");
        let main_html = outputs
            .docs()
            .find(|d| d.output_path == "index.html")
            .expect("index.html")
            .html
            .clone();

        assert!(
            main_html.contains("data-files=\"content/main.typ,templates/lib.typ\""),
            "should expose source files and skip public/: {main_html}"
        );
        assert!(
            main_html.contains("data-favicon=\"https://twyla.dev/examples/")
                && main_html.contains("/favicon.svg\""),
            "should extract mounted favicon URL: {main_html}"
        );
        assert!(
            outputs
                .iter()
                .any(|o| o.key().starts_with("examples/") && o.key().ends_with("/favicon.svg")),
            "favicon companion should be emitted"
        );
    }
}
