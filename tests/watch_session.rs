//! Session-driven watcher integration tests moved out of `twyla-watch` because
//! they exercise `DevSession` and `TwylaContext` together with `Watcher`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::time::{Duration, SystemTime};

use notify::event::{DataChange, ModifyKind, RemoveKind};
use notify::{Event, EventKind};

use twyla::ledger::FINE_RACY_WINDOW;
use twyla::project::TwylaContext;
use twyla::session::DevSession;
use twyla::watch::{Backend, Watcher};
use twyla_core::fs::{ChangedPaths, Stamp};

#[derive(Default)]
struct Fake {
    refuse: Vec<PathBuf>,
}

impl Backend for Fake {
    fn watch(&mut self, path: &Path) -> notify::Result<()> {
        if self.refuse.iter().any(|p| p == path) {
            return Err(notify::Error::io(io::Error::from(
                io::ErrorKind::PermissionDenied,
            )));
        }
        Ok(())
    }

    fn unwatch(&mut self, _path: &Path) -> notify::Result<()> {
        Ok(())
    }
}

type Tx = Sender<notify::Result<Event>>;

fn fake() -> (Watcher<Fake>, Tx) {
    fake_with(Fake::default())
}

fn fake_with(backend: Fake) -> (Watcher<Fake>, Tx) {
    let (tx, rx) = mpsc::channel();
    (Watcher::with_backend(backend, rx), tx)
}

fn event(kind: EventKind, path: &Path) -> notify::Result<Event> {
    Ok(Event::new(kind).add_path(path.to_path_buf()))
}

fn set_mtime(path: &Path, mtime: SystemTime) {
    fs::File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(mtime)
        .unwrap();
}

/// A temp-dir site for session-driven watcher tests.
fn session_site(files: &[(&str, &str)]) -> (PathBuf, tempfile::TempDir, DevSession) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::create_dir(root.join("content")).unwrap();
    for (rel, contents) in files {
        fs::write(root.join(rel), contents).unwrap();
    }
    let ctx = TwylaContext::new(&root, None).unwrap();
    let session = DevSession::new(&ctx).unwrap();
    (root, dir, session)
}

/// Drive `rounds` rebuilds through `w` and assert the loop is idle: no
/// `update` re-check queues a rebuild and no poll sees a change.
fn assert_idle(session: &mut DevSession, w: &mut Watcher<Fake>, rounds: usize) {
    for round in 0..rounds {
        let r = session.rebuild();
        w.update(&r.watch).unwrap();
        assert!(
            w.pending().is_empty(),
            "round {round}: re-check queued a rebuild: {:?}",
            w.pending()
        );
        let polled = w.poll_once();
        assert!(
            polled.is_empty(),
            "round {round}: poll saw a change: {polled:?}"
        );
    }
}

/// Regression (rev 1b): a failed rebuild retained an import's old `File`
/// stamp after the import was deleted, so every `update` re-check saw a
/// change, queued a rebuild, which failed the same way — forever, with no
/// filesystem events. The retained path must go idle, then wake when it
/// reappears.
#[test]
fn failed_rebuild_with_deleted_retained_import_goes_idle() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::create_dir(root.join("content")).unwrap();
    let main = root.join("content/main.typ");
    let lib = root.join("content/_lib.typ");
    fs::write(&main, "#import \"_lib.typ\": x\n#x").unwrap();
    fs::write(&lib, "#let x = [lib]").unwrap();
    let ctx = TwylaContext::new(&root, None).unwrap();
    let mut session = DevSession::new(&ctx).unwrap();
    let (mut w, tx) = fake();

    let r1 = session.rebuild();
    assert!(r1.result.is_ok());
    assert!(matches!(r1.watch.paths.get(&lib), Some(Stamp::File { .. })));
    w.update(&r1.watch).unwrap();

    // Break main.typ before it reaches the import, and delete the import.
    std::thread::sleep(Duration::from_millis(10));
    fs::write(&main, "#oops-undefined\n#import \"_lib.typ\": x").unwrap();
    fs::remove_file(&lib).unwrap();
    tx.send(event(
        EventKind::Modify(ModifyKind::Data(DataChange::Any)),
        &main,
    ))
    .unwrap();
    tx.send(event(EventKind::Remove(RemoveKind::File), &lib))
        .unwrap();
    let changed = w.wait().unwrap();
    assert!(changed.paths.contains(&lib));

    // Two failed rounds: neither may leave anything to rebuild for.
    for _ in 0..2 {
        let r = session.rebuild();
        assert!(r.result.is_err());
        assert_eq!(r.watch.paths.get(&lib), Some(&Stamp::Missing));
        w.update(&r.watch).unwrap();
        assert!(
            w.pending().is_empty(),
            "re-check queued a rebuild: {:?}",
            w.pending()
        );
        let polled = w.poll_once();
        assert!(polled.is_empty(), "poll reported a change: {polled:?}");
    }

    // The import reappearing wakes the loop.
    fs::write(&lib, "#let x = [back]").unwrap();
    let polled = w.poll_once();
    assert!(polled.paths.contains(&lib), "{polled:?}");
}

/// Regression (rev 1c): a dependency with an mtime in the future (clock skew)
/// used to be stamped `Unknown` on every rebuild, which never matches, so
/// every `update` queued another rebuild — a tight loop with no filesystem
/// change. With read-time stamps it's merely *racy*: the watcher verifies it
/// by hash, which matches, so the loop goes idle (here: immediately; the
/// contract is at most one extra rebuild).
#[test]
fn future_mtime_dependency_goes_idle() {
    let (root, _dir, mut session) = session_site(&[
        (
            "content/main.typ",
            "#import \"_lib.typ\": x\n#x\n#context asset.sass(\"main.scss\").url()",
        ),
        ("content/_lib.typ", "#let x = [lib]"),
        ("content/main.scss", ".a { color: red; }"),
    ]);
    let future = SystemTime::now() + Duration::from_secs(3600);
    for f in ["content/_lib.typ", "content/main.scss"] {
        set_mtime(&root.join(f), future);
    }
    // Clear of the racy window (setting the mtime moved the ctime).
    std::thread::sleep(FINE_RACY_WINDOW + Duration::from_millis(10));
    // Refused paths are polled, the case the review found looping.
    let (mut w, _tx) = fake_with(Fake {
        refuse: vec![
            root.join("content/_lib.typ"),
            root.join("content/main.scss"),
        ],
    });

    let mut extra = 0;
    for round in 0..3 {
        let r = session.rebuild();
        assert!(r.result.is_ok(), "round {round}");
        w.update(&r.watch).unwrap();
        let polled = w.poll_once();
        assert!(
            polled.is_empty(),
            "round {round}: poll saw a change: {polled:?}"
        );
        if !w.pending().is_empty() {
            extra += 1;
            let _ = w.take_pending();
        }
    }
    assert!(extra <= 1, "{extra} extra rebuilds: not idle");
    assert_eq!(session.resolver.stats.builds, 1, "asset rebuilt");
    // Rev 2b: and it's not re-read either. Raciness keys off the ctime, so a
    // future mtime doesn't put the stylesheet up for a re-hash every compile.
    assert_eq!(
        session.resolver.stats.content_reads, 1,
        "future-mtime dependency re-read on unchanged rebuilds"
    );
}

/// Rev 2b finding 1: `asset.file` on a directory opens fine and fails on the
/// read (`EISDIR`). That failure used to be recorded as an *abandoned* read
/// (`Unknown`): every compile evicted and rebuilt the asset, and a polled
/// path re-queued a rebuild on every update. It's a stable failure: one
/// failed build, then idle.
#[cfg(unix)]
#[test]
fn asset_file_on_a_directory_fails_once_then_idles() {
    let (root, _dir, mut session) =
        session_site(&[("content/main.typ", "#context asset.file(\"data\").url()")]);
    let data = root.join("content/data");
    fs::create_dir(&data).unwrap();
    let (mut w, _tx) = fake_with(Fake {
        refuse: vec![data.clone()],
    });
    let r = session.rebuild();
    assert!(r.result.is_err());
    w.update(&r.watch).unwrap();
    assert!(w.is_polled(&data));
    let _ = w.take_pending();

    assert_idle(&mut session, &mut w, 3);
    assert_eq!(session.resolver.stats.builds, 1, "failed asset rebuilt");
}

/// Rev 2b finding 2: grass probes `_partial.scss` and then reads it. After a
/// `touch`, revalidation restamps the read; the probe's observation must
/// still merge with it — it used to merge into `Unknown` on every rebuild,
/// which a polled partial turned into a rebuild loop.
#[test]
fn touched_sass_partial_does_not_loop() {
    let (root, _dir, mut session) = session_site(&[
        (
            "content/main.typ",
            "#context asset.sass(\"main.scss\").url()",
        ),
        ("content/main.scss", "@use \"partial\";\n.a { color: red; }"),
        ("content/_partial.scss", ".b { color: blue; }"),
    ]);
    let partial = root.join("content/_partial.scss");
    let (mut w, _tx) = fake_with(Fake {
        refuse: vec![partial.clone(), root.join("content/main.scss")],
    });
    let r = session.rebuild();
    assert!(r.result.is_ok());
    assert!(
        matches!(r.watch.paths.get(&partial), Some(Stamp::File { .. })),
        "probe + read should merge to the read: {:?}",
        r.watch.paths.get(&partial)
    );
    w.update(&r.watch).unwrap();
    let _ = w.take_pending();

    std::thread::sleep(FINE_RACY_WINDOW);
    set_mtime(&partial, SystemTime::now() - Duration::from_secs(60));
    std::thread::sleep(FINE_RACY_WINDOW + Duration::from_millis(10));
    let polled = w.poll_once();
    assert!(
        polled.paths.contains(&partial),
        "touch not seen: {polled:?}"
    );

    assert_idle(&mut session, &mut w, 3);
    assert_eq!(
        session.resolver.stats.builds, 1,
        "touch rebuilt the stylesheet"
    );
}

/// Rev 2b finding 3: a failure's baseline is the state *before* the failed
/// access, so a fix that lands between the failure and the watcher
/// subscribing is reported by the first `update` — here the missing file
/// being created, and (unix) an unreadable file being `chmod`ed back.
#[test]
fn fix_between_failure_and_subscribe_is_reported() {
    let (root, _dir, mut session) = session_site(&[(
        "content/main.typ",
        "#context asset.file(\"data.txt\").url()",
    )]);
    let data = root.join("content/data.txt");
    let r = session.rebuild();
    assert!(r.result.is_err());
    fs::write(&data, "data").unwrap();
    let (mut w, _tx) = fake();
    w.update(&r.watch).unwrap();
    assert!(w.pending().paths.contains(&data), "{:?}", w.pending());
    assert!(session.rebuild().result.is_ok());

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&data, fs::Permissions::from_mode(0o000)).unwrap();
        if fs::read(&data).is_ok() {
            return; // running as root: permissions aren't enforced
        }
        let r = session.rebuild();
        assert!(r.result.is_err(), "expected a permission failure");
        fs::set_permissions(&data, fs::Permissions::from_mode(0o644)).unwrap();
        let (mut w, _tx) = fake();
        w.update(&r.watch).unwrap();
        assert!(
            w.pending().paths.contains(&data),
            "chmod missed: {:?}",
            w.pending()
        );
        assert!(session.rebuild().result.is_ok());
    }
}

/// Regression (rev 1c): a subscribed dependency becomes unreadable, the
/// build fails on it, then `chmod` restores it. That's a metadata-only event,
/// which the watcher filters as noise — so nothing ever rebuilt. While the
/// last build failed, metadata events count; and the permission bits are part
/// of the stamp, so the asset ledger sees the `chmod` as a change.
#[cfg(unix)]
#[test]
fn permission_restore_after_failed_build_rebuilds() {
    use notify::event::MetadataKind;
    use std::os::unix::fs::PermissionsExt;

    let (root, _dir, mut session) = session_site(&[
        (
            "content/main.typ",
            "#context asset.sass(\"main.scss\").url()",
        ),
        ("content/main.scss", ".a { color: red; }"),
        ("content/other.typ", "#import \"_lib.typ\": x\n#x"),
        ("content/_lib.typ", "#let x = [lib]"),
    ]);
    let r1 = session.rebuild();
    assert!(r1.result.is_ok());
    let (mut w, _tx) = fake();
    w.update(&r1.watch).unwrap();
    let metadata = |p: &Path| {
        event(
            EventKind::Modify(ModifyKind::Metadata(MetadataKind::Permissions)),
            p,
        )
    };

    // A successful build: metadata events are noise.
    let mut changed = ChangedPaths::default();
    w.handle_event(metadata(&root.join("content/main.scss")), &mut changed)
        .unwrap();
    assert!(changed.is_empty(), "{changed:?}");

    for broken in ["content/main.scss", "content/_lib.typ"] {
        let path = root.join(broken);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
        if fs::read(&path).is_ok() {
            fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
            return; // running as root: permissions aren't enforced
        }
        // `chmod` alone changes no stamp, so a cached asset stays valid
        // (rightly: its bytes didn't change). Also bump the mtime so the next
        // build re-reads the file and fails on it.
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        set_mtime(&path, SystemTime::now() - Duration::from_secs(60));
        fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
        let r = session.rebuild();
        assert!(r.result.is_err(), "{broken}: expected a read failure");
        assert!(r.watch.failed);
        assert!(r.watch.contains(&path), "{broken} not watched");
        w.update(&r.watch).unwrap();
        assert!(w.pending().is_empty(), "{broken}: {:?}", w.pending());

        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        let mut changed = ChangedPaths::default();
        w.handle_event(metadata(&path), &mut changed).unwrap();
        assert!(changed.paths.contains(&path), "{broken}: chmod ignored");

        let r = session.rebuild();
        assert!(r.result.is_ok(), "{broken}: still failing after chmod");
        w.update(&r.watch).unwrap();
    }
}
