//! Execute with `python tests/m0.py`, which picks the fixture's interpreter.
use std::{
    fs,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use nexterm_session::{
    Auth, Collision, Connection, Event, FailureKind, FileFailure, Input, Operation, Session, Size,
    Trust, Updates,
};
use tempfile::TempDir;
use tokio::{runtime::Handle, time::timeout};

#[path = "loopback/manager.rs"]
mod manager;
#[path = "loopback/operations.rs"]
mod operations;
#[path = "loopback/route.rs"]
mod route;
#[path = "loopback/tunnel.rs"]
mod tunnel;

struct Peer {
    process: Child,
    base: TempDir,
}

impl Peer {
    fn start(deny_files: bool) -> Self {
        Self::listener(deny_files, false)
    }
    fn listener(deny_files: bool, ipv6: bool) -> Self {
        let base = tempfile::tempdir().unwrap();
        let mut command = Command::new(
            std::env::var_os("NEXTERM_TEST_PYTHON").unwrap_or_else(|| "python".into()),
        );
        command
            .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/m0.py"))
            .arg("--server")
            .arg(base.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        if ipv6 {
            command.arg("--ipv6");
        }
        if deny_files {
            command.arg("--deny-sftp");
        }
        let mut process = command.spawn().unwrap();
        let reader = BufReader::new(process.stdout.take().unwrap());
        let peer = Self { process, base };
        // A broken fixture or a blocked Python import must not hang the test runner.
        let (ready, result) = std::sync::mpsc::sync_channel(1);
        std::thread::spawn(move || {
            let _ = ready.send(reader.lines().next().transpose());
        });
        assert_eq!(
            result
                .recv_timeout(Duration::from_secs(30))
                .expect("test peer did not start in 30 seconds")
                .unwrap()
                .as_deref(),
            Some("READY"),
            "install tests/requirements.txt"
        );
        peer
    }

    fn path(&self, name: &str) -> PathBuf {
        self.base.path().join(name)
    }
    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.path(name)).unwrap()
    }
    fn count(&self, name: &str) -> usize {
        self.read("events")
            .lines()
            .filter(|&line| line == name)
            .count()
    }
    fn assert_no_parts(&self, dir: &str) {
        for file in fs::read_dir(self.path(dir)).unwrap() {
            let file = file.unwrap();
            assert!(
                !file.file_name().to_string_lossy().ends_with(".part"),
                "orphaned temporary file: {:?}",
                file.path()
            );
        }
    }
    async fn wait_disconnected(&self, count: usize) {
        timeout(Duration::from_secs(3), async {
            while self.count("disconnected") < count {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("peer still has an open TCP connection");
    }
    fn config(&self) -> Connection {
        Connection {
            host: "127.0.0.1".into(),
            user: "demo".into(),
            port: self.read("port").parse().unwrap(),
            auth: Auth::Key {
                path: self.path("client_key"),
                passphrase: None,
            },
            trust: Trust::Pinned(self.read("fingerprint")),
        }
    }
    async fn connect(&self) -> (Session, Updates) {
        let (session, mut events) = start(self.config());
        wait(
            &mut events,
            |e| matches!(e, Event::Frame(f) if f.text().contains("你好 123")),
        )
        .await;
        (session, events)
    }
}

impl Drop for Peer {
    fn drop(&mut self) {
        drop(self.process.stdin.take());
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            match self.process.try_wait() {
                Ok(Some(_)) => return,
                Ok(None) => std::thread::sleep(Duration::from_millis(10)),
                Err(_) => break,
            }
        }
        let _ = self.process.kill();
        let _ = self.process.wait();
        if !std::thread::panicking() {
            panic!("test peer did not shut down within five seconds");
        }
    }
}

fn start(c: Connection) -> (Session, Updates) {
    Session::start(&Handle::current(), c, Size::new(96, 25)).unwrap()
}

async fn wait(updates: &mut Updates, matches: impl Fn(&Event) -> bool) -> Event {
    timeout(Duration::from_secs(15), async {
        loop {
            let value = updates
                .next()
                .await
                .expect("session ended without an event");
            if matches(&value) {
                return value;
            }
            match value {
                Event::Closed(e) => panic!("unexpected end of session: {e:?}"),
                Event::HostKey { .. } => panic!("unexpected host prompt"),
                Event::FileError(e) => panic!("unexpected SFTP error: {e}"),
                _ => {}
            }
        }
    })
    .await
    .expect("timed out waiting for a session event")
}

async fn reply(updates: &mut Updates, text: &str) {
    wait(
        updates,
        |e| matches!(e, Event::Frame(f) if f.text().contains(text)),
    )
    .await;
}

async fn failure(updates: &mut Updates, id: u64, kind: FailureKind) -> FileFailure {
    let Event::FileError(error) = wait(updates, |event| {
        assert!(
            !matches!(event, Event::Transferred { .. }),
            "unexpected file publication"
        );
        matches!(event, Event::FileError(_))
    })
    .await
    else {
        unreachable!()
    };
    assert_eq!(error.id, id);
    assert_eq!(error.kind, kind, "{error}");
    error
}

async fn closed(updates: &mut Updates) -> anyhow::Result<()> {
    let Event::Closed(result) = wait(updates, |e| matches!(e, Event::Closed(_))).await else {
        unreachable!()
    };
    result
}

fn send(session: &Session, line: &str) {
    session.send(Input::Text(format!("{line}\r"))).unwrap();
}

#[tokio::test]
#[ignore = "run python tests/m0.py"]
async fn hidden_terminal_advances_without_publishing_intermediate_grids() {
    let peer = Peer::start(false);
    let (session, mut events) = peer.connect().await;
    session.set_visible(false);
    send(&session, "m2-history");
    send(&session, "echo m1-only-once");
    timeout(Duration::from_secs(4), async {
        while peer.count("single-command") == 0 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("hidden shell stopped reading");
    let background = timeout(Duration::from_millis(160), async {
        while let Some(event) = events.next().await {
            if let Event::Frame(frame) = event
                && frame.text().contains("row-")
            {
                return;
            }
        }
    })
    .await;
    assert!(background.is_err(), "hidden terminal published a new frame");
    session.set_visible(true);
    wait(&mut events, |e| {
        matches!(e, Event::Frame(f)
        if f.history > 120 && f.text().contains("reply=m1-only-once"))
    })
    .await;
    send(&session, "exit");
    let Event::Scrollback(mut review) =
        wait(&mut events, |e| matches!(e, Event::Scrollback(_))).await
    else {
        unreachable!()
    };
    review.view(nexterm_session::ViewAction::Top);
    assert!(review.frame().text().contains("row-000"));
    closed(&mut events).await.unwrap();
}

#[tokio::test]
#[ignore = "run python tests/m0.py"]
async fn a_stale_editor_paste_is_not_delivered_to_the_shell() {
    let peer = Peer::start(false);
    let (session, mut events) = peer.connect().await;
    for (alternate, bracketed_paste) in [(true, false), (false, true), (true, true)] {
        session
            .send(Input::Paste {
                text: String::from("echo never-submit\n").into(),
                expected: nexterm_session::Mode {
                    alternate,
                    bracketed_paste,
                    ..Default::default()
                },
            })
            .unwrap();
        wait(&mut events, |e| matches!(e, Event::PasteCancelled)).await;
    }
    session
        .send(Input::Paste {
            text: String::from("echo allowed\n").into(),
            expected: Default::default(),
        })
        .unwrap();
    reply(&mut events, "reply=allowed").await;
    send(&session, "exit");
    closed(&mut events).await.unwrap();
    assert_eq!(peer.count("unexpected-input"), 0);
}

#[tokio::test]
#[ignore = "run python tests/m0.py"]
async fn missing_key_stops_before_connecting_to_the_server() {
    let peer = Peer::start(false);
    let mut config = peer.config();
    config.auth = Auth::Key {
        path: peer.path("moved-private-key"),
        passphrase: None,
    };
    let (_session, mut events) = start(config);
    let error = closed(&mut events).await.unwrap_err();
    assert!(error.to_string().contains("私钥"));
    assert!(!peer.path("events").exists(), "unexpected TCP connection");
}

#[tokio::test]
#[ignore = "run python tests/m0.py"]
async fn slow_authentication_times_out_and_a_fresh_login_still_works() {
    let peer = Peer::start(false);
    fs::write(peer.path("stall-password"), []).unwrap();
    let mut config = peer.config();
    config.auth = Auth::Password(peer.read("secret").into());
    let (_session, mut events) = start(config);
    let event = timeout(Duration::from_secs(28), events.next())
        .await
        .expect("no timeout while waiting for authentication");
    let Some(Event::Closed(Err(error))) = event else {
        panic!("expected an authentication timeout")
    };
    assert!(error.to_string().contains("SSH 密码认证超时"), "{error:#}");
    peer.wait_disconnected(1).await;
    assert_eq!(peer.count("stalled-auth"), 1);
    assert_eq!(peer.count("authenticated"), 0);
    assert_eq!(peer.count("shell"), 0);

    let (session, mut events) = peer.connect().await;
    send(&session, "echo fresh-login");
    reply(&mut events, "reply=fresh-login").await;
    session.close();
    closed(&mut events).await.unwrap();
    peer.wait_disconnected(2).await;
    assert_eq!(peer.count("authenticated"), 1);
}

#[tokio::test]
#[ignore = "run python tests/m0.py"]
async fn same_connection_round_trip() {
    let peer = Peer::start(false);
    let (session, mut events) = peer.connect().await;
    session.resize(Size::new(101, 32));
    // Allow the coalesced resize to reach the PTY before querying it.
    wait(
        &mut events,
        |e| matches!(e, Event::Frame(f) if f.size == Size::new(101, 32)),
    )
    .await;
    send(&session, "stty size");
    reply(&mut events, "size=32x101").await;
    session.request(Operation::List(".".into())).unwrap();
    wait(&mut events, |e| matches!(e, Event::Directory(d) if d.path == "/" && d.entries.iter().any(|entry| entry.name == "欢迎.txt"))).await;

    let source = peer.path("sample.bin");
    let name = "/docs/传输 123.bin";
    session
        .request(Operation::Upload {
            local: source.clone(),
            remote: name.into(),
        })
        .unwrap();
    wait(
        &mut events,
        |e| matches!(e, Event::Progress { bytes, total, .. } if bytes < total),
    )
    .await;
    let sent = Instant::now();
    send(&session, "echo 并行测试");
    wait(&mut events, |e| {
        assert!(
            !matches!(e, Event::Transferred { .. }),
            "PTY must respond before upload completes"
        );
        matches!(e, Event::Frame(f) if f.text().contains("reply=并行测试"))
    })
    .await;
    println!("PTY echoed during upload in {:?}", sent.elapsed());
    wait(&mut events, |e| {
        matches!(
            e,
            Event::Transferred {
                bytes: 2_097_152,
                ..
            }
        )
    })
    .await;

    let target = peer.path("download.bin");
    session
        .request(Operation::Download {
            remote: name.into(),
            local: target.clone(),
        })
        .unwrap();
    wait(&mut events, |e| {
        matches!(
            e,
            Event::Transferred {
                bytes: 2_097_152,
                ..
            }
        )
    })
    .await;
    let original = fs::read(&source).unwrap();
    assert!(original == fs::read(peer.path("remote/docs/传输 123.bin")).unwrap());
    assert!(original == fs::read(&target).unwrap());
    assert_eq!(peer.count("connection"), 1);
    assert_eq!(peer.count("authenticated"), 1);
    assert_eq!(peer.count("shell"), 1);
    assert_eq!(peer.count("sftp"), 1);
    assert!(peer.count("resized") > 0);
    send(&session, "exit");
    closed(&mut events).await.unwrap();
}

#[tokio::test]
#[ignore = "run python tests/m0.py"]
async fn disabled_subsystem_keeps_shell() {
    let peer = Peer::start(true);
    let (session, mut events) = peer.connect().await;
    session.request(Operation::List(".".into())).unwrap();
    wait(&mut events, |e| matches!(e, Event::FileError(_))).await;
    send(&session, "echo still-alive");
    reply(&mut events, "reply=still-alive").await;
    assert_eq!(peer.count("connection"), 1);
    assert_eq!(peer.count("sftp"), 0);
    session.close();
    closed(&mut events).await.unwrap();
}

#[tokio::test]
#[ignore = "run python tests/m0.py"]
async fn refresh_reopens_an_expired_file_channel_without_reauthenticating() {
    let peer = Peer::start(false);
    let (session, mut events) = peer.connect().await;
    session.request(Operation::List(".".into())).unwrap();
    wait(&mut events, |e| matches!(e, Event::Directory(_))).await;
    send(&session, "close-sftp");
    reply(&mut events, "files-closed").await;
    session.request(Operation::List("/".into())).unwrap();
    wait(
        &mut events,
        |e| matches!(e, Event::FileError(error) if error.message.contains("刷新目录核对")),
    )
    .await;
    session.request(Operation::List("/docs".into())).unwrap();
    wait(
        &mut events,
        |e| matches!(e, Event::Directory(dir) if dir.path == "/docs"),
    )
    .await;
    send(&session, "echo same-shell");
    reply(&mut events, "reply=same-shell").await;
    assert_eq!(peer.count("connection"), 1);
    assert_eq!(peer.count("authenticated"), 1);
    assert_eq!(peer.count("shell"), 1);
    assert_eq!(peer.count("sftp"), 2);
    session.close();
    closed(&mut events).await.unwrap();
}

#[tokio::test]
#[ignore = "run python tests/m0.py"]
async fn authentication_and_host_key_lifecycle() {
    let peer = Peer::start(false);
    let store = peer.path("known_hosts");
    let config = || {
        let mut c = peer.config();
        c.auth = Auth::Password(peer.read("secret").into());
        c.trust = Trust::KnownHosts(store.clone());
        c
    };
    for allow in [false, true] {
        let (session, mut events) = start(config());
        let Event::HostKey {
            fingerprint, reply, ..
        } = wait(&mut events, |e| matches!(e, Event::HostKey { .. })).await
        else {
            unreachable!()
        };
        assert_eq!(fingerprint, peer.read("fingerprint"));
        reply.send(allow).unwrap();
        if allow {
            wait(&mut events, |e| matches!(e, Event::Ready)).await;
            session.close();
            closed(&mut events).await.unwrap();
        } else {
            let error = closed(&mut events).await.unwrap_err();
            assert!(format!("{error:#}").contains("未信任此主机"));
            assert!(!store.exists());
            assert_eq!(peer.count("begin_auth"), 0);
        }
    }
    assert!(!peer.read("known_hosts").contains(&peer.read("secret")));
    let mut c = config();
    c.auth = Auth::Key {
        path: peer.path("protected_key"),
        passphrase: Some(peer.read("secret").into()),
    };
    let (session, mut events) = start(c);
    wait(&mut events, |e| matches!(e, Event::Ready)).await;
    session.close();
    closed(&mut events).await.unwrap();
    let id = format!("[127.0.0.1]:{}", peer.read("port"));
    let wrong = format!("{id} {}", peer.read("client_key.pub"));
    fs::write(&store, &wrong).unwrap();
    let (_session, mut events) = start(config());
    let error = closed(&mut events).await.unwrap_err();
    assert!(format!("{error:#}").contains("主机密钥已变更"));
    assert_eq!(peer.count("begin_auth"), 2);
    assert_eq!(peer.count("authenticated"), 2);
    assert_eq!(peer.read("known_hosts"), wrong);
}

#[tokio::test]
#[ignore = "run python tests/m0.py"]
async fn bad_credentials_never_open_channels_or_leak_into_errors() {
    let peer = Peer::start(false);
    let bad_secret = "test-rejected-credential";
    for (auth, expected) in [
        (Auth::Password(bad_secret.to_owned().into()), "认证失败"),
        (
            Auth::Key {
                path: peer.path("protected_key"),
                passphrase: None,
            },
            "请输入私钥口令",
        ),
        (
            Auth::Key {
                path: peer.path("protected_key"),
                passphrase: Some(bad_secret.to_owned().into()),
            },
            "无法读取私钥",
        ),
    ] {
        let mut config = peer.config();
        config.auth = auth;
        let (_session, mut events) = start(config);
        let error = closed(&mut events).await.unwrap_err();
        let message = format!("{error:#}");
        assert!(message.contains(expected));
        assert!(!message.contains(bad_secret));
    }
    assert_eq!(peer.count("authenticated"), 0);
    assert_eq!(peer.count("shell"), 0);
    assert_eq!(peer.count("sftp"), 0);
    peer.wait_disconnected(1).await;
    assert_eq!(peer.count("connection"), 1, "bad keys must fail locally");
}

#[tokio::test]
#[ignore = "run python tests/m0.py"]
async fn closing_during_host_confirmation_does_not_trust_or_authenticate() {
    let peer = Peer::start(false);
    let mut config = peer.config();
    let store = peer.path("known_hosts");
    config.trust = Trust::KnownHosts(store.clone());
    let (session, mut events) = start(config);
    let Event::HostKey { reply, .. } =
        wait(&mut events, |e| matches!(e, Event::HostKey { .. })).await
    else {
        unreachable!()
    };
    session.close();
    let _ = closed(&mut events).await;
    peer.wait_disconnected(1).await;
    assert!(
        reply.send(true).is_err(),
        "late approval should be impossible"
    );
    assert!(!store.exists());
    assert_eq!(peer.count("begin_auth"), 0);
}

#[tokio::test]
#[ignore = "run python tests/m0.py"]
async fn repeated_connect_close_releases_both_channels() {
    let peer = Peer::start(false);
    for i in 1..=20 {
        let (session, mut events) = peer.connect().await;
        session.request(Operation::List(".".into())).unwrap();
        wait(&mut events, |e| matches!(e, Event::Directory(_))).await;
        session.close();
        closed(&mut events).await.unwrap();
        peer.wait_disconnected(i).await;
        assert_eq!(peer.count("connection"), i);
        assert_eq!(peer.count("authenticated"), i);
        assert_eq!(peer.count("shell"), i);
        assert_eq!(peer.count("sftp"), i);
    }
}

#[tokio::test]
#[ignore = "run python tests/m0.py"]
async fn exiting_the_shell_preserves_an_active_transfer() {
    let peer = Peer::start(false);
    let (session, mut events) = peer.connect().await;
    let source = peer.path("sample.bin");
    session
        .request(Operation::Upload {
            local: source.clone(),
            remote: "/final.bin".into(),
        })
        .unwrap();
    wait(
        &mut events,
        |e| matches!(e, Event::Progress { bytes, total, .. } if bytes < total),
    )
    .await;
    send(&session, "exit");
    wait(&mut events, |e| {
        assert!(!matches!(e, Event::Transferred { .. }));
        matches!(e, Event::ShellExited)
    })
    .await;
    wait(&mut events, |e| {
        matches!(
            e,
            Event::Transferred {
                bytes: 2_097_152,
                ..
            }
        )
    })
    .await;
    closed(&mut events).await.unwrap();
    assert!(fs::read(&source).unwrap() == fs::read(peer.path("remote/final.bin")).unwrap());
    assert_eq!(peer.count("connection"), 1);
    assert_eq!(peer.count("authenticated"), 1);
}

#[tokio::test]
#[ignore = "run python tests/m0.py"]
async fn no_clobber_cancel_cleanup_and_zero_bytes() {
    let peer = Peer::start(false);
    let (session, mut events) = peer.connect().await;
    let source = peer.path("sample.bin");
    let target = peer.path("remote/欢迎.txt");
    let previous = fs::read(&target).unwrap();
    for op in [
        Operation::Upload {
            local: source.clone(),
            remote: "/欢迎.txt".into(),
        },
        Operation::Download {
            remote: "/欢迎.txt".into(),
            local: source.clone(),
        },
    ] {
        let ticket = session.request(op).unwrap();
        failure(&mut events, ticket.id, FailureKind::Conflict).await;
    }
    assert!(fs::read(target).unwrap() == previous);
    assert_eq!(fs::metadata(&source).unwrap().len(), 2_097_152);

    let token = session
        .request(Operation::Upload {
            local: source,
            remote: "/cancel.bin".into(),
        })
        .unwrap();
    wait(&mut events, |e| matches!(e, Event::Progress { .. })).await;
    assert!(token.cancel());
    assert!(!token.cancel());
    failure(&mut events, token.id, FailureKind::Cancelled).await;
    assert!(!peer.path("remote/cancel.bin").exists());
    peer.assert_no_parts("remote");
    let empty = peer.path("empty");
    fs::write(&empty, []).unwrap();
    session
        .request(Operation::Upload {
            local: empty,
            remote: "/empty".into(),
        })
        .unwrap();
    wait(&mut events, |e| {
        matches!(e, Event::Transferred { bytes: 0, .. })
    })
    .await;
    session
        .request(Operation::Download {
            remote: "/empty".into(),
            local: peer.path("zero"),
        })
        .unwrap();
    wait(&mut events, |e| {
        matches!(e, Event::Transferred { bytes: 0, .. })
    })
    .await;
    assert_eq!(fs::metadata(peer.path("zero")).unwrap().len(), 0);
    session.close();
    closed(&mut events).await.unwrap();
}

#[tokio::test]
#[ignore = "run python tests/m0.py"]
async fn abrupt_network_loss_never_reports_success() {
    let peer = Peer::start(false);
    let (session, mut events) = peer.connect().await;
    session
        .request(Operation::Upload {
            local: peer.path("sample.bin"),
            remote: "/drop.bin".into(),
        })
        .unwrap();
    wait(&mut events, |e| matches!(e, Event::Progress { .. })).await;
    send(&session, "drop-connection");
    let mut file_error = false;
    timeout(Duration::from_secs(15), async {
        loop {
            match events.next().await.expect("missing disconnect event") {
                Event::Transferred { .. } => panic!("reported success after TCP reset"),
                Event::FileError(_) => file_error = true,
                Event::Closed(result) => {
                    assert!(result.is_err(), "a TCP reset is not a clean shell exit");
                    break;
                }
                _ => {}
            }
        }
    })
    .await
    .unwrap();
    assert!(file_error, "SFTP did not report the interrupted upload");
    assert!(!peer.path("remote/drop.bin").exists());
    assert_eq!(peer.count("connection"), 1);
}

#[tokio::test]
#[ignore = "run python tests/m0.py"]
async fn closing_a_live_session_cleans_up_the_upload() {
    let peer = Peer::start(false);
    let (session, mut events) = peer.connect().await;
    session
        .request(Operation::Upload {
            local: peer.path("sample.bin"),
            remote: "/quit.bin".into(),
        })
        .unwrap();
    wait(&mut events, |e| matches!(e, Event::Progress { .. })).await;
    session.close();
    loop {
        let event = timeout(Duration::from_secs(7), events.next())
            .await
            .unwrap()
            .unwrap();
        assert!(!matches!(event, Event::Transferred { .. }));
        if let Event::Closed(result) = event {
            result.unwrap();
            break;
        }
    }
    assert!(!peer.path("remote/quit.bin").exists());
    peer.assert_no_parts("remote");
}

#[tokio::test]
#[ignore = "run python tests/m0.py"]
async fn concurrent_creation_and_permission_denial_protect_the_target() {
    let peer = Peer::start(false);
    let (session, mut events) = peer.connect().await;
    fs::write(peer.path("competing-writer"), []).unwrap();
    let upload = |name: &str| Operation::Upload {
        local: peer.path("sample.bin"),
        remote: format!("/{name}"),
    };
    let ticket = session.request(upload("race.bin")).unwrap();
    failure(&mut events, ticket.id, FailureKind::Conflict).await;
    assert_eq!(peer.read("remote/race.bin"), "other writer");
    peer.assert_no_parts("remote");

    fs::write(peer.path("read-only"), []).unwrap();
    session.request(upload("denied.bin")).unwrap();
    wait(&mut events, |e| matches!(e, Event::FileError(message) if message.message.contains("只读") || message.message.contains("read-only"))).await;
    assert!(!peer.path("remote/denied.bin").exists());
    peer.assert_no_parts("remote");
    send(&session, "echo permission-error-isolated");
    reply(&mut events, "reply=permission-error-isolated").await;
    assert_eq!(peer.count("connection"), 1);
    session.close();
    closed(&mut events).await.unwrap();
}

#[tokio::test]
#[ignore = "run python tests/m0.py"]
async fn cancel_download_and_protect_a_late_local_file() {
    let peer = Peer::start(false);
    fs::copy(peer.path("sample.bin"), peer.path("remote/sample.bin")).unwrap();
    fs::write(peer.path("slow-read"), []).unwrap();
    let (session, mut events) = peer.connect().await;
    let target = peer.path("local.bin");
    for cancel in [true, false] {
        let token = session
            .request(Operation::Download {
                remote: "/sample.bin".into(),
                local: target.clone(),
            })
            .unwrap();
        wait(
            &mut events,
            |e| matches!(e, Event::Progress { bytes, total, .. } if bytes < total),
        )
        .await;
        if cancel {
            token.cancel();
        } else {
            fs::write(&target, b"other writer").unwrap();
        }
        failure(
            &mut events,
            token.id,
            if cancel {
                FailureKind::Cancelled
            } else {
                FailureKind::Conflict
            },
        )
        .await;
        if cancel {
            assert!(!target.exists());
        } else {
            assert_eq!(fs::read(&target).unwrap(), b"other writer");
        }
        peer.assert_no_parts("");
    }
    session.close();
    closed(&mut events).await.unwrap();
}

#[tokio::test]
#[ignore = "run python tests/m0.py"]
async fn missing_rename_ack_requires_reconciliation_even_if_the_file_arrived() {
    let peer = Peer::start(false);
    fs::write(peer.path("drop-after-rename"), []).unwrap();
    let (session, mut events) = peer.connect().await;
    session
        .request(Operation::Upload {
            local: peer.path("sample.bin"),
            remote: "/commit.bin".into(),
        })
        .unwrap();
    wait(&mut events, |event| {
        assert!(!matches!(event, Event::Transferred { .. }));
        matches!(event, Event::FileError(err) if err.kind == FailureKind::Unconfirmed && err.message.contains("提交结果未确认"))
    })
    .await;
    assert!(closed(&mut events).await.is_err());
    assert!(
        fs::read(peer.path("sample.bin")).unwrap()
            == fs::read(peer.path("remote/commit.bin")).unwrap()
    );
    peer.assert_no_parts("remote");
}

#[tokio::test]
#[ignore = "run python tests/m0.py"]
async fn slow_navigation_is_coalesced_and_transfer_progress_stays_routed() {
    let peer = Peer::start(false);
    fs::write(peer.path("slow-listing"), []).unwrap();
    fs::write(peer.path("deny-listing"), []).unwrap();
    let (session, mut events) = peer.connect().await;
    let upload = session
        .request(Operation::Upload {
            local: peer.path("sample.bin"),
            remote: "/navigating.bin".into(),
        })
        .unwrap();
    wait(
        &mut events,
        |e| matches!(e, Event::TransferStarted{id,total:2_097_152,..} if *id == upload.id),
    )
    .await;
    session.request(Operation::List("/logs".into())).unwrap();
    timeout(Duration::from_secs(3), async {
        while peer.count("slow-listing") == 0 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
    for _ in 0..40 {
        session.request(Operation::List("/private".into())).unwrap();
    }
    let last = session.request(Operation::List("/docs".into())).unwrap();
    let mut listed = false;
    let mut previous = 0;
    let mut finalized = false;
    timeout(Duration::from_secs(15), async {
        loop {
            match events.next().await.unwrap() {
                Event::Directory(dir) => {
                    assert_eq!(dir.id, last.id, "stale directory");
                    assert_eq!(dir.path, "/docs");
                    listed = true;
                }
                Event::Progress { id, bytes, total } => {
                    assert_eq!(id, upload.id);
                    assert_eq!(total, 2_097_152);
                    assert!(previous < bytes && bytes <= total && !finalized);
                    previous = bytes;
                }
                Event::Finalizing { id, bytes } => {
                    assert_eq!((id, bytes), (upload.id, 2_097_152));
                    assert!(
                        !upload.cancel(),
                        "a finalizing transfer cannot be cancelled"
                    );
                    finalized = true;
                }
                Event::Transferred { id, bytes, cleanup } => {
                    assert!(cleanup.is_none());
                    assert_eq!((id, bytes), (upload.id, 2_097_152));
                    assert!(finalized && listed && previous > 0);
                    break;
                }
                Event::FileError(e) => panic!("unexpected error {e}"),
                Event::Closed(e) => panic!("early close {e:?}"),
                _ => {}
            }
        }
    })
    .await
    .unwrap();
    let denied = session.request(Operation::List("/private".into())).unwrap();
    let error = failure(&mut events, denied.id, FailureKind::Failed).await;
    assert!(error.message.contains("directory denied"));
    assert_eq!(peer.count("sftp"), 1);
    assert_eq!(peer.count("authenticated"), 1);
    session.close();
    closed(&mut events).await.unwrap();
}

#[tokio::test]
#[ignore = "run python tests/m0.py"]
async fn keep_both_preserves_existing_names_and_reports_the_selected_paths() {
    let peer = Peer::start(false);
    let (session, mut events) = peer.connect().await;
    let name = "日报 02.csv";
    let copy = "日报 02 (1).csv";
    let resolved = "日报 02 (2).csv";
    let remote = peer.path("remote/docs");
    let local = peer.path("local");
    fs::create_dir(&local).unwrap();
    for dir in [&local, &remote] {
        fs::write(dir.join(name), b"original").unwrap();
        fs::write(dir.join(copy), b"previous copy").unwrap();
    }
    let source = peer.path("fresh");
    fs::write(&source, b"third").unwrap();
    let from = format!("/docs/{resolved}");
    for (operation, actual) in [
        (
            Operation::Upload {
                local: source.clone(),
                remote: format!("/docs/{name}"),
            },
            Operation::Upload {
                local: source,
                remote: from.clone(),
            },
        ),
        (
            Operation::Download {
                local: local.join(name),
                remote: from.clone(),
            },
            Operation::Download {
                local: local.join(resolved),
                remote: from,
            },
        ),
    ] {
        let ticket = session
            .request_with_collision(operation, Collision::KeepBoth)
            .unwrap();
        wait(&mut events, |e| matches!(e, Event::TransferStarted {id,operation,total:5} if *id == ticket.id && operation == &actual)).await;
        wait(
            &mut events,
            |e| matches!(e,Event::Transferred{id,bytes:5,cleanup:None} if *id==ticket.id),
        )
        .await;
    }
    for dir in [&local, &remote] {
        assert_eq!(fs::read(dir.join(name)).unwrap(), b"original");
        assert_eq!(fs::read(dir.join(copy)).unwrap(), b"previous copy");
        assert_eq!(fs::read(dir.join(resolved)).unwrap(), b"third");
    }
    peer.assert_no_parts("remote/docs");
    peer.assert_no_parts("local");
    session.close();
    closed(&mut events).await.unwrap();
}

#[tokio::test]
#[ignore = "run python tests/m0.py"]
async fn disk_full_cleanup_is_scoped_and_manual_retry_gets_a_new_ticket() {
    let peer = Peer::start(false);
    let (session, mut events) = peer.connect().await;
    let operation = Operation::Upload {
        local: peer.path("sample.bin"),
        remote: "/full.bin".into(),
    };
    let unrelated = peer.path("remote/.nexterm-other.part");
    fs::write(&unrelated, b"someone else's transfer").unwrap();
    fs::write(peer.path("disk-full"), []).unwrap();
    let first = session.request(operation.clone()).unwrap();
    let error = failure(&mut events, first.id, FailureKind::Failed).await;
    assert!(error.message.contains("No space left"), "{error}");
    assert!(error.cleanup.is_none());
    assert!(!peer.path("remote/full.bin").exists());
    assert_eq!(fs::read(&unrelated).unwrap(), b"someone else's transfer");
    assert_eq!(
        fs::read_dir(peer.path("remote"))
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".part"))
            .count(),
        1
    );

    fs::write(peer.path("deny-cleanup"), []).unwrap();
    let second = session.request(operation.clone()).unwrap();
    let error = failure(&mut events, second.id, FailureKind::Failed).await;
    let orphan = error
        .cleanup
        .expect("a failed REMOVE must identify the temporary path");
    assert!(orphan.starts_with("/.nexterm-") && orphan.ends_with(".part"));
    let path = peer.path(&format!("remote{orphan}"));
    assert!(path.is_file() && path != unrelated);
    fs::remove_file(peer.path("disk-full")).unwrap();
    fs::remove_file(peer.path("deny-cleanup")).unwrap();
    let retry = session.request(operation).unwrap();
    assert!(retry.id != first.id && retry.id != second.id);
    wait(
        &mut events,
        |e| matches!(e, Event::Transferred{id,bytes:2_097_152,cleanup:None} if *id==retry.id),
    )
    .await;
    assert!(
        fs::read(peer.path("remote/full.bin")).unwrap()
            == fs::read(peer.path("sample.bin")).unwrap()
    );
    assert!(path.is_file(), "never scavenge old temporary files");
    assert_eq!(fs::read(unrelated).unwrap(), b"someone else's transfer");
    send(&session, "echo transfer-recovered");
    reply(&mut events, "reply=transfer-recovered").await;
    assert_eq!(peer.count("sftp"), 1);
    session.close();
    closed(&mut events).await.unwrap();
}

#[tokio::test]
#[ignore = "run python tests/m0.py"]
async fn lost_rename_with_no_published_file_still_requires_review() {
    let peer = Peer::start(false);
    fs::write(peer.path("drop-before-rename"), []).unwrap();
    let (session, mut events) = peer.connect().await;
    let upload = session
        .request(Operation::Upload {
            local: peer.path("sample.bin"),
            remote: "/pending.bin".into(),
        })
        .unwrap();
    let error = failure(&mut events, upload.id, FailureKind::Unconfirmed).await;
    assert!(!peer.path("remote/pending.bin").exists());
    assert!(
        peer.path(&format!("remote{}", error.cleanup.unwrap()))
            .is_file()
    );
    assert!(closed(&mut events).await.is_err());
}

#[tokio::test]
#[ignore = "run python tests/m0.py"]
async fn replaced_remote_staging_file_is_neither_renamed_nor_removed() {
    let peer = Peer::start(false);
    fs::write(peer.path("replace-stage"), []).unwrap();
    let (session, mut events) = peer.connect().await;
    let job = session
        .request(Operation::Upload {
            local: peer.path("sample.bin"),
            remote: "/result.bin".into(),
        })
        .unwrap();
    let error = failure(&mut events, job.id, FailureKind::Failed).await;
    assert_eq!(peer.count("fault-replaced-stage"), 1);
    assert!(error.message.contains("属性已变化"));
    let warning = error
        .cleanup
        .expect("retain the path for manual inspection");
    assert_eq!(peer.read(&format!("remote{warning}")), "another process");
    assert!(!peer.path("remote/result.bin").exists());
    assert!(
        fs::read(peer.path("remote/moved-by-other")).unwrap()
            == fs::read(peer.path("sample.bin")).unwrap()
    );
    session.close();
    closed(&mut events).await.unwrap();
}

#[tokio::test]
#[ignore = "run python tests/m0.py"]
async fn changing_sources_do_not_publish_a_mixed_version() {
    use std::io::Write;
    let peer = Peer::start(false);
    let (session, mut events) = peer.connect().await;
    let local = peer.path("sample.bin");
    let up = session
        .request(Operation::Upload {
            local: local.clone(),
            remote: "/snapshot.bin".into(),
        })
        .unwrap();
    wait(
        &mut events,
        |e| matches!(e, Event::Progress { id, .. } if *id == up.id),
    )
    .await;
    fs::OpenOptions::new()
        .append(true)
        .open(&local)
        .unwrap()
        .write_all(b"extra")
        .unwrap();
    let error = failure(&mut events, up.id, FailureKind::Failed).await;
    assert!(
        error.message.contains("源文件") && error.cleanup.is_none(),
        "{error}"
    );
    assert!(!peer.path("remote/snapshot.bin").exists());
    peer.assert_no_parts("remote");

    fs::write(peer.path("remote/mutable.log"), b"initial\n").unwrap();
    fs::write(peer.path("append-source"), []).unwrap();
    let down = session
        .request(Operation::Download {
            local: peer.path("snapshot.log"),
            remote: "/mutable.log".into(),
        })
        .unwrap();
    let error = failure(&mut events, down.id, FailureKind::Failed).await;
    assert!(
        error.message.contains("远端源文件") && error.cleanup.is_none(),
        "{error}"
    );
    assert_eq!(peer.count("fault-appended-source"), 1);
    assert_eq!(peer.read("remote/mutable.log"), "initial\nnew line\n");
    assert!(!peer.path("snapshot.log").exists());
    peer.assert_no_parts("");
    session.close();
    closed(&mut events).await.unwrap();
}

/// Q07. Keep the other 49 terminals live throughout a real TCP reset.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "run python tests/m0.py"]
async fn fifty_independent_shells_release_their_transports() {
    let peers = [Peer::start(false), Peer::start(false)];
    let runtime = Handle::current();
    let baseline = runtime.metrics().num_alive_tasks();
    let started = Instant::now();
    let mut jobs = (0..50)
        .map(|i| start(peers[i % 2].config()))
        .collect::<Vec<_>>();
    for (i, (session, updates)) in jobs.iter_mut().enumerate() {
        reply(updates, "你好 123").await;
        send(session, &format!("echo owner-{i:02}"));
    }
    for (i, (_, updates)) in jobs.iter_mut().enumerate() {
        let Event::Frame(frame) = wait(
            updates,
            |event| matches!(event,Event::Frame(f) if f.text().contains("reply=owner-")),
        )
        .await
        else {
            unreachable!()
        };
        let output = frame.text();
        assert!(output.contains(&format!("reply=owner-{i:02}")));
        assert_eq!(output.matches("reply=owner-").count(), 1);
    }
    let live = runtime.metrics().num_alive_tasks();
    let (dropped, mut events) = jobs.remove(0);
    send(&dropped, "drop-connection");
    assert!(closed(&mut events).await.is_err());
    drop((dropped, events));
    for (i, (session, _)) in jobs.iter().enumerate() {
        send(session, &format!("echo after-{:02}", i + 1));
    }
    for (i, (_, events)) in jobs.iter_mut().enumerate() {
        let Event::Frame(frame) = wait(
            events,
            |event| matches!(event,Event::Frame(f) if f.text().contains("reply=after-")),
        )
        .await
        else {
            unreachable!()
        };
        assert!(frame.text().contains(&format!("reply=after-{:02}", i + 1)));
        assert_eq!(frame.text().matches("reply=after-").count(), 1);
    }
    for (session, _) in &jobs {
        session.close();
    }
    for (_, mut updates) in jobs {
        closed(&mut updates).await.unwrap();
    }
    for peer in &peers {
        peer.wait_disconnected(25).await;
        assert_eq!(peer.count("connection"), 25);
        assert_eq!(peer.count("shell"), 25);
        assert_eq!(peer.count("disconnected"), 25);
    }
    timeout(Duration::from_secs(8), async {
        while runtime.metrics().num_alive_tasks() > baseline {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("session tasks not released");
    eprintln!(
        "Q07 50 sessions, 49 survived reset, tasks {baseline} -> {live} -> {}, elapsed {:?}",
        runtime.metrics().num_alive_tasks(),
        started.elapsed()
    );
}

async fn challenge(events: &mut Updates) -> nexterm_session::Challenge {
    let Event::Challenge(value) = wait(events, |v| matches!(v, Event::Challenge(_))).await else {
        unreachable!()
    };
    value
}

#[tokio::test]
#[ignore = "run python tests/m0.py"]
async fn mfa_visible_then_hidden_cancel_and_invalid_response() {
    let peer = Peer::start(false);
    fs::write(peer.path("mfa"), []).unwrap();
    let token = peer.read("secret");
    for mode in ["cancel", "invalid", "accept"] {
        let (session, mut events) = start(Connection {
            auth: Auth::Interactive,
            ..peer.config()
        });
        let first = challenge(&mut events).await;
        assert_eq!(first.prompts.len(), 1);
        assert!(first.prompts[0].echo);
        assert_eq!(first.host, "127.0.0.1");
        first
            .reply
            .send(vec!["demo-team".to_string().into()])
            .unwrap();
        let second = challenge(&mut events).await;
        assert_eq!(second.prompts.len(), 1);
        assert!(!second.prompts[0].echo);
        if mode == "cancel" {
            drop(second);
            let error = closed(&mut events).await.unwrap_err();
            assert!(error.to_string().contains("取消"));
            assert_eq!(peer.count("mfa-finish"), 0);
        } else if mode == "invalid" {
            second
                .reply
                .send(vec!["wrong-answer".to_string().into()])
                .unwrap();
            let error = format!("{:#}", closed(&mut events).await.unwrap_err());
            assert!(!error.contains("wrong-answer") && !error.contains(&token));
        } else {
            assert!(second.reply.send(vec![token.clone().into()]).is_ok());
            reply(&mut events, "你好 123").await;
            session.close();
            closed(&mut events).await.unwrap();
        }
    }
    assert_eq!(peer.count("mfa-team"), 3);
    assert_eq!(peer.count("mfa-finish"), 2);
    assert_eq!(peer.count("authenticated"), 1);
    assert_eq!(peer.count("shell"), 1);
    assert!(!peer.read("events").contains(&token));
}

#[tokio::test]
#[ignore = "run python tests/m0.py"]
async fn isolated_agent_authenticates_and_declining_or_missing_identity_stops() {
    use russh::keys::agent::{client::AgentClient, server};
    #[derive(Clone)]
    struct Approval(bool);
    impl server::Agent for Approval {
        async fn confirm_request(&self, kind: server::MessageType) -> bool {
            self.0 || !matches!(kind, server::MessageType::Sign)
        }
    }
    let peer = Peer::start(false);
    let key = russh::keys::load_secret_key(peer.path("client_key"), None).unwrap();
    for mode in ["empty", "decline", "accept"] {
        let (stream, server_stream) = tokio::io::duplex(64 * 1024);
        let listener = futures::stream::iter([Ok(server_stream)]);
        server::serve(listener, Approval(mode != "decline"))
            .await
            .unwrap();
        let mut agent = AgentClient::connect(stream);
        if mode != "empty" {
            agent.add_identity(&key, &[]).await.unwrap();
        }
        let (session, mut events) = start(Connection {
            auth: Auth::Agent(Some(agent.dynamic())),
            ..peer.config()
        });
        if mode == "accept" {
            reply(&mut events, "你好 123").await;
            session.close();
            closed(&mut events).await.unwrap();
        } else {
            assert!(closed(&mut events).await.is_err());
        }
    }
    assert_eq!(peer.count("authenticated"), 1);
    assert_eq!(peer.count("shell"), 1);
}

#[tokio::test]
#[ignore = "run python tests/m0.py"]
async fn jump_and_ipv6_authenticate_each_hop_independently() {
    use nexterm_session::network::Route;
    let jump = Peer::start(true);
    let relayed = Peer::listener(false, true);
    fs::write(
        jump.path("allow-jump"),
        format!("::1 {}", relayed.read("port")),
    )
    .unwrap();
    let path = jump.path("known_hosts");
    let route = || {
        let mut gateway = jump.config();
        let mut server = relayed.config();
        server.host = "::1".into();
        gateway.trust = Trust::KnownHosts(path.clone());
        server.trust = Trust::KnownHosts(path.clone());
        Session::start_route(
            &Handle::current(),
            Route {
                hops: vec![gateway.into(), server.into()],
                proxy: None,
            },
            Size::new(96, 25),
            Default::default(),
        )
        .unwrap()
    };
    let (session, mut events) = route();
    for (peer, host) in [(&jump, "127.0.0.1"), (&relayed, "::1")] {
        let Event::HostKey {
            host: offered,
            port,
            fingerprint,
            reply,
            ..
        } = wait(&mut events, |e| matches!(e, Event::HostKey { .. })).await
        else {
            unreachable!()
        };
        assert_eq!(offered, host);
        assert_eq!(port.to_string(), peer.read("port"));
        assert_eq!(fingerprint, peer.read("fingerprint"));
        assert_eq!(peer.count("begin_auth"), 0);
        reply.send(true).unwrap();
    }
    reply(&mut events, "你好 123").await;
    session.close();
    closed(&mut events).await.unwrap();
    let trusted = jump.read("known_hosts");
    assert_eq!(trusted.lines().count(), 2);
    assert!(trusted.contains("[::1]:"));
    for (index, peer) in [&jump, &relayed].into_iter().enumerate() {
        let mut keys: Vec<_> = trusted.lines().map(String::from).collect();
        let id = keys[index].split_once(' ').unwrap().0;
        keys[index] = format!("{id} {}", peer.read("client_key.pub").trim());
        let content = keys.join("\n");
        fs::write(&path, &content).unwrap();
        let (_session, mut events) = route();
        let err = closed(&mut events).await.unwrap_err();
        assert!(format!("{err:#}").contains("主机密钥已变更"));
        assert!(!nexterm_session::retryable(&err));
        assert_eq!(jump.read("known_hosts"), content);
        assert_eq!(jump.count("begin_auth"), index + 1);
        assert_eq!(relayed.count("begin_auth"), 1);
        assert_eq!(relayed.count("connection"), index + 1);
    }
    assert_eq!(jump.count("shell"), 0);
    assert_eq!(jump.count("direct-tcpip"), 2);
    assert_eq!(relayed.count("shell"), 1);
}

#[tokio::test]
#[ignore = "run python tests/m0.py"]
async fn denied_proxy_is_not_a_direct_connection_and_timeout_is_recoverable() {
    use nexterm_session::network::{Proxy, ProxyKind, Route};
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };
    let server = Peer::start(false);
    for kind in [ProxyKind::Http, ProxyKind::Socks5] {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let proxy = tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            let mut data = [0; 256];
            assert!(s.read(&mut data).await.unwrap() > 0);
            s.write_all(match kind {
                ProxyKind::Http => b"HTTP/1.1 407 auth\r\n\r\n",
                ProxyKind::Socks5 => b"\x05\xff",
            })
            .await
            .unwrap();
        });
        let mut route = Route::direct(server.config());
        route.proxy = Some(Proxy {
            kind,
            host: "127.0.0.1".into(),
            port,
        });
        let (_session, mut events) = Session::start_route(
            &Handle::current(),
            route,
            Size::new(96, 25),
            Default::default(),
        )
        .unwrap();
        let error = closed(&mut events).await.unwrap_err();
        assert!(format!("{error:#}").contains("未尝试直连"));
        assert!(!nexterm_session::retryable(&error));
        proxy.await.unwrap();
        assert!(!server.path("events").exists());
    }
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let mut route = Route::direct(server.config());
    route.hops[0].connection.port = listener.local_addr().unwrap().port();
    route.hops[0].policy.timeout = Some(1);
    let (_session, mut events) = Session::start_route(
        &Handle::current(),
        route,
        Size::new(96, 25),
        Default::default(),
    )
    .unwrap();
    let err = closed(&mut events).await.unwrap_err();
    assert!(nexterm_session::retryable(&err) && format!("{err:#}").contains("握手超时"));
}

#[tokio::test]
#[ignore = "run python tests/m0.py"]
async fn edit_known_hosts_cannot_overwrite_a_later_choice() {
    use nexterm_session::trust::{identity, preview_key, records, update_record};
    let peer = Peer::start(false);
    let path = peer.path("known_hosts");
    let id = format!("[127.0.0.1]:{}", peer.read("port"));
    let old = format!("# preserve me\n{id} {}", peer.read("client_key.pub"));
    fs::write(&path, &old).unwrap();
    let rec = records(&path).unwrap().remove(0);
    assert_eq!(
        rec.fingerprint,
        identity(&peer.path("protected_key")).unwrap().fingerprint
    );
    let raw = peer.read("server_key.pub");
    assert!(preview_key(&peer.read("client_key")).is_err());
    assert!(update_record(&path, &rec, Some((&raw, "mismatch"))).is_err());
    assert_eq!(peer.read("known_hosts"), old);
    let fingerprint = preview_key(&raw).unwrap().fingerprint;
    update_record(&path, &rec, Some((&raw, &fingerprint))).unwrap();
    assert!(update_record(&path, &rec, None).is_err());
    let mut config = peer.config();
    config.trust = Trust::KnownHosts(path.clone());
    let (session, mut events) = start(config);
    wait(&mut events, |e| matches!(e, Event::Ready)).await;
    session.close();
    closed(&mut events).await.unwrap();
    let updated = records(&path).unwrap().remove(0);
    assert_eq!(updated.fingerprint, fingerprint);
    update_record(&path, &updated, None).unwrap();
    assert_eq!(peer.read("known_hosts"), "# preserve me\n");
}

async fn progress_to(
    events: &mut Updates,
    ticket: &nexterm_session::FileTicket,
    percent: u64,
) -> u64 {
    let Event::Progress{bytes,..}=wait(events,|e|matches!(e,Event::Progress{id,bytes,total} if *id==ticket.id && *bytes*100>=*total*percent)).await else{unreachable!()};
    bytes
}

#[tokio::test]
#[ignore = "run python tests/m0.py"]
async fn pause_check_resume_and_reject_changed_content() {
    let peer = Peer::start(false);
    let (session, mut events) = peer.connect().await;
    let data = (0..(8 * 1024 * 1024))
        .map(|i| (i % 251) as u8)
        .collect::<Vec<_>>();
    fs::write(peer.path("up.bin"), &data).unwrap();
    let job = Operation::Upload {
        local: peer.path("up.bin"),
        remote: "/up.bin".into(),
    };
    let mut ticket = session
        .request_checked(job.clone(), Collision::Ask)
        .unwrap();
    progress_to(&mut events, &ticket, 30).await;
    assert!(ticket.pause());
    let failure_info = failure(&mut events, ticket.id, FailureKind::Failed).await;
    let stage = peer
        .path("remote")
        .join(failure_info.cleanup.unwrap().trim_start_matches('/'));
    let (_, offset, total) = ticket.checkpoint().unwrap();
    eprintln!("Checked upload paused at {offset}/{total}");
    assert!(offset > 0 && offset < total);
    assert_eq!(fs::metadata(&stage).unwrap().len(), offset);
    assert!(!peer.path("remote/up.bin").exists());
    // Change only a byte not yet transferred. Prefix comparison alone would miss this.
    let mut changed = data.clone();
    *changed.last_mut().unwrap() ^= 1;
    fs::write(peer.path("up.bin"), &changed).unwrap();
    let original = fs::read(&stage).unwrap();
    ticket = session.resume_transfer(&ticket).unwrap();
    let err = failure(&mut events, ticket.id, FailureKind::Failed).await;
    assert!(err.message.contains("源文件已变化"), "{err}");
    assert_eq!(fs::read(&stage).unwrap(), original);
    fs::write(peer.path("up.bin"), &data).unwrap();
    let mut changed = original.clone();
    changed[0] ^= 1;
    fs::write(&stage, &changed).unwrap();
    ticket = session.resume_transfer(&ticket).unwrap();
    let err = failure(&mut events, ticket.id, FailureKind::Failed).await;
    assert!(err.message.contains("校验失败"), "{err}");
    assert_eq!(fs::read(&stage).unwrap(), changed);
    fs::write(&stage, &original).unwrap();
    let next = session.resume_transfer(&ticket).unwrap();
    assert!(session.resume_transfer(&ticket).is_err());
    wait(
        &mut events,
        |e| matches!(e,Event::Transferred{id,bytes,..}if *id==next.id && *bytes==total),
    )
    .await;
    assert_eq!(fs::read(peer.path("remote/up.bin")).unwrap(), data);
    assert!(!stage.exists());
    fs::write(peer.path("slow-read"), "").unwrap();
    let down = Operation::Download {
        remote: "/up.bin".into(),
        local: peer.path("back.bin"),
    };
    let next = session.request_checked(down, Collision::Ask).unwrap();
    progress_to(&mut events, &next, 30).await;
    assert!(next.pause());
    failure(&mut events, next.id, FailureKind::Failed).await;
    assert!(next.checkpoint().is_some());
    eprintln!(
        "Checked download paused at {}/{}",
        next.checkpoint().unwrap().1,
        total
    );
    let next = session.resume_transfer(&next).unwrap();
    wait(
        &mut events,
        |e| matches!(e,Event::Transferred{id,bytes,..}if *id==next.id && *bytes==total),
    )
    .await;
    assert_eq!(fs::read(peer.path("back.bin")).unwrap(), data);
    peer.assert_no_parts("");
    peer.assert_no_parts("remote");
    session.close();
    closed(&mut events).await.unwrap();
}

#[tokio::test]
#[ignore = "run python tests/m0.py"]
async fn interrupted_checked_transfers_need_manual_same_peer_continuation() {
    let peer = Peer::start(false);
    let other = Peer::start(false);
    let (foreign, mut foreign_events) = other.connect().await;
    let data = vec![19u8; 12 * 1024 * 1024];
    fs::write(peer.path("up.bin"), &data).unwrap();
    for op in [
        Operation::Upload {
            local: peer.path("up.bin"),
            remote: "/up.bin".into(),
        },
        Operation::Download {
            remote: "/up.bin".into(),
            local: peer.path("back.bin"),
        },
    ] {
        if matches!(op, Operation::Download { .. }) {
            fs::write(peer.path("gate-download"), "").unwrap();
        }
        let (session, mut events) = peer.connect().await;
        let ticket = session.request_checked(op.clone(), Collision::Ask).unwrap();
        progress_to(&mut events, &ticket, 67).await;
        send(&session, "drop-connection");
        let _ = failure(&mut events, ticket.id, FailureKind::Failed).await;
        assert!(closed(&mut events).await.is_err());
        let (_, pos, total) = ticket.checkpoint().expect("missing checked offset");
        eprintln!("Disconnected at confirmed offset {pos}/{total}");
        assert!(pos > 0 && pos < total);
        let out = match op {
            Operation::Download { local, .. } => local,
            _ => peer.path("remote/up.bin"),
        };
        assert!(!out.exists());
        assert!(foreign.resume_transfer(&ticket).is_err());
        let (session, mut events) = peer.connect().await;
        send(&session, "echo no-replay");
        reply(&mut events, "reply=no-replay").await;
        assert!(!out.exists());
        let next = session.resume_transfer(&ticket).unwrap();
        wait(
            &mut events,
            |e| matches!(e,Event::Transferred{id,bytes,..} if *id==next.id && *bytes==total),
        )
        .await;
        assert_eq!(fs::read(out).unwrap(), data);
        session.close();
        closed(&mut events).await.unwrap();
    }
    peer.assert_no_parts("");
    peer.assert_no_parts("remote");
    foreign.close();
    closed(&mut foreign_events).await.unwrap();
}
