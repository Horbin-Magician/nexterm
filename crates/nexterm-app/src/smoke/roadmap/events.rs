use super::*;
use crate::workspace::notifications;
use std::time::Duration;
use targets::{Target::Button, click};

pub(in crate::smoke) async fn check(ui: &Desk, cx: &mut Cx, root: &Path, out: &Path) -> Result<()> {
    run(ui, cx, root, out, true, false).await?;
    let a = &active(ui, cx)?;
    until(a, cx, "SSH directory", |t| t.files.directory.is_some()).await?;
    let a_id = a.read_with(cx, |t, _| t.id)?;
    let mac = cfg!(target_os = "macos");
    press(cx, if mac { "cmd-shift-g" } else { "ctrl-shift-g" }).await?;
    click(cx, Button("shell-link")).await?;
    click(cx, Button("manager-confirm")).await?;
    until(a, cx, "short command", |t| {
        t.signal
            .as_ref()
            .and_then(|s| s.last.as_ref())
            .is_some_and(|d| d.exit == 7)
    })
    .await?;
    press(cx, "escape").await?;
    ensure!(ui.read_with(cx, |_, cx| notifications::count(cx) == 0)?);
    for number in 2..=3 {
        text(cx, "m9-event-watch").await?;
        press(cx, "enter").await?;
        until(a, cx, "start event", |t| {
            t.signal.as_ref().is_some_and(|s| s.running)
        })
        .await?;
        if number == 2 {
            press(cx, if mac { "cmd-shift-d" } else { "ctrl-shift-d" }).await?;
            super::super::until_root(ui, cx, "split", |d| d.tabs.len() == 2).await?;
            until(&active(ui, cx)?, cx, "other PTY", |t| {
                t.phase == Phase::Live && t.files.directory.is_some()
            })
            .await?;
        }
        until(a, cx, "long command completed", |t| {
            t.signal
                .as_ref()
                .and_then(|s| s.last.as_ref())
                .is_some_and(|v| {
                    v.number == number && v.exit == 23 && v.elapsed >= Duration::from_secs(1)
                })
        })
        .await?;
        until(a, cx, "cwd changed in original pane", |t| {
            t.files
                .directory
                .as_ref()
                .is_some_and(|d| d.path == "/logs")
        })
        .await?;
        settle(cx).await;
        ensure!(ui.read_with(cx, |_, cx| notifications::count(cx) == 1)?);
        if number == 2 {
            ensure!(active(ui, cx)?.read_with(cx, |t, _| {
                t.id != a_id
                    && t.signal.is_none()
                    && t.files
                        .directory
                        .as_ref()
                        .is_some_and(|d| d.path != "/logs")
            })?);
            #[cfg(windows)]
            {
                cx.update(|w, _| Presentation::Hide.apply(w))?;
                visibility(ui, cx, &[Presentation::Hide]).await?;
            }
            cx.update(|_, cx| notifications::respond_latest(cx))?;
            #[cfg(windows)]
            visibility(ui, cx, &[Presentation::Show]).await?;
            super::super::until_root(ui, cx, "notification selects correct pane", |d| {
                d.selected == Some(a_id)
            })
            .await?;
            ensure!(ui.read_with(cx, |_, cx| notifications::count(cx) == 0)?);
            capture(cx, out, "notified.png").await?;
        }
    }
    text(cx, "m9-event-lost").await?;
    press(cx, "enter").await?;
    until(a, cx, "incomplete command", |t| {
        t.signal.as_ref().is_some_and(|s| s.running)
    })
    .await?;
    until(a, cx, "missing end is unknown", |t| {
        t.phase == Phase::Closed
            && t.signal
                .as_ref()
                .is_some_and(|s| !s.running && s.last.is_none())
    })
    .await?;
    ensure!(ui.read_with(cx, |_, cx| notifications::count(cx) == 1)?);
    press(cx, if mac { "cmd-shift-r" } else { "ctrl-shift-r" }).await?;
    until(a, cx, "manual reconnect", |t| {
        t.generation == 2 && t.phase == Phase::Live && t.signal.is_none()
    })
    .await?;
    ui.update_in(cx, |d, w, cx| {
        let id = d
            .tabs
            .iter()
            .map(|t| t.read(cx).id)
            .find(|id| *id != a_id)
            .unwrap();
        d.select_tab(id, w, cx);
        #[cfg(windows)]
        Presentation::Hide.apply(w);
    })?;
    #[cfg(windows)]
    visibility(ui, cx, &[Presentation::Hide]).await?;
    cx.update(|_, cx| notifications::respond_latest(cx))?;
    settle(cx).await;
    #[cfg(windows)]
    {
        visibility(ui, cx, &[Presentation::Hide]).await?;
        cx.update(|w, _| Presentation::Show.apply(w))?;
        visibility(ui, cx, &[Presentation::Show]).await?;
    }
    ensure!(active(ui, cx)?.read_with(cx, |t, _| t.id != a_id)?);
    ensure!(ui.read_with(cx, |_, cx| notifications::count(cx) == 0)?);
    let report = "M9 two panes, short and long command events, one notification per command, missing end unknown, stale click after reconnect ignored";
    #[cfg(windows)]
    let report = format!("{report}, only current notifications restore a hidden window");
    fs::write(root.join("m9-events.passed"), report)?;
    Ok(())
}
