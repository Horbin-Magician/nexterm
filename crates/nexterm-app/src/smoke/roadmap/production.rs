//! Use separate editors for two identical names on two fixture servers.
use super::super::{Ui, until_root};
use super::*;
use crate::workspace::Workspace;
use nexterm_session::profile::ProfileId;
use targets::{
    Target::{Button, Field, ProfileId as Item, Recipient},
    check_button, click,
};

const MAC: bool = cfg!(target_os = "macos");
const PROFILES: &str = if MAC { "cmd-t" } else { "ctrl-shift-t" };

async fn connect(ui: &Desk, cx: &mut Cx, id: ProfileId) -> Result<Ui> {
    click(cx, Item(id)).await?;
    click(cx, Button("connect")).await?;
    let tab = active(ui, cx)?;
    until(&tab, cx, "saved profile", |t| {
        t.phase == Phase::Live
            && !t.production
            && t.target.profile.id == id
            && t.files.directory.is_some()
            && t.frame.is_some()
    })
    .await?;
    Ok(tab)
}

async fn set_mark(ui: &Desk, cx: &mut Cx, id: ProfileId, marked: bool) -> Result<()> {
    click(cx, Item(id)).await?;
    press(cx, if MAC { "cmd-shift-o" } else { "ctrl-shift-o" }).await?;
    click(cx, Button("production-profile")).await?;
    click(cx, Button("organize-save")).await?;
    until_root(ui, cx, "saved production setting", |d| {
        !d.profiles.busy && d.profiles.book.details(id).production == marked
    })
    .await
}

pub(in crate::smoke) async fn run(ui: &Desk, cx: &mut Cx, root: &Path, out: &Path) -> Result<()> {
    until_root(ui, cx, "profile load", |d| !d.profiles.busy).await?;
    let left = ProfileId::from_u128(7);
    let right = ProfileId::from_u128(9);
    let a = connect(ui, cx, left).await?;
    press(cx, PROFILES).await?;
    let b = connect(ui, cx, right).await?;
    let aid = a.read_with(cx, |t, _| t.id)?;
    let bid = b.read_with(cx, |t, _| t.id)?;

    press(cx, if MAC { "cmd-shift-n" } else { "ctrl-shift-n" }).await?;
    settle(cx).await;
    let (editor, mut other) = cx.update(|w, cx| {
        let h = cx
            .windows()
            .into_iter()
            .find(|h| *h != w.window_handle())
            .and_then(|h| h.downcast::<Workspace>())
            .ok_or_else(|| anyhow::anyhow!("no second workspace"))?;
        h.update(cx, |_, w, cx| (cx.entity().downgrade(), w.to_async(cx)))
    })??;
    until_root(&editor, &mut other, "second editor", |d| !d.profiles.busy).await?;

    press(cx, if MAC { "cmd-shift-p" } else { "ctrl-shift-p" }).await?;
    text(cx, "广播目标").await?;
    press(cx, "enter").await?;
    for id in [aid, bid] {
        click(cx, Recipient(id)).await?;
    }
    click(cx, Button("set-recipients")).await?;
    text(cx, "echo m9-all").await?;
    click(cx, Button("preview-broadcast")).await?;
    settle(cx).await;
    check_button(cx, "submit-command")?;
    ensure!(ui.read_with(cx, |d, _| d.palette_status().1)?);

    set_mark(&editor, &mut other, left, true).await?;
    until(&a, cx, "warning in first window", |t| t.production).await?;
    until_root(ui, cx, "broadcast disarmed", |d| !d.palette_status().1).await?;
    ensure!(b.read_with(cx, |t, _| !t.production)?);
    ensure!(ui.read_with(cx, |d, cx| d.palette_text(cx).as_deref()
        == Some("echo m9-all"))?);
    capture(cx, out, "stopped.png").await?;
    press(cx, "escape").await?;
    press(cx, "escape").await?;

    // The new warning also invalidates an SSH exec review while preserving
    // the text and the selected IDs for an explicit second review.
    press(cx, if MAC { "cmd-shift-y" } else { "ctrl-shift-y" }).await?;
    click(cx, Button("ops-batch")).await?;
    click(
        cx,
        Field {
            index: 3,
            focused: false,
        },
    )
    .await?;
    text(cx, "fixture batch").await?;
    click(cx, Recipient(bid)).await?;
    click(cx, Button("batch-preview")).await?;
    settle(cx).await;
    check_button(cx, "batch-run")?;
    set_mark(&editor, &mut other, right, true).await?;
    until(&b, cx, "second host warning", |t| t.production).await?;
    until_root(ui, cx, "batch invalidated", |d| d.tool_status().1.is_some()).await?;
    capture(cx, out, "recheck.png").await?;
    click(cx, Button("batch-preview")).await?;
    click(cx, Button("batch-run")).await?;
    settle(cx).await;
    check_button(cx, "batch-production-run")?;
    capture(cx, out, "production.png").await?;
    press(cx, "escape").await?;
    press(cx, "escape").await?;
    press(cx, "escape").await?;

    press(cx, PROFILES).await?;
    click(cx, Item(left)).await?;
    let name = ui.read_with(cx, |d, _| d.profiles.editor.name.clone())?;
    targets::click_field(cx, name.clone()).await?;
    press(cx, if MAC { "cmd-a" } else { "ctrl-a" }).await?;
    text(cx, "unsaved-name").await?;
    set_mark(&editor, &mut other, left, false).await?;
    settle(cx).await;
    ensure!(a.read_with(cx, |t, _| t.production
        && t.id == aid
        && t.phase == Phase::Live)?);
    ensure!(b.read_with(cx, |t, _| t.production
        && t.id == bid
        && t.phase == Phase::Live)?);
    ensure!(name.read_with(cx, |v, _| v.text() == "unsaved-name"));
    let saved = fs::read(root.join("profiles.toml"))?;
    click(cx, Button("save-profile")).await?;
    until_root(ui, cx, "stale editor refused", |d| {
        !d.profiles.busy && d.profiles.error.is_some()
    })
    .await?;
    ensure!(name.read_with(cx, |v, _| v.text() == "unsaved-name"));
    ensure!(fs::read(root.join("profiles.toml"))? == saved);
    capture(cx, out, "conflict.png").await?;
    fs::write(
        root.join("m6-production.passed"),
        "M6 two windows, same names, production warnings, broadcast and batch disarmed, draft and login preserved, stale save refused",
    )?;
    Ok(())
}
