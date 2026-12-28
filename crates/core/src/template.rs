//! Template directory resolution, virtual-path confinement, and remote Git
//! template fetching/caching.
//!
//! A Twyla template is a directory containing `lib.typ`. It comes from one of
//! three sources:
//!
//! - **Implicit**: `<project_root>/templates` when `<project_root>/templates/lib.typ`
//!   exists (absent means an empty `template` module and no page wrapping).
//! - **Explicit local**: `--template <path>`, resolved relative to the caller's
//!   current working directory (or absolute). Missing directory or `lib.typ` is
//!   an error.
//! - **Explicit remote**: `--template <remote>[#<ref>][:<subdir>]`, shallowly
//!   checked out under `<project_root>/.twyla/templates/<remote-key>/<commit>` via
//!   the system `git` binary. Reused offline while the requested ref matches;
//!   re-fetched on `--update-template` or when the requested ref changes.
//!
//! External templates (any explicit `--template`) are exposed to Typst under
//! the internal project virtual prefix [`TEMPLATE_VIRTUAL_PREFIX`] so that:
//! - relative imports and assets inside the template resolve within the
//!   template directory (confined against `..` and escaping symlinks),
//! - absolute `/...` paths (including `/templates/...`) continue to resolve
//!   against the project root without shadowing project `/templates/` imports.

use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use typst_library::diag::{FileError, FileResult};
use typst_syntax::{FileId, RootedPath, VirtualPath, VirtualRoot};
use url::Url;

use crate::emit::{create_new, replace_via_temp, run_name};
use crate::project::TwylaContext;

/// Internal project-root virtual prefix under which files from an explicit
/// `--template` directory are addressed.
pub const TEMPLATE_VIRTUAL_PREFIX: &str = "__twyla_template__";

/// Virtual path of an explicit template's entry point.
pub const TEMPLATE_ENTRY_VPATH: &str = "__twyla_template__/lib.typ";

/// Project-root and optional external-template root used to map Typst
/// `VirtualRoot::Project` paths onto the filesystem.
#[derive(Debug, Clone, Copy)]
pub struct FileRoots<'a> {
    pub project: &'a Path,
    pub template: Option<&'a Path>,
}

impl<'a> FileRoots<'a> {
    pub fn new(project: &'a Path, template: Option<&'a Path>) -> Self {
        Self { project, template }
    }

    pub fn project_only(project: &'a Path) -> Self {
        Self {
            project,
            template: None,
        }
    }

    /// Resolve a `VirtualPath` under `VirtualRoot::Project` to its on-disk
    /// path. When an external template is active and `vpath` lives under
    /// [`TEMPLATE_VIRTUAL_PREFIX`], resolve it inside the template directory
    /// with symlink/traversal confinement; otherwise resolve against the
    /// project root.
    pub fn resolve_vpath(&self, vpath: &VirtualPath) -> FileResult<PathBuf> {
        let rel = vpath.get_without_slash();
        if let Some(template_root) = self.template
            && let Some(sub) = strip_template_prefix(rel)
        {
            return resolve_confined(template_root, sub);
        }
        Ok(self.project.join(rel))
    }

    /// Resolve a project [`FileId`] to its on-disk path. Package `FileId`s are
    /// not handled here and return [`FileError::AccessDenied`].
    pub fn resolve_file_id(&self, id: FileId) -> FileResult<PathBuf> {
        match id.root() {
            VirtualRoot::Project => self.resolve_vpath(id.vpath()),
            VirtualRoot::Package(_) => Err(FileError::AccessDenied),
        }
    }

    /// Keep failed template imports watchable without reading a denied target.
    pub fn resolve_tracked(
        &self,
        id: FileId,
        rec: &crate::ledger::DepRecorder,
    ) -> FileResult<PathBuf> {
        self.resolve_file_id(id).inspect_err(|_| {
            if let Some(root) = self.template
                && let Some(rel) = strip_template_prefix(id.vpath().get_without_slash())
            {
                let mut path = root.to_owned();
                for component in Path::new(rel).components() {
                    path.push(component);
                    rec.stat(&path);
                    if path.is_symlink() {
                        break;
                    }
                }
            }
        })
    }

    /// Whether `path` (normalized lexically and, if it exists, canonically)
    /// stays inside `self.template` (when it falls lexically inside it) or
    /// `self.project`. Used to confine external asset compilers such as Sass.
    pub fn is_confined_path(&self, path: &Path, in_template: bool) -> bool {
        let root = if in_template {
            match self.template {
                Some(t) => t,
                None => return false,
            }
        } else {
            self.project
        };
        let norm = normalize_lexical(path);
        if !norm.starts_with(root) {
            return false;
        }
        check_symlinks_within(root, &norm).is_ok()
    }
}

/// If `rel` (a leading-slash-free virtual path) is inside
/// [`TEMPLATE_VIRTUAL_PREFIX`], return the template-relative path.
pub fn strip_template_prefix(rel: &str) -> Option<&str> {
    if rel == TEMPLATE_VIRTUAL_PREFIX {
        Some("")
    } else {
        rel.strip_prefix(TEMPLATE_VIRTUAL_PREFIX)
            .and_then(|rest| rest.strip_prefix('/'))
    }
}

/// Whether a [`VirtualPath`] points into [`TEMPLATE_VIRTUAL_PREFIX`].
pub fn is_template_vpath(vpath: &VirtualPath) -> bool {
    strip_template_prefix(vpath.get_without_slash()).is_some()
}

/// Canonical `FileId` for an explicit external template's `lib.typ`.
pub fn external_template_entry_id() -> FileId {
    FileId::new(RootedPath::new(
        VirtualRoot::Project,
        VirtualPath::new(TEMPLATE_ENTRY_VPATH).expect("valid static vpath"),
    ))
}

/// Canonical `FileId` for the implicit project `templates/lib.typ`.
pub fn implicit_template_entry_id() -> FileId {
    FileId::new(RootedPath::new(
        VirtualRoot::Project,
        VirtualPath::new("templates/lib.typ").expect("valid static vpath"),
    ))
}

/// Resolve `sub` inside `root` (which must be canonicalized), rejecting any
/// `..` traversal or symlink escape outside `root`.
pub fn resolve_confined(root: &Path, sub: &str) -> FileResult<PathBuf> {
    let mut rel = PathBuf::new();
    for component in Path::new(sub).components() {
        match component {
            Component::Normal(part) => rel.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(FileError::AccessDenied);
            }
        }
    }
    let candidate = root.join(&rel);
    check_symlinks_within(root, &candidate)?;
    Ok(candidate)
}

/// Ensure neither `candidate` nor any existing ancestor inside `root` is a
/// symlink resolving outside `root`. Non-existent trailing components are
/// allowed (so callers can report `NotFound` and watch the missing path).
fn check_symlinks_within(root: &Path, candidate: &Path) -> FileResult<()> {
    let root_canon = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let Ok(rel) = candidate.strip_prefix(root) else {
        return Err(FileError::AccessDenied);
    };
    let mut cur = root.to_path_buf();
    for comp in rel.components() {
        cur.push(comp);
        match fs::symlink_metadata(&cur) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    match fs::canonicalize(&cur) {
                        Ok(target) if target.starts_with(&root_canon) => {}
                        // Escaping or dangling symlink.
                        Ok(_) => return Err(FileError::AccessDenied),
                        Err(_) => {
                            // A dangling symlink whose link target points
                            // outside `root` is refused; an internal dangling
                            // symlink falls through to ordinary NotFound.
                            if let Ok(link) = fs::read_link(&cur) {
                                let resolved = if link.is_absolute() {
                                    normalize_lexical(&link)
                                } else {
                                    normalize_lexical(&cur.parent().unwrap_or(root).join(&link))
                                };
                                if !resolved.starts_with(root) && !resolved.starts_with(&root_canon)
                                {
                                    return Err(FileError::AccessDenied);
                                }
                            } else {
                                return Err(FileError::AccessDenied);
                            }
                        }
                    }
                }
            }
            Err(_) => {
                // Component does not exist yet; remaining components cannot
                // exist either.
                break;
            }
        }
    }
    // Final canonical check when `candidate` itself exists.
    if let Ok(real) = fs::canonicalize(candidate)
        && !real.starts_with(&root_canon)
    {
        return Err(FileError::AccessDenied);
    }
    Ok(())
}

fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Parsing `--template <source>`
// ---------------------------------------------------------------------------

/// Parsed `--template <source>` value: either a local filesystem path or a
/// validated remote Git specification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TemplateSpec {
    Local(PathBuf),
    Remote(RemoteTemplateSpec),
}

/// Validated remote Git template specification (`remote[#ref][:subdir]`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteTemplateSpec {
    /// URL passed to `git fetch` (never contains embedded credentials).
    pub fetch_url: String,
    /// Normalized remote identity used to derive the `.twyla/templates/<key>`
    /// directory name. Excludes `#ref` and `:subdir`.
    pub remote_key: String,
    /// Optional requested Git ref (branch, tag, or commit hash). `None` means
    /// the remote's default branch (`HEAD`).
    pub requested_ref: Option<String>,
    /// Optional safe relative subdirectory inside the repository.
    pub subdir: Option<String>,
}

/// Parse `--template <raw>` into a [`TemplateSpec`].
///
/// Recognized remote forms:
/// - `https://...` (with or without `.git`)
/// - `ssh://...`
/// - `git@host:path`
/// - `github.com/owner/repo` (expanded to `https://github.com/owner/repo.git`)
/// - `github:owner/repo` (expanded to `https://github.com/owner/repo.git`)
///
/// Any of the above may carry an optional `#ref`, `#:subdir`, or `#ref:subdir`
/// suffix. GitHub shorthand also accepts `:subdir` without a ref.
/// Disallowed URL protocols (`http://`, `git://`, `file://`, `ext::`,
/// etc.) and embedded credentials are rejected. Ordinary filesystem paths
/// remain [`TemplateSpec::Local`].
pub fn parse_template_spec(raw: &str) -> Result<TemplateSpec, String> {
    if raw.is_empty() {
        return Err("template source cannot be empty".to_string());
    }

    // Explicit filesystem path prefixes are always local, even if a directory
    // name happens to look unusual.
    if is_explicit_local_path(raw) {
        return Ok(TemplateSpec::Local(PathBuf::from(raw)));
    }

    // Check for remote forms (split optional `#ref[:subdir]` first only when
    // the prefix is a remote or disallowed protocol).
    let (remote_part, fragment) = match raw.split_once('#') {
        Some((before, after)) => (before, Some(after)),
        // Only GitHub shorthand has an unambiguous colon after the owner.
        // Leave URL ports, scp-style paths and local filenames untouched.
        None if raw.starts_with("github.com/") || raw.starts_with("github:") => {
            match raw
                .split_once('/')
                .and_then(|(_, repo)| repo.split_once(':'))
            {
                Some((_, subdir)) => {
                    let (remote, suffix) = raw.split_at(raw.len() - subdir.len() - 1);
                    (remote, Some(suffix))
                }
                None => (raw, None),
            }
        }
        None => (raw, None),
    };

    if let Some((fetch_url, canonical_id)) = classify_remote(remote_part)? {
        let (requested_ref, subdir) = match fragment {
            Some(frag) => parse_fragment(frag)?,
            None => (None, None),
        };
        let remote_key = derive_remote_key(&canonical_id);
        return Ok(TemplateSpec::Remote(RemoteTemplateSpec {
            fetch_url,
            remote_key,
            requested_ref,
            subdir,
        }));
    }

    // Ordinary path (relative to caller's cwd).
    Ok(TemplateSpec::Local(PathBuf::from(raw)))
}

fn is_explicit_local_path(raw: &str) -> bool {
    raw == "."
        || raw == ".."
        || raw.starts_with('/')
        || raw.starts_with("./")
        || raw.starts_with("../")
        || raw.starts_with("~/")
        || raw.starts_with('\\')
        || raw.starts_with(".\\")
        || raw.starts_with("..\\")
        || is_windows_drive_path(raw)
}

fn is_windows_drive_path(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
}

/// Classify `remote_part`:
/// - `Ok(Some((fetch_url, canonical_id)))`: valid supported Git remote.
/// - `Ok(None)`: ordinary local path.
/// - `Err(msg)`: recognized remote / disallowed protocol that failed validation.
fn classify_remote(remote_part: &str) -> Result<Option<(String, String)>, String> {
    if remote_part.starts_with("https://") {
        let (fetch_url, canonical) = validate_url_remote(remote_part, false)?;
        return Ok(Some((fetch_url, canonical)));
    }
    if remote_part.starts_with("ssh://") {
        let (fetch_url, canonical) = validate_url_remote(remote_part, true)?;
        return Ok(Some((fetch_url, canonical)));
    }
    if let Some(rest) = remote_part.strip_prefix("github:") {
        let (owner, repo) = parse_github_owner_repo(rest, remote_part)?;
        let fetch_url = format!("https://github.com/{owner}/{repo}.git");
        let canonical = format!("https://github.com/{owner}/{repo}");
        return Ok(Some((fetch_url, canonical)));
    }
    if let Some(rest) = remote_part.strip_prefix("github.com/") {
        let (owner, repo) = parse_github_owner_repo(rest, remote_part)?;
        let fetch_url = format!("https://github.com/{owner}/{repo}.git");
        let canonical = format!("https://github.com/{owner}/{repo}");
        return Ok(Some((fetch_url, canonical)));
    }
    if let Some(rest) = remote_part.strip_prefix("git@") {
        let (fetch_url, canonical) = validate_scp_remote(rest, remote_part)?;
        return Ok(Some((fetch_url, canonical)));
    }

    // Explicitly reject disallowed / unsafe remote URL protocols rather than
    // silently treating them as local paths.
    if let Some(scheme) = disallowed_remote_scheme(remote_part) {
        return Err(format!(
            "unsupported template remote protocol `{scheme}` in `{remote_part}` — \
             supported remotes are `https://`, `ssh://`, `git@host:path`, \
             `github.com/owner/repo`, and `github:owner/repo` (or pass a local directory)"
        ));
    }

    Ok(None)
}

fn disallowed_remote_scheme(s: &str) -> Option<&str> {
    if s.starts_with("ext::") {
        return Some("ext::");
    }
    if s.starts_with("fd::") {
        return Some("fd::");
    }
    if let Some((scheme, _)) = s.split_once("://")
        && !scheme.is_empty()
        && scheme
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    {
        return Some(scheme);
    }
    None
}

fn validate_url_remote(raw: &str, allow_username: bool) -> Result<(String, String), String> {
    if raw.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(format!(
            "template remote URL `{raw}` contains whitespace or control characters"
        ));
    }
    let parsed =
        Url::parse(raw).map_err(|e| format!("invalid template remote URL `{raw}`: {e}"))?;
    if parsed.password().is_some() {
        return Err(
            "do not embed credentials in `--template` URLs; configure a git credential helper or use SSH"
                .to_string(),
        );
    }
    if !allow_username && !parsed.username().is_empty() {
        return Err(
            "do not embed credentials or userinfo in HTTPS `--template` URLs; configure a git credential helper or use SSH"
                .to_string(),
        );
    }
    if allow_username
        && !parsed.username().is_empty()
        && (parsed.username().starts_with('-')
            || parsed
                .username()
                .chars()
                .any(|c| c.is_whitespace() || c.is_control()))
    {
        return Err("invalid username in SSH template remote URL".to_string());
    }
    let host = parsed
        .host_str()
        .filter(|h| !h.is_empty())
        .ok_or_else(|| format!("template remote URL `{raw}` is missing a host"))?;
    if host.starts_with('-') {
        return Err(format!("invalid host `{host}` in template remote URL"));
    }
    if parsed.query().is_some() {
        return Err(format!(
            "template remote URL `{raw}` must not contain a query string"
        ));
    }
    let path = parsed.path().trim_end_matches('/');
    if path.is_empty() {
        return Err(format!(
            "template remote URL `{raw}` is missing a repository path"
        ));
    }
    if path.split('/').any(|seg| seg == "..") {
        return Err(format!(
            "template remote URL `{raw}` must not contain `..` path segments"
        ));
    }

    // Keep the user's URL (without trailing slash) for `git fetch`, and strip
    // an optional `.git` suffix only for the cache key identity so
    // `https://github.com/a/b` and `https://github.com/a/b.git` share a cache.
    let fetch_url = raw.trim_end_matches('/').to_string();
    let canonical_path = path.strip_suffix(".git").unwrap_or(path);
    let mut canonical = format!("{}://", parsed.scheme());
    if !parsed.username().is_empty() {
        canonical.push_str(parsed.username());
        canonical.push('@');
    }
    canonical.push_str(&host.to_ascii_lowercase());
    if let Some(port) = parsed.port() {
        canonical.push(':');
        canonical.push_str(&port.to_string());
    }
    canonical.push_str(canonical_path);
    Ok((fetch_url, canonical))
}

fn validate_scp_remote(rest: &str, raw: &str) -> Result<(String, String), String> {
    if raw.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(format!(
            "template remote `{raw}` contains whitespace or control characters"
        ));
    }
    let (host, path) = rest.split_once(':').ok_or_else(|| {
        format!("invalid SSH template remote `{raw}` — expected `git@host:owner/repo`")
    })?;
    if host.is_empty()
        || !host
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric())
        || !host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
    {
        return Err(format!(
            "invalid SSH host `{host}` in template remote `{raw}`"
        ));
    }
    let path = path.trim_end_matches('/');
    if path.is_empty() || path.starts_with('-') {
        return Err(format!(
            "invalid repository path in SSH template remote `{raw}`"
        ));
    }
    if path.split('/').any(|seg| seg == "..") {
        return Err(format!(
            "template remote `{raw}` must not contain `..` path segments"
        ));
    }
    let fetch_url = format!("git@{host}:{path}");
    let canonical_path = path.strip_suffix(".git").unwrap_or(path);
    let canonical = format!("git@{}:{canonical_path}", host.to_ascii_lowercase());
    Ok((fetch_url, canonical))
}

fn parse_github_owner_repo(rest: &str, raw: &str) -> Result<(String, String), String> {
    let rest = rest.trim_end_matches('/');
    let mut parts = rest.split('/');
    let owner = parts.next().unwrap_or("");
    let repo_raw = parts.next().unwrap_or("");
    if parts.next().is_some() || owner.is_empty() || repo_raw.is_empty() {
        return Err(format!(
            "invalid GitHub template shorthand `{raw}` — expected `owner/repo` \
             (use `#ref:subdir` for a branch/tag or subdirectory)"
        ));
    }
    let repo = repo_raw.strip_suffix(".git").unwrap_or(repo_raw);
    let valid_ident = |s: &str| {
        !s.is_empty()
            && s != "."
            && s != ".."
            && !s.starts_with('-')
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    if !valid_ident(owner) || !valid_ident(repo) {
        return Err(format!(
            "invalid GitHub owner or repository name in `{raw}`"
        ));
    }
    Ok((owner.to_string(), repo.to_string()))
}

/// Parse the `#...` fragment of a remote template spec:
/// - `ref` -> `(Some(ref), None)`
/// - `:subdir` -> `(None, Some(subdir))`
/// - `ref:subdir` -> `(Some(ref), Some(subdir))`
fn parse_fragment(frag: &str) -> Result<(Option<String>, Option<String>), String> {
    if frag.is_empty() {
        return Err(
            "empty `#` fragment in `--template` — omit `#` or pass `#ref`, `#:subdir`, or `#ref:subdir`"
                .to_string(),
        );
    }
    let (ref_part, subdir_part) = match frag.split_once(':') {
        Some((r, s)) => (r, Some(s)),
        None => (frag, None),
    };

    let requested_ref = if ref_part.is_empty() {
        None
    } else {
        validate_git_ref(ref_part)?;
        Some(ref_part.to_string())
    };
    let subdir = match subdir_part {
        Some(s) => Some(validate_subdir(s)?),
        None => None,
    };
    if requested_ref.is_none() && subdir.is_none() {
        return Err(
            "empty `#` fragment in `--template` — pass `#ref`, `#:subdir`, or `#ref:subdir`"
                .to_string(),
        );
    }
    Ok((requested_ref, subdir))
}

/// Validate a Git branch, tag, or commit hash for safe use as a `git fetch`
/// ref argument (mirrors `git-check-ref-format`, plus rejects leading `-`/`+`
/// and `:` so it can never be parsed as an option or `src:dst` refspec).
fn validate_git_ref(r: &str) -> Result<(), String> {
    if r.is_empty() {
        return Err("template Git ref cannot be empty".to_string());
    }
    if r.starts_with('-') || r.starts_with('+') {
        return Err(format!("invalid template Git ref `{r}`"));
    }
    if r.starts_with('/')
        || r.ends_with('/')
        || r.starts_with('.')
        || r.ends_with('.')
        || r.contains("//")
        || r.contains("..")
        || r.contains("@{")
        || r == "@"
        || r == "FETCH_HEAD"
    {
        return Err(format!("invalid template Git ref `{r}`"));
    }
    for seg in r.split('/') {
        if seg.is_empty() || seg.starts_with('.') || seg.ends_with('.') || seg.ends_with(".lock") {
            return Err(format!("invalid template Git ref `{r}`"));
        }
    }
    if r.chars().any(|c| {
        c.is_whitespace()
            || c.is_control()
            || matches!(c, '~' | '^' | ':' | '?' | '*' | '[' | '\\' | '#')
    }) {
        return Err(format!("invalid template Git ref `{r}`"));
    }
    Ok(())
}

/// Validate a relative repository subdirectory (`:subdir`). Rejects absolute
/// paths, `..`, `.`, backslashes, drive prefixes, colons, empty segments, and
/// control characters.
fn validate_subdir(raw: &str) -> Result<String, String> {
    if raw.is_empty() {
        return Err("template subdirectory after `:` cannot be empty".to_string());
    }
    if raw.starts_with('/') || raw.ends_with('/') {
        return Err(format!(
            "template subdirectory `{raw}` must be a relative path without leading or trailing `/`"
        ));
    }
    if raw
        .chars()
        .any(|c| c == '\\' || c == ':' || c == '\0' || c.is_control() || c == '#')
    {
        return Err(format!("invalid template subdirectory `{raw}`"));
    }
    let mut parts = Vec::new();
    for seg in raw.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return Err(format!(
                "template subdirectory `{raw}` must be a safe relative path (no `.`, `..`, or empty segments)"
            ));
        }
        parts.push(seg);
    }
    Ok(parts.join("/"))
}

/// Stable, filesystem-safe directory key derived from the canonical remote
/// identity (excluding `#ref` and `:subdir`).
fn derive_remote_key(canonical_id: &str) -> String {
    let digest = Sha256::digest(canonical_id.as_bytes());
    let short_hash = hex::encode(&digest[..8]);
    let tail = canonical_id.rsplit(['/', ':']).next().unwrap_or("template");
    let slug: String = tail
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .take(32)
        .collect();
    let slug = slug.trim_matches('-');
    if slug.is_empty() {
        short_hash
    } else {
        format!("{slug}-{short_hash}")
    }
}

// ---------------------------------------------------------------------------
// Resolution & Git checkout management
// ---------------------------------------------------------------------------

/// Persisted checkout state alongside `.twyla/templates/<key>/<commit>/`.
/// Tracks `requested_ref` explicitly even though the checkout itself is always
/// detached at `FETCH_HEAD`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct CheckoutState {
    version: u32,
    remote: String,
    requested_ref: Option<String>,
    resolved_commit: String,
}

const STATE_VERSION: u32 = 1;

/// Resolve an explicit `--template <raw>` string into a canonicalized local
/// directory containing `lib.typ`.
///
/// - Local paths are resolved relative to `caller_cwd` (or used as-is if
///   absolute).
/// - Remote specs are shallowly fetched/cached under
///   `<ctx.root>/.twyla/templates/<remote-key>/<commit>` and reused offline when
///   `!update` and `requested_ref` matches the cached state.
pub fn resolve_template(
    ctx: &TwylaContext,
    raw: &str,
    caller_cwd: &Path,
    update: bool,
) -> Result<PathBuf, String> {
    match parse_template_spec(raw)? {
        TemplateSpec::Local(path) => {
            let full = if path.is_absolute() {
                path
            } else {
                caller_cwd.join(&path)
            };
            validate_local_template_dir(&full, raw)
        }
        TemplateSpec::Remote(remote) => resolve_remote_template(ctx, &remote, update),
    }
}

/// Validate an explicit local template directory: must exist, be a directory,
/// and contain a `lib.typ` file confined inside it. Returns the canonicalized
/// directory path.
pub fn validate_local_template_dir(dir: &Path, label: &str) -> Result<PathBuf, String> {
    let meta = fs::metadata(dir).map_err(|_| {
        format!(
            "template directory `{label}` ({}) does not exist",
            dir.display()
        )
    })?;
    if !meta.is_dir() {
        return Err(format!(
            "template `{label}` ({}) is not a directory",
            dir.display()
        ));
    }
    let canonical = dir.canonicalize().map_err(|e| {
        format!(
            "cannot canonicalize template directory `{label}` ({}): {e}",
            dir.display()
        )
    })?;
    validate_template_entry(&canonical, label)?;
    Ok(canonical)
}

fn validate_template_entry(canonical_dir: &Path, label: &str) -> Result<(), String> {
    let entry = resolve_confined(canonical_dir, "lib.typ").map_err(|_| {
        format!("template `{label}` has an unsafe `lib.typ` (escapes the template directory)")
    })?;
    match fs::metadata(&entry) {
        Ok(meta) if meta.is_file() => Ok(()),
        Ok(_) => Err(format!(
            "template `{label}` has a `lib.typ` that is not a file ({})",
            entry.display()
        )),
        Err(_) => Err(format!(
            "template `{label}` is missing `lib.typ` ({})",
            entry.display()
        )),
    }
}

fn resolve_remote_template(
    ctx: &TwylaContext,
    spec: &RemoteTemplateSpec,
    update: bool,
) -> Result<PathBuf, String> {
    let templates_root = ctx.templates_cache_dir();
    ensure_twyla_templates_dir(&templates_root)?;

    let slot_dir = templates_root.join(&spec.remote_key);
    fs::create_dir_all(&slot_dir)
        .map_err(|e| format!("cannot create template cache {}: {e}", slot_dir.display()))?;

    // Serialize concurrent fetches for the same remote slot.
    let lock_path = slot_dir.join("fetch.lock");
    let lock_file = fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(&lock_path)
        .map_err(|e| format!("cannot open template lock {}: {e}", lock_path.display()))?;
    lock_file
        .lock()
        .map_err(|e| format!("cannot lock template cache {}: {e}", lock_path.display()))?;

    let state_path = slot_dir.join("state.json");
    let cached = read_state(&state_path).filter(|st| {
        !update
            && st.version == STATE_VERSION
            && st.remote == spec.fetch_url
            && st.requested_ref == spec.requested_ref
            && matches!(st.resolved_commit.len(), 40 | 64)
            && is_hex_commit_hash(&st.resolved_commit)
            && slot_dir.join(&st.resolved_commit).is_dir()
    });
    let commit = match &cached {
        Some(state) => state.resolved_commit.clone(),
        None => fetch_and_checkout(&slot_dir, spec)?,
    };
    let repo_dir = resolve_confined(&slot_dir, &commit)
        .map_err(|_| "template checkout escapes its cache directory".to_string())?;
    let canonical_repo = repo_dir.canonicalize().map_err(|e| {
        format!(
            "cannot canonicalize cached template checkout {}: {e}",
            repo_dir.display()
        )
    })?;

    let target_dir = match &spec.subdir {
        Some(sub) => {
            let resolved = resolve_confined(&canonical_repo, sub).map_err(|_| {
                format!(
                    "template subdirectory `{sub}` escapes repository `{}`",
                    spec.fetch_url
                )
            })?;
            let meta = fs::metadata(&resolved).map_err(|_| {
                format!(
                    "template subdirectory `{sub}` not found in `{}`",
                    spec.fetch_url
                )
            })?;
            if !meta.is_dir() {
                return Err(format!(
                    "template subdirectory `{sub}` in `{}` is not a directory",
                    spec.fetch_url
                ));
            }
            let canonical_sub = resolved
                .canonicalize()
                .map_err(|e| format!("cannot canonicalize template subdirectory `{sub}`: {e}"))?;
            if !canonical_sub.starts_with(&canonical_repo) {
                return Err(format!(
                    "template subdirectory `{sub}` escapes repository `{}`",
                    spec.fetch_url
                ));
            }
            canonical_sub
        }
        None => canonical_repo,
    };

    let label = match &spec.subdir {
        Some(sub) => format!("{}:{sub}", spec.fetch_url),
        None => spec.fetch_url.clone(),
    };
    validate_template_entry(&target_dir, &label)?;
    if cached.is_none() {
        write_state(
            &state_path,
            &CheckoutState {
                version: STATE_VERSION,
                remote: spec.fetch_url.clone(),
                requested_ref: spec.requested_ref.clone(),
                resolved_commit: commit,
            },
        )?;
    }
    Ok(target_dir)
}

fn ensure_twyla_templates_dir(templates_root: &Path) -> Result<(), String> {
    fs::create_dir_all(templates_root).map_err(|e| {
        format!(
            "cannot create template cache directory {}: {e}",
            templates_root.display()
        )
    })?;
    if let Some(twyla_dir) = templates_root.parent() {
        let ignore = twyla_dir.join(".gitignore");
        if !ignore.exists() {
            let _ = fs::write(&ignore, "# Created by twyla.\n*\n");
        }
    }
    Ok(())
}

fn read_state(path: &Path) -> Option<CheckoutState> {
    let bytes = fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn write_state(path: &Path, state: &CheckoutState) -> Result<(), String> {
    let json = serde_json::to_vec_pretty(state)
        .map_err(|e| format!("failed to serialize template state: {e}"))?;
    replace_via_temp(path, |tmp| create_new(tmp)?.write_all(&json))
        .map_err(|e| format!("failed to write template state {}: {e}", path.display()))
}

/// Publish immutable snapshots so another build switching refs cannot change
/// files under a running server. The caller holds the per-remote lock.
fn fetch_and_checkout(slot_dir: &Path, spec: &RemoteTemplateSpec) -> Result<String, String> {
    let staging = slot_dir.join(format!(".tmp-{}", run_name()));
    fs::create_dir(&staging)
        .map_err(|e| format!("cannot create staging dir {}: {e}", staging.display()))?;
    let result = (|| {
        run_git(&staging, &["init", "--quiet"])?;
        let rev = fetch_into(&staging, spec)?;
        run_git(&staging, &["checkout", "--quiet", "--detach", &rev])?;
        let commit = rev_parse_head(&staging)?;
        let dest = slot_dir.join(&commit);
        if !dest.is_dir() {
            fs::remove_dir_all(staging.join(".git"))
                .map_err(|e| format!("cannot remove staged Git metadata: {e}"))?;
            fs::rename(&staging, &dest)
                .map_err(|e| format!("cannot publish template checkout: {e}"))?;
        }
        Ok(commit)
    })();
    let _ = fs::remove_dir_all(&staging);
    result
}

/// Fetch the requested ref (or remote `HEAD`) shallowly into `repo_dir`.
/// Returns the revision name to check out (`"FETCH_HEAD"`, or the commit hash
/// when the commit-hash fallback fetched `HEAD` history).
fn fetch_into(repo_dir: &Path, spec: &RemoteTemplateSpec) -> Result<String, String> {
    let ref_arg = spec.requested_ref.as_deref().unwrap_or("HEAD");
    let direct = run_git(
        repo_dir,
        &[
            "fetch",
            "--depth=1",
            "--no-tags",
            "--no-recurse-submodules",
            "--",
            &spec.fetch_url,
            ref_arg,
        ],
    );
    match direct {
        Ok(_) => Ok("FETCH_HEAD".to_string()),
        Err(direct_err) => {
            // Some servers (and local bare repos with default config) reject
            // direct shallow fetch of a commit SHA. When the requested ref
            // looks like a hex commit hash, fall back to fetching full branch
            // history and verifying the commit object exists.
            if let Some(sha) = spec.requested_ref.as_deref()
                && is_hex_commit_hash(sha)
            {
                let commit_spec = format!("{sha}^{{commit}}");
                let attempts: &[&[&str]] = &[
                    &[
                        "fetch",
                        "--depth=2147483647",
                        "--no-tags",
                        "--no-recurse-submodules",
                        "--",
                        &spec.fetch_url,
                        "HEAD",
                    ],
                    &[
                        "fetch",
                        "--depth=2147483647",
                        "--no-tags",
                        "--no-recurse-submodules",
                        "--",
                        &spec.fetch_url,
                        "refs/heads/*:refs/remotes/twyla/*",
                    ],
                ];
                for args in attempts {
                    if run_git(repo_dir, args).is_ok()
                        && let Ok(full) =
                            run_git(repo_dir, &["rev-parse", "--verify", &commit_spec])
                    {
                        let full = full.trim();
                        if !full.is_empty() {
                            return Ok(full.to_string());
                        }
                    }
                }
            }
            Err(format!(
                "failed to fetch template `{}`{}: {direct_err}",
                spec.fetch_url,
                spec.requested_ref
                    .as_deref()
                    .map(|r| format!(" at ref `{r}`"))
                    .unwrap_or_default(),
            ))
        }
    }
}

fn rev_parse_head(repo_dir: &Path) -> Result<String, String> {
    let out = run_git(repo_dir, &["rev-parse", "HEAD"])?;
    let sha = out.trim();
    if sha.is_empty() {
        return Err("git rev-parse HEAD returned empty output".to_string());
    }
    Ok(sha.to_string())
}

fn is_hex_commit_hash(s: &str) -> bool {
    (7..=64).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Run the system `git` binary with explicit arguments (no shell), blocking
/// interactive credential prompts, `ext::` remote helpers, and recursive
/// submodules. Sanitizes any credentials from output on error.
fn run_git(cwd: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .current_dir(cwd)
        // A build invoked by a Git hook may inherit the site's work tree.
        .env_remove("GIT_DIR")
        .env_remove("GIT_COMMON_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_OBJECT_DIRECTORY")
        .env("GIT_TERMINAL_PROMPT", "0")
        .arg("-c")
        .arg("protocol.ext.allow=never")
        .arg("-c")
        .arg("submodule.recurse=false")
        .args(args)
        .output()
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                "remote `--template` requires `git` on PATH, but `git` was not found".to_string()
            } else {
                format!("failed to invoke `git`: {e}")
            }
        })?;

    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let detail = if !stderr.trim().is_empty() {
            stderr.trim()
        } else if !stdout.trim().is_empty() {
            stdout.trim()
        } else {
            "git exited with a non-zero status"
        };
        Err(sanitize_credentials(detail))
    }
}

/// Redact any `scheme://userinfo@host` occurrences so credentials echoed by
/// git or a credential helper never leak into Twyla diagnostics.
pub(crate) fn sanitize_credentials(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(idx) = rest.find("://") {
        let end_scheme = idx + 3;
        out.push_str(&rest[..end_scheme]);
        rest = &rest[end_scheme..];
        let token_end = rest
            .find(|c: char| c.is_whitespace() || matches!(c, '\'' | '"' | '<' | '>' | ')'))
            .unwrap_or(rest.len());
        let authority_and_path = &rest[..token_end];
        let authority_end = authority_and_path
            .find('/')
            .unwrap_or(authority_and_path.len());
        let authority = &authority_and_path[..authority_end];
        if let Some(at) = authority.rfind('@') {
            out.push_str("<redacted>@");
            out.push_str(&authority_and_path[at + 1..]);
        } else {
            out.push_str(authority_and_path);
        }
        rest = &rest[token_end..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_local_paths_as_local() {
        for raw in [
            "templates",
            "./my-theme",
            "../shared/theme",
            "/opt/themes/minimal",
            "~/Src/my-theme",
            "themes/blog",
            "./github.com/owner/repo",
            ".",
            "..",
        ] {
            assert_eq!(
                parse_template_spec(raw).unwrap(),
                TemplateSpec::Local(PathBuf::from(raw)),
                "expected local for {raw:?}"
            );
        }
    }

    #[test]
    fn parses_https_ssh_scp_and_github_shorthands() {
        let TemplateSpec::Remote(r1) =
            parse_template_spec("https://github.com/owner/repo").unwrap()
        else {
            panic!("expected remote");
        };
        assert_eq!(r1.fetch_url, "https://github.com/owner/repo");
        assert_eq!(r1.requested_ref, None);
        assert_eq!(r1.subdir, None);

        let TemplateSpec::Remote(r2) =
            parse_template_spec("https://github.com/owner/repo.git").unwrap()
        else {
            panic!("expected remote");
        };
        assert_eq!(r2.fetch_url, "https://github.com/owner/repo.git");
        assert_eq!(r1.remote_key, r2.remote_key, ".git shares cache key");

        let TemplateSpec::Remote(gh1) = parse_template_spec("github.com/owner/repo").unwrap()
        else {
            panic!("expected remote");
        };
        let TemplateSpec::Remote(gh2) = parse_template_spec("github:owner/repo").unwrap() else {
            panic!("expected remote");
        };
        assert_eq!(gh1.fetch_url, "https://github.com/owner/repo.git");
        assert_eq!(gh2.fetch_url, "https://github.com/owner/repo.git");
        assert_eq!(gh1.remote_key, r1.remote_key);
        assert_eq!(gh2.remote_key, r1.remote_key);

        let TemplateSpec::Remote(ssh) =
            parse_template_spec("ssh://git@git.example.com:2222/team/theme.git").unwrap()
        else {
            panic!("expected remote");
        };
        assert_eq!(
            ssh.fetch_url,
            "ssh://git@git.example.com:2222/team/theme.git"
        );

        let TemplateSpec::Remote(scp) =
            parse_template_spec("git@github.com:owner/repo.git").unwrap()
        else {
            panic!("expected remote");
        };
        assert_eq!(scp.fetch_url, "git@github.com:owner/repo.git");
    }

    #[test]
    fn parses_ref_and_subdir_variants_including_slashes() {
        let TemplateSpec::Remote(a) =
            parse_template_spec("https://github.com/owner/themes#release/v1.0:themes/blog/dark")
                .unwrap()
        else {
            panic!("expected remote");
        };
        assert_eq!(a.requested_ref.as_deref(), Some("release/v1.0"));
        assert_eq!(a.subdir.as_deref(), Some("themes/blog/dark"));

        let TemplateSpec::Remote(b) =
            parse_template_spec("github:owner/themes#:themes/minimal").unwrap()
        else {
            panic!("expected remote");
        };
        assert_eq!(b.requested_ref, None);
        assert_eq!(b.subdir.as_deref(), Some("themes/minimal"));

        let TemplateSpec::Remote(c) =
            parse_template_spec("git@github.com:owner/themes#feat/new-look").unwrap()
        else {
            panic!("expected remote");
        };
        assert_eq!(c.requested_ref.as_deref(), Some("feat/new-look"));
        assert_eq!(c.subdir, None);

        let TemplateSpec::Remote(d) = parse_template_spec(
            "https://github.com/owner/themes#0123456789abcdef0123456789abcdef01234567:sub",
        )
        .unwrap() else {
            panic!("expected remote");
        };
        assert_eq!(
            d.requested_ref.as_deref(),
            Some("0123456789abcdef0123456789abcdef01234567")
        );
        assert_eq!(d.subdir.as_deref(), Some("sub"));
    }

    #[test]
    fn github_shorthand_accepts_subdirs_without_a_ref() {
        for prefix in ["github.com/", "github:"] {
            let base = format!("{prefix}samsartor/twyla-templates");
            for subdir in ["paper", "themes/dark"] {
                let short = parse_template_spec(&format!("{base}:{subdir}")).unwrap();
                let explicit = parse_template_spec(&format!("{base}#:{subdir}")).unwrap();
                assert_eq!(short, explicit);
            }
        }
    }

    #[test]
    fn rejects_unsafe_protocols_credentials_refs_and_subdirs() {
        for bad in [
            "",
            "http://github.com/owner/repo",
            "git://github.com/owner/repo.git",
            "file:///tmp/repo",
            "ftp://example.com/repo",
            "ext::sh -c id",
            "https://token@github.com/owner/repo",
            "https://user:pass@github.com/owner/repo",
            "ssh://git:secret@github.com/owner/repo",
            "git@-evil:owner/repo",
            "github:owner",
            "github:owner/repo:",
            "github.com/owner/repo:../escape",
            "github.com/owner/repo:/abs",
            "github:owner/repo/extra",
            "github.com/owner/repo/extra",
            "https://github.com/owner/repo#",
            "https://github.com/owner/repo#:",
            "https://github.com/owner/repo#main:",
            "https://github.com/owner/repo#-upload-pack=evil",
            "https://github.com/owner/repo#+main",
            "https://github.com/owner/repo#a..b",
            "https://github.com/owner/repo#bad/ref.lock",
            "https://github.com/owner/repo#:../escape",
            "https://github.com/owner/repo#:/abs",
            "https://github.com/owner/repo#:a/../b",
            "https://github.com/owner/repo#:a//b",
            "https://github.com/owner/repo#:a\\b",
        ] {
            assert!(
                parse_template_spec(bad).is_err(),
                "expected {bad:?} to be rejected"
            );
        }
    }

    #[test]
    fn sanitizes_credentials_in_git_errors() {
        let msg = "fatal: repository 'https://ghp_secret123@github.com/o/r.git/' not found";
        let clean = sanitize_credentials(msg);
        assert!(!clean.contains("ghp_secret123"), "{clean}");
        assert!(
            clean.contains("https://<redacted>@github.com/o/r.git/"),
            "{clean}"
        );
    }
}
