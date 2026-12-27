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
    let programs = LocalProgram::available();
    let mut tested = Vec::new();
    for program in programs.into_iter().filter(|p| p.distribution.is_none()) {
        let name = program.label.clone();
        let cmd = match name.as_str() {
            "CMD" => "echo 本地%CD%\r",
            "Windows PowerShell" | "PowerShell 7" => "Write-Output ('本地'+$PWD.Path)\r",
            _ => "printf '本地%s\\n' \"$PWD\"; stty size\r",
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
        while !matches!(next(&mut events).await, Event::Frame(ref frame) if frame.size==Size::new(124,32))
        {
        }
        session.send(Input::Text(cmd.into())).unwrap();
        let mut screen = String::new();
        let marker = if cfg!(windows) {
            format!("本地{}", cwd.display())
        } else {
            "32 124".into()
        };
        let matched = timeout(Duration::from_secs(15), async {
            loop {
                match next(&mut events).await {
                    Event::Frame(frame) => {
                        screen = frame.text();
                        if frame.size == Size::new(124, 32)
                            && screen.contains(&marker)
                            && screen.contains("中文 目录")
                        {
                            return true;
                        }
                    }
                    Event::Closed(e) => panic!("unexpected {name} exit {e:?}"),
                    _ => {}
                }
            }
        })
        .await;
        assert!(
            matched.unwrap_or(false),
            "{name} did not echo CJK in cwd, screen length {}",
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
