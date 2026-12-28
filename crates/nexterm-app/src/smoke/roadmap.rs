//! Exercise each incremental desktop workflow with an isolated profile root.
mod browser;
mod compact;
pub(super) mod events;
pub(super) mod organization;
pub(super) mod pool;
pub(super) mod production;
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
            .is_some_and(|f| f.text().contains("/docs/readme.md"))
    })
    .await?;
    check_links(tab, cx).await?;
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
    // The command after closing the search must reach the shell unchanged.
    // Clicking non-field controls used to let the PTY claim subsequent text.
    press(cx, all).await?;
    text(cx, "never-submit").await?;
    until(tab, cx, "editing after copy", |t| {
        t.find_status() == "0 / 0"
    })
    .await?;
    press(cx, all).await?;
    text(cx, "Error").await?;
    until(tab, cx, "restored query", |t| t.find_status() == "1 / 3").await?;
    for (id, expected) in [("find-prev", "3 / 3"), ("find-next", "1 / 3")] {
        targets::click(cx, targets::Target::Button(id)).await?;
        until(tab, cx, "button navigation", |t| {
            t.find_status() == expected
        })
        .await?;
        ensure!(
            tab.update_in(cx, |t, w, _| !t.focus.is_focused(w))?,
            "search navigation gave focus to PTY"
        );
    }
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
    for _ in 0..4 {
        press(cx, "tab").await?;
    }
    text(cx, "later").await?;
    press(cx, "pagedown").await?;
    targets::click(cx, targets::Target::Button("style-keyword")).await?;
    capture(cx, out, "muted.png").await?;
    press(cx, if mac { "cmd-enter" } else { "ctrl-enter" }).await?;
    until(tab, cx, "M5 apply", |t| {
        t.surface.style.size == Some(17)
            && t.surface.style.muted_keywords.contains("later")
            && t.surface.style.active_keywords().next().is_none()
    })
    .await?;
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
        fn inspect(
            d: &crate::workspace::Workspace,
            w: &gpui::Window,
            cx: &gpui::App,
        ) -> Result<usize> {
            ensure!(
                cx.displays()
                    .iter()
                    .any(|display| display.bounds().contains(&w.bounds().origin)),
                "off-screen restored window"
            );
            for tab in &d.tabs {
                let t = tab.read(cx);
                ensure!(
                    t.phase == Phase::Closed
                        && t.generation == 0
                        && t.target.profile.host.is_empty()
                        && !t.files.busy(),
                    "restored an active or incorrect pane"
                );
            }
            Ok(d.tabs.len())
        }
        until_root(ui, cx, "restore", |d| {
            !d.profiles.busy && !d.tabs.is_empty()
        })
        .await?;
        let first = ui.update_in(cx, |d, w, cx| inspect(d, w, cx))??;
        let start = std::time::Instant::now();
        let destination = loop {
            let other = cx.update(|w, cx| -> Result<_> {
                let others: Vec<_> = cx
                    .windows()
                    .into_iter()
                    .filter(|h| *h != w.window_handle())
                    .filter_map(|h| h.downcast::<crate::workspace::Workspace>())
                    .collect();
                ensure!(others.len() <= 1, "restored too many windows");
                let Some(h) = others.first() else {
                    return Ok(None);
                };
                h.update(cx, |d, w, cx| {
                    if d.profiles.busy || d.tabs.is_empty() {
                        return Ok(None);
                    }
                    inspect(d, w, cx).map(|n| Some((n, *h)))
                })?
            })??;
            if let Some((other, handle)) = other {
                let mut counts = [first, other];
                counts.sort_unstable();
                ensure!(counts == [1, 3], "wrong restored pane counts: {counts:?}");
                break handle;
            }
            ensure!(start.elapsed().as_secs() < 15, "missing restored window");
            settle(cx).await;
        };
        capture(cx, out, "missing.png").await?;
        // Approve Quit only on the other window. The surviving window
        // should get the new revision and own the next checkpoint.
        ui.read_with(cx, |_, cx| {
            crate::desktop::request(crate::desktop::Command::Quit, cx)
        })?;
        until_root(ui, cx, "two-window quit prompt", |d| {
            d.confirmation.is_some()
        })
        .await?;
        // Like native event dispatch, borrow just the affected window.
        destination.update(cx, |d, w, cx| {
            ensure!(
                d.confirmation.is_some(),
                "secondary window closed without confirming"
            );
            d.answer_close(true, w, cx);
            Ok::<_, anyhow::Error>(())
        })??;
        until_root(ui, cx, "closing snapshot propagated", |d| {
            d.layouts
                .data
                .last
                .as_ref()
                .is_some_and(|l| l.windows.len() == 1 && l.bounds[0] != -80000)
        })
        .await?;
        press(cx, "escape").await?;
        until_root(ui, cx, "survivor checkpoint", |d| {
            d.confirmation.is_none()
                && d.tabs.len() == first
                && d.layouts
                    .data
                    .last
                    .as_ref()
                    .is_some_and(|l| l.windows.is_empty())
        })
        .await?;
        for expected in (0..first).rev() {
            press(
                cx,
                if cfg!(target_os = "macos") {
                    "cmd-w"
                } else {
                    "ctrl-shift-w"
                },
            )
            .await?;
            until_root(ui, cx, "explicitly closed a pane", |d| {
                d.tabs.len() == expected
            })
            .await?;
        }
        until_root(ui, cx, "all panes deliberately removed", |d| {
            d.layouts.data.last.is_none()
        })
        .await?;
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
    run(ui, cx, root, out, true, false).await?;
    let back = active(ui, cx)?;
    until(&back, cx, "new shell in original window", |t| {
        t.phase == Phase::Live && t.files.directory.is_some() && t.frame.is_some()
    })
    .await?;
    press(cx, layout).await?;
    press(cx, "tab").await?;
    press(cx, "tab").await?;
    text(cx, "双窗口").await?;
    targets::click(cx, Button("save-workspace")).await?;
    until_root(ui, cx, "named multi-window layout", |d| {
        d.layouts
            .data
            .named
            .get("双窗口")
            .is_some_and(|l| l.windows.len() == 1)
    })
    .await?;
    until_root(ui, cx, "automatic multi-window checkpoint", |d| {
        d.layouts
            .data
            .last
            .as_ref()
            .is_some_and(|l| l.windows.len() == 1)
    })
    .await?;
    ensure!(
        cx.update(|_, cx| destination.update(cx, |other, _, _| {
            other.layouts.data.named.contains_key("双窗口")
                && other
                    .layouts
                    .data
                    .last
                    .as_ref()
                    .is_some_and(|l| l.windows.len() == 1)
        }))??,
        "layout save was not propagated to second window"
    );
    fs::write(
        root.join("m6.passed"),
        "M6 nested independent panes, zoom, close, title, named layout, live move, targeted cancellation and offline two-window restoration",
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
    if cfg!(windows) {
        use targets::{Target::Button, click};
        press(cx, "ctrl-shift-p").await?;
        text(cx, "新建命令").await?;
        press(cx, "enter").await?;
        text(cx, "echo {{word}}").await?;
        click(cx, Button("posix-template")).await?;
        click(cx, Button("preview-run")).await?;
        ensure!(ui.read_with(cx, |d, _| {
            d.tool_status().1.is_some_and(|e| e.contains("本地终端"))
        })?);
        press(cx, "escape").await?;
        press(cx, "escape").await?;
    }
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

pub(super) async fn outage(ui: &Desk, cx: &mut Cx, root: &Path, out: &Path) -> Result<()> {
    use nexterm_session::network::Policy;
    use std::time::{Duration, Instant};
    super::until_root(ui, cx, "load", |d| !d.profiles.busy).await?;
    ui.update_in(cx, |d, _, _| {
        d.profiles.book.network.default = Policy {
            timeout: Some(2),
            keepalive: Some(1),
            max_misses: Some(2),
            retries: Some(3),
            backoff: Some(1),
        };
    })?;
    run(ui, cx, root, out, true, false).await?;
    let tab = &active(ui, cx)?;
    until(tab, cx, "live at start", |t| {
        t.phase == Phase::Live && t.frame.is_some() && t.files.directory.is_some()
    })
    .await?;
    text(cx, "echo m1-only-once").await?;
    press(cx, "enter").await?;
    until(tab, cx, "before loss", |t| {
        t.frame
            .as_ref()
            .is_some_and(|f| f.text().contains("reply=m1-only-once"))
    })
    .await?;
    let lost = Instant::now();
    fs::write(root.join("stall"), "")?;
    for (index, delay) in [1u64, 2, 4].into_iter().enumerate() {
        until(tab, cx, "bounded heartbeat recovery", |t| {
            t.retry_delay == Some(delay) && t.retry_count == index as u8 + 1
        })
        .await?;
        let start = Instant::now();
        if index == 0 {
            ensure!(
                lost.elapsed() >= Duration::from_millis(950),
                "did not wait for missed heartbeats"
            );
            ensure!(root.join("dropped-reply").is_file(), "no heartbeat seen");
        }
        if index == 2 {
            capture(cx, out, "last-retry.png").await?;
        }
        until(tab, cx, "start after backoff", |t| {
            t.generation == index as u64 + 2
        })
        .await?;
        ensure!(
            start.elapsed() + Duration::from_millis(250) >= Duration::from_secs(delay),
            "retry before backoff"
        );
    }
    until(tab, cx, "exhausted", |t| {
        t.phase == Phase::Closed
            && t.retry_delay.is_none()
            && t.generation == 4
            && t.retry_error.is_some()
    })
    .await?;
    fs::remove_file(root.join("stall"))?;
    fs::write(root.join("reject-key"), "")?;
    targets::click(cx, targets::Target::Button("confirm-retry")).await?;
    until(tab, cx, "rejection without retry", |t| {
        t.phase == Phase::Closed
            && t.generation == 5
            && t.retry_error.is_some()
            && t.retry_delay.is_none()
    })
    .await?;
    cx.background_executor()
        .timer(Duration::from_millis(1200))
        .await;
    fs::remove_file(root.join("reject-key"))?;
    targets::click(cx, targets::Target::Button("confirm-retry")).await?;
    until(tab, cx, "manual recovery", |t| {
        t.phase == Phase::Live && t.generation == 6 && t.frame.is_some()
    })
    .await?;
    text(cx, "exit").await?;
    press(cx, "enter").await?;
    until(tab, cx, "normal exit", |t| {
        t.phase == Phase::Closed && t.retry_delay.is_none()
    })
    .await?;
    cx.background_executor()
        .timer(Duration::from_millis(1200))
        .await;
    ensure!(tab.read_with(cx, |t, _| t.generation == 6 && t.session.is_none())?);
    fs::write(
        root.join("m7-outage.passed"),
        "M7 missing heartbeats over live TCP, 3 silent handshakes with 1/2/4 s backoff, no retry on rejection or normal exit, manual recovery",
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
    use super::{Ui, files::pick, until_root};
    use std::time::Duration;
    use tokio::sync::oneshot;

    async fn delayed_choice(
        tab: &Ui,
        cx: &mut Cx,
        path: &Path,
        download: Option<&str>,
    ) -> Result<oneshot::Sender<()>> {
        let (tx, rx) = oneshot::channel();
        tab.update_in(cx, |t, _, _| t.files.test_picker_wait = Some(rx))?;
        pick(tab, cx, Some(path.to_owned()), download).await?;
        ensure!(tab.read_with(cx, |t, _| t.files.picking)?);
        Ok(tx)
    }

    async fn reject_stale_choice(tab: &Ui, cx: &mut Cx, tx: oneshot::Sender<()>) -> Result<()> {
        ensure!(tx.send(()).is_ok(), "missing pending choice");
        until(tab, cx, "picker completion", |t| !t.files.picking).await?;
        ensure!(
            tab.read_with(cx, |t, _| t.files.rows().next().is_none())?,
            "stale picker started a transfer"
        );
        ensure!(tab.read_with(cx, |t, _| t.files.error.as_deref()
            == Some("锁定后需重新选择文件"))?);
        Ok(())
    }
    run(ui, cx, root, out, true, false).await?;
    let tab = &active(ui, cx)?;
    until(tab, cx, "lock ready", |t| {
        t.phase == Phase::Live && t.frame.is_some() && t.files.directory.is_some()
    })
    .await?;
    super::show_files(tab, cx).await?;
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
    let upload = root.join("before-lock.txt");
    fs::write(&upload, "only after a fresh selection")?;
    let pending_upload = delayed_choice(tab, cx, &upload, None).await?;
    press(cx, key).await?;
    text(cx, pass).await?;
    press(cx, "tab").await?;
    text(cx, pass).await?;
    press(cx, if mac { "cmd-enter" } else { "ctrl-enter" }).await?;
    until_root(ui, cx, "manual lock", |d| d.locked).await?;
    settle(cx).await;
    ensure!(all(cx, true)?);
    capture(cx, out, "locked.png").await?;
    targets::check_locks(cx)?;
    reject_stale_choice(tab, cx, pending_upload).await?;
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
    targets::click(cx, targets::Target::Button("dismiss-file-error")).await?;
    let download = root.join("after-unlock.txt");
    let pending_download = delayed_choice(tab, cx, &download, Some("欢迎.txt")).await?;
    ui.read_with(cx, |d, cx| d.simulate_idle(cx))?;
    until_root(ui, cx, "idle lock", |d| d.locked).await?;
    ensure!(all(cx, true)?);
    text(cx, pass).await?;
    press(cx, "enter").await?;
    until_root(ui, cx, "unlocked again", |d| !d.locked).await?;
    reject_stale_choice(tab, cx, pending_download).await?;
    targets::click(cx, targets::Target::Button("dismiss-file-error")).await?;
    let remote = root.join("remote/before-lock.txt");
    ensure!(!download.exists() && !remote.exists());
    pick(tab, cx, Some(upload.clone()), None).await?;
    until(tab, cx, "fresh upload", |t| {
        !t.files.busy() && remote.is_file()
    })
    .await?;
    ensure!(fs::read(remote)? == fs::read(upload)?);
    text(cx, "echo same-tab").await?;
    press(cx, "enter").await?;
    until(tab, cx, "same session", |t| {
        t.generation == 1
            && t.frame
                .as_ref()
                .is_some_and(|f| f.text().contains("reply=same-tab"))
    })
    .await?;
    // Exercise activity in the same foreground turn as the idle deadline,
    // before the background timer can refresh either window.
    let shortcut = gpui::Keystroke::parse(if mac { "cmd-shift-p" } else { "ctrl-shift-p" })?;
    ui.read_with(cx, |d, cx| d.simulate_idle(cx))?;
    let blocked = cx.update(|w, cx| {
        w.dispatch_keystroke(shortcut, cx);
        crate::workspace::lock::active(cx)
    })?;
    ensure!(blocked, "input extended an expired idle deadline");
    until_root(ui, cx, "lock on input", |d| d.locked).await?;
    ensure!(all(cx, true)?);
    text(cx, pass).await?;
    press(cx, "enter").await?;
    until_root(ui, cx, "unlock after deadline", |d| !d.locked).await?;
    text(cx, "echo deadline-restored").await?;
    press(cx, "enter").await?;
    until(tab, cx, "same session after deadline", |t| {
        t.generation == 1
            && t.frame
                .as_ref()
                .is_some_and(|f| f.text().contains("reply=deadline-restored"))
    })
    .await?;
    // A private-key dialog may outlive a lock in another window. A
    // delayed result must not change the editor after the app unlocks.
    let (send, recv) = oneshot::channel();
    let original = ui.update_in(cx, |d, w, cx| {
        d.show_profiles(w, cx);
        d.profiles.editor.method = nexterm_session::profile::Method::Key;
        d.profiles.test_identity = Some(recv);
        d.choose_identity(w, cx);
        d.profiles.editor.identity.clone()
    })?;
    ensure!(ui.read_with(cx, |d, _| d.profiles.choosing_identity)?);
    ui.read_with(cx, |d, cx| d.simulate_idle(cx))?;
    until_root(ui, cx, "lock with identity panel", |d| d.locked).await?;
    ensure!(all(cx, true)?);
    text(cx, pass).await?;
    press(cx, "enter").await?;
    until_root(ui, cx, "unlock with identity panel", |d| !d.locked).await?;
    ensure!(send.send(Some(root.join("different.key"))).is_ok());
    until_root(ui, cx, "stale identity", |d| !d.profiles.choosing_identity).await?;
    ensure!(ui.read_with(cx, |d, _| d.profiles.editor.identity == original)?);
    fs::write(
        root.join("m7-lock.passed"),
        "Manual and idle lock across two windows, delayed picker returns ignored during and after lock, fresh upload, wrong passphrase, no PTY input while locked, original session retained, first key after idle deadline blocked, delayed key selection discarded",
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
    super::show_files(tab, cx).await?;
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

pub(super) async fn manage(ui: &Desk, cx: &mut Cx, root: &Path, out: &Path) -> Result<()> {
    use browser::ready;
    use gpui::{MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, px};
    use nexterm_session::manager::Outcome;
    use targets::{
        Target::{Button, Column, Managed},
        center, click,
    };
    run(ui, cx, root, out, true, false).await?;
    let tab = &active(ui, cx)?;
    until(tab, cx, "SSH directory", |t| t.files.directory.is_some()).await?;
    let mac = cfg!(target_os = "macos");
    let all = if mac { "cmd-a" } else { "ctrl-a" };
    press(cx, if mac { "cmd-shift-g" } else { "ctrl-shift-g" }).await?;
    let panel = tab.read_with(cx, |t, _| t.manager.as_ref().unwrap().downgrade())?;
    ready(&panel, cx).await?;
    capture(cx, out, "manager.png").await?;
    ensure!(panel.read_with(cx, |m, _| m.sides.iter().all(|s| s.data.is_some()))?);
    ensure!(ui.read_with(cx, |_, cx| crate::workspace::notifications::count(cx) == 0)?);
    let start = center(cx, Managed(0, 0))?;
    let end = center(cx, Column(1))?;
    cx.update(|w, cx| {
        w.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: start,
                ..Default::default()
            }),
            cx,
        );
        w.dispatch_event(
            PlatformInput::MouseDown(MouseDownEvent {
                position: start,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        let mut next = start;
        next.x += px(18.);
        w.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: next,
                pressed_button: Some(MouseButton::Left),
                ..Default::default()
            }),
            cx,
        );
    })?;
    settle(cx).await;
    cx.update(|w, cx| {
        w.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: end,
                pressed_button: Some(MouseButton::Left),
                ..Default::default()
            }),
            cx,
        );
    })?;
    settle(cx).await;
    cx.update(|w, cx| {
        w.dispatch_event(
            PlatformInput::MouseUp(MouseUpEvent {
                position: end,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        )
    })?;
    ready(&panel, cx).await?;
    ensure!(
        panel.read_with(cx, |m, _| m.test_preview())?,
        "no drag preview"
    );
    ensure!(!root.join("remote/报告 2026").exists());
    capture(cx, out, "plan.png").await?;
    click(cx, Button("manager-confirm")).await?;
    ready(&panel, cx).await?;
    ensure!(panel.read_with(cx, |p, _| {
        p.report
            .as_ref()
            .is_some_and(|r| r.count(Outcome::Success) == 4)
    })?);
    ensure!(ui.read_with(cx, |_, cx| crate::workspace::notifications::count(cx) == 1)?);
    click(cx, Button("report-close")).await?;
    let row = panel
        .read_with(cx, |p, _| {
            let s = &p.sides[1];
            s.rows
                .iter()
                .position(|&i| s.data.as_ref().unwrap().items[i].path.name() == "日记.txt")
        })?
        .unwrap();
    click(cx, Managed(1, row)).await?;
    click(cx, Button("manage-delete")).await?;
    press(cx, "escape").await?;
    ensure!(root.join("remote/日记.txt").exists());
    click(cx, Button("manage-edit")).await?;
    ready(&panel, cx).await?;
    let field = panel.read_with(cx, |p, _| p.draft.as_ref().unwrap().input.clone())?;
    targets::click_field(cx, field).await?;
    press(cx, all).await?;
    text(cx, "修改内容").await?;
    press(cx, "enter").await?;
    text(cx, "第二行").await?;
    ensure!(tab.read_with(cx, |t, _| t.files.draft)?);
    capture(cx, out, "draft.png").await?;
    fs::write(root.join("remote/日记.txt"), "另一份")?;
    click(cx, Button("draft-save")).await?;
    click(cx, Button("manager-confirm")).await?;
    ready(&panel, cx).await?;
    ensure!(panel.read_with(cx, |p, _| {
        p.test_error().is_some_and(|e| e.contains("变化"))
    })?);
    capture(cx, out, "conflict.png").await?;
    click(cx, Button("draft-as")).await?;
    text(cx, "/副本.txt").await?;
    click(cx, Button("manager-confirm")).await?;
    ready(&panel, cx).await?;
    ensure!(tab.read_with(cx, |t, _| !t.files.draft)?, "save as failed");
    press(cx, "escape").await?;
    ready(&panel, cx).await?;
    click(cx, Button("shell-link")).await?;
    capture(cx, out, "link.png").await?;
    click(cx, Button("manager-confirm")).await?;
    until(tab, cx, "follow latest", |t| {
        t.signal
            .as_ref()
            .and_then(|s| s.last.as_ref())
            .is_some_and(|v| v.exit == 7)
            && t.files
                .directory
                .as_ref()
                .is_some_and(|dir| dir.path == "/日志 ' 01")
    })
    .await?;
    ready(&panel, cx).await?;
    ensure!(panel.read_with(cx, |m, _| {
        m.sides[1]
            .data
            .as_ref()
            .is_some_and(|d| d.directory.name() == "日志 ' 01")
    })?);
    click(cx, Button("open-terminal-dir")).await?;
    capture(cx, out, "cd.png").await?;
    press(cx, "escape").await?;
    ensure!(!fs::read_to_string(root.join("events"))?.contains("correct-cd"));
    click(cx, Button("open-terminal-dir")).await?;
    click(cx, Button("manager-confirm")).await?;
    click(cx, Button("shell-link")).await?;
    click(cx, Button("manager-confirm")).await?;
    settle(cx).await;
    ensure!(tab.read_with(cx, |t, _| {
        t.integration.is_none()
            && t.files
                .directory
                .as_ref()
                .is_some_and(|dir| dir.path == "/日志 ' 01")
    })?);
    browser::check(&panel, cx, root).await?;
    press(cx, "escape").await?;
    fs::write(
        root.join("m8-manage.passed"),
        "directory DnD and explicit preview, cancel delete, edit/save conflict, save as, filter, sort, hidden entries, favorites, permission denial and retry",
    )?;
    Ok(())
}

pub(super) async fn commands(ui: &Desk, cx: &mut Cx, root: &Path, out: &Path) -> Result<()> {
    use super::until_root;
    use targets::{
        Target::{Button, Recipient},
        click,
    };
    const MAC: bool = cfg!(target_os = "macos");
    async fn pick(cx: &mut Cx, query: &str) -> Result<()> {
        press(cx, if MAC { "cmd-shift-p" } else { "ctrl-shift-p" }).await?;
        text(cx, query).await?;
        press(cx, "enter").await
    }
    run(ui, cx, root, out, true, false).await?;
    let tab = &active(ui, cx)?;
    until(tab, cx, "live", |t| t.files.directory.is_some()).await?;
    let all = if MAC { "cmd-a" } else { "ctrl-a" };
    // A keyboard without a Menu key must have a path to local tools.
    let hidden = tab.read_with(cx, |t, _| t.files.hidden)?;
    pick(cx, "聚焦工作区工具栏").await?;
    ensure!(tab.read_with(cx, |t, _| t.files.navigating())?);
    press(cx, "right").await?;
    super::activate(cx).await?;
    until(tab, cx, "keyboard toggle", |t| t.files.hidden != hidden).await?;
    ensure!(tab.read_with(cx, |t, _| t.files.navigating())?);
    super::activate(cx).await?;
    until(tab, cx, "restore file pane", |t| t.files.hidden == hidden).await?;
    press(cx, "escape").await?;
    ensure!(tab.update_in(cx, |t, w, _| !t.files.navigating() && t.focus.is_focused(w))?);
    pick(cx, "自定义快捷键").await?;
    press(cx, all).await?;
    text(cx, "d").await?;
    click(cx, Button("save-bindings")).await?;
    settle(cx).await;
    ensure!(!root.join("shortcuts.toml").exists());
    capture(cx, out, "shortcut-conflict.png").await?;
    press(cx, all).await?;
    text(cx, "h").await?;
    click(cx, Button("save-bindings")).await?;
    settle(cx).await;
    ensure!(root.join("shortcuts.toml").exists());
    press(cx, if MAC { "cmd-shift-h" } else { "ctrl-shift-h" }).await?;
    text(cx, "自定义快捷键").await?;
    press(cx, "enter").await?;
    click(cx, Button("reset-all-bindings")).await?;
    click(cx, Button("save-bindings")).await?;
    pick(cx, "命令历史").await?;
    click(cx, Button("toggle-history")).await?;
    press(cx, "escape")
        .await
        .map_err(|e| e.context("leave history"))?;
    press(cx, "escape")
        .await
        .map_err(|e| e.context("leave history picker"))?;
    pick(cx, "输出日志").await?;
    press(cx, all).await?;
    text(cx, root.to_str().unwrap()).await?;
    click(cx, Button("start-log")).await?;
    until(tab, cx, "log opened", |t| {
        t.output_log
            .as_ref()
            .is_some_and(|l| l.status.borrow().path.is_some())
    })
    .await?;
    capture(cx, out, "log.png").await?;
    press(cx, "escape")
        .await
        .map_err(|e| e.context("leave recording"))?;
    press(cx, "escape")
        .await
        .map_err(|e| e.context("leave recording picker"))?;
    pick(cx, "新建命令").await?;
    text(cx, "echo m9-once").await?;
    click(cx, Button("preview-run")).await?;
    click(cx, Button("submit-command")).await?;
    until(tab, cx, "explicit execution", |t| {
        t.history.as_ref().is_some_and(|h| h.len() == 1)
            && t.frame
                .as_ref()
                .is_some_and(|f| f.text().contains("reply=m9-once"))
    })
    .await?;
    pick(cx, "新建命令").await?;
    text(cx, "echo {{!value}}").await?;
    click(cx, Button("preview-run")).await?;
    ensure!(ui.read_with(cx, |d, _| d.tool_status().1.is_some())?);
    click(cx, Button("posix-template")).await?;
    click(cx, Button("preview-run")).await?;
    click(cx, Button("resolve-parameters")).await?;
    ensure!(ui.read_with(cx, |d, _| d.tool_status().1.is_some())?);
    text(cx, "M9-FIXTURE-VALUE")
        .await
        .map_err(|e| e.context("required value after error"))?;
    click(cx, Button("resolve-parameters")).await?;
    ensure!(ui.read_with(cx, |d, cx| d.palette_text(cx).as_deref()
        == Some("echo '••••••'"))?);
    click(cx, Button("submit-command")).await?;
    until(
        tab,
        cx,
        "sensitive result bypasses logging and history",
        |t| {
            t.history.as_ref().is_some_and(|h| h.len() == 1)
                && t.output_log.as_ref().is_some_and(|l| l.paused())
                && t.frame
                    .as_ref()
                    .is_some_and(|f| f.text().contains("reply='M9-FIXTURE-VALUE'"))
        },
    )
    .await?;
    pick(cx, "输出日志").await?;
    click(cx, Button("pause-log")).await?;
    ensure!(tab.read_with(cx, |t, _| {
        t.output_log.as_ref().is_some_and(|l| !l.paused())
    })?);
    click(cx, Button("pause-log")).await?;
    press(cx, "escape")
        .await
        .map_err(|e| e.context("leave paused log"))?;
    press(cx, "escape")
        .await
        .map_err(|e| e.context("leave paused log picker"))?;
    pick(cx, "新建命令").await?;
    text(cx, "echo m9-insert").await?;
    click(cx, Button("preview-insert")).await?;
    click(cx, Button("submit-command")).await?;
    settle(cx).await;
    ensure!(!fs::read_to_string(root.join("events"))?.contains("m9-insert"));
    press(cx, "enter").await?;
    until(tab, cx, "manual submit", |t| {
        t.frame
            .as_ref()
            .is_some_and(|f| f.text().contains("reply=m9-insert"))
    })
    .await?;
    pick(cx, "输出日志").await?;
    click(cx, Button("stop-log")).await?;
    press(cx, "escape")
        .await
        .map_err(|e| e.context("leave stopped log"))?;
    press(cx, "escape")
        .await
        .map_err(|e| e.context("leave stopped log picker"))?;
    pick(cx, "新建命令").await?;
    text(cx, "echo {{text}}").await?;
    press(cx, "shift-tab").await?;
    press(cx, "shift-tab").await?;
    text(cx, "共享示例").await?;
    click(cx, Button("snippet-favorite")).await?;
    capture(cx, out, "snippet.png").await?;
    click(cx, Button("snippet-save")).await?;
    until_root(ui, cx, "save snippet", |_| {
        root.join("commands.toml").is_file()
    })
    .await?;
    text(cx, "共享示例").await?;
    capture(cx, out, "picker.png").await?;
    press(cx, "enter").await?;
    click(cx, Button("posix-template")).await?;
    click(cx, Button("preview-run")).await?;
    text(cx, "a ' b").await?;
    click(cx, Button("resolve-parameters")).await?;
    capture(cx, out, "preview.png").await?;
    click(cx, Button("submit-command")).await?;
    until(tab, cx, "quoted template", |t| {
        t.history
            .as_ref()
            .is_some_and(|h| h.front().is_some_and(|s| s.as_str() == r"echo 'a '\'' b'"))
    })
    .await?;
    pick(cx, "命令历史").await?;
    text(cx, "ONCE")
        .await
        .map_err(|e| e.context("search in history"))?;
    press(cx, "down").await?;
    capture(cx, out, "recall.png").await?;
    press(cx, "enter").await?;
    ensure!(ui.read_with(cx, |d, cx| d.palette_text(cx).as_deref()
        == Some("echo m9-once"))?);
    press(cx, "escape").await?;
    press(cx, "escape").await?;
    pick(cx, "命令历史").await?;
    click(cx, Button("clear-history")).await?;
    ensure!(tab.read_with(cx, |t, _| t.history.as_ref().is_some_and(|h| h.is_empty()))?);
    click(cx, Button("toggle-history")).await?;
    ensure!(tab.read_with(cx, |t, _| t.history.is_none())?);
    press(cx, "escape").await?;
    press(cx, "escape").await?;
    press(cx, if MAC { "cmd-shift-d" } else { "ctrl-shift-d" }).await?;
    until_root(ui, cx, "split", |d| d.tabs.len() == 2).await?;
    let b = active(ui, cx)?;
    until(&b, cx, "second PTY", |t| {
        t.phase == Phase::Live && t.frame.is_some()
    })
    .await?;
    b.update_in(cx, |t, _, cx| {
        t.production = true;
        cx.notify()
    })?;
    pick(cx, "广播目标").await?;
    let a_id = tab.read_with(cx, |t, _| t.id)?;
    let b_id = b.read_with(cx, |t, _| t.id)?;
    click(cx, Recipient(a_id)).await?;
    click(cx, Recipient(b_id)).await?;
    click(cx, Button("set-recipients")).await?;
    text(cx, "echo m9-all").await?;
    click(cx, Button("preview-broadcast")).await?;
    click(cx, Button("submit-command")).await?;
    ensure!(ui.read_with(cx, |d, _| d.palette_status().2)?);
    capture(cx, out, "production.png").await?;
    press(cx, "escape")
        .await
        .map_err(|e| e.context("leave command preview"))?;
    ensure!(!fs::read_to_string(root.join("events"))?.contains("m9-all"));
    click(cx, Button("submit-command")).await?;
    click(cx, Button("production-send")).await?;
    // The overlay suppresses frame publication. Check the two independent
    // server PTYs directly instead of depending on repaint timing.
    until_root(ui, cx, "two server receipts", |_| {
        fs::read_to_string(root.join("events"))
            .unwrap_or_default()
            .lines()
            .filter(|s| s.starts_with("all-received-"))
            .collect::<std::collections::HashSet<_>>()
            .len()
            == 2
    })
    .await?;
    text(cx, "echo m9-stale").await?;
    click(cx, Button("preview-broadcast")).await?;
    tab.update_in(cx, |t, _, _| t.session.as_ref().unwrap().close())?;
    until_root(ui, cx, "broadcast invalidated", |d| !d.palette_status().1).await?;
    capture(cx, out, "stopped.png").await?;
    fs::write(
        root.join("m9.passed"),
        "Insert, run, logging, history, quoted template, production approval and broadcast invalidation",
    )?;
    Ok(())
}

pub(super) async fn startup(ui: &Desk, cx: &mut Cx, root: &Path, out: &Path) -> Result<()> {
    use super::{Login, Method, Target, Trust, until_root};
    use targets::{Target::Button, click};
    let mac = cfg!(target_os = "macos");
    until_root(ui, cx, "profiles", |d| !d.profiles.busy).await?;
    super::login_form(ui, cx, root).await?;
    ui.update_in(cx, |ui, _, cx| {
        let editor = &mut ui.profiles.editor;
        editor.secret.update(cx, |f, cx| f.set("", cx));
        editor.method = Method::Key;
        editor.identity = Some(root.join("client_key"));
        cx.notify();
    })?;
    press(cx, if mac { "cmd-s" } else { "ctrl-s" }).await?;
    until_root(ui, cx, "save", |d| {
        !d.profiles.busy && d.profiles.book.entries().len() == 1
    })
    .await?;
    press(cx, if mac { "cmd-shift-p" } else { "ctrl-shift-p" }).await?;
    text(cx, "登录动作").await?;
    press(cx, "enter").await?;
    text(cx, "/work dir").await?;
    press(cx, "tab").await?;
    text(cx, "NX_LANG=测试").await?;
    press(cx, "tab").await?;
    text(cx, "echo m9-start").await?;
    click(cx, Button("save-startup")).await?;
    capture(cx, out, "authorize.png").await?;
    ensure!(!root.join("commands.toml").exists());
    click(cx, Button("save-startup")).await?;
    until_root(ui, cx, "save startup", |_| {
        root.join("commands.toml").exists()
    })
    .await?;
    settle(cx).await;
    press(cx, "escape").await?;
    ensure!(!root.join("events").exists());
    let pin = fs::read_to_string(root.join("fingerprint"))?;
    ui.update_in(cx, |ui, w, cx| {
        let profile = ui.profiles.book.get(ui.profiles.editor.id).unwrap().clone();
        ui.profiles.book.network.default.retries = Some(2);
        ui.profiles.book.network.default.backoff = Some(1);
        ui.start_login(
            Login {
                target: Target {
                    profile,
                    trust: Trust::Pinned(pin.trim().to_owned()),
                    ask_secret: false,
                },
                secret: Default::default(),
            },
            w,
            cx,
        )
    })?;
    let tab = &active(ui, cx)?;
    until_root(ui, cx, "login preview", |ui| ui.palette_status().0).await?;
    capture(cx, out, "login-preview.png").await?;
    ensure!(!fs::read_to_string(root.join("events"))?.contains("startup-ok"));
    click(cx, Button("submit-command")).await?;
    until(tab, cx, "explicit launch", |t| {
        t.frame
            .as_ref()
            .is_some_and(|f| f.text().contains("launch confirmed"))
    })
    .await?;
    text(cx, "drop-connection").await?;
    press(cx, "enter").await?;
    until(tab, cx, "recovered", |t| {
        t.phase == Phase::Live && t.generation == 2 && t.frame.is_some()
    })
    .await?;
    ensure!(!ui.read_with(cx, |d, _| d.palette_status().0)?);
    text(cx, "echo normal").await?;
    press(cx, "enter").await?;
    until(tab, cx, "not replayed", |t| {
        t.frame
            .as_ref()
            .is_some_and(|f| f.text().contains("reply=normal"))
    })
    .await?;
    fs::write(
        root.join("m9-startup.passed"),
        "Directory, environment and login command sent exactly once after confirmation, not on automatic reconnect",
    )?;
    Ok(())
}

pub(super) async fn operate(ui: &Desk, cx: &mut Cx, root: &Path, out: &Path) -> Result<()> {
    use super::until_root;
    use nexterm_session::{ops::Outcome, tunnel::Stage};
    use targets::{
        Target::{Button, Field, Recipient},
        click,
    };
    let mac = cfg!(target_os = "macos");
    let open = if mac { "cmd-shift-y" } else { "ctrl-shift-y" };
    let all = if mac { "cmd-a" } else { "ctrl-a" };
    run(ui, cx, root, out, true, false).await?;
    let a = active(ui, cx)?;
    until(&a, cx, "first", |t| t.files.directory.is_some()).await?;
    run(ui, cx, &root.join("second"), out, true, false).await?;
    let b = active(ui, cx)?;
    until(&b, cx, "second", |t| t.files.directory.is_some()).await?;
    let aid = a.read_with(cx, |t, _| t.id)?;
    let bid = b.update_in(cx, |t, _, cx| {
        t.production = true;
        cx.notify();
        t.id
    })?;
    press(cx, open).await?;
    click(
        cx,
        Field {
            index: 2,
            focused: false,
        },
    )
    .await?;
    press(cx, all).await?;
    text(cx, "1").await?;
    click(cx, Button("health-start")).await?;
    until(&b, cx, "CPU and network", |t| {
        t.monitor.as_ref().is_some_and(|m| {
            m.updates
                .borrow()
                .sample
                .as_ref()
                .is_some_and(|v| v.cpu.is_some() && v.network.is_some())
        })
    })
    .await?;
    ensure!(a.read_with(cx, |t, _| t.monitor.is_none())?);
    capture(cx, out, "resources.png").await?;
    click(cx, Button("ops-processes")).await?;
    click(cx, Button("health-start")).await?;
    until(&b, cx, "processes", |t| {
        t.monitor.as_ref().is_some_and(|m| {
            m.updates
                .borrow()
                .sample
                .as_ref()
                .is_some_and(|v| !v.processes().is_empty())
        })
    })
    .await?;
    click(cx, Button("select-process")).await?;
    capture(cx, out, "signal.png").await?;
    press(cx, "escape").await?;
    click(cx, Button("health-stop")).await?;
    ensure!(b.read_with(cx, |t, _| t.monitor.is_none())?);
    click(cx, Button("ops-batch")).await?;
    capture(cx, out, "batch-form.png").await?;
    click(
        cx,
        Field {
            index: 3,
            focused: false,
        },
    )
    .await?;
    text(cx, "fixture batch").await?;
    click(cx, Recipient(aid)).await?;
    click(cx, Recipient(bid)).await?;
    click(cx, Button("batch-preview")).await?;
    click(cx, Button("batch-run")).await?;
    capture(cx, out, "production.png").await?;
    press(cx, "escape").await?;
    for p in ["events", "second/events"] {
        ensure!(!fs::read_to_string(root.join(p))?.contains("exec"));
    }
    click(cx, Button("batch-run")).await?;
    click(cx, Button("batch-production-run")).await?;
    until_root(ui, cx, "batch done", |d| {
        d.ops_report().is_some_and(|r| r.done)
    })
    .await?;
    ensure!(
        ui.read_with(cx, |d, _| d.ops_report().unwrap().count(Outcome::Success)
            == 2)?
    );
    capture(cx, out, "results.png").await?;
    let audit = fs::read_to_string(root.join("audit.toml"))?;
    ensure!(
        !audit.contains("fixture") && !audit.contains("contents") && !audit.contains("127.0.0.1")
    );
    click(cx, Button("ops-audit")).await?;
    until_root(ui, cx, "audit", |d| d.ops_audit_count() == Some(2)).await?;
    capture(cx, out, "audit.png").await?;
    click(cx, Button("audit-clear")).await?;
    press(cx, "escape").await?;
    ensure!(fs::read_to_string(root.join("audit.toml"))? == audit);
    click(cx, Button("audit-clear")).await?;
    click(cx, Button("audit-confirm")).await?;
    until_root(ui, cx, "audit cleared", |d| d.ops_audit_count() == Some(0)).await?;
    click(cx, Button("ops-forwards")).await?;
    click(cx, Button("new-forward")).await?;
    text(cx, "本地测试").await?;
    click(cx, Button("kind-dynamic")).await?;
    click(
        cx,
        Field {
            index: 2,
            focused: false,
        },
    )
    .await?;
    press(cx, all).await?;
    text(cx, "0.0.0.0").await?;
    click(cx, Button("preview-forward")).await?;
    click(cx, Button("start-forward")).await?;
    capture(cx, out, "exposure.png").await?;
    press(cx, "escape").await?;
    press(cx, "escape").await?;
    ensure!(ui.read_with(cx, |d, _| d.ops_tunnel().is_none())?);
    click(
        cx,
        Field {
            index: 2,
            focused: false,
        },
    )
    .await?;
    press(cx, all).await?;
    text(cx, "127.0.0.1").await?;
    click(cx, Button("preview-forward")).await?;
    click(cx, Button("start-forward")).await?;
    until_root(ui, cx, "listening", |d| {
        matches!(d.ops_tunnel(), Some(Stage::Listening(_)))
    })
    .await?;
    capture(cx, out, "tunnel.png").await?;
    press(cx, "escape").await?;
    b.update_in(cx, |t, _, _| t.session.as_ref().unwrap().close())?;
    until(&b, cx, "original closed", |t| t.phase == Phase::Closed).await?;
    ensure!(ui.read_with(cx, |d, _| matches!(
        d.ops_tunnel(),
        Some(Stage::Listening(_))
    ))?);
    ui.update_in(cx, |d, w, cx| d.quit(w, cx))?;
    until_root(ui, cx, "warn before quitting", |d| d.confirmation.is_some()).await?;
    capture(cx, out, "closing.png").await?;
    press(cx, "escape").await?;
    press(cx, open).await?;
    click(cx, Button("ops-forwards")).await?;
    click(cx, Button("stop-forward")).await?;
    until_root(ui, cx, "tunnel stopped", |d| {
        d.ops_tunnel() == Some(Stage::Stopped)
    })
    .await?;
    fs::write(
        root.join("m10.passed"),
        "Isolated sampling, cancelled signal, two SSH exec channels, explicit production approval, metadata-only audit, cancelled public listener and independent loopback listener",
    )?;
    Ok(())
}

pub(super) async fn backup(ui: &Desk, cx: &mut Cx, root: &Path, out: &Path) -> Result<()> {
    use super::until_root;
    use targets::{Target::Button, click};
    async fn done(ui: &Desk, cx: &mut Cx, id: &'static str, error: bool) -> Result<()> {
        click(cx, Button(id)).await?;
        until_root(ui, cx, id, |d| !d.tool_status().0 && !d.profiles.busy).await?;
        let result = ui.read_with(cx, |d, _| d.tool_status().1.map(str::to_owned))?;
        ensure!(result.is_some() == error, "{id}: {result:?}");
        Ok(())
    }
    until_root(ui, cx, "legacy", |d| {
        !d.profiles.busy && d.profiles.book.entries().len() == 1
    })
    .await?;
    let config = root.join("profiles.toml");
    let original = fs::read(&config)?;
    let path = root.join("test.nxb");
    let path = path.to_str().unwrap();
    let pass = "test-backup-passphrase";
    let panel = if cfg!(target_os = "macos") {
        "cmd-shift-p"
    } else {
        "ctrl-shift-p"
    };
    press(cx, panel).await?;
    text(cx, "备份与恢复").await?;
    press(cx, "enter").await?;
    capture(cx, out, "export.png").await?;
    text(cx, path).await?;
    press(cx, "tab").await?;
    text(cx, pass).await?;
    press(cx, "tab").await?;
    text(cx, pass).await?;
    done(ui, cx, "backup-go", false).await?;
    ensure!(Path::new(path).is_file());
    for i in 0..3 {
        click(cx, Button("backup-open")).await?;
        text(cx, path).await?;
        press(cx, "tab").await?;
        text(cx, if i == 0 { "wrong-passphrase" } else { pass }).await?;
        done(ui, cx, "backup-go", i == 0).await?;
        ensure!(fs::read(&config)? == original);
        if i == 0 {
            continue;
        }
        click(cx, Button("backup-rename")).await?;
        capture(cx, out, "conflict.png").await?;
        done(ui, cx, "backup-check", false).await?;
        ensure!(fs::read(&config)? == original);
        if i == 1 {
            press(cx, "escape").await?;
            ensure!(fs::read(&config)? == original);
            press(cx, panel).await?;
            text(cx, "备份与恢复").await?;
            press(cx, "enter").await?;
        }
    }
    done(ui, cx, "backup-confirm", false).await?;
    ensure!(ui.read_with(cx, |d, _| {
        let book = &d.profiles.book;
        book.entries().len() == 2
            && book.network.pending(book.entries()[1].id)
            && book.entries()[1].name == "测试主机 (2)"
            && d.tabs.is_empty()
    })?);
    done(ui, cx, "backup-local", false).await?;
    done(ui, cx, "backup-inspect", false).await?;
    capture(cx, out, "rollback.png").await?;
    done(ui, cx, "backup-rollback", false).await?;
    ensure!(fs::read(&config)? == original);
    press(cx, "escape").await?;
    ensure!(ui.read_with(cx, |d, _| d.tabs.is_empty()
        && d.profiles.book.entries().len() == 1)?);
    fs::write(
        root.join("m11-backup.passed"),
        "M11 encrypted export, bad secret, cancel, rename and exact M4 rollback with no login",
    )?;
    Ok(())
}

pub(super) async fn link(ui: &Desk, cx: &mut Cx, root: &Path, out: &Path) -> Result<()> {
    use super::until_root;
    until_root(ui, cx, "launch", |d| !d.profiles.busy).await?;
    let mode = fs::read_to_string(root.join("link-mode"))?;
    let ok = ui.read_with(cx, |d, cx| {
        let p = &d.profiles;
        let e = &p.editor;
        if p.load_error.is_some()
            || p.book.entries().len() != 1
            || !d.tabs.is_empty()
            || !e.secret.read(cx).text().is_empty()
        {
            return false;
        }
        let local = p.book.entries()[0].id;
        match mode.as_str() {
            "form" => {
                e.id != local
                    && e.external
                    && e.host.read(cx).text() == "node.example"
                    && e.user.read(cx).text() == "operator"
                    && e.port.read(cx).text() == "2222"
                    && p.error.is_none()
                    && p.modified(cx)
            }
            "session" => e.id == local && !e.external && !p.modified(cx) && p.error.is_none(),
            "reject" => {
                !p.modified(cx)
                    && p.error
                        .as_ref()
                        .is_some_and(|err| !err.message.contains("fixture-secret"))
                    && e.host.read(cx).text().is_empty()
            }
            _ => false,
        }
    })?;
    ensure!(ok, "unexpected form for {mode}");
    capture(cx, out, &format!("launch-{mode}.png")).await?;
    fs::write(
        root.join("m11-link.passed"),
        "M11 session lookup and isolated URI preview, no login",
    )?;
    Ok(())
}

pub(super) async fn interruption(ui: &Desk, cx: &mut Cx, root: &Path, out: &Path) -> Result<()> {
    use super::until_root;
    use nexterm_session::recovery::history;
    use targets::{
        Target::{Button, Recipient},
        click,
    };
    until_root(ui, cx, "initial load", |d| !d.profiles.busy).await?;
    let mac = cfg!(target_os = "macos");
    if let Ok(mode) = fs::read_to_string(root.join("phase")) {
        ensure!(crate::launch::safe_mode());
        ensure!(ui.read_with(cx, |d, _| d.tabs.is_empty() && d.preference_error.is_some())?);
        if mode == "explicit" {
            ensure!(!history().interrupted());
            click(cx, Button("recovery-close")).await?;
        } else {
            ensure!(history().crashes == 1 && history().unconfirmed == 1);
            if mode == "safe" {
                capture(cx, out, "recovery.png").await?;
                click(cx, Button("recovery-preview")).await?;
                text(cx, root.join("report.txt").to_str().unwrap()).await?;
                capture(cx, out, "diagnostic.png").await?;
                click(cx, Button("report-save")).await?;
                until_root(ui, cx, "diagnostic", |d| {
                    !d.tool_status().0 && root.join("report.txt").exists()
                })
                .await?;
                click(cx, Button("report-back")).await?;
                click(cx, Button("recovery-close")).await?;
                ensure!(ui.read_with(cx, |d, _| d.tabs.is_empty())?);
            } else {
                click(cx, Button("recovery-review")).await?;
                until_root(ui, cx, "review", |d| {
                    !d.tool_status().0 && !history().interrupted()
                })
                .await?;
                click(cx, Button("recovery-layout")).await?;
                until_root(ui, cx, "offline split", |d| d.tabs.len() == 2).await?;
                ensure!(ui.read_with(cx, |d, cx| d.tabs.iter().all(|tab| {
                    let t = tab.read(cx);
                    t.phase == Phase::Closed
                        && t.generation == 0
                        && t.session.is_none()
                        && !t.files.busy()
                }))?);
                capture(cx, out, "recovered.png").await?;
            }
        }
        fs::write(root.join(format!("{mode}.passed")), "safe")?;
        return Ok(());
    }
    ensure!(!crate::launch::safe_mode());
    run(ui, cx, root, out, true, false).await?;
    let a = active(ui, cx)?;
    until(&a, cx, "first", |t| {
        t.phase == Phase::Live && t.files.directory.is_some() && t.frame.is_some()
    })
    .await?;
    press(cx, if mac { "cmd-shift-b" } else { "ctrl-shift-b" }).await?;
    click(cx, Button("restore-layout")).await?;
    until_root(ui, cx, "persisted layout", |d| {
        d.layouts.data.restore_on_start
    })
    .await?;
    press(cx, if mac { "cmd-shift-d" } else { "ctrl-shift-d" }).await?;
    until_root(ui, cx, "split", |d| d.tabs.len() == 2).await?;
    let b = active(ui, cx)?;
    until(&b, cx, "second", |t| {
        t.phase == Phase::Live && t.files.directory.is_some() && t.frame.is_some()
    })
    .await?;
    until_root(ui, cx, "split checkpoint", |d| {
        d.layouts.data.last.as_ref().is_some_and(|layout| {
            matches!(
                layout.groups[0].tree,
                crate::workspace::layout::Tree::Split { .. }
            )
        })
    })
    .await?;
    b.update_in(cx, |t, _, cx| {
        t.transfer(root.join("sample.bin"), None)?;
        cx.notify();
        Ok::<_, anyhow::Error>(())
    })??;
    press(cx, if mac { "cmd-shift-p" } else { "ctrl-shift-p" }).await?;
    text(cx, "广播目标").await?;
    press(cx, "enter").await?;
    for tab in [a, b] {
        let id = tab.read_with(cx, |t, _| t.id)?;
        click(cx, Recipient(id)).await?;
    }
    click(cx, Button("set-recipients")).await?;
    text(cx, "echo m9-all").await?;
    click(cx, Button("preview-broadcast")).await?;
    until_root(ui, cx, "server rename", |_| {
        fs::read_to_string(root.join("events"))
            .unwrap_or_default()
            .contains("commit-published")
    })
    .await?;
    fs::write(root.join("interrupt-here"), "ready")?;
    std::future::pending::<Result<()>>().await
}

pub(super) async fn updater(ui: &Desk, cx: &mut Cx, root: &Path, out: &Path) -> Result<()> {
    use super::until_root;
    use targets::{Target::Button, click};
    until_root(ui, cx, "loaded", |d| !d.profiles.busy).await?;
    let state = |cx: &mut Cx| ui.read_with(cx, |d, cx| d.update_info_for_test(cx));
    ensure!(state(cx)? == (false, false, false, false));
    press(
        cx,
        if cfg!(target_os = "macos") {
            "cmd-shift-p"
        } else {
            "ctrl-shift-p"
        },
    )
    .await?;
    text(cx, "检查更新").await?;
    press(cx, "enter").await?;
    for enable in [true, false] {
        click(cx, Button("auto-check")).await?;
        for _ in 0..120 {
            settle(cx).await;
            if !state(cx)?.2 {
                break;
            }
        }
        ensure!(state(cx)? == (enable, false, false, false));
    }
    click(cx, Button("check-update")).await?;
    for _ in 0..500 {
        settle(cx).await;
        if !state(cx)?.2 {
            break;
        }
    }
    capture(cx, out, "update.png").await?;
    ensure!(state(cx)? == (false, true, false, false));
    click(cx, Button("close-update")).await?;
    fs::write(
        root.join("m11-update.passed"),
        "M11 opt in, disable, manual HTTPS release check without installing",
    )?;
    Ok(())
}

#[cfg(windows)]
use crate::desktop::Presentation;

#[cfg(windows)]
async fn visibility(ui: &Desk, cx: &mut Cx, expected: &[Presentation]) -> Result<Presentation> {
    for _ in 0..64 {
        if let Some(actual) = ui.update_in(cx, |_, w, _| crate::desktop::presentation(w))?
            && expected.contains(&actual)
        {
            return Ok(actual);
        }
        settle(cx).await;
    }
    anyhow::bail!("window visibility failed: {expected:?}")
}

pub(super) async fn tray(ui: &Desk, cx: &mut Cx, root: &Path, out: &Path) -> Result<()> {
    use super::until_root;
    use crate::desktop::{self, Command};
    ensure!(
        ui.read_with(cx, |_, cx| desktop::available(cx))?,
        "native tray unavailable"
    );
    run(ui, cx, root, out, true, false).await?;
    let tab = &active(ui, cx)?;
    until(tab, cx, "connected", |t| {
        t.phase == Phase::Live && t.files.directory.is_some()
    })
    .await?;
    press(
        cx,
        if cfg!(target_os = "macos") {
            "cmd-shift-p"
        } else {
            "ctrl-shift-p"
        },
    )
    .await?;
    text(cx, "隐藏窗口").await?;
    press(cx, "enter").await?;
    #[cfg(windows)]
    let hidden = visibility(ui, cx, &[Presentation::Hide, Presentation::Minimize]).await?;
    tab.update_in(cx, |t, _, _| {
        t.send(nexterm_session::Input::Text("echo m1-only-once\r".into()))
    })?;
    until_root(ui, cx, "input while hidden", |_| {
        fs::read_to_string(root.join("events"))
            .unwrap_or_default()
            .contains("single-command")
    })
    .await?;
    ui.read_with(cx, |_, cx| desktop::request(Command::Show, cx))?;
    #[cfg(windows)]
    {
        visibility(ui, cx, &[Presentation::Show]).await?;
        // Exercise the fallback without modifying Explorer or the real icon.
        let fallback = Presentation::hide(None);
        ensure!(fallback == Presentation::Minimize);
        ui.update_in(cx, |_, w, _| fallback.apply(w))?;
        visibility(ui, cx, &[Presentation::Minimize]).await?;
        ui.read_with(cx, |_, cx| desktop::request(Command::Show, cx))?;
        visibility(ui, cx, &[Presentation::Show]).await?;
    }
    until(tab, cx, "retained", |t| {
        t.phase == Phase::Live
            && t.frame
                .as_ref()
                .is_some_and(|f| f.text().contains("reply=m1-only-once"))
    })
    .await?;
    ui.read_with(cx, |_, cx| desktop::request(Command::Quit, cx))?;
    until_root(ui, cx, "guarded tray exit", |d| d.confirmation.is_some()).await?;
    capture(cx, out, "exit.png").await?;
    press(cx, "escape").await?;
    ensure!(ui.read_with(cx, |d, _| d.confirmation.is_none())?);
    ensure!(tab.read_with(cx, |t, _| t.phase == Phase::Live)?);
    text(cx, "exit").await?;
    press(cx, "enter").await?;
    until(tab, cx, "exit", |t| t.phase == Phase::Closed).await?;
    #[cfg(windows)]
    let report = format!(
        "M11 Windows tray {hidden:?}, active transport, restore, unavailable tray minimizes, guarded quit"
    );
    #[cfg(not(windows))]
    let report = "M11 native tray, hide, active transport, restore and guarded quit";
    fs::write(root.join("m11-tray.passed"), report)?;
    Ok(())
}

pub(super) async fn language(ui: &Desk, cx: &mut Cx, root: &Path, out: &Path) -> Result<()> {
    use super::until_root;
    use gpui::{px, size};
    use targets::Target::Button;
    let marker = root.join("m11-language.passed");
    let hint =
        |cx: &mut Cx| ui.read_with(cx, |d, cx| d.profiles.editor.host.read(cx).placeholder());
    until_root(ui, cx, "profiles loaded", |d| !d.profiles.busy).await?;
    if root.join("second-start").is_file() {
        ensure!(
            i18n::english() && hint(cx)? == "Hostname or IP address",
            "saved language must override Chinese OS"
        );
        capture(cx, out, "restart-en.png").await?;
        fs::write(
            marker,
            "M11 system fallback, live switch under SSH, original command, remote filename and output, persistence",
        )?;
        return Ok(());
    }
    ensure!(
        i18n::english() && hint(cx)? == "Hostname or IP address",
        "unsupported locale fallback"
    );
    cx.update(|w, _| w.resize(size(px(760.), px(550.))))?;
    settle(cx).await;
    capture(cx, out, "narrow-login.png").await?;
    targets::click(cx, Button("save-profile")).await?;
    let validation = ui.read_with(cx, |d, _| {
        d.profiles.error.as_ref().map(|e| e.message.clone())
    })?;
    ensure!(
        validation.as_deref().is_some_and(|msg| msg.is_ascii()),
        "English validation {validation:?}"
    );
    capture(cx, out, "narrow-validation.png").await?;
    run(ui, cx, root, out, true, false).await?;
    let tab = &active(ui, cx)?;
    until(tab, cx, "remote content and filename", |t| {
        t.phase == Phase::Live
            && t.frame
                .as_ref()
                .is_some_and(|f| f.text().contains("你好 123"))
            && t.files
                .directory
                .as_ref()
                .is_some_and(|dir| dir.entries.iter().any(|file| file.name == "取消"))
    })
    .await?;
    let mac = cfg!(target_os = "macos");
    let palette = if mac { "cmd-shift-p" } else { "ctrl-shift-p" };
    capture(cx, out, "narrow-shell.png").await?;
    compact::english(cx, out).await?;
    press(cx, if mac { "cmd-," } else { "ctrl-," }).await?;
    for _ in 0..6 {
        press(cx, "tab").await?;
    }
    settle(cx).await;
    capture(cx, out, "narrow-keywords.png").await?;
    targets::center(
        cx,
        targets::Target::Field {
            index: 9,
            focused: true,
        },
    )?;
    press(cx, "pageup").await?;
    settle(cx).await;
    capture(cx, out, "narrow-settings.png").await?;
    press(cx, "pagedown").await?;
    press(cx, "escape").await?;
    text(cx, "echo 取消").await?;
    press(cx, "enter").await?;
    until(tab, cx, "literal content", |t| {
        t.frame
            .as_ref()
            .is_some_and(|f| f.text().contains("reply=取消"))
    })
    .await?;
    for (query, english) in [("Language", false), ("语言", true)] {
        press(cx, palette).await?;
        text(cx, query).await?;
        press(cx, "enter").await?;
        settle(cx).await;
        if !english {
            capture(cx, out, "choose.png").await?;
            // Tab twice to Chinese, activate with Space and leave the
            // modal backwards, wrapping inside its own focus group.
            for key in ["tab", "tab"] {
                press(cx, key).await?;
                ensure!(
                    cx.update(|w, cx| crate::ui::Button::has_focus(w, cx))?,
                    "tool button lost focus"
                );
            }
            settle(cx).await;
            capture(cx, out, "keyboard.png").await?;
            super::composition_key(cx, "space")?;
            super::release(cx, "space")?;
            for key in ["shift-tab", "shift-tab"] {
                press(cx, key).await?;
                ensure!(
                    cx.update(|w, cx| crate::ui::Button::has_focus(w, cx))?,
                    "focus escaped modal"
                );
            }
            settle(cx).await;
            super::composition_key(cx, "enter")?;
            super::release(cx, "enter")?;
        } else {
            targets::click(cx, Button("language-en")).await?;
            targets::click(cx, Button("language-apply")).await?;
        }
        until_root(ui, cx, "language changed", |_| i18n::english() == english).await?;
        ensure!(
            hint(cx)?
                == if english {
                    "Hostname or IP address"
                } else {
                    "主机名或 IP 地址"
                }
        );
        ensure!(tab.read_with(cx, |t, _| {
            t.target.profile.name == "本机演示"
                && t.frame
                    .as_ref()
                    .is_some_and(|f| f.text().contains("reply=取消"))
                && t.files
                    .directory
                    .as_ref()
                    .is_some_and(|dir| dir.entries.iter().any(|file| file.name == "取消"))
        })?);
        settle(cx).await;
        capture(
            cx,
            out,
            if english {
                "after-en.png"
            } else {
                "after-zh.png"
            },
        )
        .await?;
    }
    text(cx, "exit").await?;
    press(cx, "enter").await?;
    until(tab, cx, "exit", |t| t.phase == Phase::Closed).await?;
    fs::write(marker, "first launch complete")?;
    Ok(())
}

async fn check_links(tab: &super::Ui, cx: &mut Cx) -> Result<()> {
    use gpui::{Modifiers, point, px};
    let mac = cfg!(target_os = "macos");
    let modifiers = Modifiers {
        control: !mac,
        platform: mac,
        ..Default::default()
    };
    for (line, expected, choice) in [
        ("https://example.org/test", "https://example.org/test", 0),
        ("2001:db8::1", "2001:db8::1", 1),
        ("'/docs/demo file'", "/docs/demo file", 1),
        ("/docs/readme.md", "/docs/readme.md", 2),
    ] {
        settle(cx).await;
        let p = tab.update_in(cx, |t, _, _| {
            t.surface.link_prompt = Some((choice, String::new()));
            t.surface.test_clipboard = Some("untouched".to_owned());
            let frame = t.frame.as_ref().unwrap();
            let row = (0..frame.rows.len())
                .find(|i| frame.line(*i).trim() == line)
                .ok_or_else(|| anyhow::anyhow!("sample link not visible {line}"))?;
            if line.starts_with("https://") {
                ensure!(frame.wrap_columns[row] == Some(frame.size.cols()));
                ensure!(frame.line(row + 1).trim() == "next");
            }
            Ok::<_, anyhow::Error>(t.surface.grid.unwrap().point(3, row) + point(px(1.), px(2.)))
        })??;
        super::terminal::drag_with(cx, p, p, 1, modifiers)?;
        settle(cx).await;
        tab.update_in(cx, |t, _, _| {
            let (_, preview) = t.surface.link_prompt.take().unwrap();
            ensure!(preview == expected, "unexpected link preview {preview:?}");
            ensure!(
                t.surface.test_clipboard.as_deref()
                    == Some(if choice == 1 { expected } else { "untouched" })
            );
            if choice != 2 {
                ensure!(t.files.directory.as_ref().unwrap().path == "/");
            }
            Ok::<_, anyhow::Error>(())
        })??;
    }
    super::files::directory(tab, cx, "/docs").await?;
    super::files::entry(tab, cx, "readme.md").await
}
