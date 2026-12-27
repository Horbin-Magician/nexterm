use super::*;
use nexterm_session::manager::{
    Action, Item, Listing, Location, Outcome, Response, Sort, Transfer,
};
use zeroize::Zeroizing;

fn remote(p: &str) -> Location {
    Location::Remote(p.to_owned())
}
async fn run(s: &Session, action: Action) -> anyhow::Result<Response> {
    let job = s.manage(action)?;
    timeout(Duration::from_secs(50), job.result).await??
}
async fn list(s: &Session, path: Location) -> Listing {
    let Response::Listing(v) = run(s, Action::List(path)).await.unwrap() else {
        panic!()
    };
    v
}
fn pick(list: &Listing, name: &str) -> Item {
    list.items
        .iter()
        .find(|i| i.path.name() == name)
        .unwrap()
        .clone()
}

#[tokio::test]
#[ignore = "run python tests/m0.py"]
async fn management_paths_and_non_recursive_delete_behind_confirmation() {
    let peer = Peer::start(false);
    let (session, mut events) = peer.connect().await;
    for root in [
        remote("/"),
        Location::Local(peer.base.path().canonicalize().unwrap()),
    ] {
        let dir = root.child("带 空格").unwrap();
        run(
            &session,
            Action::Create {
                path: dir.clone(),
                folder: true,
            },
        )
        .await
        .unwrap();
        let file = dir.child(".隐藏").unwrap();
        run(
            &session,
            Action::Create {
                path: file.clone(),
                folder: false,
            },
        )
        .await
        .unwrap();
        assert!(
            run(
                &session,
                Action::Create {
                    path: file.clone(),
                    folder: false
                }
            )
            .await
            .is_err()
        );
        let entries = list(&session, dir.clone()).await;
        assert!(entries.filtered("", false, Sort::Name, false).is_empty());
        assert_eq!(entries.filtered("藏", true, Sort::Size, true), vec![0]);
        let old = pick(&entries, ".隐藏");
        assert!(
            run(
                &session,
                Action::Rename {
                    item: old.clone(),
                    name: "../outside".into()
                }
            )
            .await
            .is_err()
        );
        run(
            &session,
            Action::Rename {
                item: old,
                name: "新 文件.ini".into(),
            },
        )
        .await
        .unwrap();
        let Response::Listing(hits) = run(
            &session,
            Action::Search {
                root: dir.clone(),
                query: "ini".into(),
            },
        )
        .await
        .unwrap() else {
            panic!()
        };
        assert_eq!(hits.items.len(), 1);
        let folder = pick(&list(&session, root.clone()).await, "带 空格");
        let Response::Report(report) = run(&session, Action::Delete(vec![folder])).await.unwrap()
        else {
            panic!()
        };
        assert_eq!(report.count(Outcome::Failed), 1);
        assert!(dir.child("..").is_err());
        {
            let item = hits.items[0].clone();
            run(&session, Action::Delete(vec![item])).await.unwrap();
        }
        let folder = pick(&list(&session, root).await, "带 空格");
        let Response::Report(report) = run(&session, Action::Delete(vec![folder])).await.unwrap()
        else {
            panic!()
        };
        assert_eq!(report.count(Outcome::Success), 1);
    }
    send(&session, "exit");
    closed(&mut events).await.unwrap();
}

#[tokio::test]
#[ignore = "run python tests/m0.py"]
async fn directory_preview_uses_lstat_and_refuses_later_changes() {
    let peer = Peer::start(false);
    let (session, mut events) = peer.connect().await;
    let source = peer.path("remote/preview");
    fs::create_dir(&source).unwrap();
    fs::write(source.join("data"), b"one").unwrap();
    let dest = peer.path("out");
    fs::create_dir(&dest).unwrap();

    let mut cached = pick(&list(&session, remote("/")).await, "preview");
    let actual = fs::metadata(&source)
        .unwrap()
        .modified()
        .unwrap()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    // Windows SFTP servers can expose an older directory timestamp in
    // READDIR even when LSTAT already sees the last child creation.
    cached.mtime = Some(actual - 1);
    let scan = |item| Action::Scan {
        selection: vec![item],
        destination: Location::Local(dest.canonicalize().unwrap()),
    };
    let Response::Plan(plan) = run(&session, scan(cached.clone())).await.unwrap() else {
        panic!()
    };
    assert_eq!(plan.steps().len(), 2, "{:?}", plan.steps());
    assert_eq!(plan.steps()[0].source.mtime, Some(actual));
    assert!(!dest.join("preview").exists());

    // Permission differences must still reject the directory before traversal.
    cached.mode = cached.mode.map(|mode| mode ^ 0o100);
    let Response::Plan(rejected) = run(&session, scan(cached)).await.unwrap() else {
        panic!()
    };
    assert_eq!(rejected.steps().len(), 1);
    assert!(matches!(rejected.steps()[0].operation, Transfer::Error(_)));

    // Move the timestamp by a full minute without waiting on wall time.
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_BACKUP_SEMANTICS, FILE_WRITE_ATTRIBUTES,
        };
        options
            .access_mode(FILE_WRITE_ATTRIBUTES)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS);
    }
    options
        .open(&source)
        .unwrap()
        .set_modified(std::time::UNIX_EPOCH + Duration::from_secs(actual + 60))
        .unwrap();
    let Response::Report(report) = run(&session, Action::Copy(plan)).await.unwrap() else {
        panic!()
    };
    assert_eq!(report.count(Outcome::Failed), 1, "{:?}", report.records);
    assert_eq!(report.count(Outcome::Skipped), 1);
    assert!(!dest.join("preview").exists());
    send(&session, "exit");
    closed(&mut events).await.unwrap();
}

#[tokio::test]
#[ignore = "run python tests/m0.py"]
async fn management_directory_roundtrip_and_cancel() {
    let peer = Peer::start(false);
    let (s, mut events) = peer.connect().await;
    fs::create_dir_all(peer.path("src/根/second/deep/空")).unwrap();
    fs::create_dir_all(peer.path("remote/根")).unwrap();
    fs::create_dir(peer.path("out")).unwrap();
    fs::write(peer.path("remote/根/same"), b"keep").unwrap();
    fs::write(peer.path("src/根/same"), b"collision").unwrap();
    for i in 0..72 {
        fs::write(
            peer.path(&format!("src/根/second/deep/file-{i:02}.dat")),
            vec![i; 1024],
        )
        .unwrap();
    }
    let link = peer.path("src/根/second/loop");
    #[cfg(unix)]
    std::os::unix::fs::symlink("../", &link).unwrap();
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // Directory junctions exercise reparse points even when the host
        // disallows unprivileged symbolic links. Both ends are disposable.
        let status = Command::new("powershell.exe")
            .creation_flags(0x08000000) // CREATE_NO_WINDOW
            .args(["-NoProfile","-NonInteractive","-Command",
                "New-Item -ItemType Junction -Path $env:NEXTERM_TEST_LINK -Target $env:NEXTERM_TEST_SOURCE -ErrorAction Stop | Out-Null"])
            .env("NEXTERM_TEST_LINK",&link)
            .env("NEXTERM_TEST_SOURCE",peer.path("src/根"))
            .status().unwrap();
        assert!(status.success());
    }
    let up = pick(&list(&s, Location::Local(peer.path("src"))).await, "根");
    let Response::Plan(plan) = run(
        &s,
        Action::Scan {
            selection: vec![up],
            destination: remote("/"),
        },
    )
    .await
    .unwrap() else {
        panic!()
    };
    let n = plan.steps().len();
    assert_eq!(n, 78);
    assert!(
        plan.steps()
            .iter()
            .any(|s| s.source.path.name() == "loop" && matches!(s.operation, Transfer::Skip(_)))
    );
    assert_eq!(plan.size(), 72 * 1024);
    assert!(matches!(plan.steps()[0].operation, Transfer::Merge));
    assert_eq!(peer.read("remote/根/same"), "keep");
    let Response::Report(report) = run(&s, Action::Copy(plan)).await.unwrap() else {
        panic!()
    };
    assert_eq!(report.records.len(), n);
    assert_eq!(
        report.count(Outcome::Success),
        76,
        "{:?}",
        report
            .records
            .iter()
            .filter(|r| r.status == Outcome::Failed)
            .take(2)
            .collect::<Vec<_>>()
    );
    assert_eq!(report.count(Outcome::Skipped), n - 76);
    assert!(!peer.path("remote/根/second/loop").exists());
    #[cfg(windows)]
    fs::remove_dir(&link).unwrap(); // unlink only the test junction
    #[cfg(unix)]
    fs::remove_file(&link).unwrap();
    assert!(peer.path("src/根/second/deep/空").is_dir());
    assert_eq!(peer.read("remote/根/same"), "keep");
    let down = pick(&list(&s, remote("/")).await, "根");
    let dest = Location::Local(peer.path("out").canonicalize().unwrap());
    let Response::Plan(plan) = run(
        &s,
        Action::Scan {
            selection: vec![down],
            destination: dest,
        },
    )
    .await
    .unwrap() else {
        panic!()
    };
    let Response::Report(report) = run(&s, Action::Copy(plan)).await.unwrap() else {
        panic!()
    };
    assert_eq!(
        report.count(Outcome::Success),
        77,
        "{:?}",
        report
            .records
            .iter()
            .filter(|r| r.status != Outcome::Success)
            .take(4)
            .collect::<Vec<_>>()
    );
    assert!(peer.path("out/根/second/deep/空").is_dir());
    for i in 0..72 {
        assert_eq!(
            fs::read(peer.path(&format!("out/根/second/deep/file-{i:02}.dat"))).unwrap(),
            vec![i; 1024]
        );
    }
    fs::create_dir(peer.path("cancel")).unwrap();
    fs::write(peer.path("slow-read"), b"").unwrap();
    for name in ["a-big", "z-last"] {
        fs::write(
            peer.path(&format!("remote/{name}")),
            vec![9; 4 * 1024 * 1024],
        )
        .unwrap();
    }
    let files = list(&s, remote("/")).await;
    let dest = Location::Local(peer.path("cancel").canonicalize().unwrap());
    let Response::Plan(plan) = run(
        &s,
        Action::Scan {
            selection: vec![pick(&files, "a-big"), pick(&files, "z-last")],
            destination: dest,
        },
    )
    .await
    .unwrap() else {
        panic!()
    };
    let mut job = s.manage(Action::Copy(plan)).unwrap();
    timeout(
        Duration::from_secs(10),
        job.progress.wait_for(|p| p.bytes > 0),
    )
    .await
    .unwrap()
    .unwrap();
    job.cancel.cancel();
    let Response::Report(report) = job.result.await.unwrap().unwrap() else {
        panic!()
    };
    assert_eq!(report.count(Outcome::Cancelled), 2);
    assert_eq!(fs::read_dir(peer.path("cancel")).unwrap().count(), 0);
    eprintln!("directory copy {n} entries, 72 verified files, 2 cancelled");
    send(&s, "exit");
    closed(&mut events).await.unwrap();
}

#[tokio::test]
#[ignore = "run python tests/m0.py"]
async fn management_versioned_text_saves_and_conflicts() {
    let peer = Peer::start(false);
    let (s, mut events) = peer.connect().await;
    let path = peer.path("remote/notes");
    fs::write(&path, "第一行\r\n").unwrap();
    fs::write(peer.path("remote/raw"), b"a\0b").unwrap();
    let dir = list(&s, remote("/")).await;
    assert!(run(&s, Action::Read(pick(&dir, "raw"))).await.is_err());
    let Response::Text(doc) = run(&s, Action::Read(pick(&dir, "notes"))).await.unwrap() else {
        panic!()
    };
    assert_eq!(doc.text(), "第一行\r\n");
    let save = |original, content: &str| Action::Save {
        original: Some(original),
        path: remote("/notes"),
        content: Zeroizing::new(content.to_owned()),
    };
    for (fault, draft) in [
        ("read-only", "draft".to_string()),
        ("disk-full", "z".repeat(200_000)),
    ] {
        fs::write(peer.path(fault), b"").unwrap();
        let err = run(&s, save(doc.clone(), &draft)).await.err().unwrap();
        assert!(!format!("{err:#}").contains(&draft));
        fs::remove_file(peer.path(fault)).unwrap();
        assert_eq!(peer.read("remote/notes"), "第一行\r\n");
        peer.assert_no_parts("remote");
    }
    fs::write(peer.path("stage-group"), b"").unwrap();
    for draft in ["private draft", ""] {
        let error = run(&s, save(doc.clone(), draft)).await.err().unwrap();
        let message = format!("{error:#}");
        assert!(message.contains("属主"), "{message}");
        assert!(!message.contains("private draft"));
        peer.assert_no_parts("remote");
    }
    assert_eq!(
        peer.count("draft-write"),
        0,
        "wrote before checking the group"
    );
    assert_eq!(peer.read("remote/notes"), "第一行\r\n");
    peer.assert_no_parts("remote");
    fs::remove_file(peer.path("stage-group")).unwrap();
    let Response::Text(after) = run(&s, save(doc, "第二行\r\n")).await.unwrap() else {
        panic!()
    };
    assert_eq!(after.text(), "第二行\r\n");
    assert_eq!(
        peer.read(&format!("remote{}", after.backup().unwrap())),
        "第一行\r\n"
    );
    let stamp = fs::metadata(&path).unwrap().modified().unwrap();
    fs::write(&path, "第三行\r\n").unwrap();
    fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(stamp)
        .unwrap();
    let error = run(&s, save(after, "my draft")).await.err().unwrap();
    assert!(format!("{error:#}").contains("变化"));
    let copy = || Action::Save {
        original: None,
        path: remote("/copy"),
        content: Zeroizing::new("my draft".into()),
    };
    run(&s, copy()).await.unwrap();
    assert!(run(&s, copy()).await.is_err());
    assert_eq!(peer.read("remote/notes"), "第三行\r\n");
    assert_eq!(peer.read("remote/copy"), "my draft");
    peer.assert_no_parts("remote");
    send(&s, "exit");
    closed(&mut events).await.unwrap();
}
