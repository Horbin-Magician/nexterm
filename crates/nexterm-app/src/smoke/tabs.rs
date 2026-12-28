//! Native, isolated acceptance tests for the window, not a mock tab switcher.
use super::{
    Cx, Desk, Ui, active, capture,
    files::{directory, enter_path, entry, pick, progress, report, shell},
    press, settle,
    targets::{Target, click},
    text, until, until_root, wait_with_limit,
};
use crate::{
    files::{Stage, Status},
    profiles::Navigation,
    tab::{Phase, TabId},
    workspace::{
        Pane,
        queue::{Action, Key},
    },
};
use anyhow::{Context as _, Result, ensure};
use gpui::*;
use nexterm_session::{Directory, Event, Input};
use std::{fs, path::Path, time::Duration};

const MAC: bool = cfg!(target_os = "macos");
const NEW: &str = if MAC { "cmd-t" } else { "ctrl-shift-t" };
const CLOSE: &str = if MAC { "cmd-w" } else { "ctrl-shift-w" };
const QUEUE: &str = if MAC { "cmd-shift-j" } else { "ctrl-shift-j" };
const FIND: &str = if MAC { "cmd-f" } else { "ctrl-f" };
const ADDRESS: &str = if MAC { "cmd-shift-l" } else { "ctrl-shift-l" };
const RECONNECT: &str = if MAC { "cmd-shift-r" } else { "ctrl-shift-r" };
const NUMBERS: [&str; 5] = if MAC {
    ["cmd-1", "cmd-2", "cmd-3", "cmd-4", "cmd-5"]
} else {
    ["ctrl-1", "ctrl-2", "ctrl-3", "ctrl-4", "ctrl-5"]
};
const FILE: &str = "部署 包.bin";

pub(super) async fn run(
    mode: &str,
    desk: &Desk,
    cx: &mut Cx,
    root: &Path,
    out: &Path,
) -> Result<()> {
    until_root(desk, cx, "load profiles", |d| !d.profiles.busy).await?;
    settle(cx).await;
    let result = match mode {
        "--tabs-soak" => soak(desk, cx, root, out).await,
        "--tabs-restore" => restore(desk, cx, out).await,
        "--tabs-lists" => lists(desk, cx, root, out).await,
        "--tabs-bench" => benchmark(desk, cx, root, out).await,
        "--tabs-linux" => linux(desk, cx, root, out).await,
        _ => local(desk, cx, root, out, mode == "--tabs-demo").await,
    };
    if result.is_err() {
        let _ = capture(cx, out, "tabs-failed.png").await;
        let _ = desk.read_with(cx, |d, cx| {
            eprintln!(
                "Pane {:?} selected {:?} profiles {:?}",
                d.pane, d.selected, d.profiles.error
            );
            for t in &d.tabs {
                let t = t.read(cx);
                eprintln!(
                    "size {:?} frame {:?} paint {:?}",
                    t.surface.size,
                    t.frame.as_ref().map(|f| f.size),
                    t.surface.painted.as_ref().map(|(f, _)| f.size)
                );
                eprintln!(
                    "tab {:?} fg={} generation={} state={:?} dir={:?} progress={:?} report={:?}",
                    t.id,
                    t.foreground,
                    t.generation,
                    t.phase,
                    t.files.directory.as_ref().map(|d| &d.path),
                    t.files.progress(),
                    t.files.report
                );
            }
        });
    }
    let summary = result?;
    if mode == "--tabs-check" {
        desk.update_in(cx, |d, w, cx| d.quit(w, cx))?;
        ensure!(desk.read_with(cx, |d, _| d.confirmation.is_some())?);
        // The outer harness checks that both SSH sessions disconnect, only
        // the deliberately denied staging file remains and filters persist.
        desk.update_in(cx, |d, w, cx| d.answer_close(true, w, cx))?;
    }
    fs::write(root.join(format!("{}.passed", &mode[2..])), summary)?;
    Ok(())
}

async fn restore(desk: &Desk, cx: &mut Cx, out: &Path) -> Result<String> {
    ensure!(
        desk.read_with(cx, |d, cx| d.tabs.is_empty()
            && d.profiles.search.read(cx).text() == "开发"
            && d.profiles.collapsed.contains("运维")
            && d.profiles.editor.secret.read(cx).text().is_empty()
            && d.profiles.rows(cx).0 == 2)?,
        "filter not restored"
    );
    capture(cx, out, "restore.png").await?;
    Ok("Search and group collapse restored in another process. No tabs reopened.".into())
}

fn selected(desk: &Desk, cx: &mut Cx, id: TabId) -> Result<()> {
    ensure!(
        desk.read_with(cx, |d, cx| d.pane == Pane::Terminal
            && d.selected == Some(id)
            && d.tabs.iter().all(|tab| {
                let t = tab.read(cx);
                t.foreground == (t.id == id)
            }))?,
        "wrong foreground for {id:?}"
    );
    Ok(())
}

async fn select(desk: &Desk, cx: &mut Cx, index: usize, id: TabId) -> Result<()> {
    press(cx, NUMBERS[index]).await?;
    selected(desk, cx, id)?;
    settle(cx).await;
    Ok(())
}

async fn open(desk: &Desk, cx: &mut Cx, base: &Path, label: &str, search: bool) -> Result<Ui> {
    if !desk.read_with(cx, |d, _| d.in_profiles())? {
        press(cx, NEW).await?;
    }
    let port = fs::read_to_string(base.join("port"))?
        .trim()
        .parse::<u16>()?;
    let profile = desk
        .read_with(cx, |d, _| {
            d.profiles
                .book
                .entries()
                .iter()
                .find(|p| p.name == label)
                .cloned()
        })?
        .context("missing test profile")?;
    ensure!(
        profile.host == "127.0.0.1"
            && profile.port == port
            && profile.user == "demo"
            && profile.key_path == Some(base.join("client_key")),
        "unexpected test endpoint"
    );
    if search {
        press(cx, FIND).await?;
        text(cx, label).await?;
        press(cx, "enter").await?;
    } else {
        desk.update_in(cx, |d, w, cx| {
            d.navigate(Navigation::Select(profile.id), w, cx)
        })?;
    }
    ensure!(
        desk.read_with(cx, |d, _| d.in_profiles()
            && d.profiles.editor.id == profile.id)?,
        "wrong profile"
    );
    press(cx, "enter").await?;
    let ui = active(desk, cx)?;
    ensure!(
        ui.read_with(cx, |t, _| t.target.profile == profile)?,
        "unexpected tab"
    );
    Ok(ui)
}

async fn approve(ui: &Ui, cx: &mut Cx, base: &Path) -> Result<()> {
    until(ui, cx, "host key", |t| t.pending_host.is_some()).await?;
    let expected = fs::read_to_string(base.join("fingerprint"))?;
    ui.update_in(cx, |t, _, cx| {
        ensure!(
            t.foreground
                && t.pending_host
                    .as_ref()
                    .is_some_and(|k| k.fingerprint == expected && k.port == t.target.profile.port)
        );
        t.decide_host_key(true, cx);
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}

async fn ready(ui: &Ui, cx: &mut Cx) -> Result<()> {
    until(ui, cx, "ready and painted", |t| {
        t.phase == Phase::Live
            && t.files.directory.is_some()
            && t.foreground
            && t.surface
                .painted
                .as_ref()
                .is_some_and(|(f, _)| f.text().contains("demo@") && Some(f.size) == t.surface.size)
    })
    .await
}

async fn drain(ui: &Ui, cx: &mut Cx) -> Result<()> {
    wait_with_limit(
        ui,
        cx,
        "drain transfer queue",
        Duration::from_secs(55),
        |t| !t.files.busy(),
    )
    .await
}

async fn open_five(desk: &Desk, cx: &mut Cx, root: &Path) -> Result<[Ui; 5]> {
    let a = open(desk, cx, root, "开发机", true).await?;
    approve(&a, cx, root).await?;
    ready(&a, cx).await?;
    super::show_files(&a, cx).await?;
    enter_path(cx, "/docs").await?;
    directory(&a, cx, "/docs").await?;
    shell(&a, cx, "echo 开发机一", "reply=开发机一").await?;
    let second = root.join("second");
    let b = open(desk, cx, &second, "归档节点", true).await?;
    until(&b, cx, "other key", |t| t.pending_host.is_some()).await?;
    press(cx, "ctrl-shift-tab").await?;
    selected(desk, cx, TabId(1))?;
    shell(&a, cx, "echo 隔离", "reply=隔离").await?;
    ensure!(
        b.read_with(cx, |t, _| t.pending_host.is_some())?,
        "key accepted in background"
    );
    press(cx, "ctrl-tab").await?;
    selected(desk, cx, TabId(2))?;
    approve(&b, cx, &second).await?;
    // Change selection before Ready. The authentication callback must not steal focus.
    desk.update_in(cx, |d, w, cx| d.select_tab(TabId(1), w, cx))?;
    until(&b, cx, "background ready", |t| {
        t.phase == Phase::Live && t.files.directory.is_some()
    })
    .await?;
    shell(&a, cx, "echo 首个标签", "reply=首个标签").await?;
    select(desk, cx, 1, TabId(2)).await?;
    ready(&b, cx).await?;
    super::show_files(&b, cx).await?;
    enter_path(cx, "/docs").await?;
    directory(&b, cx, "/docs").await?;
    shell(&b, cx, "echo 归档节点", "reply=归档节点").await?;
    let c = open(desk, cx, root, "开发机", true).await?;
    ready(&c, cx).await?;
    super::show_files(&c, cx).await?;
    ensure!(
        a.read_with(cx, |t, _| t.target.profile.id)?
            == c.read_with(cx, |t, _| t.target.profile.id)?
    );
    enter_path(cx, "/logs").await?;
    directory(&c, cx, "/logs").await?;
    shell(&c, cx, "echo 独立目录", "reply=独立目录").await?;
    let d = open(desk, cx, root, "构建节点", true).await?;
    ready(&d, cx).await?;
    super::show_files(&d, cx).await?;
    shell(&d, cx, "echo 构建任务", "reply=构建任务").await?;
    let e = open(desk, cx, root, "日志中心", true).await?;
    ready(&e, cx).await?;
    super::show_files(&e, cx).await?;
    shell(&e, cx, "echo 日志中心", "reply=日志中心").await?;
    ensure!(desk.read_with(cx, |d, _| d.tabs.len() == 5)?);
    for (i, ui) in [&a, &b, &c, &d, &e].into_iter().enumerate() {
        let content = ui.read_with(cx, |t, _| t.frame.as_ref().unwrap().text())?;
        for (j, marker) in ["开发机一", "归档节点", "独立目录", "构建任务", "日志中心"]
            .iter()
            .enumerate()
        {
            ensure!(
                content.contains(marker) == (i == j),
                "crossed terminal output {i} {j}"
            );
        }
    }
    Ok([a, b, c, d, e])
}

async fn isolation(desk: &Desk, cx: &mut Cx, tabs: &[Ui; 5], out: &Path) -> Result<()> {
    let [a, _, c, d, e] = tabs;
    press(cx, "ctrl-tab").await?;
    selected(desk, cx, TabId(1))?;
    press(cx, ADDRESS).await?;
    text(cx, "/log").await?;
    click(cx, Target::Button("reconnect")).await?;
    press(cx, "shift-tab").await?;
    capture(cx, out, "retry-action.png").await?;
    press(cx, "enter").await?;
    super::release(cx, "enter")?;
    ensure!(
        a.update_in(cx, |t, w, _| t.page == crate::tab::Page::Reconnect
            && t.retry_actions[1].is_focused(w))?,
        "a focused reconnect button bypassed explicit approval"
    );
    press(cx, "shift-tab").await?;
    super::activate(cx).await?;
    ensure!(
        a.update_in(cx, |t, w, cx| t.page == crate::tab::Page::Terminal
            && t.files.editor_focus(cx).is_some_and(|f| f.is_focused(w)))?,
        "cancelled reconnect lost path draft or focus"
    );
    click(cx, Target::Button("toggle-files")).await?;
    settle(cx).await;
    super::targets::check_workspace(cx, false)?;
    click(cx, Target::Button("toggle-files")).await?;
    for (width, height) in [
        (949., 639.),
        (950., 640.),
        (959., 693.),
        (960., 694.),
        (1023., 700.),
        (1024., 700.),
        (1280., 720.),
        (1120., 700.),
    ] {
        cx.update(|w, _| w.resize(size(px(width), px(height))))?;
        settle(cx).await;
        super::targets::check_workspace(cx, true)?;
        ensure!(
            a.update_in(cx, |t, w, cx| t
                .files
                .editor_focus(cx)
                .is_some_and(|f| f.is_focused(w)))?,
            "draft focus lost while resizing"
        );
        if width >= 1023. && width != 1120. {
            capture(cx, out, &format!("split-{}.png", width as u32)).await?;
        }
    }
    press(cx, "ctrl-shift-tab").await?;
    selected(desk, cx, TabId(5))?;
    // The native input bridge can still hold an old password field for one
    // frame. Its late callbacks must not repopulate the hidden form.
    a.update_in(cx, |t, w, cx| {
        t.retry_secret.update(cx, |f, cx| {
            f.replace_and_mark_text_in_range(None, "never-submit", None, w, cx);
            f.replace_text_in_range(None, "never-submit", w, cx);
        });
    })?;
    ensure!(a.read_with(cx, |t, cx| t.retry_secret.read(cx).text().is_empty())?);
    shell(e, cx, "m2-history", "row-179").await?;
    press(cx, "shift-pageup").await?;
    until(e, cx, "scrollback preserved", |t| {
        t.frame.as_ref().is_some_and(|f| f.offset > 0)
    })
    .await?;
    click(cx, Target::Tab(TabId(1))).await?;
    selected(desk, cx, TabId(1))?;
    ensure!(
        a.update_in(cx, |t, w, cx| t
            .files
            .editor_focus(cx)
            .is_some_and(|h| h.is_focused(w)))?,
        "path draft lost focus on tab switch"
    );
    text(cx, "s").await?;
    press(cx, "enter").await?;
    directory(a, cx, "/logs").await?;
    enter_path(cx, "/docs").await?;
    directory(a, cx, "/docs").await?;
    // A composition and an IME callback belonging to a hidden entity cannot
    // complete in the new foreground terminal.
    a.update_in(cx, |t, w, cx| {
        t.replace_and_mark_text_in_range(None, "never-submit", None, w, cx)
    })?;
    select(desk, cx, 3, TabId(4)).await?;
    a.update_in(cx, |t, w, cx| {
        t.replace_text_in_range(None, "echo never-submit", w, cx);
        t.send(Input::Text("echo never-submit\r".into()));
    })?;
    shell(d, cx, "echo 终端隔离", "reply=终端隔离").await?;
    d.update_in(cx, |t, _, cx| t.request_paste("echo never-submit\n", cx))?;
    ensure!(d.read_with(cx, |t, _| t.surface.waiting_for_paste())?);
    select(desk, cx, 4, TabId(5)).await?;
    ensure!(!d.read_with(cx, |t, _| t.surface.waiting_for_paste())?);
    ensure!(e.read_with(cx, |t, _| t.frame.as_ref().is_some_and(|f| f.offset > 0))?);
    press(cx, "shift-end").await?;
    select(desk, cx, 2, TabId(3)).await?;
    c.update_in(cx, |t, w, cx| t.toggle_files(w, cx))?;
    select(desk, cx, 0, TabId(1)).await?;
    shell(a, cx, "echo 两个开发机标签", "reply=两个开发机标签").await?;
    ensure!(a.read_with(cx, |t, _| !t.files.hidden
        && !t.frame.as_ref().unwrap().text().contains("never-submit"))?);
    ensure!(c.read_with(cx, |t, _| t.files.hidden)?);
    directory(c, cx, "/logs").await?;
    capture(cx, out, "tabs.png").await?;
    cx.update(|w, _| w.resize(size(px(760.), px(550.))))?;
    select(desk, cx, 4, TabId(5)).await?;
    capture(cx, out, "narrow.png").await?;
    super::targets::check_workspace(cx, true)?;
    click(cx, Target::Button("toggle-files")).await?;
    capture(cx, out, "narrow-terminal.png").await?;
    super::targets::check_workspace(cx, false)?;
    click(cx, Target::Button("toggle-files")).await?;
    click(cx, Target::Button("tab-prev")).await?;
    click(cx, Target::Button("tab-next")).await?;
    ensure!(desk.read_with(cx, |d, _| d.selected != Some(TabId(1)))?);
    select(desk, cx, 2, TabId(3)).await?;
    press(cx, NEW).await?;
    press(cx, if MAC { "cmd-n" } else { "ctrl-n" }).await?;
    let mut profile = a.read_with(cx, |t, _| t.target.profile.clone())?;
    ensure!(desk.read_with(cx, |d, cx| d.live_tab_numbers(&profile, cx))? == [1, 3]);
    profile.user.push_str("-changed");
    ensure!(desk.read_with(cx, |d, cx| d.live_tab_numbers(&profile, cx).is_empty())?);
    capture(cx, out, "profiles-small.png").await?;
    press(cx, "escape").await?;
    selected(desk, cx, TabId(3))?;
    cx.update(|w, _| w.resize(size(px(1120.), px(700.))))?;
    select(desk, cx, 0, TabId(1)).await
}

fn job(ui: &Ui, cx: &mut Cx, name: &str, stage: Stage) -> Result<Key> {
    ui.read_with(cx, |t, _| {
        t.files
            .rows()
            .find(|r| crate::files::name(r.operation) == name && r.stage == stage)
            .map(|r| Key {
                job: r.id,
                tab: t.id,
                generation: t.generation,
            })
    })?
    .context("expected job missing")
}

fn action(desk: &Desk, cx: &mut Cx, key: Key, action: Action) -> Result<()> {
    desk.update_in(cx, |d, w, cx| d.queue_action(key, action, w, cx))?;
    Ok(())
}

async fn transfers(
    desk: &Desk,
    cx: &mut Cx,
    tabs: &[Ui; 5],
    root: &Path,
    out: &Path,
) -> Result<()> {
    let [a, b, c, _, _] = tabs;
    let second = root.join("second");
    pick(a, cx, Some(root.join(FILE)), None).await?;
    progress(a, cx).await?;
    let batch = ["排队取消.txt", "版本.txt", "说明.txt"].map(|name| root.join(name));
    a.update_in(cx, |t, _, _| t.files.test_picker = Some(Some(batch.into())))?;
    click(cx, Target::Button("upload")).await?;
    until(a, cx, "selected batch", |t| t.files.waiting_count() == 3).await?;
    let waiting = job(a, cx, "排队取消.txt", Stage::Waiting)?;
    ensure!(a.read_with(cx, |t, _| t.files.waiting_count() == 3)?);
    select(desk, cx, 1, TabId(2)).await?;
    pick(b, cx, Some(second.join(FILE)), None).await?;
    progress(b, cx).await?;
    let first = job(a, cx, FILE, Stage::Running)?;
    let second_attempt = job(b, cx, FILE, Stage::Running)?;
    select(desk, cx, 2, TabId(3)).await?;
    c.update_in(cx, |t, w, cx| t.toggle_files(w, cx))?;
    shell(c, cx, "echo 两台主机正在传输", "reply=两台主机正在传输").await?;
    capture(cx, out, "parallel.png").await?;
    press(cx, QUEUE).await?;
    ensure!(desk.read_with(cx, |d, cx| d.pane == Pane::Queue
        && d.tabs.iter().all(|tab| !tab.read(cx).foreground))?);
    capture(cx, out, "queue.png").await?;
    // The first two rows have the very same remote path, on distinct hosts.
    // Cancel a queued item on #1, then the active transfer belonging to #2.
    // Select Waiting using local filters. A release on Details must not
    // activate the command previously pressed on this row.
    for key in ["right", "right", "down", "tab", "space", "right"] {
        press(cx, key).await?;
    }
    super::release(cx, "space")?;
    ensure!(job(a, cx, "排队取消.txt", Stage::Waiting)? == waiting);
    press(cx, "left").await?;
    capture(cx, out, "queue-action.png").await?;
    super::activate(cx).await?;
    press(cx, "left").await?;
    press(cx, "left").await?;
    ensure!(job(a, cx, "排队取消.txt", Stage::Done(Status::Cancelled))? == waiting);
    click(cx, Target::QueueAction(second_attempt, Action::Cancel)).await?;
    report(b, cx, Status::Cancelled).await?;
    ensure!(job(a, cx, FILE, Stage::Running)? == first);
    ensure!(job(b, cx, FILE, Stage::Done(Status::Cancelled))? == second_attempt);
    // Rows are now reordered. An old click with the wrong tab must be harmless.
    action(
        desk,
        cx,
        Key {
            tab: first.tab,
            ..second_attempt
        },
        Action::Cancel,
    )?;
    ensure!(job(a, cx, FILE, Stage::Running)? == first);
    // Pointer selection stays on the same attempt when Cancelled moves it.
    press(cx, "tab").await?;
    super::activate(cx).await?;
    progress(b, cx).await?;
    let retried = job(b, cx, FILE, Stage::Running)?;
    ensure!(retried.job != second_attempt.job);
    action(desk, cx, second_attempt, Action::Cancel)?;
    action(desk, cx, second_attempt, Action::Retry)?;
    action(desk, cx, second_attempt, Action::Visit)?;
    ensure!(desk.read_with(cx, |d, _| d.pane == Pane::Queue)?);
    ensure!(b.read_with(cx, |t, _| t.files.outstanding() == 1)?);
    // Click the owner column to return directly to #2.
    click(cx, Target::QueueOwner(retried)).await?;
    selected(desk, cx, TabId(2))?;
    ensure!(
        b.update_in(cx, |t, w, _| t.focus.is_focused(w))?,
        "queue owner did not restore terminal focus"
    );
    b.update_in(cx, |t, _, cx| {
        t.transfer(second.join("下载副本.bin"), Some(FILE.into()))?;
        cx.notify();
        Ok::<_, anyhow::Error>(())
    })??;
    ensure!(b.read_with(cx, |t, _| t.files.waiting_count() == 1)?);
    select(desk, cx, 2, TabId(3)).await?;
    pick(c, cx, Some(root.join(FILE)), None).await?;
    progress(c, cx).await?;
    pick(c, cx, Some(root.join("关闭取消.txt")), None).await?;
    press(cx, CLOSE).await?;
    ensure!(desk.read_with(cx, |d, _| d.confirmation.is_some())?);
    capture(cx, out, "confirm.png").await?;
    press(cx, "enter").await?;
    ensure!(desk.read_with(cx, |d, _| d.confirmation.is_some())?);
    press(cx, "escape").await?;
    selected(desk, cx, TabId(3))?;
    ensure!(c.read_with(cx, |t, _| t.files.outstanding() == 2)?);
    // Closing a background tab must not change foreground selection.
    select(desk, cx, 3, TabId(4)).await?;
    click(cx, Target::CloseTab(TabId(3))).await?;
    ensure!(desk.read_with(cx, |d, _| d.confirmation.is_some()
        && d.selected == Some(TabId(4)))?);
    click(cx, Target::Button("approve-close")).await?;
    until_root(desk, cx, "background transfer close", |d| d.tabs.len() == 4).await?;
    selected(desk, cx, TabId(4))?;
    until_root(desk, cx, "release background tab", |_| {
        c.upgrade().is_none()
    })
    .await?;
    wait_with_limit(a, cx, "first collision", Duration::from_secs(40), |t| {
        t.files.needs_decision()
    })
    .await?;
    let conflict = job(a, cx, "版本.txt", Stage::Done(Status::Conflict))?;
    ensure!(a.read_with(cx, |t, _| t.files.waiting_count() == 1)?);
    ensure!(!root.join("remote/docs/说明.txt").exists());
    press(cx, QUEUE).await?;
    capture(cx, out, "attention.png").await?;
    // No SFTP decision in #1 should stall another tab.
    drain(b, cx).await?;
    ensure!(b.read_with(cx, |t, _| {
        t.files
            .rows()
            .filter(|r| r.stage == Stage::Done(Status::Success))
            .count()
            == 2
    })?);
    ensure!(!root.join("remote/docs/说明.txt").exists());
    press(cx, "down").await?;
    press(cx, "enter").await?;
    ensure!(job(a, cx, "版本.txt", Stage::Done(Status::Conflict))? == conflict);
    selected(desk, cx, TabId(1))?;
    ensure!(a.read_with(cx, |t, _| t.files.tool_focused(crate::files::Tool::Inspect))?);
    press(cx, "left").await?;
    ensure!(a.read_with(cx, |t, _| {
        t.files.tool_focused(crate::files::Tool::KeepBoth)
    })?);
    press(cx, "enter").await?;
    ensure!(job(a, cx, "版本.txt", Stage::Done(Status::Conflict))? == conflict);
    capture(cx, out, "conflict-focus.png").await?;
    super::activate(cx).await?;
    press(cx, "escape").await?;
    drain(a, cx).await?;
    entry(a, cx, "说明.txt").await?;
    ensure!(a.read_with(cx, |t, _| {
        t.files
            .rows()
            .filter(|r| r.stage == Stage::Done(Status::Success))
            .count()
            == 3
    })?);
    press(cx, QUEUE).await?;
    cx.update(|w, _| w.resize(size(px(760.), px(550.))))?;
    for _ in 0..5 {
        press(cx, "right").await?;
    }
    press(cx, "down").await?;
    capture(cx, out, "queue-small.png").await?;
    super::targets::check_queue(cx)?;
    press(cx, "tab").await?;
    press(cx, "right").await?;
    super::activate(cx).await?;
    capture(cx, out, "queue-paths.png").await?;
    super::targets::center(cx, Target::Button("queue-copy"))?;
    press(cx, "escape").await?;
    ensure!(desk.read_with(cx, |d, _| d.pane == Pane::Queue)?);
    for owner in [a, b] {
        owner.update_in(cx, |t, _, _| t.surface.test_clipboard = Some(String::new()))?;
    }
    super::activate(cx).await?;
    press(cx, "tab").await?;
    press(cx, "enter").await?;
    super::release(cx, "enter")?;
    ensure!(a.read_with(cx, |t, _| t.surface.test_clipboard.as_deref() == Some(""))?);
    super::activate(cx).await?;
    let source = root.join("版本.txt");
    let expected = format!("{}\n/docs/版本 (1).txt", source.display());
    ensure!(
        a.read_with(cx, |t, _| t.surface.test_clipboard.as_deref()
            == Some(expected.as_str()))?,
        "queue details did not copy the original source and actual destination"
    );
    ensure!(b.read_with(cx, |t, _| t.surface.test_clipboard.as_deref() == Some(""))?);
    cx.update(|w, _| w.resize(size(px(1120.), px(700.))))?;
    press(cx, "escape").await?;
    selected(desk, cx, TabId(1))?;
    Ok(())
}

async fn reconnect(desk: &Desk, cx: &mut Cx, tabs: &[Ui; 5]) -> Result<()> {
    let [a, b, _, d, _] = tabs;
    let old_key = job(a, cx, "排队取消.txt", Stage::Done(Status::Cancelled))?;
    let old = a.read_with(cx, |t, _| t.frame.clone().unwrap())?;
    let previous_generation = a.read_with(cx, |t, _| t.generation)?;
    shell(a, cx, "echo 只执行一次", "reply=只执行一次").await?;
    text(cx, "drop-connection").await?;
    press(cx, "enter").await?;
    select(desk, cx, 1, TabId(2)).await?;
    until(a, cx, "offline A", |t| t.phase == Phase::Closed).await?;
    selected(desk, cx, TabId(2))?;
    shell(b, cx, "echo 连接未受影响", "reply=连接未受影响").await?;
    directory(b, cx, "/docs").await?;
    select(desk, cx, 0, TabId(1)).await?;
    press(cx, RECONNECT).await?;
    until(a, cx, "new generation", |t| {
        t.generation > previous_generation
    })
    .await?;
    ready(a, cx).await?;
    directory(a, cx, "/").await?;
    a.update_in(cx, |t, w, cx| {
        let events = [
            Event::Frame(old),
            Event::Directory(Directory {
                id: 1,
                path: "/stale".into(),
                entries: vec![],
                skipped: 0,
            }),
            Event::Progress {
                id: 1,
                bytes: 999,
                total: 999,
            },
            Event::Closed(Ok(())),
        ];
        for event in events {
            ensure!(!t.route_event(previous_generation, event, w, cx));
        }
        ensure!(
            t.phase == Phase::Live
                && t.frame.as_ref().is_some_and(
                    |f| !f.text().contains("开发机一") && !f.text().contains("只执行一次")
                )
        );
        Ok::<_, anyhow::Error>(())
    })??;
    // The id of a cancelled task may be retained after reconnect, but
    // callbacks rendered by the previous attempt must no longer work.
    action(desk, cx, old_key, Action::Retry)?;
    ensure!(!a.read_with(cx, |t, _| t.files.busy())?);
    shell(a, cx, "echo 全新连接", "reply=全新连接").await?;
    directory(a, cx, "/").await?;
    directory(b, cx, "/docs").await?;
    ensure!(d.read_with(cx, |t, _| t.phase == Phase::Live && t.generation == 1)?);
    Ok(())
}

async fn start_pair(owner: &Ui, cx: &mut Cx, root: &Path, filename: &str) -> Result<()> {
    directory(owner, cx, "/").await?;
    owner.update_in(cx, |t, _, cx| {
        t.transfer(root.join(filename), None)?;
        t.transfer(root.join("关闭取消.txt"), None)?;
        cx.notify();
        Ok::<_, anyhow::Error>(())
    })??;
    progress(owner, cx).await?;
    ensure!(owner.read_with(cx, |t, _| t.files.outstanding() == 2)?);
    Ok(())
}

async fn reconnect_busy(desk: &Desk, cx: &mut Cx, tabs: &[Ui; 5], root: &Path) -> Result<()> {
    let e = &tabs[4];
    select(desk, cx, 3, TabId(5)).await?;
    start_pair(e, cx, root, FILE).await?;
    let active = job(e, cx, FILE, Stage::Running)?;
    let queued = job(e, cx, "关闭取消.txt", Stage::Waiting)?;
    press(cx, RECONNECT).await?;
    ensure!(e.read_with(cx, |t, _| t.page == crate::tab::Page::Reconnect
        && t.files.outstanding() == 2)?);
    press(cx, "enter").await?;
    until(e, cx, "new session after transfer cleanup", |t| {
        t.generation == active.generation + 1
    })
    .await?;
    ready(e, cx).await?;
    for (file, before) in [(FILE, active), ("关闭取消.txt", queued)] {
        let after = job(e, cx, file, Stage::Done(Status::Cancelled))?;
        ensure!(after.job == before.job && after.generation != before.generation);
        action(desk, cx, before, Action::Retry)?;
    }
    ensure!(e.read_with(cx, |t, _| !t.files.busy() && !t.files.needs_decision())?);
    ensure!(!root.join("remote").join(FILE).exists());
    shell(e, cx, "echo 重连完成", "reply=重连完成").await?;
    directory(&tabs[1], cx, "/docs").await?;
    Ok(())
}

// Simulate a server refusing to remove a staging file during cancellation.
// An earlier close confirmation cannot cover a subsequently discovered risk.
async fn denied_cleanup(
    desk: &Desk,
    cx: &mut Cx,
    owner: &Ui,
    root: &Path,
    out: &Path,
) -> Result<()> {
    select(desk, cx, 2, TabId(4)).await?;
    fs::write(root.join("deny-cleanup"), [])?;
    start_pair(owner, cx, root, "sample.bin").await?;
    select(desk, cx, 0, TabId(1)).await?;
    desk.update_in(cx, |d, w, cx| d.request_close(Some(TabId(4)), w, cx))?;
    ensure!(desk.read_with(cx, |d, _| d.confirmation.is_some())?);
    desk.update_in(cx, |d, w, cx| d.answer_close(true, w, cx))?;
    until(owner, cx, "unresolved cleanup retained", |t| {
        t.phase == Phase::Closed && t.files.needs_decision()
    })
    .await?;
    selected(desk, cx, TabId(1))?;
    shell(&active(desk, cx)?, cx, "echo 前台继续", "reply=前台继续").await?;
    ensure!(owner.read_with(cx, |t, _| !t.files.busy() && !t.files.hidden)?);
    job(owner, cx, "关闭取消.txt", Stage::Done(Status::Cancelled))?;
    let cleanup = owner
        .read_with(cx, |t, _| {
            t.files.report.as_ref().and_then(|r| r.cleanup.clone())
        })?
        .context("no cleanup path")?;
    fs::write(root.join("reported-orphan"), cleanup)?;
    fs::remove_file(root.join("deny-cleanup"))?;
    press(cx, QUEUE).await?;
    click(cx, Target::AttentionFilter).await?; // 待处理
    click(cx, Target::Button("clear-history")).await?; // 清除记录
    ensure!(desk.read_with(cx, |d, cx| {
        d.tabs
            .iter()
            .map(|t| t.read(cx).files.rows().count())
            .sum::<usize>()
            == 1
    })?);
    ensure!(owner.read_with(cx, |t, _| t.files.needs_decision())?);
    let retained = job(owner, cx, "sample.bin", Stage::Done(Status::Cancelled))?;
    click(cx, Target::QueueAction(retained, Action::Visit)).await?; // 查看
    selected(desk, cx, TabId(4))?;
    capture(cx, out, "cleanup.png").await?;
    press(cx, CLOSE).await?;
    ensure!(desk.read_with(cx, |d, _| d.confirmation.is_some())?);
    press(cx, "shift-tab").await?;
    press(cx, "enter").await?;
    ensure!(desk.read_with(cx, |d, _| d.confirmation.is_some())?);
    capture(cx, out, "close-with-risk.png").await?;
    super::activate(cx).await?;
    until_root(desk, cx, "explicit confirmation", |d| d.tabs.len() == 3).await?;
    selected(desk, cx, TabId(5))?;
    settle(cx).await;
    let keystroke = Keystroke::parse(CLOSE)?;
    cx.update(|w, cx| {
        w.dispatch_event(
            PlatformInput::KeyDown(KeyDownEvent {
                keystroke,
                is_held: true,
                prefer_character_input: false,
            }),
            cx,
        )
    })?;
    settle(cx).await;
    ensure!(desk.read_with(cx, |d, _| d.tabs.len() == 3)?);
    selected(desk, cx, TabId(5))
}

async fn close_selected(desk: &Desk, cx: &mut Cx) -> Result<()> {
    let n = desk.read_with(cx, |d, _| d.tabs.len())?;
    let old = active(desk, cx)?;
    press(cx, CLOSE).await?;
    until_root(desk, cx, "close selected", |d| d.tabs.len() == n - 1).await?;
    settle(cx).await;
    // GPUI may retain the old native input handler until the next frame.
    until_root(desk, cx, "release closed tab", |_| old.upgrade().is_none()).await?;
    Ok(())
}

// Use a disposable fixture account that the test server does not accept.
// Select the live terminal in the same GPUI update, before the asynchronous
// reply. The foreground form and PTY must both remain untouched.
async fn background_failure(desk: &Desk, cx: &mut Cx, live: &Ui, out: &Path) -> Result<()> {
    let (id, mut target) = live.read_with(cx, |t, _| (t.id, t.target.clone()))?;
    target.profile.name = "数据归档与构建验证".repeat(6);
    target.profile.user = "unavailable-fixture-".repeat(5);
    let failed = desk.update_in(cx, |d, w, cx| {
        d.start_login(
            crate::tab::Login {
                target,
                secret: Default::default(),
            },
            w,
            cx,
        );
        let failed = d.active(cx).unwrap().downgrade();
        d.select_tab(id, w, cx);
        failed
    })?;
    until(&failed, cx, "rejected background login", |t| {
        t.phase == Phase::Closed
    })
    .await?;
    selected(desk, cx, id)?;
    ensure!(live.update_in(cx, |t, w, _| t.focus.is_focused(w)
        && t.phase == Phase::Live)?);
    ensure!(
        failed.read_with(cx, |t, _| t.connection_issue() == Some("连接失败")
            && t.message.is_some()
            && t.frame.is_none()
            && !t.foreground)?
    );
    let rejected = failed.read_with(cx, |t, _| t.id)?;
    select(desk, cx, 1, rejected).await?;
    capture(cx, out, "login-failed.png").await?;
    click(cx, Target::Button("connection-info")).await?;
    ensure!(failed.read_with(cx, |t, _| t.files.in_dialog())?);
    capture(cx, out, "login-failed-details.png").await?;
    press(cx, "escape").await?;
    close_selected(desk, cx).await?;
    selected(desk, cx, id)?;
    Ok(())
}

async fn baseline(desk: &Desk, cx: &mut Cx, count: usize) -> Result<()> {
    until_root(desk, cx, "workers back to baseline", |d| {
        d.runtime.metrics().num_alive_tasks() <= count
    })
    .await
}

async fn local(desk: &Desk, cx: &mut Cx, root: &Path, out: &Path, demo: bool) -> Result<String> {
    let start = desk.read_with(cx, |d, _| d.runtime.metrics().num_alive_tasks())?;
    println!("Tokio tasks at baseline: {start}");
    let tabs = open_five(desk, cx, root).await?;
    if demo {
        return Ok("interactive".into());
    }
    println!("Five tabs opened, duplicate profile and background authentication OK");
    isolation(desk, cx, &tabs, out).await?;
    println!("Focus, path draft, IME, hidden PTY, paste and scrollback isolation OK");
    transfers(desk, cx, &tabs, root, out).await?;
    println!("Parallel transfer, FIFO, cancellation, retry, conflicts and background close OK");
    reconnect(desk, cx, &tabs).await?;
    reconnect_busy(desk, cx, &tabs, root).await?;
    println!("Reconnect rejected stale PTY, directory, progress, close and retry callbacks");
    denied_cleanup(desk, cx, &tabs[3], root, out).await?;
    println!("Cleanup failure survived close and clear, repeat key ignored");
    desk.update_in(cx, |d, w, cx| d.quit(w, cx))?;
    ensure!(desk.read_with(cx, |d, _| d.confirmation.is_some())?);
    press(cx, "escape").await?;
    for _ in 0..3 {
        close_selected(desk, cx).await?;
    }
    ensure!(desk.read_with(cx, |d, _| d.in_profiles() && d.selected.is_none())?);
    baseline(desk, cx, start).await?;
    let mut samples = Vec::new();
    for i in 0..20 {
        if i == 0 {
            cx.update(|w, _| w.resize(size(px(760.), px(550.))))?;
            settle(cx).await;
        }
        let t = open(desk, cx, root, "开发机", false).await?;
        ready(&t, cx).await?;
        if i == 0 {
            capture(cx, out, "narrow-first-open.png").await?;
            super::targets::check_workspace(cx, false)?;
            ensure!(t.read_with(cx, |t, _| t.files.directory.is_some())?);
            click(cx, Target::Button("toggle-files")).await?;
            settle(cx).await;
            super::targets::check_workspace(cx, true)?;
            cx.update(|w, _| w.resize(size(px(1120.), px(700.))))?;
            settle(cx).await;
            super::targets::check_workspace(cx, true)?;
        }
        ensure!(t.read_with(cx, |t, _| t.id.0 == 6 + i
            && t.files.rows().next().is_none()
            && t.generation == 1)?);
        close_selected(desk, cx).await?;
        baseline(desk, cx, start).await?;
        samples.push(desk.read_with(cx, |d, _| d.runtime.metrics().num_alive_tasks())?);
    }
    // Leave two real transfers and two pending requests to the window close
    // coordinator. The test driver must not close them individually.
    let a = open(desk, cx, root, "开发机", false).await?;
    ready(&a, cx).await?;
    background_failure(desk, cx, &a, out).await?;
    let second = root.join("second");
    let b = open(desk, cx, &second, "归档节点", false).await?;
    ready(&b, cx).await?;
    start_pair(&a, cx, root, FILE).await?;
    start_pair(&b, cx, &second, FILE).await?;
    ensure!(a.read_with(cx, |t, _| t.files.outstanding() == 2)?);
    desk.update_in(cx, |d, _, cx| {
        d.profiles.collapsed.insert("运维".to_owned());
        d.profiles.search.update(cx, |f, cx| f.set("开发", cx));
        cx.notify();
    })?;
    Ok(format!(
        "Five tabs on two hosts, duplicates, keyboard/mouse switching, isolated focus and input, parallel FIFO, targeted cancellation/retry, guarded close, idle and busy reconnect without replay, rejected late events.\nTokio tasks before login: {start}, after 20 individual open/close cycles: {samples:?}"
    ))
}

async fn linux(desk: &Desk, cx: &mut Cx, root: &Path, out: &Path) -> Result<String> {
    let a = open(desk, cx, root, "开发机", true).await?;
    approve(&a, cx, root).await?;
    ready(&a, cx).await?;
    super::show_files(&a, cx).await?;
    shell(
        &a,
        cx,
        "export M4=alpha; cd /tmp; echo test=$M4",
        "test=alpha",
    )
    .await?;
    let b = open(desk, cx, root, "开发机", true).await?;
    ready(&b, cx).await?;
    super::show_files(&b, cx).await?;
    shell(&b, cx, "export M4=beta; echo test=$M4", "test=beta").await?;
    enter_path(cx, "/tmp").await?;
    directory(&b, cx, "/tmp").await?;
    let tabs = [a, b];
    for (n, t) in tabs.iter().enumerate() {
        select(desk, cx, n, TabId(n as u64 + 1)).await?;
        pick(t, cx, Some(root.join(format!("测试 {n}.bin"))), None).await?;
    }
    for (n, t) in tabs.iter().enumerate() {
        select(desk, cx, n, TabId(n as u64 + 1)).await?;
        drain(t, cx).await?;
        let file = format!("测试 {n}.bin");
        let path = if n == 0 { "/home/demo" } else { "/tmp" };
        directory(t, cx, path).await?;
        entry(t, cx, &file).await?;
        let expected = fs::read_to_string(root.join(format!("sha-{n}")))?;
        shell(
            t,
            cx,
            "echo state=$M4@$PWD",
            if n == 0 {
                "state=alpha@/tmp"
            } else {
                "state=beta@/home/demo"
            },
        )
        .await?;
        shell(t, cx, &format!("sha256sum '{path}/{file}'"), &expected).await?;
        t.update_in(cx, |t, _, cx| {
            t.transfer(root.join(format!("下载 {n}.bin")), Some(file))?;
            cx.notify();
            Ok::<_, anyhow::Error>(())
        })??;
    }
    for tab in &tabs {
        drain(tab, cx).await?;
        ensure!(tab.read_with(cx, |t, _| {
            t.files
                .rows()
                .filter(|r| r.stage == Stage::Done(Status::Success))
                .count()
                == 2
        })?);
    }
    capture(cx, out, "linux.png").await?;
    press(cx, QUEUE).await?;
    capture(cx, out, "linux-queue.png").await?;
    press(cx, "escape").await?;
    close_selected(desk, cx).await?;
    close_selected(desk, cx).await?;
    Ok("Linux OpenSSH: two logins to the same profile, isolated shell variables, working directories and SFTP directories, both round trips matched server SHA-256.".into())
}

async fn benchmark(desk: &Desk, cx: &mut Cx, root: &Path, out: &Path) -> Result<String> {
    let [a, b, _, _, foreground] = open_five(desk, cx, root).await?;
    let mut samples = String::from("phase\tindex\tmilliseconds\n");
    let mut summary = super::sample_echo(&foreground, &[&a, &b], cx, "idle", &mut samples).await?;
    select(desk, cx, 0, TabId(1)).await?;
    pick(&a, cx, Some(root.join(FILE)), None).await?;
    progress(&a, cx).await?;
    select(desk, cx, 1, TabId(2)).await?;
    pick(&b, cx, Some(root.join("second").join(FILE)), None).await?;
    progress(&b, cx).await?;
    select(desk, cx, 4, TabId(5)).await?;
    summary.push_str(
        &super::sample_echo(&foreground, &[&a, &b], cx, "two-uploads", &mut samples).await?,
    );
    drain(&a, cx).await?;
    drain(&b, cx).await?;
    report(&a, cx, Status::Success).await?;
    report(&b, cx, Status::Success).await?;
    for _ in 0..5 {
        close_selected(desk, cx).await?;
    }
    fs::write(out.join("tabs-latency.tsv"), samples)?;
    Ok(summary)
}

async fn lists(desk: &Desk, cx: &mut Cx, root: &Path, out: &Path) -> Result<String> {
    use super::targets::Frame;
    use std::{fmt::Write, time::Instant};
    let tabs = open_five(desk, cx, root).await?;
    let mut samples = String::from("phase\tindex\tmilliseconds\n");
    let mut summary = String::new();
    for phase in ["tabs", "queue"] {
        if phase == "queue" {
            // History fixtures are presentation-only. No extra SFTP requests,
            // retries or file creation are used to populate the queue.
            for tab in &tabs {
                tab.update_in(cx, |t, _, cx| {
                    t.files.fill_history(root);
                    cx.notify()
                })?;
            }
            press(cx, QUEUE).await?;
            capture(cx, out, "full-queue.png").await?;
            super::targets::check_queue(cx)?;
        }
        let mut times = Vec::new();
        for i in 0..100 {
            let index = i % 5;
            let name = if phase == "tabs" {
                NUMBERS[index]
            } else {
                "right"
            };
            let stroke = Keystroke::parse(name)?;
            if phase == "tabs" {
                // A tab switch reuses the last PTY frame. Reset only the
                // test timestamp, so painting unchanged content is observable.
                tabs[index].update_in(cx, |t, _, _| t.surface.painted = None)?;
            }
            let start = Instant::now();
            ensure!(cx.update(|w, cx| w.dispatch_keystroke(stroke, cx))?);
            let end = loop {
                if phase == "tabs" {
                    if let Some(paint) =
                        tabs[index].read_with(cx, |t, _| t.surface.painted.as_ref().map(|f| f.1))?
                        && paint >= start
                    {
                        selected(desk, cx, TabId((index + 1) as u64))?;
                        break paint;
                    }
                } else if let Some((filter, count, paint)) =
                    cx.update(|w, cx| Frame::current(w, cx).queue.get())?
                    && paint >= start
                    && filter == (index + 1) % 5
                {
                    ensure!(
                        count == [640, 0, 0, 160, 480][filter],
                        "queue filter {filter} painted {count} rows"
                    );
                    break paint;
                }
                ensure!(
                    start.elapsed() < Duration::from_secs(3),
                    "no {phase} frame on switch {i}"
                );
                cx.background_executor()
                    .timer(Duration::from_millis(2))
                    .await;
            };
            let elapsed = end.duration_since(start).as_secs_f64() * 1000.;
            times.push(elapsed);
            writeln!(samples, "{phase}\t{i}\t{elapsed:.3}")?;
        }
        times.sort_by(f64::total_cmp);
        writeln!(
            summary,
            "{phase}: n=100 P50 {:.3}, P95 {:.3}, max {:.3} ms",
            times[49], times[94], times[99]
        )?;
    }
    fs::write(out.join("navigation.tsv"), samples)?;
    // End and Home must expose the intended job even with 640 entries.
    press(cx, "end").await?;
    capture(cx, out, "full-queue-end.png").await?;
    super::targets::check_queue(cx)?;
    press(cx, "home").await?;
    press(cx, "shift-tab").await?;
    for key in ["right", "right", "right", "shift-tab", "left"] {
        press(cx, key).await?;
    }
    capture(cx, out, "clear-scope.png").await?;
    super::activate(cx).await?;
    ensure!(
        desk.read_with(cx, |d, cx| d.tabs.iter().all(|t| t
            .read(cx)
            .files
            .rows()
            .next()
            .is_none()))?,
        "filtered clear left completed jobs"
    );
    press(cx, "escape").await?;
    for _ in 0..5 {
        close_selected(desk, cx).await?;
    }
    Ok(summary)
}

/// Use Python only as a clock/RSS sampler. Open, select, echo, transfer,
/// disconnect, reconnect and close via the same application paths as M4.
async fn soak(desk: &Desk, cx: &mut Cx, root: &Path, out: &Path) -> Result<String> {
    use std::io::Write as _;
    let n = fs::read_to_string(root.join("rounds"))?.parse::<usize>()?;
    ensure!((1..=240).contains(&n));
    let count = |cx: &mut Cx| desk.read_with(cx, |d, _| d.runtime.metrics().num_alive_tasks());
    // On Win32 a hidden window has not received its first placement yet.
    cx.update(|w, _| w.resize(size(px(1120.), px(700.))))?;
    settle(cx).await;
    let viewport = cx.update(|w, _| w.viewport_size())?;
    ensure!(
        viewport.width >= px(900.) && viewport.height >= px(540.),
        "hidden viewport {viewport:?}"
    );
    let initial = count(cx)?;
    // The long test must not leave an interactive window on the desktop.
    // Hidden windows have no display link. Drive GPUI layout and paint
    // only during the scripted portion of each round.
    let pump = |cx: &Cx| {
        cx.spawn(async move |cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(40))
                    .await;
                if cx
                    .update(|w, cx| {
                        w.simulate_next_frame(cx);
                        w.draw(cx).clear(cx);
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
    };
    let startup = pump(cx);
    let tabs = open_five(desk, cx, root).await?;
    // The first scroll lazily allocates terminal history. Keep the normal
    // cold run and allow an explicit control with history already in use.
    if root.join("warm-history").is_file() {
        for (i, ui) in tabs.iter().enumerate().skip(1) {
            select(desk, cx, i, TabId(i as u64 + 1)).await?;
            shell(ui, cx, "m2-history", "row-179").await?;
            ensure!(ui.read_with(cx, |t, _| t.frame.as_ref().is_some_and(|f| f.history > 0))?);
        }
    }
    let mut state = fs::File::create(out.join("panes.tsv"))?;
    writeln!(
        state,
        "cycle\ttab\tlogin\tcolumns\trows\thistory\tfile_jobs"
    )?;
    drop(startup);
    for round in 0..=n {
        let permit = root.join(format!("go-{round}"));
        while !permit.is_file() {
            cx.background_executor().timer(Duration::from_secs(1)).await;
        }
        let _frames = pump(cx);
        let filename = format!("soak-{round}.bin");
        let uploader = &tabs[3];
        select(desk, cx, 3, TabId(4)).await?;
        uploader.update_in(cx, |t, _, cx| {
            t.transfer(root.join(&filename), None)?;
            cx.notify();
            Ok::<_, anyhow::Error>(())
        })??;
        progress(uploader, cx).await?;
        for (i, ui) in tabs.iter().enumerate() {
            select(desk, cx, i, TabId(i as u64 + 1)).await?;
            let tag = format!("cycle-{round}-tab-{i}-ok");
            shell(ui, cx, &format!("echo {tag}"), &format!("reply={tag}")).await?;
            for (j, other) in tabs.iter().enumerate() {
                if i != j {
                    ensure!(other.read_with(cx, |t, _| {
                        t.frame.as_ref().is_none_or(|f| !f.text().contains(&tag))
                    })?);
                }
            }
        }
        drain(uploader, cx).await?;
        report(uploader, cx, Status::Success).await?;
        let reconnecting = &tabs[0];
        select(desk, cx, 0, TabId(1)).await?;
        let generation = reconnecting.read_with(cx, |t, _| t.generation)?;
        text(cx, "drop-connection").await?;
        press(cx, "enter").await?;
        until(reconnecting, cx, "soak disconnect", |t| {
            t.phase == Phase::Closed
        })
        .await?;
        press(cx, RECONNECT).await?;
        until(reconnecting, cx, "soak reconnect", |t| {
            t.generation == generation + 1
        })
        .await?;
        ready(reconnecting, cx).await?;
        shell(reconnecting, cx, "echo reconnected", "reply=reconnected").await?;
        cx.background_executor().timer(Duration::from_secs(2)).await;
        for (i, ui) in tabs.iter().enumerate() {
            ui.read_with(cx, |t, _| -> Result<()> {
                ensure!(t.phase == Phase::Live && !t.files.busy());
                let frame = t.frame.as_ref().context("missing terminal frame")?;
                writeln!(
                    state,
                    "{round}\t{}\t{}\t{}\t{}\t{}\t{}",
                    i + 1,
                    t.generation,
                    frame.size.cols(),
                    frame.size.rows(),
                    frame.history,
                    t.files.rows().count()
                )?;
                Ok(())
            })??;
        }
        fs::write(root.join("tasks-tmp"), count(cx)?.to_string())?;
        fs::rename(root.join("tasks-tmp"), root.join(format!("idle-{round}")))?;
    }
    let _frames = pump(cx);
    while !root.join("close-all").is_file() {
        cx.background_executor()
            .timer(Duration::from_millis(100))
            .await;
    }
    for _ in 0..5 {
        close_selected(desk, cx).await?;
    }
    baseline(desk, cx, initial).await?;
    let end = count(cx)?;
    Ok(format!(
        "Sessions:5 -> 0, Tokio tasks before/after: {initial}/{end}"
    ))
}
