use std::str::FromStr;

use serde_json::json;
use typst::foundations::Bytes;
use typst::syntax::package::PackageSpec;
use typst::syntax::{FileId, RootedPath, VirtualPath, VirtualRoot};

use super::*;
use crate::asset::{AssetSource, image, sass, svg};

fn project(path: &str) -> FileId {
    FileId::new(RootedPath::new(
        VirtualRoot::Project,
        VirtualPath::new(path).unwrap(),
    ))
}

/// The serialized form *is* the on-disk key, so it's pinned here: a change
/// to any of these is a cache format change (bump
/// `FORMAT_VERSION`), not a refactor.
#[test]
fn spec_json_is_pinned() {
    let cases = [
        (
            AssetSpec::File {
                file: project("static/a.png"),
            },
            json!({"kind": "file", "file": {"package": null, "path": "/static/a.png"}}),
        ),
        (
            AssetSpec::Sass {
                source: AssetSource::File(project("style/main.scss")),
                format: sass::Format::Auto,
                minify: true,
            },
            json!({
                "kind": "sass",
                "source": {"file": {"package": null, "path": "/style/main.scss"}},
                "format": "auto",
                "minify": true,
            }),
        ),
        (
            AssetSpec::Raw {
                bytes: Bytes::new(b"hi".to_vec()),
                ext: Some("txt".into()),
            },
            json!({
                "kind": "raw",
                "bytes": "sha256:8f434346648f6b96df89dda901c5176b10a6d83961dd3c1ac88b59b2dc327aa4",
                "ext": "txt",
            }),
        ),
        (
            AssetSpec::Svg {
                source: AssetSource::Bytes(Bytes::new(b"hi".to_vec())),
                minify: false,
                id: svg::SvgId::Fixed("logo".into()),
            },
            json!({
                "kind": "svg",
                "source": {"bytes": "sha256:8f434346648f6b96df89dda901c5176b10a6d83961dd3c1ac88b59b2dc327aa4"},
                "minify": false,
                "id": {"fixed": "logo"},
            }),
        ),
        (
            AssetSpec::Image {
                source: AssetSource::File(FileId::new(RootedPath::new(
                    VirtualRoot::Package(PackageSpec::from_str("@preview/pkg:1.2.3").unwrap()),
                    VirtualPath::new("img/x.jpg").unwrap(),
                ))),
                width: Some(640),
                height: None,
                fit: image::Fit::Cover,
                filter: image::Filter::CatmullRom,
                format: image::Format::Explicit(image::OutputFormat::Avif),
                quality: 80,
            },
            json!({
                "kind": "image",
                "source": {"file": {"package": "@preview/pkg:1.2.3", "path": "/img/x.jpg"}},
                "width": 640,
                "height": null,
                "fit": "cover",
                "filter": "catmull-rom",
                "format": {"explicit": "avif"},
                "quality": 80,
            }),
        ),
    ];
    for (spec, expected) in cases {
        let key = SpecKey::new(&spec);
        assert_eq!(key.json, expected, "{spec:?}");
        assert!(spec.is_stable());
    }
}

/// The key is a function of the serialized spec alone — in particular not
/// of `FileId` interning order, which differs from process to process.
#[test]
fn key_ignores_interning_order() {
    // Intern a fresh id first, so the ids below get different raw numbers
    // than they would otherwise; the keys can't tell.
    let _ = project("cache-test/padding.png");
    let a = SpecKey::new(&AssetSpec::File {
        file: project("cache-test/a.png"),
    });
    let expected = json!({"kind": "file", "file": {"package": null, "path": "/cache-test/a.png"}});
    assert_eq!(a.json, expected);
    let bytes = serde_json::to_vec(&expected).unwrap();
    assert_eq!(a.hex, hex::encode(&Sha256::digest(&bytes)[..16]));
    assert_eq!(a.hex.len(), 32);
}

/// Inline `asset.typst` content keys apart from other content within a run,
/// but is marked unstable so no later run trusts it.
#[test]
fn inline_content_is_an_unstable_placeholder() {
    use crate::asset::typst_doc::{Format, TypstInput};
    use typst::foundations::NativeElement;
    use typst::text::TextElem;
    let spec = |text: &str| AssetSpec::Typst {
        input: TypstInput::Content(TextElem::new(text.into()).pack()),
        format: Format::Svg,
        ppi: 0,
        minify: false,
    };
    let (a, b) = (spec("a"), spec("b"));
    assert!(!a.is_stable());
    let (ka, kb) = (SpecKey::new(&a), SpecKey::new(&b));
    assert_ne!(ka.hex, kb.hex);
    assert_eq!(ka, SpecKey::new(&spec("a")));
    assert!(ka.json["input"]["content"]["unstable-hash"].is_string());
}

// ---------------------------------------------------------------------------
// Object store
// ---------------------------------------------------------------------------

fn digest(bytes: &[u8]) -> [u8; 32] {
    crate::ledger::sha256(bytes)
}

#[test]
fn put_files_a_read_only_object_once() {
    let dir = tempfile::tempdir().unwrap();
    let store = ObjectStore::new(dir.path().join(".twyla/cache"));
    let sha = digest(b"body");
    let path = store.put(b"body", &sha).unwrap();
    assert_eq!(path, store.path(&sha));
    assert_eq!(std::fs::read(&path).unwrap(), b"body");
    assert!(std::fs::metadata(&path).unwrap().permissions().readonly());
    // Content-addressed: putting it again is a no-op, not a rewrite.
    let stamp = crate::watch::Stamp::now(&path);
    assert_eq!(store.put(b"body", &sha).unwrap(), path);
    assert_eq!(crate::watch::Stamp::now(&path), stamp);
    // No temporaries left behind.
    let siblings: Vec<_> = std::fs::read_dir(path.parent().unwrap()).unwrap().collect();
    assert_eq!(siblings.len(), 1);
    // `.twyla/` ignores itself.
    let ignore = std::fs::read_to_string(dir.path().join(".twyla/.gitignore")).unwrap();
    assert!(ignore.lines().any(|line| line == "*"));
}

#[test]
fn absorb_moves_outputs_into_the_store() {
    use crate::asset::{Companion, CompanionKind};
    let dir = tempfile::tempdir().unwrap();
    let store = ObjectStore::new(dir.path().join("cache"));
    let mut built = Built {
        emit: Emit::Bytes(Bytes::new(b"main".to_vec())),
        sha256: digest(b"main"),
        ext: Some("js".into()),
        stem: None,
        dimensions: None,
        elem_id: None,
        output_path: None,
        companions: vec![Companion {
            path: "assets/chunk.js".into(),
            emit: Emit::Bytes(Bytes::new(b"chunk".to_vec())),
            sha256: digest(b"chunk"),
            kind: CompanionKind::Chunk,
        }],
        preload: Vec::new(),
    };
    store.absorb(&mut built);
    assert_eq!(built.emit, Emit::Object(store.path(&digest(b"main"))));
    assert_eq!(
        built.companions[0].emit,
        Emit::Object(store.path(&digest(b"chunk")))
    );
    assert_eq!(built.emit.read().unwrap().as_slice(), b"main");
}

/// An unwritable cache keeps the bytes in memory rather than failing.
#[test]
fn absorb_keeps_bytes_when_the_store_is_unwritable() {
    let dir = tempfile::tempdir().unwrap();
    // A file where the cache dir should be.
    std::fs::write(dir.path().join("cache"), "").unwrap();
    let store = ObjectStore::new(dir.path().join("cache"));
    let mut emit = Emit::Bytes(Bytes::new(b"x".to_vec()));
    store.absorb_emit(&mut emit, &digest(b"x"));
    assert!(matches!(emit, Emit::Bytes(_)));
}

/// What a compile hands out holds no output bytes.
#[test]
fn resolved_assets_hold_no_bytes() {
    use crate::render::RenderWorld;
    use crate::resolver::Resolver;
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("content")).unwrap();
    std::fs::write(
        dir.path().join("content/main.typ"),
        "#context asset.sass(\"main.scss\").url()",
    )
    .unwrap();
    std::fs::write(dir.path().join("content/main.scss"), "a { b: c }").unwrap();
    let ctx = crate::project::TwylaContext::new(dir.path(), None).unwrap();
    let world = RenderWorld::new(&ctx).unwrap();
    let outputs = world.compile_bundle(&mut Resolver::new(&ctx)).unwrap();
    let asset = outputs.assets().next().unwrap();
    let Emit::Object(path) = &asset.built.emit else {
        panic!("expected a stored object, got {:?}", asset.built.emit);
    };
    assert!(path.starts_with(ctx.cache_dir()));
    assert_eq!(
        crate::ledger::sha256(&std::fs::read(path).unwrap()),
        asset.built.sha256
    );
}

// ---------------------------------------------------------------------------
// Linking into the output dir
// ---------------------------------------------------------------------------

#[cfg(unix)]
#[test]
fn build_links_objects_and_rebuilds_over_them() {
    use std::os::unix::fs::MetadataExt;

    use crate::build::{Build, run};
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
    let store = ObjectStore::new(ctx.cache_dir());

    build();
    let css = std::fs::read(out.join("main.css")).unwrap();
    let object = store.path(&digest(&css));
    let ino = |p: &Path| std::fs::metadata(p).unwrap().ino();
    assert_eq!(ino(&out.join("main.css")), ino(&object), "hard-linked");
    // Rebuilding unchanged is a no-op for the link.
    build();
    assert_eq!(ino(&out.join("main.css")), ino(&object));

    // A changed stylesheet replaces the output; the old object is untouched.
    std::fs::write(root.join("content/main.scss"), "a { b: d }").unwrap();
    build();
    let css2 = std::fs::read(out.join("main.css")).unwrap();
    assert_ne!(css2, css);
    assert_eq!(std::fs::read(&object).unwrap(), css);
    assert_eq!(
        ino(&out.join("main.css")),
        ino(&store.path(&digest(&css2)))
    );
    // No temporaries left in the output dir.
    let litter: Vec<_> = std::fs::read_dir(&out)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.starts_with(".tmp-"))
        .collect();
    assert!(litter.is_empty(), "{litter:?}");
}
