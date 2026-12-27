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
            _ => "printf '本地%s\\n' \"$PWD\"; cat cwd-check.txt; echo; stty size\r",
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
        session.resize(Size::new(124, 32));
        // Resize and the first default prompt arrive independently. In
        // particular PSReadLine may flush input while it starts up.
        let mut screen = String::new();
        let mut submitted = false;
        let matched = timeout(Duration::from_secs(25), async {
            loop {
                match events.next().await.expect("PTY worker ended") {
                    Event::Frame(frame) => {
                        screen = frame.text().replace('\n', "");
                        if frame.size != Size::new(124, 32) {
                            continue;
                        }
                        if !submitted && (!cfg!(windows) || screen.contains("中文 目录>")) {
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
            "{name} CJK test stalled, submitted={submitted}, cwd={}, token={}, marker={}, frame chars={}",
            screen.contains("中文 目录"),
            screen.contains(&token),
            screen.contains("本地"),
            screen.len()
        );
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

#[tokio::test]
async fn missing_program_and_directory_fail_without_opening_a_shell() {
    let dir = tempfile::tempdir().unwrap();
    for program in [
        LocalProgram::custom(dir.path().join("missing")),
        LocalProgram::available().remove(0),
    ] {
        let bad = LocalShell {
            program,
            directory: Some(dir.path().join("missing")),
            clean_start: true,
        };
        let (_session, events) = Session::start_local(
            &Handle::current(),
            bad,
            Size::new(80, 24),
            TerminalOptions::default(),
        );
        let error = closed(events).await.unwrap_err();
        assert!(format!("{error}").contains("不可用"));
    }
}
