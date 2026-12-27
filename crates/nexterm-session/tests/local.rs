//! Real native PTYs, temporary working directories. Never use the user's
//! startup scripts or establish network connections.
use nexterm_session::{
    Event, Input, LocalProgram, LocalShell, Operation, Session, Size, TerminalOptions, Updates,
};
use std::time::Duration;
use tokio::{runtime::Handle, time::timeout};

async fn next(events: &mut Updates) -> Event {
    timeout(Duration::from_secs(12), events.next())
        .await
        .expect("PTY stalled")
        .expect("missing exit")
}

async fn closed(mut events: Updates) -> anyhow::Result<()> {
    loop {
        match next(&mut events).await {
            Event::Closed(result) => return result,
            Event::HostKey { .. } | Event::Directory(_) => panic!("SSH event in local pane"),
            _ => {}
        }
    }
}

#[tokio::test]
async fn local_shell_cjk_resize_exit_and_close() {
    let dir = tempfile::tempdir().unwrap();
    let cwd = dir.path().join("中文 目录");
    std::fs::create_dir(&cwd).unwrap();
    let token = uuid::Uuid::new_v4().to_string();
    std::fs::write(cwd.join("cwd-check.txt"), &token).unwrap();
    let programs = LocalProgram::available();
    let mut tested = Vec::new();
    for program in programs.into_iter().filter(|p| p.distribution.is_none()) {
        let name = program.label.clone();
        eprintln!("Checking {name}");
        let cmd = match name.as_str() {
            "CMD" => "echo 本地%CD% & type cwd-check.txt\r",
            "Windows PowerShell" | "PowerShell 7" => {
                "Write-Output ('本地'+$PWD.Path); Get-Content -LiteralPath ./cwd-check.txt\r"
            }
            _ => {
                "/bin/stty size > pty-size.txt; cat pty-size.txt; printf '本地%s\\n' \"$PWD\"; cat cwd-check.txt; echo\r"
            }
        };
        let shell = LocalShell {
            program,
            directory: Some(cwd.clone()),
            clean_start: true,
        };
        let (session, mut events) = Session::start_local(
            &Handle::current(),
            shell,
            Size::new(115, 25),
            TerminalOptions::default(),
        );
        assert!(session.request(Operation::List(".".into())).is_err());
        let ready = next(&mut events).await;
        if let Event::Closed(e) = ready {
            panic!("{name} failed: {e:?}")
        }
        if !matches!(ready, Event::Ready | Event::Frame(_)) {
            panic!("unexpected initial state")
        }
        // Updates prioritizes the latest frame over Ready. A late consumer
        // can see the entire prompt in the first event and never get another
        // frame until it issues the resize.
        let mut first = Some(ready);
        // Observe the first prompt before resizing. Some shells restore their
        // saved dimensions during startup, and PSReadLine can flush early input.
        let mut resized = false;
        let mut screen = String::new();
        let mut submitted = false;
        let matched = timeout(Duration::from_secs(25), async {
            loop {
                let event = match first.take() {
                    Some(event) => event,
                    None => events.next().await.expect("PTY worker ended"),
                };
                match event {
                    Event::Frame(frame) => {
                        screen = frame.text().replace('\n', "");
                        if !resized {
                            let prompted = if cfg!(windows) {
                                screen.contains("中文 目录>")
                            } else {
                                screen.trim_end().ends_with(['$', '%', '#'])
                            };
                            if prompted {
                                session.resize(Size::new(124, 32));
                                resized = true;
                            }
                            continue;
                        }
                        if frame.size != Size::new(124, 32) {
                            continue;
                        }
                        if !submitted {
                            session.send(Input::Text(cmd.into())).unwrap();
                            submitted = true;
                        }
                        // Windows may expand an 8.3 TEMP path and macOS may
                        // canonicalize /var. Verify the directory by reading a
                        // unique relative file, without echoing the marker.
                        if screen.contains(&token)
                            && screen.contains("本地")
                            && screen.contains("中文 目录")
                            && (cfg!(windows) || screen.contains("32 124"))
                        {
                            return;
                        }
                    }
                    Event::Closed(e) => panic!("unexpected {name} exit {e:?}"),
                    _ => {}
                }
            }
        })
        .await;
        assert!(
            matched.is_ok(),
            "{name} CJK test stalled, submitted={submitted}, cwd={}, token={}, marker={}, frame chars={}, stty={:?}",
            screen.contains("中文 目录"),
            screen.contains(&token),
            screen.contains("本地"),
            screen.len(),
            std::fs::read_to_string(cwd.join("pty-size.txt")).ok()
        );
        if !cfg!(windows) {
            let size = cwd.join("pty-size.txt");
            assert_eq!(std::fs::read_to_string(&size).unwrap().trim(), "32 124");
            std::fs::remove_file(size).unwrap();
        }
        if name == "CMD" || name == "zsh" {
            session.send(Input::Text("exit\r".into())).unwrap();
        } else {
            session.close();
        }
        closed(events).await.unwrap();
        tested.push(name);
    }
    eprintln!("Native PTYs tested: {tested:?}");
    assert!(!tested.is_empty());
}

async fn assert_launch_rejected(program: LocalProgram, directory: &std::path::Path, reason: &str) {
    let bad = LocalShell {
        program,
        directory: Some(directory.to_owned()),
        clean_start: true,
    };
    let (_session, events) = Session::start_local(
        &Handle::current(),
        bad,
        Size::new(80, 24),
        TerminalOptions::default(),
    );
    let error = closed(events).await.unwrap_err();
    assert!(error.to_string().contains(reason), "{error:#}");
}

#[tokio::test]
async fn missing_program_and_directory_fail_without_opening_a_shell() {
    let dir = tempfile::tempdir().unwrap();
    // Break only one setting at a time. A missing directory must not
    // accidentally satisfy the assertion for a missing executable.
    assert_launch_rejected(
        LocalProgram::custom(dir.path().join("missing.exe")),
        dir.path(),
        "程序不可用",
    )
    .await;
    assert_launch_rejected(
        LocalProgram::available().remove(0),
        &dir.path().join("missing"),
        "启动目录不可用",
    )
    .await;
}

#[cfg(windows)]
#[tokio::test]
async fn removed_wsl_distribution_is_rejected_before_creating_a_pty() {
    let dir = tempfile::tempdir().unwrap();
    // A regular file passes path validation without invoking the system
    // WSL stub, installing a distribution or using anyone's shell profile.
    let path = dir.path().join("wsl.exe");
    std::fs::write(&path, []).unwrap();
    let stale = LocalProgram {
        label: "WSL · Nexterm-test".into(),
        path,
        distribution: Some("Nexterm-test".into()),
    };
    assert_launch_rejected(stale, dir.path(), "WSL 发行版不可用").await;
}
