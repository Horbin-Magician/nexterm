//! The two columns have independent filters, selections and favorites.
use super::{Cx, press, settle, targets, text};
use crate::manager::Manager;
use anyhow::{Result, ensure};
use gpui::WeakEntity;
use std::{fs, path::Path};
use targets::{
    Target::{Button, Favorite, Field, Managed},
    click, column_click,
};

type Panel = WeakEntity<Manager>;

pub(super) async fn ready(panel: &Panel, cx: &mut Cx) -> Result<()> {
    for _ in 0..200 {
        settle(cx).await;
        if panel.read_with(cx, |p, _| p.ready())? {
            return Ok(());
        }
    }
    anyhow::bail!("manager timed out")
}

async fn expect_rows(panel: &Panel, cx: &mut Cx, expected: &[&str]) -> Result<()> {
    ready(panel, cx).await?;
    let (names, selected) = panel.read_with(cx, |p, _| {
        let side = &p.sides[1];
        let entries = &side.data.as_ref().unwrap().items;
        let names = side
            .rows
            .iter()
            .map(|i| entries[*i].path.name().to_owned())
            .collect::<Vec<_>>();
        (names, side.selected.len())
    })?;
    ensure!(
        names == expected,
        "remote rows {names:?}, expected {expected:?}"
    );
    ensure!(selected == 0, "stale selection after changing visible rows");
    Ok(())
}

async fn toggle_favorite(cx: &mut Cx, side: usize) -> Result<()> {
    column_click(cx, side, Button("bookmarks"), false).await?;
    click(cx, Button("favorite-toggle")).await?;
    press(cx, "escape").await
}

pub(super) async fn check(panel: &Panel, cx: &mut Cx, root: &Path) -> Result<()> {
    let dir = "索引-子目录";
    let (a, b, hidden) = ("索引-a", "索引-b", ".索引-c");
    expect_rows(panel, cx, &[dir, "其他", a, b]).await?;
    column_click(
        cx,
        1,
        Field {
            index: 2,
            focused: false,
        },
        false,
    )
    .await?;
    text(cx, "索引").await?;
    expect_rows(panel, cx, &[dir, a, b]).await?;
    column_click(cx, 1, Button("hidden"), false).await?;
    expect_rows(panel, cx, &[dir, hidden, a, b]).await?;
    click(cx, Managed(1, 1)).await?;
    ensure!(panel.read_with(cx, |p, _| p.sides[1].selected.len() == 1)?);
    // Modified time, size, reverse size, kind with name tie-break, name.
    for (shift, expected) in [
        (false, [dir, b, hidden, a]),
        (false, [dir, hidden, b, a]),
        (true, [dir, a, b, hidden]),
        (false, [dir, b, a, hidden]),
        (false, [dir, b, a, hidden]),
        (true, [dir, hidden, a, b]),
    ] {
        column_click(cx, 1, Button("sort"), shift).await?;
        expect_rows(panel, cx, &expected).await?;
    }
    column_click(cx, 1, Button("hidden"), false).await?;
    expect_rows(panel, cx, &[dir, a, b]).await?;
    column_click(cx, 1, Button("manager-reload"), false).await?;
    expect_rows(panel, cx, &[dir, "其他", a, b]).await?;

    toggle_favorite(cx, 0).await?;
    toggle_favorite(cx, 1).await?;
    toggle_favorite(cx, 0).await?;
    column_click(cx, 1, Button("manager-up"), false).await?;
    ready(panel, cx).await?;
    ensure!(panel.read_with(cx, |p, _| {
        p.sides[1].data.as_ref().unwrap().directory.display() == "/"
    })?);
    column_click(cx, 1, Button("bookmarks"), false).await?;
    click(cx, Favorite(0)).await?;
    expect_rows(panel, cx, &[dir, "其他", a, b]).await?;
    ensure!(panel.read_with(cx, |p, cx| {
        p.sides[0].filter.read(cx).text().is_empty()
            && p.sides[1].data.as_ref().unwrap().directory.display() == "/日志 ' 01"
    })?);
    // The server deliberately omits the filename from this denial. A
    // failed creation must identify the entry and leave the panel usable.
    let name = "待创建 03.txt";
    let file = root.join("remote/日志 ' 01").join(name);
    let deny = root.join("read-only");
    fs::write(&deny, [])?;
    for blocked in [true, false] {
        click(cx, Button("manage-new")).await?;
        text(cx, name).await?;
        click(cx, Button("manager-confirm")).await?;
        ready(panel, cx).await?;
        let error = panel.read_with(cx, |p, _| p.test_error().map(str::to_owned))?;
        if blocked {
            ensure!(!file.exists());
            ensure!(
                error.as_ref().is_some_and(|e| e.contains(name)
                    && e.contains("fixture is read-only")
                    && e.contains("远程")),
                "missing filename in {error:?}"
            );
            fs::remove_file(&deny)?;
        } else {
            ensure!(error.is_none() && file.is_file(), "retry failed: {error:?}");
            expect_rows(panel, cx, &[dir, "其他", name, a, b]).await?;
        }
    }
    Ok(())
}
