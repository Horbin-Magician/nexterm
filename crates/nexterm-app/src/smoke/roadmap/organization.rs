use super::super::{terminal::drag_with, until_root};
use super::*;
use crate::profiles::Recent;
use nexterm_session::{profile::ProfileId, settings::Store};
use targets::{
    Target::{Button, GroupLevel, ProfileId as Item},
    center, click,
};

const MAC: bool = cfg!(target_os = "macos");
const ORGANIZE: &str = if MAC { "cmd-shift-o" } else { "ctrl-shift-o" };
const PREFS: &str = if MAC { "cmd-," } else { "ctrl-," };
const GROUP: &str = "运维/华东/上海";

async fn select(ui: &Desk, cx: &mut Cx, ids: &[ProfileId]) -> Result<()> {
    for (idx, id) in ids.iter().enumerate() {
        settle(cx).await;
        let at = center(cx, Item(*id))?;
        drag_with(
            cx,
            at,
            at,
            1,
            gpui::Modifiers {
                control: !MAC,
                platform: MAC,
                ..Default::default()
            },
        )?;
        ensure!(
            ui.read_with(cx, |d, _| d.profiles.selected.len() == idx + 1
                && d.profiles.selected.contains(id))?,
            "failed multi-select"
        );
    }
    press(cx, ORGANIZE).await
}

async fn load_recent(root: &Path, cx: &mut Cx, ids: &[ProfileId]) -> Result<()> {
    let start = std::time::Instant::now();
    while !Store::<Recent>::load(root).is_ok_and(|s| s.data.ids == ids) {
        ensure!(start.elapsed().as_secs() < 10, "recent ids were not saved");
        settle(cx).await;
    }
    Ok(())
}

pub(in crate::smoke) async fn run(ui: &Desk, cx: &mut Cx, root: &Path, out: &Path) -> Result<()> {
    until_root(ui, cx, "profile load", |d| !d.profiles.busy).await?;
    let ids = [ProfileId::from_u128(7), ProfileId::from_u128(9)];
    let port = fs::read_to_string(root.join("port"))?
        .trim()
        .parse::<u16>()?;
    ensure!(
        ui.read_with(cx, |d, _| d.profiles.book.entries().len() == 2
            && ids.iter().all(|&id| {
                d.profiles.book.get(id).is_some_and(|p| {
                    p.host == "127.0.0.1"
                        && p.port == port
                        && p.key_path == Some(root.join("client_key"))
                })
            }))?,
        "unexpected profiles"
    );
    if root.join("restart").exists() {
        ensure!(
            ui.read_with(cx, |d, cx| d.profiles.collapsed.contains("运维")
                && d.profiles.rows(cx).1.len() == 1
                && d.profiles
                    .book
                    .filtered("")
                    .iter()
                    .map(|p| p.id)
                    .eq([ids[1], ids[0]])
                && cx.try_global::<Recent>().is_some_and(|s| s.ids == ids[..1]))?,
            "group, order or recents changed across restart"
        );
        press(cx, ORGANIZE).await?;
        capture(cx, out, "recent.png").await?;
        click(cx, Button("clear-recent")).await?;
        load_recent(root, cx, &[]).await?;
        fs::write(root.join("clear.passed"), "cleared")?;
        return Ok(());
    }
    // The two names are intentionally identical. Both should move together
    // even when the displayed order changes.
    select(ui, cx, &ids).await?;
    text(cx, GROUP).await?;
    press(cx, "tab").await?;
    text(cx, "夜班, north").await?;
    press(cx, "tab").await?;
    text(cx, "维护窗口").await?;
    for key in ["favorite-profile", "pin-profile", "production-profile"] {
        click(cx, Button(key)).await?;
    }
    capture(cx, out, "edit.png").await?;
    click(cx, Button("organize-save")).await?;
    until_root(ui, cx, "batch organization", |d| {
        !d.profiles.busy
            && d.profiles.book.filtered("上海 夜班 north 维护窗口").len() == 2
            && ids.iter().all(|&id| {
                let m = d.profiles.book.details(id);
                m.pinned
                    && m.favorite
                    && m.production
                    && d.profiles.book.get(id).unwrap().group == GROUP
            })
    })
    .await?;
    // Move the last row to the first using the same target used by the sidebar.
    settle(cx).await;
    let mut initial = ui.read_with(cx, |d, _| {
        d.profiles
            .book
            .filtered("")
            .into_iter()
            .map(|p| p.id)
            .collect::<Vec<_>>()
    })?;
    if initial[0] == ids[1] {
        let a = center(cx, Item(ids[0]))?;
        let b = center(cx, Item(ids[1]))?;
        drag_with(cx, a, b, 1, Default::default())?;
        until_root(ui, cx, "first drag", |d| {
            !d.profiles.busy && d.profiles.book.filtered("")[0].id == ids[0]
        })
        .await?;
        initial.reverse();
        settle(cx).await;
    }
    let a = center(cx, Item(initial[1]))?;
    let b = center(cx, Item(initial[0]))?;
    drag_with(cx, a, b, 1, Default::default())?;
    until_root(ui, cx, "row reorder", |d| {
        !d.profiles.busy && d.profiles.book.filtered("")[0].id == ids[1]
    })
    .await?;

    // The same UUID must resolve its own font, then fall back to the group
    // and finally the global setting after those overrides are reset.
    click(cx, Item(ids[0])).await?;
    press(cx, PREFS).await?;
    for (scope, size) in [
        (None, "14"),
        (Some("scope-group"), "17"),
        (Some("scope-profile"), "20"),
    ] {
        if let Some(layer) = scope {
            click(cx, Button(layer)).await?;
        }
        press(cx, "tab").await?;
        press(cx, "tab").await?;
        text(cx, size).await?;
    }
    capture(cx, out, "scope.png").await?;
    for (layer, expected) in [
        (None, 20),
        (Some("scope-profile"), 17),
        (Some("scope-group"), 14),
    ] {
        if let Some(layer) = layer {
            press(cx, PREFS).await?;
            click(cx, Button(layer)).await?;
            click(cx, Button("style-reset")).await?;
        }
        click(cx, Button("style-save")).await?;
        until_root(ui, cx, "font inheritance", |d| {
            d.preferences
                .data
                .resolve(d.profiles.book.get(ids[0]).unwrap())
                .size
                == Some(expected)
        })
        .await?;
    }
    select(ui, cx, &ids).await?;
    click(cx, Button("batch-connect")).await?;
    capture(cx, out, "confirm.png").await?;
    press(cx, "escape").await?;
    ensure!(
        !root.join("events").exists() && ui.read_with(cx, |d, _| d.tabs.is_empty())?,
        "connecting before confirmation"
    );
    press(cx, ORGANIZE).await?;
    click(cx, Button("batch-connect")).await?;
    click(cx, Button("batch-connect")).await?;
    until_root(ui, cx, "independent tabs", |d| d.tabs.len() == 2).await?;
    for (index, id) in ids.iter().enumerate() {
        let tab = ui.read_with(cx, |d, cx| {
            d.tabs
                .iter()
                .find(|t| t.read(cx).target.profile.id == *id)
                .unwrap()
                .downgrade()
        })?;
        until(&tab, cx, "independent batch results", |t| {
            t.production
                && if index == 0 {
                    t.phase == Phase::Live && t.files.directory.is_some()
                } else {
                    t.phase == Phase::Closed && t.message.is_some() && t.generation > 0
                }
        })
        .await?;
    }
    load_recent(root, cx, &ids[..1]).await?;
    capture(cx, out, "results.png").await?;
    press(cx, if MAC { "cmd-t" } else { "ctrl-shift-t" }).await?;
    click(cx, GroupLevel(0)).await?;
    ensure!(
        ui.read_with(cx, |d, cx| d.profiles.collapsed.contains("运维")
            && d.profiles.rows(cx).1.len() == 1)?
    );
    ui.read_with(cx, |d, cx| d.save_filter(cx))?;
    fs::write(
        root.join("m6-organize.passed"),
        "M6 real multi-select, nested groups, drag reorder, inheritance, confirmed mixed batch, production markers and recent IDs",
    )?;
    Ok(())
}
