//! End-to-end tests for Twyla's template/theme system:
//! - Automatic `{resolved-kind}-template(body)` dispatch, metadata visibility,
//!   defaults (`root`/`dir`/`page`), `#show:` stacking, no-match opt-out, and
//!   error diagnostics.
//! - Inline `document(...)` dispatch, single-wrapping, contextual lookups, and
//!   fixed-point convergence.
//! - Global `template` module (`#import template: ...`, `#template.foo`),
//!   empty implicit fallback, no recursive bootstrap, and non-shadowing of
//!   project `/templates/...`.
//! - External template directories: relative imports and assets (Sass, file,
//!   SVG, image, Typst, JS), site-root absolute paths, confinement, on-disk
//!   asset cache isolation, and watch-session refresh.
//! - CLI `--template` / `--update-template` with local cwd-relative dirs and
//!   remote Git repos (shallow checkout, offline reuse, `--update-template`,
//!   ref switches including slashes, commit hashes, subdirs, default-branch
//!   return, and safe failure handling via Git `url.<insteadOf>` rewrite).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use twyla::RenderSession;
use twyla::TwylaContext;
use twyla::render::{Outputs, render_site};
use twyla_core::fs::Stamp;

fn write(root: &Path, rel: &str, contents: impl AsRef<[u8]>) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
}

fn site(files: &[(&str, &str)]) -> (TwylaContext, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("content")).unwrap();
    for (rel, contents) in files {
        write(dir.path(), rel, contents);
    }
    let ctx = TwylaContext::new(dir.path(), Some("https://example.com".into())).unwrap();
    (ctx, dir)
}

fn page<'a>(outputs: &'a Outputs, key: &str) -> &'a str {
    &outputs
        .docs()
        .find(|d| d.output_path == key)
        .unwrap_or_else(|| {
            let have: Vec<_> = outputs.docs().map(|d| d.output_path.clone()).collect();
            panic!("missing doc {key:?}; have {have:?}")
        })
        .html
}

fn tiny_png() -> Vec<u8> {
    let img = ::image::RgbImage::from_pixel(6, 6, ::image::Rgb([20, 140, 220]));
    let mut buf = Vec::new();
    ::image::DynamicImage::ImageRgb8(img)
        .write_to(
            &mut std::io::Cursor::new(&mut buf),
            ::image::ImageFormat::Png,
        )
        .unwrap();
    buf
}

// ---------------------------------------------------------------------------
// Automatic dispatch, defaults, metadata, opt-out, errors, show stacking
// ---------------------------------------------------------------------------

#[test]
fn dispatch_uses_default_kinds_explicit_kind_and_exposes_metadata() {
    let (ctx, _dir) = site(&[
        (
            "templates/lib.typ",
            r#"
#let shell(tag, body) = context html.html({
  html.head(html.title(if document.title == none { "untitled" } else { plain-text(document.title) }))
  html.body({
    html.div(class: "meta", tag + "|" + document.kind + "|" + document.output + "|" + document.url() + "|" + document.extra.at("badge", default: "none"))
    body
  })
})
#let root-template(body) = shell("ROOT", body)
#let dir-template(body) = shell("DIR", body)
#let page-template(body) = shell("PAGE", body)
#let post-template(body) = shell("POST", body)
"#,
        ),
        (
            "content/main.typ",
            "#set document(title: \"Home\")\nHome body",
        ),
        (
            "content/blog/main.typ",
            "#set document(title: \"Blog\")\nBlog index",
        ),
        (
            "content/about.typ",
            "#set document(title: \"About\")\nAbout body",
        ),
        (
            "content/blog/hello.typ",
            "#set document(title: \"Hello\", kind: \"post\", extra: (badge: \"featured\"))\nPost body",
        ),
    ]);

    let outputs = render_site(&ctx).expect("render");
    let home = page(&outputs, "index.html");
    assert!(home.contains("<title>Home</title>"), "{home}");
    assert!(
        home.contains("ROOT|root|/index.html|https://example.com/|none"),
        "{home}"
    );
    assert!(home.contains("Home body"), "{home}");

    let dir = page(&outputs, "blog/index.html");
    assert!(dir.contains("<title>Blog</title>"), "{dir}");
    assert!(
        dir.contains("DIR|dir|/blog/index.html|https://example.com/blog/|none"),
        "{dir}"
    );

    let about = page(&outputs, "about/index.html");
    assert!(about.contains("<title>About</title>"), "{about}");
    assert!(
        about.contains("PAGE|page|/about/index.html|https://example.com/about/|none"),
        "{about}"
    );

    let post = page(&outputs, "blog/hello/index.html");
    assert!(post.contains("<title>Hello</title>"), "{post}");
    assert!(
        post.contains("POST|post|/blog/hello/index.html|https://example.com/blog/hello/|featured"),
        "{post}"
    );
}

#[test]
fn unmatched_kind_leaves_page_unchanged_without_page_template_fallback() {
    let (ctx, _dir) = site(&[
        (
            "templates/lib.typ",
            r#"#let page-template(body) = html.html(html.body(html.div(class: "wrapped", body)))"#,
        ),
        ("content/main.typ", "Root content"),
        ("content/normal.typ", "Normal content"),
        (
            "content/raw.typ",
            "#set document(kind: \"raw\")\nRaw content",
        ),
    ]);

    let outputs = render_site(&ctx).expect("render");
    let root = page(&outputs, "index.html");
    assert!(root.contains("Root content"), "{root}");
    assert!(
        !root.contains("class=\"wrapped\""),
        "root fell back to page-template:\n{root}"
    );

    let raw = page(&outputs, "raw/index.html");
    assert!(raw.contains("Raw content"), "{raw}");
    assert!(
        !raw.contains("class=\"wrapped\""),
        "raw kind fell back to page-template:\n{raw}"
    );

    let normal = page(&outputs, "normal/index.html");
    assert!(
        normal.contains("class=\"wrapped\"") && normal.contains("Normal content"),
        "{normal}"
    );
}

#[test]
fn matched_non_function_errors_while_unmatched_non_function_is_ignored() {
    let (ctx, dir) = site(&[
        (
            "templates/lib.typ",
            "#let unused-template = 123\n#let page-template(body) = html.div(class: \"ok\", body)",
        ),
        ("content/page.typ", "Hi"),
    ]);

    // Unmatched non-function export does not error.
    let outputs = render_site(&ctx).expect("unmatched non-function should be ignored");
    assert!(page(&outputs, "page/index.html").contains("class=\"ok\""));

    // Matching the non-function export produces an error naming it.
    write(
        dir.path(),
        "content/bad.typ",
        "#set document(kind: \"unused\")\nBoom",
    );
    let err = render_site(&ctx)
        .err()
        .expect("matched non-function should fail");
    let msg = err.to_string();
    assert!(
        msg.contains("unused-template") && msg.contains("function"),
        "unexpected error:\n{msg}"
    );
}

#[test]
fn template_runtime_and_arity_errors_use_native_diagnostics() {
    let (ctx, dir) = site(&[
        ("templates/lib.typ", "#let page-template() = [no args]"),
        ("content/a.typ", "Hello"),
    ]);
    let err = render_site(&ctx).err().expect("arity mismatch should fail");
    let msg = err.to_string();
    assert!(
        msg.contains("templates/lib.typ") && msg.contains("unexpected argument"),
        "unexpected arity error:\n{msg}"
    );

    write(
        dir.path(),
        "templates/lib.typ",
        "#let page-template(body) = panic(\"template exploded\")",
    );
    let err = render_site(&ctx).err().expect("runtime panic should fail");
    let msg = err.to_string();
    assert!(
        msg.contains("templates/lib.typ") && msg.contains("template exploded"),
        "unexpected runtime error:\n{msg}"
    );
}

#[test]
fn inner_show_rules_stack_inside_outer_template_wrapper() {
    let (ctx, _dir) = site(&[
        (
            "templates/lib.typ",
            r#"
#let page-template(body) = {
  show "alpha": "ALPHA"
  context html.html({
    html.head(html.title(plain-text(document.title)))
    html.body(html.div(class: "outer", body))
  })
}
"#,
        ),
        (
            "content/stacked.typ",
            r#"
#set document(title: "Stacked Page")
#show "beta": "BETA"
#show: body => html.div(class: "inner", body)

alpha and beta
"#,
        ),
    ]);

    let outputs = render_site(&ctx).expect("render");
    let html = page(&outputs, "stacked/index.html");
    assert!(html.contains("<title>Stacked Page</title>"), "{html}");
    let outer = html.find("class=\"outer\"").expect("outer wrapper");
    let inner = html.find("class=\"inner\"").expect("inner wrapper");
    assert!(outer < inner, "template must be outer wrapper:\n{html}");
    assert!(html.contains("ALPHA and BETA"), "{html}");
}

// ---------------------------------------------------------------------------
// Inline document(...) wrapping, metadata, assets, convergence
// ---------------------------------------------------------------------------

#[test]
fn inline_documents_wrap_once_with_resolved_kind_assets_and_convergence() {
    let (ctx, _dir) = site(&[
        ("templates/card.scss", ".card { color: teal; }"),
        (
            "templates/lib.typ",
            r#"
#let root-template(body) = html.html(html.body(html.div(class: "root-wrap", body)))
#let page-template(body) = html.html(html.body(html.div(class: "page-wrap", body)))
#let card-template(body) = context html.html({
  html.head({
    html.title(if document.title == none { "card" } else { plain-text(document.title) })
    html.link(rel: "stylesheet", href: asset.sass("card.scss").url())
  })
  html.body({
    html.div(
      class: "card-wrap",
      "CARD|" + document.kind + "|" + document.output + "|" + document.url() + "|count=" + str(documents().len()),
    )
    body
  })
})
"#,
        ),
        (
            "content/main.typ",
            r#"
#set document(title: "Site Home")
Home prose.

// Inline without `kind:` on `content/main.typ` must default to `"page"`, NOT `"root"`.
#document(output: "plain-child/index.html", title: "Plain Child")[Plain child body]

// Explicit kind with template that uses contextual metadata, documents(), and assets.
#document(output: "card/index.html", kind: "card", title: "My Card")[Card body]

// URL-only inline document (never shown).
#context html.a(href: document(output: auto, kind: "card", title: "Auto Card")[Auto body].url())[link]

// Unmatched kind opts out.
#document(output: "raw-child/index.html", kind: "raw")[Raw child]

// Context-generated inline document driven by documents().
#context for d in documents().filter(d => d.kind == "card" and d.output == "/card/index.html") {
  document(output: "generated/index.html", kind: "page", title: d.title)[Generated for #d.title]
}
"#,
        ),
    ]);

    let outputs = render_site(&ctx).expect("render");

    let home = page(&outputs, "index.html");
    assert_eq!(home.matches("class=\"root-wrap\"").count(), 1, "{home}");

    let plain_child = page(&outputs, "plain-child/index.html");
    assert_eq!(
        plain_child.matches("class=\"page-wrap\"").count(),
        1,
        "inline child without kind should use page-template once:\n{plain_child}"
    );
    assert!(
        !plain_child.contains("root-wrap"),
        "inline child on main.typ leaked root-template:\n{plain_child}"
    );

    let card = page(&outputs, "card/index.html");
    assert_eq!(
        card.matches("class=\"card-wrap\"").count(),
        1,
        "card wrapped more than once:\n{card}"
    );
    assert!(card.contains("<title>My Card</title>"), "{card}");
    assert!(
        card.contains("CARD|card|/card/index.html|https://example.com/card/|count=6"),
        "{card}"
    );
    assert!(
        card.contains("href=\"https://example.com/assets/card-") && card.contains(".css\""),
        "template asset not resolved on inline doc:\n{card}"
    );

    let auto_card = outputs
        .docs()
        .find(|d| d.output_path.starts_with("assets/document-"))
        .expect("auto inline doc");
    assert_eq!(
        auto_card.html.matches("class=\"card-wrap\"").count(),
        1,
        "{}",
        auto_card.html
    );
    assert!(auto_card.html.contains("Auto body"), "{}", auto_card.html);

    let raw_child = page(&outputs, "raw-child/index.html");
    assert!(
        raw_child.contains("Raw child")
            && !raw_child.contains("page-wrap")
            && !raw_child.contains("root-wrap"),
        "{raw_child}"
    );

    let generated = page(&outputs, "generated/index.html");
    assert_eq!(
        generated.matches("class=\"page-wrap\"").count(),
        1,
        "{generated}"
    );
    assert!(generated.contains("Generated for My Card"), "{generated}");
}

// ---------------------------------------------------------------------------
// Global `template` module, implicit missing, no shadowing, no recursion
// ---------------------------------------------------------------------------

#[test]
fn template_module_exposes_exports_and_never_shadows_project_templates_dir() {
    let (mut ctx, _site_dir) = site(&[
        (
            "templates/lib.typ",
            r#"
#let note(body) = html.div(class: "project-note", body)
#let page-template(body) = html.div(class: "project-wrap", body)
"#,
        ),
        ("templates/local.typ", r#"#let local-tag = "FROM-PROJECT""#),
        (
            "content/main.typ",
            r#"
#import template: note
#import "/templates/local.typ": local-tag
#import "/templates/lib.typ": note as project-note

#note[via-import]
#template.note[via-module]
#project-note[via-slash-templates]
#local-tag
"#,
        ),
    ]);

    // Implicit project template first.
    let out1 = render_site(&ctx).expect("implicit render");
    let html1 = page(&out1, "index.html");
    assert_eq!(
        html1.matches("class=\"project-note\"").count(),
        3,
        "{html1}"
    );
    assert!(html1.contains("FROM-PROJECT"), "{html1}");

    // Now select an external template directory: `template` switches to the
    // external dir, while `/templates/...` STILL resolves to the project's dir.
    let ext_dir = tempfile::tempdir().unwrap();
    write(
        ext_dir.path(),
        "lib.typ",
        r#"
#let note(body) = html.div(class: "ext-note", body)
#let root-template(body) = html.div(class: "ext-wrap", body)
"#,
    );
    ctx.template = Some(ext_dir.path().canonicalize().unwrap());

    let out2 = render_site(&ctx).expect("external render");
    let html2 = page(&out2, "index.html");
    assert!(html2.contains("class=\"ext-wrap\""), "{html2}");
    assert_eq!(
        html2.matches("class=\"ext-note\"").count(),
        2,
        "both `#import template: note` and `#template.note` should come from external template:\n{html2}"
    );
    assert_eq!(
        html2.matches("class=\"project-note\"").count(),
        1,
        "`/templates/lib.typ` was shadowed:\n{html2}"
    );
    assert!(html2.contains("FROM-PROJECT"), "{html2}");
}

#[test]
fn missing_implicit_entry_provides_empty_template_module_and_no_wrapping() {
    let (ctx, dir) = site(&[(
        "content/main.typ",
        r#"
#import template: *
exports=#dictionary(template).len()
"#,
    )]);

    let outputs = render_site(&ctx).expect("render without templates/lib.typ");
    let html = page(&outputs, "index.html");
    assert!(html.contains("exports=0"), "{html}");

    // Accessing a missing symbol on the empty module yields a native Typst error.
    write(dir.path(), "content/main.typ", "#import template: nope");
    let err = render_site(&ctx)
        .err()
        .expect("missing import on empty template should fail");
    assert!(
        err.to_string().contains("unresolved import"),
        "unexpected error:\n{err}"
    );

    write(dir.path(), "content/main.typ", "#template.nope");
    let err = render_site(&ctx)
        .err()
        .expect("missing field on empty template should fail");
    assert!(
        err.to_string().contains("does not contain"),
        "unexpected error:\n{err}"
    );
}

#[test]
fn template_entry_cannot_bootstrap_recursively() {
    let (ctx, _dir) = site(&[
        ("templates/lib.typ", "#import template: foo\n#let foo = 1"),
        ("content/main.typ", "Hi"),
    ]);
    let err = render_site(&ctx)
        .err()
        .expect("recursive bootstrap should fail");
    assert!(
        err.to_string().contains("unknown variable: template"),
        "unexpected error:\n{err}"
    );
}

#[test]
fn explicit_template_missing_lib_or_invalid_module_errors() {
    let (mut ctx, _site_dir) = site(&[("content/main.typ", "Hi")]);
    let empty_dir = tempfile::tempdir().unwrap();
    ctx.template = Some(empty_dir.path().canonicalize().unwrap());

    let err = render_site(&ctx)
        .err()
        .expect("missing explicit lib.typ should fail");
    assert!(
        err.to_string().contains("lib.typ"),
        "unexpected error:\n{err}"
    );

    write(empty_dir.path(), "lib.typ", "#let broken = (");
    let err = render_site(&ctx)
        .err()
        .expect("invalid explicit lib.typ should fail");
    assert!(
        err.to_string().contains("<template>/lib.typ"),
        "expected `<template>/lib.typ` in diagnostic:\n{err}"
    );
}

// ---------------------------------------------------------------------------
// External template assets, site-root absolutes, confinement, cache, watch
// ---------------------------------------------------------------------------

#[test]
fn external_template_supports_relative_assets_imports_and_site_root_absolutes() {
    let (mut ctx, _site_dir) = site(&[
        ("templates/site_cfg.typ", r#"#let brand = "SiteBrand""#),
        ("sass/site.scss", ".site { color: navy; }"),
        (
            "scripts/site_util.ts",
            r#"export const siteVal = "SITE_JS";"#,
        ),
        ("shared.typ", r#"#let shared = "SHARED_TYP""#),
        ("site-data.txt", "SITE_DATA"),
        ("content/main.typ", "Hello external world"),
    ]);

    let ext = tempfile::tempdir().unwrap();
    write(ext.path(), "parts.typ", r#"#let part-label = "THEME_PART""#);
    write(ext.path(), "styles/_colors.scss", "$accent: crimson;");
    write(
        ext.path(),
        "styles/theme.scss",
        "@use \"colors\";\n.theme { color: colors.$accent; }",
    );
    write(ext.path(), "files/badge.txt", "THEME_BADGE");
    write(
        ext.path(),
        "img/icon.svg",
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 4 4\"><rect width=\"4\" height=\"4\"/></svg>",
    );
    write(ext.path(), "img/dot.png", tiny_png());
    write(ext.path(), "fig/_dep.typ", r#"#let label = "THEME_FIG""#);
    write(
        ext.path(),
        "fig/chart.typ",
        "#import \"_dep.typ\": label\n#import \"/shared.typ\": shared\n#set page(width: auto, height: auto, margin: 1pt)\n#label #shared",
    );
    write(
        ext.path(),
        "scripts/util.ts",
        r#"export const themeVal = "THEME_JS";"#,
    );
    write(ext.path(), "scripts/note.txt", "RAW_THEME_TXT");
    write(
        ext.path(),
        "scripts/app.ts",
        r#"
import { themeVal } from "./util";
import { siteVal } from "/scripts/site_util.ts";
import rawNote from "./note.txt?raw";
console.log(themeVal, siteVal, rawNote);
"#,
    );
    write(ext.path(), "theme-data.txt", "THEME_DATA");
    write(
        ext.path(),
        "lib.typ",
        r#"
#import "parts.typ": part-label
#import "/templates/site_cfg.typ": brand

#let root-template(body) = context html.html({
  html.head({
    html.link(rel: "stylesheet", href: asset.sass("styles/theme.scss").url())
    html.link(rel: "stylesheet", href: asset.sass("/sass/site.scss").url())
    html.script(type: "module", src: asset.js("scripts/app.ts").url())
  })
  html.body({
    html.div(class: "info", brand + "|" + part-label + "|" + read("theme-data.txt") + "|" + read("/site-data.txt"))
    html.a(href: asset.file("files/badge.txt").url())[badge]
    html.img(src: asset.svg("img/icon.svg").url())
    html.img(src: asset.image("img/dot.png", width: 4).url())
    html.img(src: asset.typst("fig/chart.typ", format: "svg").url())
    body
  })
})
"#,
    );

    ctx.template = Some(ext.path().canonicalize().unwrap());
    let outputs = render_site(&ctx).expect("external template with all assets should build");
    let html = page(&outputs, "index.html");
    assert!(
        html.contains("SiteBrand|THEME_PART|THEME_DATA|SITE_DATA"),
        "{html}"
    );
    assert!(html.contains("Hello external world"), "{html}");

    let mut asset_keys: Vec<String> = outputs.assets().map(|a| a.output_path.clone()).collect();
    asset_keys.sort();
    assert!(
        asset_keys
            .iter()
            .any(|k| k.starts_with("assets/theme-") && k.ends_with(".css")),
        "missing theme sass asset: {asset_keys:?}"
    );
    assert!(
        asset_keys
            .iter()
            .any(|k| k.starts_with("assets/site-") && k.ends_with(".css")),
        "missing site sass asset: {asset_keys:?}"
    );
    assert!(
        asset_keys
            .iter()
            .any(|k| k.starts_with("assets/badge-") && k.ends_with(".txt")),
        "missing theme file asset: {asset_keys:?}"
    );
    assert!(
        asset_keys
            .iter()
            .any(|k| k.starts_with("assets/icon-") && k.ends_with(".svg")),
        "missing theme svg asset: {asset_keys:?}"
    );
    assert!(
        asset_keys
            .iter()
            .any(|k| k.starts_with("assets/dot-") && k.ends_with(".png")),
        "missing theme image asset: {asset_keys:?}"
    );
    assert!(
        asset_keys
            .iter()
            .any(|k| k.starts_with("assets/chart-") && k.ends_with(".svg")),
        "missing theme typst asset: {asset_keys:?}"
    );
    let js_asset = outputs
        .assets()
        .find(|a| a.output_path.starts_with("assets/app-") && a.output_path.ends_with(".js"))
        .expect("missing theme js asset");
    let js_code = String::from_utf8(js_asset.built.emit.read().unwrap().to_vec()).unwrap();
    assert!(
        js_code.contains("THEME_JS")
            && js_code.contains("SITE_JS")
            && js_code.contains("RAW_THEME_TXT"),
        "unexpected js bundle:\n{js_code}"
    );
}

#[test]
fn external_template_confines_filesystem_access() {
    let parent = tempfile::tempdir().unwrap();
    let secret = parent.path().join("secret.txt");
    fs::write(&secret, "TOP_SECRET").unwrap();
    fs::write(parent.path().join("secret.scss"), "$s: red;").unwrap();
    fs::write(parent.path().join("secret.js"), "export const s = 1;").unwrap();

    let site_root = parent.path().join("site");
    write(&site_root, "content/main.typ", "Hi");
    let theme_root = parent.path().join("theme");
    fs::create_dir_all(&theme_root).unwrap();

    // 1. Typst `../secret.txt` resolves to site root, NOT parent of theme_root.
    write(
        &theme_root,
        "lib.typ",
        "#let root-template(body) = [#read(\"../secret.txt\") #body]",
    );
    let mut ctx = TwylaContext::new(&site_root, None).unwrap();
    ctx.template = Some(theme_root.canonicalize().unwrap());
    let err = render_site(&ctx)
        .err()
        .expect("parent traversal should not read sibling secret.txt");
    assert!(!err.to_string().contains("TOP_SECRET"), "{err}");

    // 2. Sass `@use "../secret"` escaping theme_root is blocked.
    write(
        &theme_root,
        "style.scss",
        "@use \"../secret\";\na { color: secret.$s; }",
    );
    write(
        &theme_root,
        "lib.typ",
        "#let root-template(body) = context [#asset.sass(\"style.scss\").url() #body]",
    );
    assert!(
        render_site(&ctx).is_err(),
        "sass @use outside template root should fail"
    );

    // 3. JS `import "../secret.js"` escaping theme_root is blocked.
    write(
        &theme_root,
        "app.js",
        "import { s } from \"../secret.js\"; console.log(s);",
    );
    write(
        &theme_root,
        "lib.typ",
        "#let root-template(body) = context [#asset.js(\"app.js\").url() #body]",
    );
    assert!(
        render_site(&ctx).is_err(),
        "js import outside template root should fail"
    );

    // 4. Escaping symlink inside theme_root is blocked by Typst read and asset.file.
    #[cfg(unix)]
    {
        let link = theme_root.join("escape.txt");
        std::os::unix::fs::symlink(&secret, &link).unwrap();
        write(
            &theme_root,
            "lib.typ",
            "#let root-template(body) = [#read(\"escape.txt\") #body]",
        );
        assert!(
            render_site(&ctx).is_err(),
            "escaping symlink read should fail"
        );

        write(
            &theme_root,
            "lib.typ",
            "#let root-template(body) = context [#asset.file(\"escape.txt\").url() #body]",
        );
        assert!(
            render_site(&ctx).is_err(),
            "escaping symlink asset.file should fail"
        );
    }
}

#[test]
fn on_disk_asset_cache_isolates_external_templates() {
    let (mut ctx, _site_dir) = site(&[("content/main.typ", "Hello")]);

    let theme_a = tempfile::tempdir().unwrap();
    write(theme_a.path(), "style.scss", ".box { color: red; }");
    write(
        theme_a.path(),
        "lib.typ",
        "#let root-template(body) = context html.html({ html.head(html.link(rel: \"stylesheet\", href: asset.sass(\"style.scss\").url())); html.body(body) })",
    );

    let theme_b = tempfile::tempdir().unwrap();
    write(theme_b.path(), "style.scss", ".box { color: blue; }");
    write(
        theme_b.path(),
        "lib.typ",
        "#let root-template(body) = context html.html({ html.head(html.link(rel: \"stylesheet\", href: asset.sass(\"style.scss\").url())); html.body(body) })",
    );

    let css_of = |outputs: &Outputs| -> String {
        let css = outputs
            .assets()
            .find(|a| a.output_path.ends_with(".css"))
            .expect("css asset");
        String::from_utf8(css.built.emit.read().unwrap().to_vec()).unwrap()
    };

    ctx.template = Some(theme_a.path().canonicalize().unwrap());
    let css_a = css_of(&render_site(&ctx).unwrap());
    assert!(css_a.contains("red"), "{css_a}");

    // Switching templates while sharing the same `.twyla/cache` must NOT reuse theme_a's CSS.
    ctx.template = Some(theme_b.path().canonicalize().unwrap());
    let css_b = css_of(&render_site(&ctx).unwrap());
    assert!(css_b.contains("blue") && !css_b.contains("red"), "{css_b}");

    // Switching back still produces theme_a's CSS cleanly.
    ctx.template = Some(theme_a.path().canonicalize().unwrap());
    let css_a2 = css_of(&render_site(&ctx).unwrap());
    assert!(css_a2.contains("red"), "{css_a2}");
}

#[test]
fn watch_session_tracks_implicit_creation_deletion_and_external_theme_edits() {
    // Part 1: implicit `templates/lib.typ` lifecycle (absent -> created -> imported dep edited -> deleted).
    let (ctx, dir) = site(&[("content/main.typ", "Hello watch")]);
    let lib_path = ctx.templates_dir().join("lib.typ");
    let parts_path = ctx.templates_dir().join("parts.typ");

    let mut session = RenderSession::new(&ctx).unwrap();
    let r1 = session.render();
    let html1 = page(r1.result.as_ref().unwrap(), "index.html");
    assert!(!html1.contains("WRAP-"), "{html1}");
    assert_eq!(
        r1.watch.paths.get(&lib_path),
        Some(&Stamp::Missing),
        "missing implicit templates/lib.typ must be watched"
    );

    write(dir.path(), "templates/parts.typ", r#"#let tag = "V1""#);
    write(
        dir.path(),
        "templates/lib.typ",
        "#import \"parts.typ\": tag\n#let root-template(body) = html.div(class: \"WRAP-\" + tag, body)",
    );
    let r2 = session.render();
    assert!(page(r2.result.as_ref().unwrap(), "index.html").contains("WRAP-V1"));
    assert!(r2.watch.contains(&lib_path));
    assert!(r2.watch.contains(&parts_path));

    std::thread::sleep(Duration::from_millis(10));
    write(dir.path(), "templates/parts.typ", r#"#let tag = "V2""#);
    let r3 = session.render();
    assert!(page(r3.result.as_ref().unwrap(), "index.html").contains("WRAP-V2"));

    fs::remove_file(&lib_path).unwrap();
    let r4 = session.render();
    assert!(!page(r4.result.as_ref().unwrap(), "index.html").contains("WRAP-"));
    assert_eq!(r4.watch.paths.get(&lib_path), Some(&Stamp::Missing));

    // Part 2: explicit external local template dir edits + asset edits.
    let ext = tempfile::tempdir().unwrap();
    let ext_root = ext.path().canonicalize().unwrap();
    write(&ext_root, "parts.typ", r#"#let label = "EXT-1""#);
    write(&ext_root, "theme.scss", ".t { color: green; }");
    write(
        &ext_root,
        "lib.typ",
        r#"
#import "parts.typ": label
#let root-template(body) = context html.div(
  class: label,
  { html.style(asset.sass("theme.scss").read()); body },
)
"#,
    );
    let mut ext_ctx = ctx.clone();
    ext_ctx.template = Some(ext_root.clone());
    let mut ext_session = RenderSession::new(&ext_ctx).unwrap();

    let e1 = ext_session.render();
    let e1_html = page(e1.result.as_ref().unwrap(), "index.html");
    assert!(
        e1_html.contains("EXT-1") && e1_html.contains("green"),
        "{e1_html}"
    );
    assert!(e1.watch.contains(ext_root.join("lib.typ")));
    assert!(e1.watch.contains(ext_root.join("parts.typ")));
    assert!(e1.watch.contains(ext_root.join("theme.scss")));

    std::thread::sleep(Duration::from_millis(10));
    write(&ext_root, "parts.typ", r#"#let label = "EXT-2""#);
    write(&ext_root, "theme.scss", ".t { color: orange; }");
    let e2 = ext_session.render();
    let e2_html = page(e2.result.as_ref().unwrap(), "index.html");
    assert!(
        e2_html.contains("EXT-2") && e2_html.contains("orange"),
        "{e2_html}"
    );
}

// ---------------------------------------------------------------------------
// CLI `--template` (local cwd-relative) and remote Git cache/update/refs
// ---------------------------------------------------------------------------

fn git(cwd: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(cwd)
        .env("GIT_AUTHOR_NAME", "Twyla Test")
        .env("GIT_AUTHOR_EMAIL", "test@twyla.dev")
        .env("GIT_COMMITTER_NAME", "Twyla Test")
        .env("GIT_COMMITTER_EMAIL", "test@twyla.dev")
        .args(args)
        .output()
        .expect("invoke git");
    assert!(
        out.status.success(),
        "git {args:?} failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn file_url(path: &Path) -> String {
    let resolved = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    format!("file://{}", resolved.to_str().unwrap().replace('\\', "/"))
}

fn run_twyla_build(
    cwd: &Path,
    site_root: &Path,
    out_dir: &Path,
    template: &str,
    update: bool,
    rewrite_target: Option<&str>,
) -> std::process::Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_twyla"));
    cmd.current_dir(cwd)
        .arg("build")
        .arg("--root")
        .arg(site_root)
        .arg("-o")
        .arg(out_dir)
        .arg("--template")
        .arg(template);
    if update {
        cmd.arg("--update-template");
    }
    if let Some(target) = rewrite_target {
        cmd.env("GIT_CONFIG_COUNT", "1")
            .env("GIT_CONFIG_KEY_0", format!("url.{target}.insteadOf"))
            .env("GIT_CONFIG_VALUE_0", "https://github.com/twyla-test/");
    }
    cmd.output().expect("invoke twyla binary")
}

#[test]
fn cli_local_template_resolves_relative_to_caller_cwd() {
    let ws = tempfile::tempdir().unwrap();
    let caller_cwd = ws.path().join("caller");
    let site_root = ws.path().join("site");
    let out_dir = ws.path().join("out");
    fs::create_dir_all(&caller_cwd).unwrap();
    write(&site_root, "content/main.typ", "Page body");
    write(
        &caller_cwd,
        "my-theme/lib.typ",
        "#let root-template(body) = html.div(class: \"from-caller-cwd\", body)",
    );

    let out = run_twyla_build(&caller_cwd, &site_root, &out_dir, "my-theme", false, None);
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let html = fs::read_to_string(out_dir.join("index.html")).unwrap();
    assert!(html.contains("from-caller-cwd"), "{html}");
}

#[test]
fn remote_git_template_cache_offline_reuse_update_ref_switches_and_subdirs() {
    let ws = tempfile::tempdir().unwrap();

    // Build a bare fixture repository under `<ws>/remotes/theme.git` (so
    // `https://github.com/twyla-test/theme.git` rewrites to `<remotes>/theme.git`).
    let remotes_dir = ws.path().join("remotes");
    let bare = remotes_dir.join("theme.git");
    fs::create_dir_all(&bare).unwrap();
    git(&bare, &["init", "--bare", "--initial-branch=main"]);

    let work = ws.path().join("work");
    fs::create_dir_all(&work).unwrap();
    git(&work, &["init", "--initial-branch=main"]);
    git(&work, &["remote", "add", "origin", bare.to_str().unwrap()]);

    // Commit 1 on main + tag v1.0, including nested subdirectories.
    write(
        &work,
        "lib.typ",
        "#let root-template(body) = html.div(class: \"THEME-V1\", body)",
    );
    write(
        &work,
        "themes/nested/deep/lib.typ",
        "#let root-template(body) = html.div(class: \"DEEP-V1\", body)",
    );
    write(
        &work,
        "themes/alt/lib.typ",
        "#let root-template(body) = html.div(class: \"ALT-V1\", body)",
    );
    git(&work, &["add", "."]);
    git(&work, &["commit", "-m", "v1"]);
    let sha_v1 = git(&work, &["rev-parse", "HEAD"]);
    git(&work, &["tag", "v1.0"]);
    git(&work, &["push", "origin", "main", "v1.0"]);

    // Branch with slash `release/v2` containing v2.
    git(&work, &["checkout", "-b", "release/v2"]);
    write(
        &work,
        "lib.typ",
        "#let root-template(body) = html.div(class: \"THEME-V2\", body)",
    );
    write(
        &work,
        "themes/alt/lib.typ",
        "#let root-template(body) = html.div(class: \"ALT-V2\", body)",
    );
    git(&work, &["add", "."]);
    git(&work, &["commit", "-m", "v2"]);
    git(&work, &["push", "origin", "release/v2"]);

    // Advance `main` to v3.
    git(&work, &["checkout", "main"]);
    write(
        &work,
        "lib.typ",
        "#let root-template(body) = html.div(class: \"THEME-V3\", body)",
    );
    write(
        &work,
        "themes/nested/deep/lib.typ",
        "#let root-template(body) = html.div(class: \"DEEP-V3\", body)",
    );
    git(&work, &["add", "."]);
    git(&work, &["commit", "-m", "v3"]);
    git(&work, &["push", "origin", "main"]);

    let site_root = ws.path().join("site");
    write(&site_root, "content/main.typ", "Hello remote");
    let out_dir = ws.path().join("public");

    let mut online_prefix = file_url(&remotes_dir);
    if !online_prefix.ends_with('/') {
        online_prefix.push('/');
    }
    let offline_prefix = file_url(&ws.path().join("does-not-exist-offline-remote"));

    let assert_build = |template: &str, update: bool, rewrite: &str, expected: &str| {
        let out = run_twyla_build(
            ws.path(),
            &site_root,
            &out_dir,
            template,
            update,
            Some(rewrite),
        );
        assert!(
            out.status.success(),
            "build failed for `{template}` (update={update}):\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let html = fs::read_to_string(out_dir.join("index.html")).unwrap();
        assert!(
            html.contains(expected),
            "expected `{expected}` for `{template}`, got:\n{html}"
        );
    };

    // 1. Initial clone on default branch (`main` = v3), creates `.twyla/.gitignore` and `.twyla/templates/`.
    assert_build(
        "https://github.com/twyla-test/theme.git",
        false,
        &online_prefix,
        "THEME-V3",
    );
    assert!(site_root.join(".twyla/.gitignore").is_file());
    assert!(site_root.join(".twyla/templates").is_dir());

    // 2. Offline reuse on same remote + same default ref (broken URL rewrite proves zero fetch!).
    assert_build(
        "https://github.com/twyla-test/theme.git",
        false,
        &offline_prefix,
        "THEME-V3",
    );

    // 3. Offline reuse with nested `:subdir` on same requested ref (`#:themes/nested/deep`).
    assert_build(
        "https://github.com/twyla-test/theme.git#:themes/nested/deep",
        false,
        &offline_prefix,
        "DEEP-V3",
    );

    let first_snapshot = fs::read_dir(site_root.join(".twyla/templates"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path()
        .read_dir()
        .unwrap()
        .map(|entry| entry.unwrap().path().join("lib.typ"))
        .find(|path| path.is_file())
        .unwrap();
    let first_source = fs::read_to_string(&first_snapshot).unwrap();

    // 4. Advance remote `main` to v4: without `--update-template` keeps cached v3;
    //    with `--update-template` fetches v4.
    write(
        &work,
        "lib.typ",
        "#let root-template(body) = html.div(class: \"THEME-V4\", body)",
    );
    git(&work, &["add", "."]);
    git(&work, &["commit", "-m", "v4"]);
    git(&work, &["push", "origin", "main"]);

    assert_build(
        "https://github.com/twyla-test/theme.git",
        false,
        &online_prefix,
        "THEME-V3",
    );
    assert_build(
        "https://github.com/twyla-test/theme.git",
        true,
        &online_prefix,
        "THEME-V4",
    );

    // A server using the previous snapshot must still see its original files.
    assert_eq!(fs::read_to_string(first_snapshot).unwrap(), first_source);

    // 5. Switch to tag via `github:owner/repo#v1.0` shorthand -> fetches v1.
    assert_build(
        "github:twyla-test/theme#v1.0",
        false,
        &online_prefix,
        "THEME-V1",
    );

    // 6. Switch to branch with slash + subdir via `github.com/owner/repo#release/v2:themes/alt`.
    assert_build(
        "github.com/twyla-test/theme#release/v2:themes/alt",
        false,
        &online_prefix,
        "ALT-V2",
    );

    // 7. Switch to commit hash (`#sha_v1`) -> fetches v1.
    assert_build(
        &format!("https://github.com/twyla-test/theme.git#{sha_v1}"),
        false,
        &online_prefix,
        "THEME-V1",
    );

    // 8. Switch BACK to default branch (`remote` alone, even though checkout is detached) -> fetches v4.
    assert_build(
        "https://github.com/twyla-test/theme.git",
        false,
        &online_prefix,
        "THEME-V4",
    );

    // 9. Switch BACK to previously used ref (`#v1.0`) -> fetches v1.
    assert_build(
        "https://github.com/twyla-test/theme.git#v1.0",
        false,
        &online_prefix,
        "THEME-V1",
    );

    // 10. Failed fetch (nonexistent ref) fails cleanly AND preserves the previous
    //     checkout/state so offline reuse on `#v1.0` still succeeds.
    let bad = run_twyla_build(
        ws.path(),
        &site_root,
        &out_dir,
        "https://github.com/twyla-test/theme.git#no-such-ref",
        false,
        Some(&online_prefix),
    );
    assert!(!bad.status.success(), "nonexistent ref must fail");
    assert_build(
        "https://github.com/twyla-test/theme.git#v1.0",
        false,
        &offline_prefix,
        "THEME-V1",
    );

    // 11. Missing subdir or subdir without `lib.typ` fails cleanly.
    let missing_sub = run_twyla_build(
        ws.path(),
        &site_root,
        &out_dir,
        "https://github.com/twyla-test/theme.git#v1.0:themes/missing",
        false,
        Some(&offline_prefix),
    );
    assert!(!missing_sub.status.success());
    let missing_lib = run_twyla_build(
        ws.path(),
        &site_root,
        &out_dir,
        "https://github.com/twyla-test/theme.git#v1.0:themes",
        false,
        Some(&offline_prefix),
    );
    assert!(!missing_lib.status.success());
    assert!(
        String::from_utf8_lossy(&missing_lib.stderr).contains("lib.typ"),
        "expected lib.typ error: {}",
        String::from_utf8_lossy(&missing_lib.stderr)
    );

    // Verify only one remote cache directory was created under `.twyla/templates/`
    // (all refs/subdirs/shorthands for the same remote share one keyed slot).
    let slots: Vec<PathBuf> = fs::read_dir(site_root.join(".twyla/templates"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    assert_eq!(slots.len(), 1, "expected 1 remote slot, got {slots:?}");
}

#[test]
fn wrapper_sees_final_metadata_without_retroactive_body_styles() {
    let (ctx, _dir) = site(&[
        (
            "templates/lib.typ",
            r#"#let root-template(body) = context [#if document.extra == none and document.title == [Later] [FINAL] #body]"#,
        ),
        (
            "content/main.typ",
            r#"#context if document.title == none [EARLY]
#set document(title: [Later], extra: none)
#context if document.title == [Later] [LATE]"#,
        ),
    ]);
    let outputs = render_site(&ctx).unwrap();
    let html = page(&outputs, "index.html");
    for marker in ["FINAL", "EARLY", "LATE"] {
        assert!(html.contains(marker), "{html}");
    }
}

#[cfg(unix)]
#[test]
fn watch_recovers_after_denied_template_import_is_repaired() {
    use std::os::unix::fs::symlink;
    let (mut ctx, dir) = site(&[("content/main.typ", "Body"), ("outside.typ", "Outside")]);
    let theme = tempfile::tempdir().unwrap();
    let root = theme.path().canonicalize().unwrap();
    write(&root, "lib.typ", "#import \"part.typ\": *");
    let link = root.join("part.typ");
    symlink(dir.path().join("outside.typ"), &link).unwrap();
    ctx.template = Some(root.clone());
    let mut session = RenderSession::new(&ctx).unwrap();
    let failed = session.render();
    assert!(failed.result.is_err());
    assert!(failed.watch.contains(&link));
    fs::remove_file(&link).unwrap();
    write(
        &root,
        "part.typ",
        "#let root-template(body) = [REPAIRED #body]",
    );
    let outputs = session.render().result.unwrap();
    assert!(page(&outputs, "index.html").contains("REPAIRED"));
}
