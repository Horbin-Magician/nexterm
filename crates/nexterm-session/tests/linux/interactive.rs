//! One OpenSSH login shared with the monitoring test. No simulated OSC
//! events: the guest's interactive programs must produce the prompt hooks.
use anyhow::{Context, Result, bail, ensure};
use nexterm_session::{
    Event, Input, Mode, Session, Updates,
    manager::{Action, Document, Location, Response},
    shell::{Installation, Shell, Signal, change_directory},
};
use std::time::Duration;
use tokio::time::timeout;
use zeroize::Zeroizing;

const DEST: &str = "/home/demo/日志 ' 01";
const LIMIT: Duration = Duration::from_secs(15);

async fn request(session: &Session, action: Action) -> Result<Response> {
    timeout(LIMIT, session.manage(action)?.result).await??
}

async fn read(session: &Session, path: &Location) -> Result<Document> {
    let parent = path.parent().context("missing parent")?;
    let Response::Listing(items) = request(session, Action::List(parent)).await? else {
        bail!("expected directory listing")
    };
    let item = items
        .items
        .into_iter()
        .find(|i| &i.path == path)
        .context("missing text file")?;
    let Response::Text(file) = request(session, Action::Read(item)).await? else {
        bail!("expected text")
    };
    Ok(file)
}

async fn save(
    session: &Session,
    path: &Location,
    old: Option<Document>,
    value: &str,
) -> Result<Document> {
    let action = Action::Save {
        path: path.clone(),
        original: old,
        content: Zeroizing::new(value.to_owned()),
    };
    let Response::Text(file) = request(session, action).await? else {
        bail!("expected saved document")
    };
    Ok(file)
}

async fn editor(session: &Session) -> Result<()> {
    let dir = Location::Remote(DEST.to_owned());
    request(
        session,
        Action::Create {
            path: dir.clone(),
            folder: true,
        },
    )
    .await?;
    let file = dir.child("配置.ini")?;
    let old = save(session, &file, None, "第一行\r\n").await?;
    ensure!(old.item().owner == Some((1000, 1000)) && old.item().mode == Some(0o600));
    request(
        session,
        Action::Mode {
            item: old.item().clone(),
            bits: 0o640,
        },
    )
    .await?;
    let current = read(session, &file).await?;
    ensure!(current.item().mode == Some(0o640));
    let next = save(session, &file, Some(current.clone()), "第二行\r\n").await?;
    ensure!(next.item().owner == old.item().owner && next.item().mode == Some(0o640));
    let backup = Location::Remote(next.backup().context("no backup")?.to_owned());
    ensure!(read(session, &backup).await?.text() == old.text());
    ensure!(
        save(session, &file, Some(current), "stale draft")
            .await
            .is_err()
    );
    ensure!(read(session, &file).await?.text() == "第二行\r\n");
    println!("OpenSSH text: CJK path, CRLF, mode 0600 -> 0640, owner, backup and stale edit OK");
    Ok(())
}

// A prompt can arrive before or after the coalesced VT frame. Require both
// when the test is waiting for a command, and only use the new input mode.
async fn prompt(
    events: &mut Updates,
    label: &str,
    expected: Option<(&Installation, u64, u8, &str)>,
) -> Result<Mode> {
    let mut signal: Option<Signal> = None;
    let mut mode = None;
    let mut frames = 0;
    let mut last = None;
    timeout(LIMIT, async {
        while let Some(event) = events.next().await {
            match event {
                Event::Frame(frame) => {
                    let text = frame.text();
                    frames += 1;
                    let suffix = text.trim_end().ends_with(label);
                    last = Some((suffix, frame.mode.bracketed_paste, frame.input_position));
                    mode = (suffix && frame.mode.bracketed_paste).then_some(frame.mode);
                }
                Event::Integration(_) if expected.is_none() => bail!("unexpected event without hooks"),
                Event::Integration(event) => signal = Some(event),
                Event::Closed(result) => {
                    result?;
                    bail!("unexpected disconnect")
                }
                _ => {}
            }
            let Some(mode) = mode else { continue };
            if let Some((installation, number, exit, directory)) = expected {
                let Some(s) = signal.as_ref() else { continue };
                ensure!(
                    &s.source == installation,
                    "prompt from a different installation"
                );
                if s.running || s.directory.as_deref() != Some(directory) {
                    continue;
                }
                if number != 0 {
                    let Some(done) = s.last.as_ref() else {
                        continue;
                    };
                    if done.number < number {
                        continue;
                    }
                    ensure!(
                        done.number == number && done.exit == exit,
                        "completion {done:?}, expected #{number} exit {exit}"
                    );
                    if exit != 0 {
                        ensure!(
                            done.elapsed >= Duration::from_millis(200),
                            "missing duration"
                        );
                    }
                }
            }
            return Ok(mode);
        }
        bail!("no PTY")
    })
    .await
    .with_context(|| {
        format!(
            "waiting for {label}, frames={frames}, last (prompt, bracketed paste, position)={last:?}, signal received={}",
            signal.is_some()
        )
    })?
}

async fn interactive(session: &Session, events: &mut Updates, shell: Shell) -> Result<()> {
    let label = match shell {
        Shell::Bash => "probe-bash>",
        Shell::Zsh => "probe-zsh>",
    };
    let mode = prompt(events, label, None)
        .await
        .context("waiting for first interactive prompt")?;
    let hook = Installation::new(shell);
    timeout(LIMIT, session.integrate(&hook, mode, true)?).await???;
    let mut mode = prompt(events, label, Some((&hook, 0, 0, "/home/demo"))).await?;
    for (number, line, exit, cwd) in [
        (1, change_directory(DEST)?, 0, DEST),
        (2, "sleep 0.3 && false".into(), 1, DEST),
        (3, "test -r 配置.ini".into(), 0, DEST),
        (4, change_directory("/home/demo")?, 0, "/home/demo"),
    ] {
        timeout(LIMIT, session.submit(Zeroizing::new(line), mode, true)?).await???;
        mode = prompt(events, label, Some((&hook, number, exit, cwd))).await?;
    }
    timeout(LIMIT, session.integrate(&hook, mode, false)?).await???;
    prompt(events, label, None)
        .await
        .context("waiting for prompt after removal")?;
    session.send(Input::Text("exit 0\r".into()))?;
    println!("{shell:?} via SSH: prompt, quoted directory, exits 0/1/0/0, duration and removal OK");
    Ok(())
}

pub(super) async fn exercise(session: &Session, events: &mut Updates) -> Result<()> {
    editor(session).await?;
    // The parent ash asks for the cursor position immediately after drawing
    // its prompt. Starting zsh on that first frame can put the command ahead
    // of the reply and leave the reply in zsh's input buffer. Run the two
    // children in sequence without an intermediate interactive ash prompt.
    session.send(Input::Text(
        concat!(
            "PS1='probe-'bash'> ' /bin/bash --norc --noprofile -i && ",
            "PS1='probe-'zsh'> ' /bin/zsh -f -i\r"
        )
        .into(),
    ))?;
    interactive(session, events, Shell::Bash).await?;
    interactive(session, events, Shell::Zsh).await?;
    timeout(LIMIT, async {
        while let Some(event) = events.next().await {
            match event {
                Event::Frame(frame) if frame.text().trim_end().ends_with("demo@nexterm-lab:~$") => {
                    return Ok(());
                }
                Event::Integration(_) => bail!("unexpected event after removal"),
                Event::Closed(_) => break,
                _ => {}
            }
        }
        bail!("no parent shell")
    })
    .await??;
    Ok(())
}
