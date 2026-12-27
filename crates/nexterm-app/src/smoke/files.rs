//! Native GPUI clicks/keys use normal production handlers. The picker returns
//! a path in the disposable fixture instead of opening a modal OS dialog.
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result, ensure};
use gpui::*;
use nexterm_session::{Collision, Operation};

use super::{
    Cx, Ui, capture, press, settle,
    targets::{self, Target, click},
    terminal, text, until,
};
use crate::{
    files::{Status, Tool},
    tab::Phase,
};

const FILE: &str = "部署 包.bin";
const FOLDER: &str = "/docs/项目 资料";
const ADDRESS: &str = if cfg!(target_os = "macos") {
    "cmd-shift-l"
} else {
    "ctrl-shift-l"
};
const ALL: &str = if cfg!(target_os = "macos") {
    "cmd-a"
} else {
    "ctrl-a"
};

pub(super) async fn run(
    mode: &str,
    ui: &super::Desk,
    cx: &mut Cx,
    root: &Path,
    out: &Path,
) -> Result<()> {
    super::run(ui, cx, root, out, true, false).await?;
    let ui = &super::active(ui, cx)?;
    ready(ui, cx).await?;
    if mode == "--file-check" {
        super::show_files(ui, cx).await?;
    }
    let result = match mode {
        "--file-demo" => Ok("interactive".to_owned()),
        "--file-linux" => linux(ui, cx, root, out).await,
        "--file-large" => large(ui, cx, root, out).await,
        _ => local(ui, cx, root, out).await,
    };
    if result.is_err() {
        let _ = capture(cx, out, "failed.png").await;
        let _ = ui.read_with(cx, |app, _| {
            eprintln!(
                "File panel: path={:?}, error={:?}, report={:?}",
                app.files.directory.as_ref().map(|d| &d.path),
                app.files.error,
                app.files.report
            );
        });
    }
    fs::write(root.join("m3.passed"), result?)?;
    Ok(())
}

async fn ready(ui: &Ui, cx: &mut Cx) -> Result<()> {
    until(ui, cx, "live shell and SFTP", |app| {
        app.phase == Phase::Live
            && app.files.directory.is_some()
            && app
                .surface
                .painted
                .as_ref()
                .is_some_and(|(f, _)| f.text().contains("demo@"))
    })
    .await?;
    settle(cx).await;
    Ok(())
}

pub(super) async fn directory(ui: &Ui, cx: &mut Cx, path: &str) -> Result<()> {
    until(ui, cx, path, |app| {
        app.files.directory.as_ref().is_some_and(|d| d.path == path)
    })
    .await
}

pub(super) async fn report(ui: &Ui, cx: &mut Cx, status: Status) -> Result<()> {
    until(ui, cx, &format!("transfer status {status:?}"), |app| {
        !app.files.transferring()
            && app
                .files
                .report
                .as_ref()
                .is_some_and(|r| r.status == status)
    })
    .await
}

pub(super) async fn progress(ui: &Ui, cx: &mut Cx) -> Result<()> {
    until(ui, cx, "mid-transfer progress", |app| {
        app.files
            .progress()
            .is_some_and(|(n, total)| n > 0 && n < total)
    })
    .await
}

pub(super) async fn entry(ui: &Ui, cx: &mut Cx, name: &str) -> Result<()> {
    until(ui, cx, name, |app| {
        app.files
            .directory
            .as_ref()
            .is_some_and(|d| d.entries.iter().any(|e| e.name == name))
    })
    .await
}

fn file_target(ui: &Ui, cx: &mut Cx, name: &str) -> Result<Target> {
    ui.read_with(cx, |tab, _| {
        let dir = tab.files.directory.as_ref()?;
        let index = dir.entries.iter().position(|entry| entry.name == name)?;
        Some(Target::Entry(tab.id, dir.id, index))
    })?
    .context("missing file in the current listing")
}

async fn open_folder(ui: &Ui, cx: &mut Cx, name: &str) -> Result<()> {
    let target = file_target(ui, cx, name)?;
    click(cx, target).await
}

pub(super) async fn pick(
    ui: &Ui,
    cx: &mut Cx,
    local: Option<PathBuf>,
    down: Option<&str>,
) -> Result<()> {
    let target = if let Some(name) = down {
        entry(ui, cx, name).await?;
        file_target(ui, cx, name)?
    } else {
        Target::Button("upload")
    };
    ui.update_in(cx, |app, _, _| {
        app.files.test_picker = Some(local.map(|p| vec![p]))
    })?;
    click(cx, target).await?;
    until(ui, cx, "picker returned", |app| {
        app.files.test_picker.is_none()
    })
    .await?;
    settle(cx).await;
    Ok(())
}

pub(super) async fn enter_path(cx: &mut Cx, path: &str) -> Result<()> {
    press(cx, ADDRESS).await?;
    text(cx, path).await?;
    press(cx, "enter").await
}

pub(super) async fn shell(ui: &Ui, cx: &mut Cx, command: &str, expected: &str) -> Result<()> {
    text(cx, command).await?;
    press(cx, "enter").await?;
    until(ui, cx, "PTY echo", |app| {
        app.frame
            .as_ref()
            .is_some_and(|f| f.text().contains(expected))
    })
    .await
}

async fn copy_path(ui: &Ui, cx: &mut Cx, target: Target, expected: &str) -> Result<()> {
    ui.update_in(cx, |t, _, _| t.surface.test_clipboard = Some(String::new()))?;
    click(cx, target).await?;
    ensure!(ui.read_with(cx, |t, _| t.files.in_dialog())?);
    press(cx, "tab").await?;
    super::activate(cx).await?;
    ensure!(
        ui.read_with(cx, |t, _| !t.files.in_dialog()
            && t.surface.test_clipboard.as_deref() == Some(expected))?,
        "wrong path copied from file details"
    );
    Ok(())
}

async fn navigation(ui: &Ui, cx: &mut Cx, out: &Path) -> Result<()> {
    directory(ui, cx, "/").await?;
    pick(ui, cx, None, None).await?;
    ensure!(ui.read_with(cx, |app, _| !app.files.transferring()
        && app.files.report.is_none())?);
    for key in ["menu", "up", "enter"] {
        press(cx, key).await?;
    }
    ensure!(
        ui.read_with(cx, |t, _| t.files.tool_focused(Tool::Endpoint))?,
        "Menu did not focus tools"
    );
    press(cx, "right").await?;
    super::activate(cx).await?;
    ensure!(ui.read_with(cx, |t, _| t.files.hidden)?);
    super::activate(cx).await?;
    press(cx, "tab").await?;
    ensure!(ui.read_with(cx, |t, _| t.files.tool_focused(Tool::Upload))?);
    // The picker fixture cancels without touching the host or local disk.
    ui.update_in(cx, |t, _, _| t.files.test_picker = Some(None))?;
    super::activate(cx).await?;
    until(ui, cx, "keyboard picker", |t| t.files.test_picker.is_none()).await?;
    settle(cx).await;
    press(cx, "tab").await?;
    capture(cx, out, "file-focus.png").await?;
    ensure!(ui.read_with(cx, |t, _| t.files.tool_focused(Tool::Entry(0)))?);
    ui.update_in(cx, |t, _, _| t.surface.test_clipboard = Some(String::new()))?;
    press(cx, "right").await?;
    press(cx, "tab").await?;
    super::activate(cx).await?;
    ensure!(ui.read_with(cx, |t, _| t.surface.test_clipboard.as_deref()
        == Some("/docs")
        && t.files.tool_focused(Tool::Entry(0)))?);
    press(cx, "enter").await?;
    directory(ui, cx, "/docs").await?;
    press(cx, "escape").await?;
    ensure!(ui.read_with(cx, |t, _| !t.files.navigating())?);
    enter_path(cx, "项目 资料").await?;
    directory(ui, cx, FOLDER).await?;
    click(cx, Target::Navigation("back")).await?;
    directory(ui, cx, "/docs").await?;
    click(cx, Target::Navigation("arrow")).await?;
    directory(ui, cx, FOLDER).await?;
    click(cx, Target::Navigation("parent")).await?;
    directory(ui, cx, "/docs").await?;
    click(cx, Target::Navigation("home")).await?;
    directory(ui, cx, "/").await?;
    enter_path(cx, "~/docs/项目 资料").await?;
    directory(ui, cx, FOLDER).await?;
    click(cx, Target::Crumb(1)).await?; // docs breadcrumb
    directory(ui, cx, "/docs").await?;
    press(cx, ADDRESS).await?;
    text(cx, "/never-submit").await?;
    press(cx, "escape").await?;
    shell(ui, cx, "echo 输入隔离", "reply=输入隔离").await?;
    ensure!(ui.read_with(cx, |app, _| {
        app.frame
            .as_ref()
            .is_some_and(|f| !f.text().contains("never-submit"))
    })?);
    enter_path(cx, "/private").await?;
    until(ui, cx, "denied navigation", |app| app.files.error.is_some()).await?;
    directory(ui, cx, "/docs").await?;
    capture(cx, out, "denied.png").await?;
    targets::center(cx, Target::Error("directory"))?;
    copy_path(ui, cx, Target::Button("directory-details"), "/private").await?;
    copy_path(ui, cx, Target::Button("current-directory"), "/docs").await?;
    ui.update_in(cx, |app, _, cx| {
        app.list_directory("/logs".to_owned());
        cx.notify();
    })?;
    settle(cx).await;
    ui.update_in(cx, |app, _, cx| {
        app.list_directory("/private".to_owned());
        app.list_directory(FOLDER.to_owned());
        cx.notify();
    })?;
    directory(ui, cx, FOLDER).await?;
    settle(cx).await;
    ensure!(ui.read_with(cx, |app, _| app.files.error.is_none())?);
    let current = ui.read_with(cx, |app, _| app.files.directory.as_ref().unwrap().id)?;
    click(cx, Target::Navigation("refresh")).await?;
    until(ui, cx, "refresh without moving", |app| {
        app.files
            .directory
            .as_ref()
            .is_some_and(|d| d.id != current && d.path == FOLDER)
    })
    .await?;
    capture(cx, out, "browser.png").await?;
    open_folder(ui, cx, "历史版本").await?;
    directory(ui, cx, "/docs/项目 资料/历史版本").await?;
    settle(cx).await;
    for key in ["menu", "up", "enter", "tab", "tab", "end"] {
        press(cx, key).await?;
    }
    capture(cx, out, "file-last.png").await?;
    let last = file_target(ui, cx, "build-159.json")?;
    targets::center(cx, last)?;
    ensure!(ui.read_with(cx, |t, _| t.files.tool_focused(Tool::Entry(159)))?);
    press(cx, "home").await?;
    press(cx, "escape").await?;
    settle(cx).await;
    let first = file_target(ui, cx, "build-000.json")?;
    let at = targets::center(cx, first)?;
    terminal::wheel(cx, at, -28., Modifiers::default())?;
    until(ui, cx, "scroll a long listing", |app| {
        app.files.scroll_y() < px(-80.)
    })
    .await?;
    let (offset, previous_id) = ui.read_with(cx, |app, _| {
        (
            app.files.scroll_y(),
            app.files.directory.as_ref().unwrap().id,
        )
    })?;
    click(cx, Target::Navigation("refresh")).await?;
    until(ui, cx, "refresh preserves scroll", |app| {
        app.files.scroll_y() == offset
            && app
                .files
                .directory
                .as_ref()
                .is_some_and(|d| d.id != previous_id)
    })
    .await?;
    click(cx, Target::Navigation("back")).await?;
    directory(ui, cx, FOLDER).await?;
    ensure!(ui.read_with(cx, |app, _| app.files.scroll_y() == px(0.))?);
    click(cx, Target::Navigation("arrow")).await?;
    until(ui, cx, "forward restores scroll", |app| {
        app.files.scroll_y() == offset
    })
    .await?;
    click(cx, Target::Navigation("back")).await?;
    directory(ui, cx, FOLDER).await
}

async fn local(ui: &Ui, cx: &mut Cx, root: &Path, out: &Path) -> Result<String> {
    navigation(ui, cx, out).await?;
    let folder = root.join("remote/docs/项目 资料");
    // Navigate and use the PTY while streaming. Retry must use the old path.
    pick(ui, cx, Some(root.join(FILE)), None).await?;
    progress(ui, cx).await?;
    shell(
        ui,
        cx,
        "echo 文件上传中，终端可用",
        "reply=文件上传中，终端可用",
    )
    .await?;
    capture(cx, out, "upload.png").await?;
    click(cx, Target::Navigation("home")).await?;
    directory(ui, cx, "/").await?;
    progress(ui, cx).await?;
    click(cx, Target::Button("cancel-file")).await?;
    report(ui, cx, Status::Cancelled).await?;
    ensure!(!folder.join(FILE).exists());
    capture(cx, out, "cancelled.png").await?;
    click(cx, Target::Button("retry-file")).await?;
    progress(ui, cx).await?;
    ui.update_in(cx, |app, w, cx| app.toggle_files(w, cx))?;
    ensure!(ui.read_with(cx, |app, _| app.files.badge().is_some())?);
    ui.update_in(cx, |app, w, cx| app.toggle_files(w, cx))?;
    report(ui, cx, Status::Success).await?;
    directory(ui, cx, "/").await?;
    click(cx, Target::Button("locate-file")).await?; // 查看目录
    directory(ui, cx, FOLDER).await?;
    entry(ui, cx, FILE).await?;
    pick(ui, cx, Some(root.join("download.bin")), Some(FILE)).await?;
    progress(ui, cx).await?;
    settle(cx).await;
    capture(cx, out, "download.png").await?;
    click(cx, Target::Button("cancel-file")).await?;
    report(ui, cx, Status::Cancelled).await?;
    ensure!(!root.join("download.bin").exists());
    click(cx, Target::Button("retry-file")).await?;
    progress(ui, cx).await?;
    report(ui, cx, Status::Success).await?;

    // Exercise all three collision choices and the actual inline field.
    pick(ui, cx, Some(root.join("同名.txt")), None).await?;
    report(ui, cx, Status::Conflict).await?;
    capture(cx, out, "conflict.png").await?;
    click(cx, Target::Button("skip-file")).await?;
    report(ui, cx, Status::Skipped).await?;
    pick(ui, cx, Some(root.join("同名.txt")), None).await?;
    report(ui, cx, Status::Conflict).await?;
    click(cx, Target::Button("keep-both")).await?;
    report(ui, cx, Status::Success).await?;
    entry(ui, cx, "同名 (1).txt").await?;
    pick(ui, cx, Some(root.join("同名.txt")), Some("同名.txt")).await?;
    report(ui, cx, Status::Conflict).await?;
    click(cx, Target::Button("rename-file")).await?;
    ensure!(
        ui.update_in(cx, |t, w, cx| t
            .files
            .editor_focus(cx)
            .is_some_and(|h| h.is_focused(w)))?,
        "rename field did not receive focus"
    );
    text(cx, "../never-submit.txt").await?;
    press(cx, "enter").await?;
    report(ui, cx, Status::Conflict).await?;
    press(cx, ALL).await?;
    text(cx, "下载 副本.txt").await?;
    press(cx, "enter").await?;
    report(ui, cx, Status::Success).await?;
    ensure!(root.join("下载 副本.txt").is_file());
    let full = root.join("disk-full");
    fs::write(&full, [])?;
    pick(ui, cx, Some(root.join("sample.bin")), None).await?;
    report(ui, cx, Status::Failed).await?;
    ensure!(!folder.join("sample.bin").exists());
    capture(cx, out, "disk-full.png").await?;
    fs::remove_file(full)?;
    click(cx, Target::Button("retry-file")).await?;
    report(ui, cx, Status::Success).await?;
    entry(ui, cx, "sample.bin").await?;
    pick(ui, cx, Some(root.join("新说明.txt")), None).await?;
    report(ui, cx, Status::Success).await?;
    entry(ui, cx, "新说明.txt").await?;
    pick(ui, cx, Some(root.join("空 文件.dat")), None).await?;
    report(ui, cx, Status::Success).await?;
    entry(ui, cx, "空 文件.dat").await?;
    // The refreshed list now extends below the viewport. Select by name.
    ui.update_in(cx, |app, _, cx| {
        let result = app.transfer(root.join("empty.dat"), Some("空 文件.dat".into()));
        cx.notify();
        result
    })??;
    report(ui, cx, Status::Success).await?;
    ensure!(ui.read_with(cx, |app, _| {
        app.files.report.as_ref().is_some_and(|r| r.bytes == 0)
    })?);
    terminal::resize(ui, cx, 760., 550.).await?;
    pick(ui, cx, Some(root.join("同名.txt")), None).await?;
    report(ui, cx, Status::Conflict).await?;
    click(cx, Target::Button("rename-file")).await?;
    text(cx, "归档 01.txt").await?;
    click(cx, Target::Button("toggle-files")).await?;
    click(cx, Target::Button("toggle-files")).await?;
    capture(cx, out, "rename-small.png").await?;
    press(cx, "enter").await?;
    report(ui, cx, Status::Success).await?;
    entry(ui, cx, "归档 01.txt").await?;
    ensure!(fs::read(folder.join("归档 01.txt"))? == b"local copy");
    terminal::resize(ui, cx, 1120., 700.).await?;
    click(cx, Target::Navigation("home")).await?;
    directory(ui, cx, "/").await?;

    // A disconnect in the data phase is retryable only after orphan review.
    let mut orphans = vec![];
    for before_rename in [false, true] {
        let (source, expected) = if before_rename {
            fs::write(root.join("pending.txt"), b"pending")?;
            fs::write(root.join("drop-before-rename"), [])?;
            ("pending.txt", Status::Review)
        } else {
            fs::copy(root.join(FILE), root.join("interrupted.bin"))?;
            ("interrupted.bin", Status::Failed)
        };
        pick(ui, cx, Some(root.join(source)), None).await?;
        if !before_rename {
            progress(ui, cx).await?;
            text(cx, "drop-connection").await?;
            press(cx, "enter").await?;
        }
        until(ui, cx, "connection lost", |app| app.phase == Phase::Closed).await?;
        report(ui, cx, expected).await?;
        ensure!(!root.join("remote").join(source).exists());
        if before_rename {
            fs::remove_file(root.join("drop-before-rename"))?;
        }
        ui.update_in(cx, |app, w, cx| app.reconnect(w, cx))?;
        ready(ui, cx).await?;
        report(ui, cx, expected).await?;
        let orphan = ui
            .read_with(cx, |app, _| {
                app.files.report.as_ref().and_then(|r| r.cleanup.clone())
            })?
            .context("missing orphan path")?;
        ensure!(orphan.starts_with("/.nexterm-") && orphan.ends_with(".part"));
        orphans.push(orphan);
        ui.update_in(cx, |app, _, _| app.retry_file(Collision::Ask))?;
        ensure!(ui.read_with(cx, |app, _| !app.files.transferring())?);
        click(cx, Target::Button("skip-file")).await?;
        until(ui, cx, "review before retry", |app| {
            app.files.report.as_ref().is_some_and(|r| r.can_retry())
        })
        .await?;
        click(cx, Target::Button("retry-file")).await?;
        report(ui, cx, Status::Success).await?;
        entry(ui, cx, source).await?;
    }
    fs::write(root.join("reported-orphans"), orphans.join("\n"))?;

    // Drop the SSH transport after the server has actually done the rename.
    fs::write(root.join("commit.txt"), b"commit")?;
    fs::write(root.join("drop-after-rename"), [])?;
    pick(ui, cx, Some(root.join("commit.txt")), None).await?;
    until(ui, cx, "transport loss", |app| app.phase == Phase::Closed).await?;
    report(ui, cx, Status::Review).await?;
    ui.update_in(cx, |app, _, _| {
        app.surface.test_clipboard = Some(String::new())
    })?;
    click(cx, Target::Button("file-details")).await?;
    capture(cx, out, "offline-paths.png").await?;
    press(cx, "tab").await?;
    super::activate(cx).await?;
    ensure!(
        ui.read_with(cx, |t, _| t.phase == Phase::Closed
            && !t.files.in_dialog()
            && t.surface
                .test_clipboard
                .as_deref()
                .is_some_and(|value| value.lines().nth(1) == Some("/commit.txt")))?,
        "offline transfer destination was not copied"
    );
    copy_path(ui, cx, Target::Button("current-directory"), "/").await?;
    let offline = file_target(ui, cx, "docs")?;
    copy_path(ui, cx, offline, "/docs").await?;
    ensure!(ui.read_with(cx, |t, _| t.phase == Phase::Closed
        && t.files.needs_decision())?);
    ui.update_in(cx, |app, w, cx| app.reconnect(w, cx))?;
    ready(ui, cx).await?;
    report(ui, cx, Status::Review).await?;
    entry(ui, cx, "commit.txt").await?;
    ui.update_in(cx, |app, _, _| app.retry_file(Collision::Ask))?;
    ensure!(
        ui.read_with(cx, |app, _| !app.files.transferring())?,
        "unsafe blind retry"
    );
    capture(cx, out, "review.png").await?;
    // Review blocks new transfers. Tab must skip Upload, but both copy
    // actions stay reachable, even when the panel has to scroll.
    for key in ["menu", "up", "enter", "tab"] {
        press(cx, key).await?;
    }
    ensure!(ui.read_with(cx, |t, _| !t.files.tool_focused(Tool::Upload))?);
    for key in ["shift-tab", "shift-tab", "right"] {
        press(cx, key).await?;
    }
    ensure!(ui.read_with(cx, |t, _| t.files.tool_focused(Tool::CopyDestination))?);
    super::activate(cx).await?;
    ensure!(ui.read_with(cx, |t, _| t.surface.test_clipboard.as_deref()
        == Some("/commit.txt"))?);
    press(cx, "right").await?;
    ensure!(ui.read_with(cx, |t, _| t.files.tool_focused(Tool::CopyCleanup))?);
    super::activate(cx).await?;
    ensure!(ui.read_with(cx, |t, _| {
        t.files
            .report
            .as_ref()
            .is_some_and(|r| r.cleanup.is_some() && r.cleanup == t.surface.test_clipboard)
    })?);
    for _ in 0..3 {
        press(cx, "tab").await?;
    }
    ensure!(ui.read_with(cx, |t, _| t.files.tool_focused(Tool::Entry(0)))?);
    press(cx, "enter").await?;
    directory(ui, cx, "/docs").await?;
    press(cx, "escape").await?;
    ensure!(ui.read_with(cx, |t, _| !t.files.navigating())?);
    click(cx, Target::Button("skip-file")).await?;
    press(cx, "tab").await?;
    press(cx, "enter").await?;
    ensure!(
        ui.read_with(cx, |t, _| t.files.in_dialog() && t.files.needs_decision())?,
        "abandoned an unobserved commit without separate approval"
    );
    capture(cx, out, "abandon.png").await?;
    press(cx, "escape").await?;
    report(ui, cx, Status::Review).await?;
    click(cx, Target::Button("locate-file")).await?;
    directory(ui, cx, "/").await?;
    entry(ui, cx, "commit.txt").await?;
    click(cx, Target::Button("skip-file")).await?;
    until(ui, cx, "review dismissed", |app| app.files.report.is_none()).await?;
    shell(ui, cx, "echo 已核对", "reply=已核对").await?;
    Ok("Navigation, cancelled picker, concurrent PTY, upload/download progress, cancel + retry, skip/keep both/rename, disk full, empty file, lost RENAME acknowledgement, explicit reconnect and review".into())
}

async fn linux(ui: &Ui, cx: &mut Cx, root: &Path, out: &Path) -> Result<String> {
    directory(ui, cx, "/home/demo").await?;
    click(cx, Target::Navigation("parent")).await?;
    directory(ui, cx, "/home").await?;
    click(cx, Target::Navigation("home")).await?;
    directory(ui, cx, "/home/demo").await?;
    pick(ui, cx, Some(root.join(FILE)), None).await?;
    report(ui, cx, Status::Success).await?;
    entry(ui, cx, FILE).await?;
    shell(ui, cx, "ls -l", FILE).await?;
    let expected = fs::read_to_string(root.join("payload-sha256"))?;
    shell(ui, cx, "sha256sum '部署 包.bin'", &expected).await?;
    capture(cx, out, "openssh.png").await?;
    pick(ui, cx, Some(root.join("download.bin")), Some(FILE)).await?;
    report(ui, cx, Status::Success).await?;
    pick(ui, cx, Some(root.join(FILE)), None).await?;
    report(ui, cx, Status::Conflict).await?;
    click(cx, Target::Button("keep-both")).await?;
    report(ui, cx, Status::Success).await?;
    entry(ui, cx, "部署 包 (1).bin").await?;
    pick(ui, cx, Some(root.join("空 文件.dat")), None).await?;
    report(ui, cx, Status::Success).await?;
    entry(ui, cx, "空 文件.dat").await?;
    pick(ui, cx, Some(root.join("empty.dat")), Some("空 文件.dat")).await?;
    report(ui, cx, Status::Success).await?;
    pick(ui, cx, Some(root.join("notes.txt")), Some("notes.txt")).await?;
    report(ui, cx, Status::Success).await?;
    shell(ui, cx, "ls -la", "部署 包 (1).bin").await?;
    ensure!(ui.read_with(cx, |app, _| {
        app.frame
            .as_ref()
            .is_some_and(|f| !f.text().contains(".nexterm-"))
    })?);
    Ok("OpenSSH internal-sftp: parent/home, Chinese and space names, upload, download, numbered copy, empty file, original untouched, one login".into())
}

async fn large(ui: &Ui, cx: &mut Cx, root: &Path, out: &Path) -> Result<String> {
    let name = "大文件.bin";
    let expected = fs::metadata(root.join(name))?.len();
    ensure!(expected == 1 << 30 || expected == 10 << 30);
    let mut summary = format!(
        "Loopback SFTP, {} GiB round trip, one SSH connection.\n",
        expected >> 30
    );
    let mut raw = String::from("phase\tindex\tmilliseconds\n");
    summary.push_str(&super::sample_echo(ui, &[ui], cx, "idle", &mut raw).await?);
    for download in [false, true] {
        let start = Instant::now();
        if download {
            pick(ui, cx, Some(root.join("download.bin")), Some(name)).await?;
        } else {
            pick(ui, cx, Some(root.join(name)), None).await?;
        }
        progress(ui, cx).await?;
        let phase = if download { "download" } else { "upload" };
        summary.push_str(&super::sample_echo(ui, &[ui], cx, phase, &mut raw).await?);
        fs::write(out.join("latency.tsv"), &raw)?;
        let mut previous = 0;
        let mut count = 0;
        let mut next = 64;
        loop {
            let (running, progress) = ui.read_with(cx, |app, _| {
                (app.files.transferring(), app.files.progress())
            })?;
            if !running {
                break;
            }
            if let Some((n, total)) = progress {
                ensure!(
                    n >= previous && n <= total && total == expected,
                    "invalid byte count"
                );
                if n != previous {
                    previous = n;
                    count += 1;
                }
                if (n >> 20) >= next {
                    eprintln!(
                        "{} {next} MiB in {:.1}s",
                        if download { "Download" } else { "Upload" },
                        start.elapsed().as_secs_f64()
                    );
                    next += 64;
                }
            }
            cx.background_executor()
                .timer(Duration::from_millis(80))
                .await;
        }
        let bytes = ui.read_with(cx, |app, _| {
            app.files
                .report
                .as_ref()
                .filter(|r| {
                    r.status == Status::Success
                        && matches!(r.operation, Operation::Download { .. }) == download
                })
                .map(|r| r.bytes)
        })?;
        ensure!(bytes == Some(expected) && count > 1, "incomplete transfer");
        summary.push_str(&format!(
            "{} in {:.2} s, {} distinct progress observations\n",
            if download { "Download" } else { "Upload" },
            start.elapsed().as_secs_f64(),
            count
        ));
    }
    Ok(summary)
}
