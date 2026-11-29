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
    let store = Cache::new(dir.path(), dir.path().join(".twyla/cache"));
    let sha = digest(b"body");
    let path = store.put(b"body", &sha).unwrap();
    assert_eq!(path, store.object_path(&sha));
    assert_eq!(std::fs::read(&path).unwrap(), b"body");
    assert!(std::fs::metadata(&path).unwrap().permissions().readonly());
    // Content-addressed: putting it again just touches it (restarting its
    // grace period), not a rewrite.
    let then = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
    std::fs::File::open(&path)
        .unwrap()
        .set_modified(then)
        .unwrap();
    assert_eq!(store.put(b"body", &sha).unwrap(), path);
    assert_eq!(std::fs::read(&path).unwrap(), b"body");
    assert!(std::fs::metadata(&path).unwrap().modified().unwrap() > then);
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
    let store = Cache::new(dir.path(), dir.path().join("cache"));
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
    assert_eq!(
        built.emit,
        Emit::Object(store.object_path(&digest(b"main")))
    );
    assert_eq!(
        built.companions[0].emit,
        Emit::Object(store.object_path(&digest(b"chunk")))
    );
    assert_eq!(built.emit.read().unwrap().as_slice(), b"main");
}

/// An unwritable cache keeps the bytes in memory rather than failing.
#[test]
fn absorb_keeps_bytes_when_the_store_is_unwritable() {
    let dir = tempfile::tempdir().unwrap();
    // A file where the cache dir should be.
    std::fs::write(dir.path().join("cache"), "").unwrap();
    let store = Cache::new(dir.path(), dir.path().join("cache"));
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
    assert!(path.starts_with(&ctx.cache_dir));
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
    let store = Cache::new(&ctx.root, ctx.cache_dir.clone());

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

/// A file already at a temporary name (a crashed run's, or a site output
/// that looks like one) is skipped for another name, never truncated or
/// deleted.
#[test]
fn replace_via_temp_never_clobbers_a_taken_name() {
    let dir = tempfile::tempdir().unwrap();
    let dest = dir.path().join("out.txt");
    let mut squatted = None;
    super::replace_via_temp(&dest, |tmp| {
        if squatted.is_none() {
            std::fs::write(tmp, "not ours").unwrap();
            squatted = Some(tmp.to_path_buf());
        }
        super::create_new(tmp)?.write_all(b"ours")
    })
    .unwrap();
    assert_eq!(std::fs::read_to_string(&dest).unwrap(), "ours");
    let squatted = squatted.unwrap();
    assert_eq!(std::fs::read_to_string(&squatted).unwrap(), "not ours");
}

// ---------------------------------------------------------------------------
// Persistent entries
// ---------------------------------------------------------------------------

mod restart {
    use std::time::Duration;

    use super::Cache;

    use typst::diag::SourceDiagnostic;

    use crate::project::TwylaContext;
    use crate::render::RenderWorld;
    use crate::resolver::Resolver;

    /// A project with one sass asset, plus `extra` files.
    fn project(main: &str, extra: &[(&str, &str)]) -> (TwylaContext, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("content")).unwrap();
        std::fs::write(dir.path().join("content/main.typ"), main).unwrap();
        for (rel, contents) in extra {
            std::fs::write(dir.path().join(rel), contents).unwrap();
        }
        let ctx = TwylaContext::new(dir.path(), None).unwrap();
        (ctx, dir)
    }

    const SASS: &str = "#context asset.sass(\"main.scss\").url()";

    /// One run of twyla: a fresh world and resolver over the same project
    /// (and so the same on-disk cache). Returns the emitted assets, how many builds
    /// ran, and the warnings.
    fn run(ctx: &TwylaContext) -> (String, usize, Vec<SourceDiagnostic>) {
        run_with(ctx, &mut Resolver::new(ctx))
    }

    /// [`run`] with a given resolver (and so the same cache run).
    fn run_with(
        ctx: &TwylaContext,
        resolver: &mut Resolver,
    ) -> (String, usize, Vec<SourceDiagnostic>) {
        resolver.stats = Default::default();
        let world = RenderWorld::new(ctx).unwrap();
        let main = super::project("content/main.typ");
        let warned = crate::compile::compile_bundle(
            ctx,
            &world,
            &[main],
            resolver,
            &crate::progress::hidden(),
        );
        let bundle = warned.output.expect("compile failed");
        let assets = bundle
            .assets
            .iter()
            .map(|(path, asset)| format!("{path} {}", hex::encode(asset.built.sha256)))
            .collect::<Vec<_>>()
            .join("\n");
        (assets, resolver.stats.builds, warned.warnings.to_vec())
    }

    /// Every entry file, for tampering with.
    fn entries(ctx: &TwylaContext) -> Vec<std::path::PathBuf> {
        let mut out = Vec::new();
        let Ok(shards) = std::fs::read_dir(ctx.cache_dir.join("entries")) else {
            return out;
        };
        for shard in shards {
            for entry in std::fs::read_dir(shard.unwrap().path()).unwrap() {
                out.push(entry.unwrap().path());
            }
        }
        out
    }

    fn edit_entry(ctx: &TwylaContext, edit: impl Fn(&mut serde_json::Value)) {
        let [path] = entries(ctx).try_into().unwrap();
        let mut json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        edit(&mut json);
        std::fs::write(&path, serde_json::to_vec(&json).unwrap()).unwrap();
    }

    #[test]
    fn a_restart_reuses_valid_entries() {
        let (ctx, _dir) = project(SASS, &[("content/main.scss", "a { b: c }")]);
        let (first, builds, _) = run(&ctx);
        assert_eq!(builds, 1);
        assert_eq!(entries(&ctx).len(), 1);
        let (second, builds, _) = run(&ctx);
        assert_eq!(builds, 0, "loaded from the cache");
        assert_eq!(second, first);
    }

    /// An edit made while no twyla was running is caught by revalidation.
    #[test]
    fn an_edit_between_runs_rebuilds() {
        let (ctx, dir) = project(SASS, &[("content/main.scss", "a { b: c }")]);
        let (first, ..) = run(&ctx);
        std::thread::sleep(Duration::from_millis(10));
        std::fs::write(dir.path().join("content/main.scss"), "a { b: d }").unwrap();
        let (second, builds, _) = run(&ctx);
        assert_eq!(builds, 1);
        assert_ne!(second, first);
        // ... and the rebuilt entry is reused in turn.
        assert_eq!(run(&ctx).1, 0);
    }

    /// Anything off about an entry makes it a miss, never an error.
    #[test]
    fn a_bad_entry_is_a_miss() {
        type Tamper = fn(&TwylaContext);
        let cases: [(&str, Tamper); 5] = [
            ("format", |ctx| {
                edit_entry(ctx, |json| json["format"] = 999.into());
            }),
            ("twyla version", |ctx| {
                edit_entry(ctx, |json| json["twyla"] = "0.0.0-other".into());
            }),
            // Another spec stored under this key: a hash collision.
            ("spec", |ctx| {
                edit_entry(ctx, |json| json["spec"]["minify"] = "tampered".into());
            }),
            ("garbage", |ctx| {
                let [path] = entries(ctx).try_into().unwrap();
                std::fs::write(path, "{ not json").unwrap();
            }),
            ("missing object", |ctx| {
                let objects = ctx.cache_dir.join("objects");
                std::fs::remove_dir_all(objects).unwrap();
            }),
        ];
        for (name, tamper) in cases {
            let (ctx, _dir) = project(SASS, &[("content/main.scss", "a { b: c }")]);
            let (first, ..) = run(&ctx);
            tamper(&ctx);
            let (second, builds, _) = run(&ctx);
            assert_eq!(builds, 1, "{name}: rebuilt");
            assert_eq!(second, first, "{name}");
            assert_eq!(run(&ctx).1, 0, "{name}: the entry was rewritten");
        }
    }

    /// A checkout copied along with its `.twyla` doesn't trust the copied
    /// entries: their deps are the original checkout's files, which may
    /// still be there, unchanged, when the copy is edited.
    #[test]
    fn a_copied_checkout_rebuilds() {
        let (ctx, dir) = project(SASS, &[("content/main.scss", "a { b: c }")]);
        let (first, ..) = run(&ctx);
        let copy = tempfile::tempdir().unwrap();
        let status = std::process::Command::new("cp")
            .arg("-a")
            .arg(format!("{}/.", dir.path().display()))
            .arg(copy.path())
            .status()
            .unwrap();
        assert!(status.success());
        std::fs::write(copy.path().join("content/main.scss"), "a { b: d }").unwrap();
        let copied = TwylaContext::new(copy.path(), None).unwrap();
        let (second, builds, _) = run(&copied);
        assert_eq!(builds, 1, "rebuilt in the copy");
        assert_ne!(second, first);
    }

    /// Inline `asset.typst` content gets an entry, in the run's own dir,
    /// but no later run trusts it, and the dir goes with the run.
    #[test]
    fn inline_content_is_never_loaded() {
        let (ctx, _dir) = project(INLINE, &[]);
        let mut resolver = Resolver::new(&ctx);
        assert_eq!(run_with(&ctx, &mut resolver).1, 1);
        assert_eq!(run_entries(&ctx).len(), 1);
        assert!(entries(&ctx).is_empty(), "not with the stable entries");
        drop(resolver);
        assert!(run_entries(&ctx).is_empty(), "removed with the run");
        assert_eq!(run(&ctx).1, 1, "rebuilt");
    }

    const INLINE: &str = "#context asset.typst([hi], format: \"svg\").url()";

    /// Every unstable entry, in any run's dir.
    fn run_entries(ctx: &TwylaContext) -> Vec<std::path::PathBuf> {
        let mut out = Vec::new();
        for run in std::fs::read_dir(ctx.cache_dir.join("runs"))
            .into_iter()
            .flatten()
        {
            let dir = run.unwrap().path().join("entries");
            for entry in std::fs::read_dir(dir).into_iter().flatten() {
                out.push(entry.unwrap().path());
            }
        }
        out
    }

    /// Make an object look like it was written two hours ago: past
    /// [`GRACE`](super::super::GRACE).
    fn age(path: &std::path::Path) {
        let then = std::time::SystemTime::now() - Duration::from_secs(2 * 60 * 60);
        std::fs::File::open(path)
            .unwrap()
            .set_modified(then)
            .unwrap();
    }

    /// Every object, aged.
    fn age_all(ctx: &TwylaContext) -> Vec<std::path::PathBuf> {
        let mut out = Vec::new();
        for shard in std::fs::read_dir(ctx.cache_dir.join("objects")).unwrap() {
            for object in std::fs::read_dir(shard.unwrap().path()).unwrap() {
                let path = object.unwrap().path();
                age(&path);
                out.push(path);
            }
        }
        out
    }

    /// A successful compile deletes the objects nothing refers to, once
    /// they're old enough, and keeps the rest.
    #[test]
    fn unreferenced_objects_are_collected() {
        let (ctx, _dir) = project(SASS, &[("content/main.scss", "a { b: c }")]);
        run(&ctx);
        let store = Cache::new(&ctx.root, ctx.cache_dir.clone());
        let [used] = age_all(&ctx).try_into().unwrap();
        let old = store.put(b"old", &super::digest(b"old")).unwrap();
        age(&old);
        let fresh = store.put(b"fresh", &super::digest(b"fresh")).unwrap();
        assert_eq!(run(&ctx).1, 0);
        assert!(used.exists(), "an entry refers to it");
        assert!(!old.exists(), "collected");
        assert!(fresh.exists(), "too new to collect");
    }

    /// Two specs that build identical bytes share an object, which outlives
    /// either one changing.
    #[test]
    fn a_shared_object_outlives_one_user() {
        let main = "#context asset.sass(\"a.scss\").url()\n#context asset.sass(\"b.scss\").url()";
        let (ctx, dir) = project(
            main,
            &[
                ("content/a.scss", "a { b: c }"),
                ("content/b.scss", "a { b: c }"),
            ],
        );
        assert_eq!(run(&ctx).1, 2);
        let [shared] = age_all(&ctx).try_into().unwrap();
        std::thread::sleep(Duration::from_millis(10));
        std::fs::write(dir.path().join("content/a.scss"), "a { b: d }").unwrap();
        assert_eq!(run(&ctx).1, 1);
        age_all(&ctx);
        assert_eq!(run(&ctx).1, 0);
        assert!(shared.exists(), "b's entry still refers to it");
    }

    /// Another twyla that's still running keeps the objects it holds, even
    /// those no entry refers to any more; once it's gone, they're collected.
    #[test]
    fn a_running_twyla_keeps_its_objects() {
        let (ctx, dir) = project(INLINE, &[]);
        // `File::lock` is per open file, so a second resolver in this
        // process looks like another process.
        let mut other = Resolver::new(&ctx);
        run_with(&ctx, &mut other);
        let held = age_all(&ctx);
        assert!(!held.is_empty());
        std::fs::write(
            dir.path().join("content/main.typ"),
            INLINE.replace("[hi]", "[bye]"),
        )
        .unwrap();
        run(&ctx);
        assert!(
            held.iter().all(|path| path.exists()),
            "the other run holds them"
        );
        drop(other);
        run(&ctx);
        assert!(held.iter().all(|path| !path.exists()), "collected");
        let runs: Vec<_> = std::fs::read_dir(ctx.cache_dir.join("runs"))
            .unwrap()
            .collect();
        assert!(runs.is_empty(), "no run dirs left: {runs:?}");
    }

    /// A run that died (its lock is free) loses its dir, and with it the
    /// claim on its objects.
    #[test]
    fn a_dead_runs_dir_is_removed() {
        let (ctx, _dir) = project(SASS, &[("content/main.scss", "a { b: c }")]);
        let store = Cache::new(&ctx.root, ctx.cache_dir.clone());
        let orphan = super::digest(b"orphan");
        let path = store.put(b"orphan", &orphan).unwrap();
        age(&path);
        let dead = ctx.cache_dir.join("runs/1-dead");
        std::fs::create_dir_all(&dead).unwrap();
        std::fs::write(ctx.cache_dir.join("runs/1-dead.lock"), "").unwrap();
        std::fs::write(
            dead.join("live.json"),
            serde_json::to_string(&[hex::encode(orphan)]).unwrap(),
        )
        .unwrap();
        run(&ctx);
        assert!(!dead.exists());
        assert!(!ctx.cache_dir.join("runs/1-dead.lock").exists());
        assert!(!path.exists());
    }

    /// A cached build's warnings come back as text, saying where from.
    #[test]
    fn warnings_survive_a_restart() {
        let (ctx, _dir) = project(
            "#context asset.svg(\"bad.svg\").url()",
            &[("content/bad.svg", "<svg><open></svg>")],
        );
        let (_, builds, warnings) = run(&ctx);
        assert_eq!(builds, 1);
        let original = warnings
            .iter()
            .find(|w| w.message.contains("svg"))
            .expect("the build warns")
            .message
            .clone();
        let (_, builds, warnings) = run(&ctx);
        assert_eq!(builds, 0);
        let replayed: Vec<_> = warnings.iter().map(|w| w.message.as_str()).collect();
        assert!(
            replayed.iter().any(|w| w.contains("svg /content/bad.svg")
                && w.contains("had a warning the last time it was built")
                && w.contains(original.as_str())),
            "{replayed:?}"
        );
    }

    /// A failed build leaves no entry, so the next run tries again.
    #[test]
    fn failures_are_not_stored() {
        let (ctx, dir) = project(SASS, &[("content/main.scss", "a { b: ")]);
        let world = RenderWorld::new(&ctx).unwrap();
        assert!(world.compile_bundle(&mut Resolver::new(&ctx)).is_err());
        assert!(entries(&ctx).is_empty());
        std::fs::write(dir.path().join("content/main.scss"), "a { b: c }").unwrap();
        assert_eq!(run(&ctx).1, 1);
    }
}
