//! Exercise each incremental desktop workflow with an isolated profile root.
use super::{Cx, Desk, Phase, active, capture, press, run, settle, targets, text, until};
use anyhow::{Result, ensure};
use std::{fs, path::Path};

pub(super) async fn terminal(ui: &Desk, cx: &mut Cx, root: &Path, out: &Path) -> Result<()> {
    run(ui, cx, root, out, true, false).await?;
    let tab = &active(ui, cx)?;
    let mac = cfg!(target_os = "macos");
    let find = if mac { "cmd-f" } else { "ctrl-shift-f" };
    let all = if mac { "cmd-a" } else { "ctrl-a" };
    until(tab, cx, "M5 live", |t| {
        t.phase == Phase::Live && t.files.directory.is_some() && t.frame.is_some()
    })
    .await?;
    tab.update_in(cx, |t, _, _| t.surface.test_clipboard = Some(String::new()))?;
    text(cx, "m5-sample").await?;
    press(cx, "enter").await?;
    until(tab, cx, "M5 history", |t| {
        t.frame
            .as_ref()
            .is_some_and(|f| f.text().contains("later-049"))
    })
    .await?;
    press(cx, find).await?;
    text(cx, "Error").await?;
    until(tab, cx, "M5 all results", |t| {
        t.find_status() == "1 / 3" && t.frame.as_ref().is_some_and(|f| f.offset > 0)
    })
    .await?;
    press(cx, "shift-enter").await?;
    until(tab, cx, "wrap backward", |t| t.find_status() == "3 / 3").await?;
    press(cx, "enter").await?;
    until(tab, cx, "wrap forward", |t| t.find_status() == "1 / 3").await?;
    capture(cx, out, "find.png").await?;
    targets::click(cx, targets::Target::Button("find-copy")).await?;
    ensure!(
        tab.read_with(cx, |t, _| t.surface.test_clipboard.as_deref()
            == Some("Error"))?,
        "copy wrong match"
    );
    targets::click(cx, targets::Target::Button("find-case")).await?;
    until(tab, cx, "M5 case", |t| t.find_status() == "1 / 1").await?;
    targets::click(cx, targets::Target::Button("find-regex")).await?;
    press(cx, all).await?;
    text(cx, "[").await?;
    until(tab, cx, "M5 malformed regex", |t| {
        t.find_status().contains("语法错误")
    })
    .await?;
    press(cx, all).await?;
    text(cx, "never-submit").await?;
    until(tab, cx, "no results", |t| t.find_status() == "0 / 0").await?;
    press(cx, all).await?;
    text(cx, r"(?i)error\s+\d+").await?;
    until(tab, cx, "valid regex", |t| t.find_status() == "1 / 3").await?;
    press(cx, "escape").await?;
    ensure!(
        tab.update_in(cx, |t, w, _| !t.find_open() && t.focus.is_focused(w))?,
        "search kept PTY focus"
    );
    press(cx, if mac { "cmd-," } else { "ctrl-," }).await?;
    text(cx, "Nexterm Missing Font").await?;
    press(cx, "tab").await?;
    press(cx, "tab").await?;
    text(cx, "17").await?;
    capture(cx, out, "preferences.png").await?;
    press(cx, if mac { "cmd-enter" } else { "ctrl-enter" }).await?;
    until(tab, cx, "M5 apply", |t| t.surface.style.size == Some(17)).await?;
    text(cx, "exit").await?;
    press(cx, "enter").await?;
    until(tab, cx, "offline", |t| t.phase == Phase::Closed).await?;
    press(cx, find).await?;
    text(cx, "日志结尾").await?;
    until(tab, cx, "M5 offline find", |t| t.find_status() == "1 / 3").await?;
    capture(cx, out, "offline.png").await?;
    press(cx, "escape").await?;
    settle(cx).await;
    fs::write(
        root.join("m5.passed"),
        "M5 search, case, regex, cycle, clipboard, focus, font fallback, preferences and offline CJK",
    )?;
    Ok(())
}

pub(super) async fn panes(
    ui: &Desk,
    cx: &mut Cx,
    root: &Path,
    out: &Path,
    restore: bool,
) -> Result<()> {
    use super::until_root;
    use targets::Target::Button;
    if restore {
        until_root(ui, cx, "restore", |d| !d.profiles.busy && d.tabs.len() == 4).await?;
        ensure!(ui.read_with(cx, |d, cx| d.tabs.iter().all(|tab| {
            let t = tab.read(cx);
            t.phase == Phase::Closed
                && t.generation == 0
                && t.target.profile.host.is_empty()
                && !t.files.busy()
        }))?);
        capture(cx, out, "missing.png").await?;
        fs::write(root.join("restore.passed"), "offline")?;
        return Ok(());
    }
    let mac = cfg!(target_os = "macos");
    let x = if mac { "cmd-shift-d" } else { "ctrl-shift-d" };
    let y = if mac { "cmd-shift-e" } else { "ctrl-shift-e" };
    let zoom = if mac { "cmd-shift-m" } else { "ctrl-shift-m" };
    let layout = if mac { "cmd-shift-b" } else { "ctrl-shift-b" };
    let next = if mac { "cmd-shift-]" } else { "ctrl-shift-]" };
    run(ui, cx, root, out, true, false).await?;
    let mut tabs = Vec::new();
    for (index, key) in [None, Some(x), Some(y), Some(y)].into_iter().enumerate() {
        if index == 3 {
            press(cx, next).await?;
        }
        if let Some(key) = key {
            press(cx, key).await?;
        }
        until_root(ui, cx, "new pane", |d| d.tabs.len() == index + 1).await?;
        let tab = active(ui, cx)?;
        until(&tab, cx, "independent shell", |t| {
            t.phase == Phase::Live && t.files.directory.is_some() && t.frame.is_some()
        })
        .await?;
        text(cx, &format!("echo pane-marker-{index}")).await?;
        press(cx, "enter").await?;
        until(&tab, cx, "mark", |t| {
            t.frame
                .as_ref()
                .is_some_and(|f| f.text().contains(&format!("reply=pane-marker-{index}")))
        })
        .await?;
        tabs.push(tab);
    }
    for (index, tab) in tabs.iter().enumerate() {
        let screen = tab.read_with(cx, |t, _| t.frame.as_ref().unwrap().text())?;
        ensure!(
            !(0..4).any(|i| i != index && screen.contains(&format!("pane-marker-{i}"))),
            "cross-pane input"
        );
    }
    capture(cx, out, "split.png").await?;
    press(cx, zoom).await?;
    capture(cx, out, "zoom.png").await?;
    press(cx, zoom).await?;
    press(cx, layout).await?;
    text(cx, "四个窗格").await?;
    press(cx, "tab").await?;
    text(cx, "333").await?;
    targets::click(cx, Button("apply-tab")).await?;
    press(cx, layout).await?;
    press(cx, "tab").await?;
    press(cx, "tab").await?;
    text(cx, "开发").await?;
    capture(cx, out, "workspace.png").await?;
    targets::click(cx, Button("save-workspace")).await?;
    until_root(ui, cx, "named workspace", |d| {
        d.layouts.data.named.contains_key("开发")
    })
    .await?;
    press(cx, layout).await?;
    targets::click(cx, Button("restore-layout")).await?;
    until_root(ui, cx, "remember last", |d| d.layouts.data.restore_on_start).await?;
    press(cx, if mac { "cmd-w" } else { "ctrl-shift-w" }).await?;
    until_root(ui, cx, "only close one", |d| d.tabs.len() == 3).await?;
    let owner = active(ui, cx)?;
    owner.update_in(cx, |t, _, cx| {
        t.transfer(root.join("moving.bin"), None)?;
        cx.notify();
        Ok::<_, anyhow::Error>(())
    })??;
    super::files::progress(&owner, cx).await?;
    press(cx, layout).await?;
    targets::click(cx, Button("detach-tab")).await?;
    until_root(ui, cx, "move out", |d| d.tabs.is_empty()).await?;
    let destination = cx
        .update(|w, cx| {
            cx.windows()
                .into_iter()
                .find(|handle| *handle != w.window_handle())
                .and_then(|h| h.downcast::<crate::workspace::Workspace>())
        })?
        .expect("missing second window");
    let (id, generation) = owner.read_with(cx, |t, _| (t.id, t.generation))?;
    let cancelled = cx.update(|_, cx| {
        destination.update(cx, |moved, _, cx| {
            if moved.selected != Some(id) || moved.tabs.len() != 3 {
                return false;
            }
            moved.tab(id, cx).unwrap().update(cx, |t, cx| {
                if t.generation != generation || !t.files.busy() {
                    return false;
                }
                t.cancel_transfer();
                cx.notify();
                true
            })
        })
    })??;
    ensure!(cancelled, "transfer did not follow pane");
    until(&owner, cx, "cancel in new window", |t| {
        !t.files.busy()
            && t.files
                .report
                .as_ref()
                .is_some_and(|r| r.status == crate::files::Status::Cancelled)
    })
    .await?;
    fs::write(
        root.join("m6.passed"),
        "M6 nested independent panes, zoom, close, title, named layout, live move, targeted cancellation and offline restoration",
    )?;
    Ok(())
}

pub(super) async fn local(ui: &Desk, cx: &mut Cx, root: &Path, out: &Path) -> Result<()> {
    use super::until_root;
    until_root(ui, cx, "profile book", |d| !d.profiles.busy).await?;
    let mac = cfg!(target_os = "macos");
    press(cx, if mac { "cmd-shift-u" } else { "ctrl-shift-u" }).await?;
    text(cx, &root.join("本地 目录").display().to_string()).await?;
    capture(cx, out, "local-picker.png").await?;
    targets::click(cx, targets::Target::Button("open-local")).await?;
    until_root(ui, cx, "local tab", |d| d.tabs.len() == 1).await?;
    let tab = active(ui, cx)?;
    until(&tab, cx, "local start", |t| {
        t.local.is_some() && t.phase == Phase::Live && t.frame.is_some()
    })
    .await?;
    let command = if mac {
        "printf '测试-%s\\n' '本机'"
    } else {
        "Write-Output ('测试-' + '本机')"
    };
    text(cx, command).await?;
    press(cx, "enter").await?;
    until(&tab, cx, "local echo", |t| {
        t.frame
            .as_ref()
            .is_some_and(|f| f.text().contains("测试-本机"))
    })
    .await?;
    ensure!(tab.read_with(cx, |t, _| t.files.hidden
        && !t.has_files_toggle()
        && t.files.directory.is_none())?);
    capture(cx, out, "local.png").await?;
    text(cx, "exit").await?;
    press(cx, "enter").await?;
    until(&tab, cx, "local exit", |t| {
        t.phase == Phase::Closed && t.frame.is_some()
    })
    .await?;
    fs::write(
        root.join("m7.passed"),
        "Local PTY, working directory, CJK echo, no SFTP, child exit and read-only final frame",
    )?;
    Ok(())
}

pub(super) async fn mfa(ui: &Desk, cx: &mut Cx, root: &Path, out: &Path) -> Result<()> {
    for cancel in [true, false] {
        run(ui, cx, root, out, true, false).await?;
        let tab = &active(ui, cx)?;
        until(tab, cx, "MFA first round", |t| {
            t.challenge
                .as_ref()
                .is_some_and(|r| r.request.prompts[0].echo)
        })
        .await?;
        text(cx, "demo-team").await?;
        press(cx, "enter").await?;
        until(tab, cx, "MFA second round", |t| {
            t.challenge
                .as_ref()
                .is_some_and(|r| !r.request.prompts[0].echo)
        })
        .await?;
        text(cx, "discarded").await?;
        let field = tab.read_with(cx, |t, _| t.challenge.as_ref().unwrap().fields[0].clone())?;
        ensure!(field.read_with(cx, |f, _| f.text() == "discarded"));
        tab.update_in(cx, |t, w, cx| {
            t.set_foreground(false, w, cx);
            t.set_foreground(true, w, cx)
        })?;
        ensure!(field.read_with(cx, |f, _| f.text().is_empty()));
        if cancel {
            text(cx, "cancel-me").await?;
            capture(cx, out, "challenge.png").await?;
            press(cx, "escape").await?;
            super::until_root(ui, cx, "MFA cancelled", |d| d.tabs.is_empty()).await?;
        } else {
            text(cx, fs::read_to_string(root.join("secret"))?.trim()).await?;
            targets::click(cx, targets::Target::Button("submit-challenge")).await?;
            until(tab, cx, "MFA completed", |t| {
                t.phase == Phase::Live && t.challenge.is_none()
            })
            .await?;
        }
        ensure!(field.read_with(cx, |f, _| f.text().is_empty()));
    }
    fs::write(
        root.join("m7-mfa.passed"),
        "SSH challenge focus, clearing on leave, cancel, hidden answer, submit, single login",
    )?;
    Ok(())
}

pub(super) async fn retry(ui: &Desk, cx: &mut Cx, root: &Path, out: &Path) -> Result<()> {
    super::until_root(ui, cx, "profile book", |d| !d.profiles.busy).await?;
    ui.update_in(cx, |d, _, _| {
        d.profiles.book.network.default.retries = Some(3);
        d.profiles.book.network.default.backoff = Some(1);
    })?;
    run(ui, cx, root, out, true, false).await?;
    let tab = &active(ui, cx)?;
    until(tab, cx, "live", |t| {
        t.phase == Phase::Live && t.frame.is_some()
    })
    .await?;
    text(cx, "echo m1-only-once").await?;
    press(cx, "enter").await?;
    until(tab, cx, "echo", |t| {
        t.frame
            .as_ref()
            .is_some_and(|f| f.text().contains("reply=m1-only-once"))
    })
    .await?;
    fs::write(root.join("refuse-next"), "")?;
    text(cx, "drop-connection").await?;
    press(cx, "enter").await?;
    until(tab, cx, "first delay", |t| t.retry_delay == Some(1)).await?;
    until(tab, cx, "second delay", |t| t.retry_delay == Some(2)).await?;
    capture(cx, out, "backoff.png").await?;
    until(tab, cx, "recovered", |t| {
        t.phase == Phase::Live && t.generation == 3 && t.frame.is_some() && t.retry_count == 0
    })
    .await?;
    text(cx, "echo after").await?;
    press(cx, "enter").await?;
    until(tab, cx, "recovered echo", |t| {
        t.frame
            .as_ref()
            .is_some_and(|f| f.text().contains("reply=after"))
    })
    .await?;
    text(cx, "drop-connection").await?;
    press(cx, "enter").await?;
    until(tab, cx, "retry stop", |t| t.retry_delay == Some(1)).await?;
    targets::click(cx, targets::Target::Button("stop-retry")).await?;
    cx.background_executor()
        .timer(std::time::Duration::from_millis(1350))
        .await;
    ensure!(tab.read_with(cx, |t, _| t.phase == Phase::Closed
        && t.generation == 3
        && t.session.is_none())?);
    fs::write(
        root.join("m7-retry.passed"),
        "Disconnection, backoff 1s / 2s, recovery after an extra reset, no replay, stop before next login",
    )?;
    Ok(())
}

pub(super) async fn config(ui: &Desk, cx: &mut Cx, root: &Path, out: &Path) -> Result<()> {
    use super::until_root;
    use targets::{Target::Button, click};
    let mac = cfg!(target_os = "macos");
    let open = if mac { "cmd-shift-i" } else { "ctrl-shift-i" };
    until_root(ui, cx, "book", |d| !d.profiles.busy).await?;
    super::login_form(ui, cx, root).await?;
    press(cx, if mac { "cmd-s" } else { "ctrl-s" }).await?;
    until_root(ui, cx, "save", |d| {
        !d.profiles.busy && d.profiles.book.entries().len() == 1
    })
    .await?;
    press(cx, open).await?;
    text(cx, "8").await?;
    for v in ["21", "4", "3", "2"] {
        press(cx, "tab").await?;
        text(cx, v).await?;
    }
    click(cx, Button("net-socks")).await?;
    text(cx, "127.0.0.1").await?;
    capture(cx, out, "settings.png").await?;
    click(cx, Button("network-apply")).await?;
    until_root(ui, cx, "network", |d| {
        !d.profiles.book.network.links.is_empty()
    })
    .await?;
    ui.read_with(cx, |d, _| {
        let b = &d.profiles.book;
        let p = &b.entries()[0];
        ensure!(b.network.resolve(p).retries == Some(3));
        ensure!(
            b.network
                .plan(b, p)?
                .describe()
                .starts_with("SOCKS5 127.0.0.1:1080")
        );
        Ok::<_, anyhow::Error>(())
    })??;
    let original = fs::read(root.join("profiles.toml"))?;
    press(cx, open).await?;
    click(cx, Button("net-credentials")).await?;
    capture(cx, out, "credentials.png").await?;
    click(cx, Button("net-hosts")).await?;
    settle(cx).await;
    click(cx, Button("host-entry")).await?;
    click(cx, Button("key-remove")).await?;
    capture(cx, out, "remove.png").await?;
    press(cx, "escape").await?;
    for confirm in [false, true] {
        press(cx, open).await?;
        click(cx, Button("net-import")).await?;
        press(cx, if mac { "cmd-a" } else { "ctrl-a" }).await?;
        text(cx, &root.join("config").display().to_string()).await?;
        click(cx, Button("network-apply")).await?;
        settle(cx).await;
        if !confirm {
            capture(cx, out, "import.png").await?;
            press(cx, "escape").await?;
            ensure!(original == fs::read(root.join("profiles.toml"))?);
        } else {
            click(cx, Button("network-apply")).await?;
            until_root(ui, cx, "imported", |app| {
                app.profiles.book.entries().len() == 3
            })
            .await?;
        }
    }
    fs::write(
        root.join("m7-config.passed"),
        "Connection editor, SOCKS5, credential view, cancel host removal, preview and atomic SSH Config import",
    )?;
    Ok(())
}

pub(super) async fn lock(ui: &Desk, cx: &mut Cx, root: &Path, out: &Path) -> Result<()> {
    use super::until_root;
    use std::time::Duration;
    run(ui, cx, root, out, true, false).await?;
    let tab = &active(ui, cx)?;
    until(tab, cx, "lock ready", |t| {
        t.phase == Phase::Live && t.frame.is_some()
    })
    .await?;
    let mac = cfg!(target_os = "macos");
    press(cx, if mac { "cmd-shift-n" } else { "ctrl-shift-n" }).await?;
    cx.background_executor()
        .timer(Duration::from_millis(400))
        .await;
    let all = |cx: &mut Cx, locked: bool| -> Result<bool> {
        let current = ui.read_with(cx, |d, _| d.locked == locked)?;
        cx.update(|w, cx| {
            let windows = cx.windows();
            current
                && windows.len() == 2
                && windows
                    .into_iter()
                    .filter(|h| *h != w.window_handle())
                    .all(|h| {
                        h.downcast::<crate::workspace::Workspace>()
                            .and_then(|win| win.read_with(cx, |ui, _| ui.locked == locked).ok())
                            .unwrap_or(false)
                    })
        })
    };
    ensure!(all(cx, false)?);
    let key = if mac { "cmd-shift-k" } else { "ctrl-shift-k" };
    let pass = "disposable-passphrase";
    press(cx, key).await?;
    text(cx, pass).await?;
    press(cx, "tab").await?;
    text(cx, pass).await?;
    press(cx, if mac { "cmd-enter" } else { "ctrl-enter" }).await?;
    until_root(ui, cx, "manual lock", |d| d.locked).await?;
    settle(cx).await;
    ensure!(all(cx, true)?);
    capture(cx, out, "locked.png").await?;
    text(cx, "echo never-submit").await?;
    press(cx, "enter").await?;
    cx.background_executor()
        .timer(Duration::from_millis(2450))
        .await;
    ensure!(all(cx, true)?);
    text(cx, pass).await?;
    press(cx, "enter").await?;
    until_root(ui, cx, "unlocked", |d| !d.locked).await?;
    settle(cx).await;
    ensure!(all(cx, false)?);
    ui.read_with(cx, |d, cx| d.simulate_idle(cx))?;
    until_root(ui, cx, "idle lock", |d| d.locked).await?;
    ensure!(all(cx, true)?);
    text(cx, pass).await?;
    press(cx, "enter").await?;
    until_root(ui, cx, "unlocked again", |d| !d.locked).await?;
    text(cx, "echo same-tab").await?;
    press(cx, "enter").await?;
    until(tab, cx, "same session", |t| {
        t.generation == 1
            && t.frame
                .as_ref()
                .is_some_and(|f| f.text().contains("reply=same-tab"))
    })
    .await?;
    fs::write(
        root.join("m7-lock.passed"),
        "Manual and idle lock across two windows, wrong passphrase, no PTY input while locked, original session retained",
    )?;
    Ok(())
}

pub(super) async fn resume(ui: &Desk, cx: &mut Cx, root: &Path, out: &Path) -> Result<()> {
    use super::files::{pick, progress};
    use crate::files::Status;
    use targets::{Target::Button, click};
    run(ui, cx, root, out, true, false).await?;
    let tab = &active(ui, cx)?;
    until(tab, cx, "directory", |t| t.files.directory.is_some()).await?;
    click(cx, Button("checked-transfers")).await?;
    ensure!(tab.read_with(cx, |t, _| t.files.checked)?);
    pick(tab, cx, Some(root.join("upload.bin")), None).await?;
    progress(tab, cx).await?;
    click(cx, Button("pause-file")).await?;
    until(tab, cx, "paused", |t| {
        t.files
            .report
            .as_ref()
            .is_some_and(|r| r.status == Status::Paused && r.bytes > 0)
    })
    .await?;
    capture(cx, out, "paused.png").await?;
    click(cx, Button("resume-file")).await?;
    until(tab, cx, "completed checked transfer", |t| {
        t.files
            .report
            .as_ref()
            .is_some_and(|r| r.status == Status::Success)
    })
    .await?;
    fs::write(
        root.join("m8-resume.passed"),
        "Enable resumable copy, pause, manual verified continuation and commit",
    )?;
    Ok(())
}
