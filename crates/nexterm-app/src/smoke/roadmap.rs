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
