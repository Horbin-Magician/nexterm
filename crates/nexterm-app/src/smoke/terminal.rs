//! Real GPUI event dispatch against the disposable fixtures in tests/m2.py.
//! All text and images captured by these tests belong to the test host.
use std::{fs, path::Path};

use anyhow::{Result, ensure};
use gpui::*;
use nexterm_session::{Frame, Tracking};

use super::{
    Cx, Ui, capture, press, settle,
    targets::{self, Target},
    text, until,
};
use crate::{tab::Phase, terminal_view::Geometry};

const COPY: &str = if cfg!(target_os = "macos") {
    "cmd-c"
} else {
    "ctrl-shift-c"
};
const PASTE: &str = if cfg!(target_os = "macos") {
    "cmd-v"
} else {
    "ctrl-shift-v"
};
const APPROVE: &str = if cfg!(target_os = "macos") {
    "cmd-enter"
} else {
    "ctrl-enter"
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
    until(ui, cx, "interactive shell and file directory", |app| {
        app.phase == Phase::Live
            && app.files.directory.is_some()
            && app.surface.painted.as_ref().is_some_and(|(f, _)| {
                f.text().contains("demo@") && app.surface.size == Some(f.size)
            })
    })
    .await?;
    if mode == "--terminal-demo" {
        fs::write(root.join("m2.passed"), "interactive")?;
        return Ok(());
    }
    clipboard(ui, cx, "")?;
    let result = if mode == "--terminal-linux" {
        linux(ui, cx, root, out).await
    } else {
        local(ui, cx, out).await
    };
    if result.is_err() {
        let _ = capture(cx, out, "failed.png").await;
    }
    let summary = result?;
    fs::write(root.join("m2.passed"), summary)?;
    Ok(())
}

async fn wait_frame(
    ui: &Ui,
    cx: &mut Cx,
    name: &str,
    condition: impl Fn(&Frame) -> bool,
) -> Result<()> {
    until(ui, cx, name, |app| {
        app.frame.as_ref().is_some_and(|f| condition(f))
    })
    .await
}

async fn contains(ui: &Ui, cx: &mut Cx, value: &str) -> Result<()> {
    wait_frame(ui, cx, value, |f| f.text().contains(value)).await
}

async fn line(cx: &mut Cx, cmd: &str) -> Result<()> {
    text(cx, cmd).await?;
    press(cx, "enter").await
}

fn clipboard(ui: &Ui, cx: &mut Cx, text: &str) -> Result<()> {
    ui.update_in(cx, |app, _, _| {
        app.surface.test_clipboard = Some(text.to_owned())
    })?;
    Ok(())
}

async fn copied(ui: &Ui, cx: &mut Cx, expected: &str) -> Result<()> {
    clipboard(ui, cx, "")?;
    press(cx, COPY).await?;
    expect_clipboard(ui, cx, expected).await
}

async fn expect_clipboard(ui: &Ui, cx: &mut Cx, expected: &str) -> Result<()> {
    until(ui, cx, "clipboard reply", |app| {
        app.surface
            .test_clipboard
            .as_ref()
            .is_some_and(|s| !s.is_empty())
    })
    .await?;
    let actual = ui
        .read_with(cx, |app, _| app.surface.test_clipboard.clone())?
        .unwrap_or_default();
    ensure!(
        actual == expected,
        "selected text differed ({} bytes, expected {})",
        actual.len(),
        expected.len()
    );
    Ok(())
}

fn grid(ui: &Ui, cx: &mut Cx) -> Result<Geometry> {
    ui.read_with(cx, |app, _| app.surface.grid)?
        .ok_or_else(|| anyhow::anyhow!("no layout"))
}

fn dispatch(cx: &mut Cx, event: PlatformInput) -> Result<()> {
    cx.update(|w, cx| w.dispatch_event(event, cx))?;
    Ok(())
}

fn mouse_move(
    cx: &mut Cx,
    position: Point<Pixels>,
    modifiers: Modifiers,
    down: bool,
) -> Result<()> {
    dispatch(
        cx,
        PlatformInput::MouseMove(MouseMoveEvent {
            position,
            pressed_button: down.then_some(MouseButton::Left),
            modifiers,
        }),
    )
}

pub(super) fn drag(
    cx: &mut Cx,
    start: Point<Pixels>,
    end: Point<Pixels>,
    count: usize,
    shift: bool,
) -> Result<()> {
    drag_with(
        cx,
        start,
        end,
        count,
        Modifiers {
            shift,
            ..Default::default()
        },
    )
}

pub(super) fn drag_with(
    cx: &mut Cx,
    start: Point<Pixels>,
    end: Point<Pixels>,
    count: usize,
    modifiers: Modifiers,
) -> Result<()> {
    mouse_move(cx, start, modifiers, false)?;
    dispatch(
        cx,
        PlatformInput::MouseDown(MouseDownEvent {
            position: start,
            click_count: count,
            modifiers,
            ..Default::default()
        }),
    )?;
    mouse_move(cx, end, modifiers, true)?;
    dispatch(
        cx,
        PlatformInput::MouseUp(MouseUpEvent {
            position: end,
            click_count: count,
            modifiers,
            ..Default::default()
        }),
    )
}

async fn menu(cx: &mut Cx, position: Point<Pixels>, shift: bool) -> Result<()> {
    let modifiers = Modifiers {
        shift,
        ..Default::default()
    };
    mouse_move(cx, position, modifiers, false)?;
    dispatch(
        cx,
        PlatformInput::MouseDown(MouseDownEvent {
            button: MouseButton::Right,
            position,
            click_count: 1,
            modifiers,
            ..Default::default()
        }),
    )?;
    dispatch(
        cx,
        PlatformInput::MouseUp(MouseUpEvent {
            button: MouseButton::Right,
            position,
            click_count: 1,
            modifiers,
        }),
    )?;
    settle(cx).await;
    Ok(())
}

pub(super) fn wheel(
    cx: &mut Cx,
    position: Point<Pixels>,
    delta: f32,
    modifiers: Modifiers,
) -> Result<()> {
    mouse_move(cx, position, modifiers, false)?;
    dispatch(
        cx,
        PlatformInput::Scroll(ScrollEvent {
            position,
            delta: ScrollDelta::Lines(point(0., delta)),
            modifiers,
            ..Default::default()
        }),
    )
}

fn row_with(ui: &Ui, cx: &mut Cx, label: &str) -> Result<usize> {
    ui.read_with(cx, |app, _| {
        app.frame
            .as_ref()
            .and_then(|f| (0..f.rows.len()).find(|n| f.line(*n).contains(label)))
    })?
    .ok_or_else(|| anyhow::anyhow!("missing row {label}"))
}

// Exercise GPUI layout and composition across fractional backing scales on
// an existing surface. This does not change the OS display or simulate its IME.
async fn scale_preedit(ui: &Ui, cx: &mut Cx, end: usize, report: &Path) -> Result<()> {
    use std::fmt::Write as _;
    let native = cx.update(|w, _| w.scale_factor())?;
    let mut data = String::from(
        "native_scale\tgpui_scale\tcols\trows\tleft\tright\tcaret_x\tcaret_y\tutf16\n",
    );
    // Keep the rendered area within the native backing surface. Restore the
    // actual scale before the next real event, including on one-to-one screens.
    for scale in [1., 1.25, 1.5, 2.]
        .into_iter()
        .filter(|s| *s < native)
        .chain([native])
    {
        ui.update_in(cx, |app, w, cx| {
            app.surface.painted = None;
            w.set_scale_factor(scale);
            cx.notify();
        })?;
        until(ui, cx, "composition at requested scale", |t| {
            t.surface
                .painted
                .as_ref()
                .is_some_and(|(f, _)| t.surface.size == Some(f.size))
        })
        .await?;
        ui.update_in(cx, |app, w, cx| -> Result<()> {
            ensure!(w.scale_factor() == scale && app.focus.is_focused(w));
            ensure!(app.marked_text_range(w, cx) == Some(0..end));
            let g = app.surface.grid.unwrap();
            let bounds = g.bounds;
            let marked = app.bounds_for_range(0..end, bounds, w, cx).unwrap();
            ensure!(
                marked.size.width > px(1.),
                "preedit was not shaped at {scale}"
            );
            let caret = app.bounds_for_range(end..end, bounds, w, cx).unwrap();
            ensure!(
                caret.left() >= bounds.left()
                    && caret.right() <= bounds.right()
                    && caret.top() >= bounds.top()
                    && caret.bottom() <= bounds.bottom() + px(1.),
                "IME caret {caret:?} outside {bounds:?} at {scale}"
            );
            let snap = |p: Pixels| px((p.as_f32() * scale).round() / scale);
            let hit = point(snap(caret.left()), snap(caret.top()));
            ensure!(
                app.character_index_for_point(hit, w, cx) == Some(end),
                "composition hit changed after device rounding at {scale}"
            );
            writeln!(
                data,
                "{native}\t{scale}\t{}\t{}\t{}\t{}\t{}\t{}\t{end}",
                g.size.cols(),
                g.size.rows(),
                bounds.left().as_f32(),
                bounds.right().as_f32(),
                caret.left().as_f32(),
                caret.top().as_f32()
            )?;
            Ok(())
        })??;
    }
    fs::write(report, data)?;
    Ok(())
}

async fn compose(ui: &Ui, cx: &mut Cx, out: &Path, file: &str) -> Result<()> {
    settle(cx).await;
    let previous = ui.read_with(cx, |app, _| app.frame.as_ref().unwrap().text())?;
    ui.update_in(cx, |app, w, cx| {
        app.replace_and_mark_text_in_range(None, "never-submit", None, w, cx);
        app.unmark_text(w, cx);
        app.replace_and_mark_text_in_range(None, "zhongwen", Some(5..5), w, cx);
        app.replace_and_mark_text_in_range(Some(5..8), "文", Some(1..1), w, cx);
        let mut actual = None;
        ensure!(
            app.text_for_range(0..6, &mut actual, w, cx).as_deref() == Some("zhong文"),
            "UTF-16 preedit lost"
        );
        ensure!(
            actual == Some(0..6) && app.marked_text_range(w, cx) == Some(0..6),
            "wrong marked range"
        );
        Ok::<_, anyhow::Error>(())
    })??;
    capture(cx, out, file).await?;
    scale_preedit(ui, cx, 6, &out.join("ime-commit.tsv")).await?;
    let mac = cfg!(target_os = "macos");
    for key in [
        "menu",
        "tab",
        "enter",
        if mac { "cmd-shift-l" } else { "ctrl-shift-l" },
        if mac { "cmd-shift-r" } else { "ctrl-shift-r" },
    ] {
        super::composition_key(cx, key)?;
    }
    ui.update_in(cx, |app, w, cx| {
        ensure!(
            app.marked_text_range(w, cx) == Some(0..6)
                && app.focus.is_focused(w)
                && !app.files.navigating(),
            "local tools interrupted IME preedit"
        );
        ensure!(
            app.frame.as_ref().unwrap().text() == previous,
            "preedit was sent before commit"
        );
        let rect = app.surface.grid.unwrap().bounds;
        let caret = app.bounds_for_range(6..6, rect, w, cx).unwrap();
        ensure!(
            caret.left() >= rect.left() && caret.right() <= rect.right() + px(1.),
            "candidate outside terminal"
        );
        app.replace_text_in_range(None, "中文输入测试", w, cx);
        ensure!(
            app.marked_text_range(w, cx).is_none(),
            "composition not cleared"
        );
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}

pub(super) async fn zoom_extremes(ui: &Ui, cx: &mut Cx, out: &Path) -> Result<()> {
    let initial = grid(ui, cx)?;
    let mac = cfg!(target_os = "macos");
    for (key, steps, height, file) in [
        (if mac { "cmd--" } else { "ctrl--" }, 5, 15., "zoom-10.png"),
        (if mac { "cmd-=" } else { "ctrl-=" }, 17, 46., "zoom-32.png"),
    ] {
        for _ in 0..steps {
            press(cx, key).await?;
        }
        settle(cx).await;
        let zoomed = grid(ui, cx)?;
        ensure!(zoomed.height == px(height) && zoomed.bounds == initial.bounds);
        wait_frame(ui, cx, "zoomed PTY", |f| f.size == zoomed.size).await?;
        capture(cx, out, file).await?;
        targets::check_workspace(cx, true)?;
        press(cx, if mac { "cmd-0" } else { "ctrl-0" }).await?;
        wait_frame(ui, cx, "restore PTY", |f| f.size == initial.size).await?;
    }
    // Repeated keyboard input at the absolute font limit must not consume
    // any part of the next wheel event. Exercise both ends of the settings.
    let saved = ui.read_with(cx, |t, _| t.surface.style.clone())?;
    let zoom = Modifiers {
        control: !mac,
        platform: mac,
        ..Default::default()
    };
    for (base, key, steps, peak, reverse, expected) in [
        (10, if mac { "cmd--" } else { "ctrl--" }, 3, 15., 1., 16.),
        (40, if mac { "cmd-=" } else { "ctrl-=" }, 12, 70., -1., 68.),
    ] {
        let mut style = saved.clone();
        style.size = Some(base);
        ui.update_in(cx, |tab, _, cx| tab.apply_style(style, cx))?;
        for _ in 0..steps {
            press(cx, key).await?;
        }
        until(ui, cx, "custom zoom limit", |t| {
            t.surface.grid.is_some_and(|g| g.height == px(peak))
        })
        .await?;
        wheel(cx, initial.point(1, 1), reverse, zoom)?;
        until(ui, cx, "first reverse wheel step", |t| {
            t.surface.grid.is_some_and(|g| g.height == px(expected))
        })
        .await?;
    }
    ui.update_in(cx, |tab, _, cx| tab.apply_style(saved, cx))?;
    wait_frame(ui, cx, "restore base font", |f| f.size == initial.size).await?;
    Ok(())
}

pub(super) async fn resize(ui: &Ui, cx: &mut Cx, width: f32, height: f32) -> Result<()> {
    let before = grid(ui, cx)?.size;
    cx.update(|w, _| w.resize(size(px(width), px(height))))?;
    until(ui, cx, "resized grid", |app| {
        app.surface.size != Some(before)
            && app
                .surface
                .painted
                .as_ref()
                .is_some_and(|(frame, _)| Some(frame.size) == app.surface.size)
    })
    .await?;
    settle(cx).await;
    Ok(())
}

async fn done(ui: &Ui, cx: &mut Cx) -> Result<()> {
    line(cx, "exit").await?;
    until(ui, cx, "normal exit", |app| {
        app.phase == Phase::Closed && app.session.is_none()
    })
    .await?;
    ensure!(ui.read_with(cx, |app, _| app.status() == "终端已退出"
        && app.connection_issue().is_none())?);
    Ok(())
}

async fn local(ui: &Ui, cx: &mut Cx, out: &Path) -> Result<String> {
    text(cx, "echo ").await?;
    contains(ui, cx, "$ echo").await?;
    compose(ui, cx, out, "composition.png").await?;
    press(cx, "enter").await?;
    contains(ui, cx, "reply=中文输入测试").await?;
    settle(cx).await;
    let grid1 = grid(ui, cx)?;
    let row = row_with(ui, cx, "reply=中文输入测试")?;
    press(
        cx,
        if cfg!(target_os = "macos") {
            "cmd-a"
        } else {
            "ctrl-shift-a"
        },
    )
    .await?;
    wait_frame(ui, cx, "select all", |f| {
        f.highlights[0].is_some() && f.highlights[row].is_some()
    })
    .await?;
    drag(cx, grid1.point(6, row), grid1.point(18, row), 1, false)?;
    let at = grid1.point(16, row) + point(px(1.), px(12.));
    clipboard(ui, cx, "")?;
    menu(cx, at, false).await?;
    let copy = targets::center(cx, Target::CopyMenuItem)?;
    mouse_move(cx, copy, Modifiers::default(), false)?;
    capture(cx, out, "menu.png").await?;
    targets::click(cx, Target::CopyMenuItem).await?;
    expect_clipboard(ui, cx, "中文输入测试").await?;
    clipboard(ui, cx, "echo menu-paste")?;
    menu(cx, at, false).await?;
    press(cx, "down").await?;
    press(cx, "down").await?;
    press(cx, "enter").await?;
    press(cx, "enter").await?;
    contains(ui, cx, "reply=menu-paste").await?;
    // Put the caret in the last column and exercise an overlong composition
    // containing a surrogate pair. Cancellation must leave the PTY untouched.
    let last = grid1.size.cols() as usize - 1;
    let x = ui.read_with(cx, |app, _| app.frame.as_ref().unwrap().cursor.unwrap().0)?;
    text(cx, &"x".repeat(last - x)).await?;
    wait_frame(ui, cx, "last column", |f| {
        f.cursor.is_some_and(|(x, _)| x == last)
    })
    .await?;
    let long = "长𠮷".repeat(100);
    let end = long.encode_utf16().count();
    ui.update_in(cx, |app, w, cx| {
        app.replace_and_mark_text_in_range(None, &long, None, w, cx)
    })?;
    settle(cx).await;
    scale_preedit(ui, cx, end, &out.join("ime-last-column.tsv")).await?;
    ui.update_in(cx, |app, w, cx| {
        let rect = grid1.bounds;
        let caret = app.bounds_for_range(end..end, rect, w, cx).unwrap();
        ensure!(
            caret.left() >= rect.left() && caret.right() <= rect.right(),
            "preedit overflow"
        );
        ensure!(
            app.character_index_for_point(caret.origin, w, cx) == Some(end),
            "preedit UTF-16 hit"
        );
        app.replace_text_in_range(None, "", w, cx);
        Ok::<_, anyhow::Error>(())
    })??;
    press(cx, "enter").await?;
    contains(ui, cx, "Test shell: use help").await?;
    ensure!(
        !ui.read_with(cx, |app, _| app
            .frame
            .as_ref()
            .unwrap()
            .text()
            .contains('长'))?,
        "cancelled composition leaked"
    );
    clipboard(ui, cx, "echo 粘贴内容")?;
    press(cx, PASTE).await?;
    press(cx, "enter").await?;
    contains(ui, cx, "reply=粘贴内容").await?;
    clipboard(ui, cx, "echo never-submit\r\necho never-submit\n")?;
    press(cx, PASTE).await?;
    ensure!(
        ui.read_with(cx, |app, _| app.surface.waiting_for_paste())?,
        "missing confirmation"
    );
    press(cx, "enter").await?;
    ensure!(
        ui.read_with(cx, |app, _| app.surface.waiting_for_paste())?,
        "Enter approved a multiline paste"
    );
    ensure!(!ui.read_with(cx, |app, _| app.surface.paste_preview_visible())?);
    capture(cx, out, "confirm.png").await?;
    press(cx, "tab").await?;
    super::activate(cx).await?;
    ensure!(ui.read_with(cx, |app, _| app.surface.paste_preview_visible())?);
    capture(cx, out, "paste-preview.png").await?;
    press(cx, "tab").await?;
    super::activate(cx).await?;
    press(cx, "enter").await?;
    ensure!(
        ui.read_with(cx, |app, _| app.surface.waiting_for_paste())?,
        "focused button bypassed paste approval"
    );
    press(cx, "escape").await?;
    line(cx, "m2-brief-editor").await?;
    wait_frame(ui, cx, "temporary editor", |f| {
        f.mode.alternate && f.mode.bracketed_paste
    })
    .await?;
    ui.update_in(cx, |app, w, cx| {
        app.replace_text_in_range(None, "echo never-submit\r\n", w, cx);
    })?;
    ensure!(
        ui.read_with(cx, |app, _| app.surface.waiting_for_paste())?,
        "multiline text service bypassed confirmation"
    );
    until(ui, cx, "cancel on editor exit", |app| {
        !app.surface.waiting_for_paste()
            && app
                .surface
                .notice
                .as_deref()
                .is_some_and(|s| s.contains("取消粘贴"))
            && app.frame.as_ref().is_some_and(|f| !f.mode.alternate)
    })
    .await?;
    clipboard(ui, cx, "echo first\r\necho second")?;
    press(cx, "shift-insert").await?;
    super::targets::click(cx, super::targets::Target::Button("preview-paste")).await?;
    ensure!(ui.read_with(cx, |app, _| app.surface.paste_preview_visible())?);
    press(cx, APPROVE).await?;
    ensure!(!ui.read_with(cx, |app, _| app.surface.paste_preview_visible())?);
    press(cx, "enter").await?;
    contains(ui, cx, "reply=first").await?;
    contains(ui, cx, "reply=second").await?;
    ui.update_in(cx, |app, _, cx| {
        app.request_paste(&"x".repeat(1_048_577), cx)
    })?;
    ensure!(
        ui.read_with(cx, |app, _| app
            .surface
            .notice
            .as_ref()
            .is_some_and(|m| m.contains("1 MiB")))?,
        "paste limit missing"
    );
    line(cx, "m2-wrap").await?;
    contains(ui, cx, "中文结尾").await?;
    let wrap = row_with(ui, cx, "wrap-")?;
    let point = grid1.point(2, wrap);
    drag(cx, point, point, 3, false)?;
    copied(ui, cx, &format!("wrap-{}中文结尾", "0123456789".repeat(12))).await?;
    line(cx, "m2-history").await?;
    contains(ui, cx, "row-179").await?;
    let start = grid1.point(0, 2);
    let edge = grid1.point(4, 0) - gpui::point(px(0.), px(9.));
    mouse_move(cx, start, Modifiers::default(), false)?;
    dispatch(
        cx,
        PlatformInput::MouseDown(MouseDownEvent {
            position: start,
            click_count: 1,
            ..Default::default()
        }),
    )?;
    mouse_move(cx, edge, Modifiers::default(), true)?;
    wait_frame(ui, cx, "selection edge scrolling", |f| f.offset >= 3).await?;
    dispatch(
        cx,
        PlatformInput::MouseUp(MouseUpEvent {
            position: edge,
            click_count: 1,
            ..Default::default()
        }),
    )?;
    let offset = ui.read_with(cx, |app, _| app.frame.as_ref().unwrap().offset)?;
    settle(cx).await;
    ensure!(
        ui.read_with(cx, |app, _| app.frame.as_ref().unwrap().offset)? <= offset + 1,
        "scroll continued after release"
    );
    press(cx, "shift-end").await?;
    wait_frame(ui, cx, "bottom after edge scroll", |f| f.offset == 0).await?;
    wheel(cx, grid1.point(1, 3), 1., Modifiers::default())?;
    wait_frame(ui, cx, "wheel", |f| f.offset == 3).await?;
    press(cx, "shift-pageup").await?;
    wait_frame(ui, cx, "history page", |f| f.offset > 20).await?;
    let point = grid1.point(6, 6);
    let before = ui.read_with(cx, |app, _| app.frame.as_ref().unwrap().line(6))?;
    drag(cx, point, point, 3, false)?;
    capture(cx, out, "history.png").await?;
    press(cx, "shift-end").await?;
    wait_frame(ui, cx, "history bottom", |f| f.offset == 0).await?;
    copied(ui, cx, &before).await?;
    let start = grid1.bounds.bottom_right() + gpui::point(px(10.), -px(4.));
    let end = grid1.bounds.top_right() + gpui::point(px(10.), px(1.));
    drag(cx, start, end, 1, false)?;
    wait_frame(ui, cx, "scroll track", |f| {
        f.offset == f.history && f.history > 100
    })
    .await?;
    line(cx, "echo resume-input").await?;
    wait_frame(ui, cx, "typing returns to live", |f| {
        f.offset == 0 && f.text().contains("reply=resume-input")
    })
    .await?;
    let zoom = Modifiers {
        control: !cfg!(target_os = "macos"),
        platform: cfg!(target_os = "macos"),
        ..Default::default()
    };
    wheel(cx, grid1.point(1, 3), 1., zoom)?;
    wait_frame(ui, cx, "zoom", |f| f.size.cols() < grid1.size.cols()).await?;
    press(
        cx,
        if cfg!(target_os = "macos") {
            "cmd-0"
        } else {
            "ctrl-0"
        },
    )
    .await?;
    wait_frame(ui, cx, "reset zoom", |f| f.size == grid1.size).await?;
    press(
        cx,
        if cfg!(target_os = "macos") {
            "cmd-="
        } else {
            "ctrl-="
        },
    )
    .await?;
    wait_frame(ui, cx, "keyboard zoom", |f| {
        f.size.cols() < grid1.size.cols()
    })
    .await?;
    press(
        cx,
        if cfg!(target_os = "macos") {
            "cmd--"
        } else {
            "ctrl--"
        },
    )
    .await?;
    wait_frame(ui, cx, "keyboard unzoom", |f| f.size == grid1.size).await?;
    resize(ui, cx, 970., 606.).await?;
    let new_size = grid(ui, cx)?.size;
    line(cx, "stty size").await?;
    contains(
        ui,
        cx,
        &format!("size={}x{}", new_size.rows(), new_size.cols()),
    )
    .await?;
    done(ui, cx).await?;
    press(cx, "shift-home").await?;
    wait_frame(ui, cx, "history after close", |f| {
        f.history > 100 && f.offset == f.history
    })
    .await?;
    let row = row_with(ui, cx, "reply=中文输入测试")?;
    let point = grid(ui, cx)?.point(8, row);
    drag(cx, point, point, 2, false)?;
    copied(ui, cx, "中文输入测试").await?;
    Ok(format!(
        "PTY {}x{} -> {}x{}, offline copy OK",
        grid1.size.cols(),
        grid1.size.rows(),
        new_size.cols(),
        new_size.rows()
    ))
}

async fn check_dimensions(ui: &Ui, cx: &mut Cx) -> Result<()> {
    let size = grid(ui, cx)?.size;
    line(cx, "stty size").await?;
    let expected = format!("{} {}", size.rows(), size.cols());
    wait_frame(ui, cx, "OpenSSH stty size", |f| {
        f.text()
            .lines()
            .rev()
            .filter(|r| !r.trim().is_empty())
            .nth(1)
            .is_some_and(|s| s.trim() == expected)
    })
    .await?;
    eprintln!("PASS: OpenSSH PTY {}x{}", size.cols(), size.rows());
    Ok(())
}

async fn toggle_files(ui: &Ui, cx: &mut Cx) -> Result<()> {
    let previous = grid(ui, cx)?.size;
    ui.update_in(cx, |app, w, cx| app.toggle_files(w, cx))?;
    wait_frame(ui, cx, "file pane resizing", |f| f.size != previous).await?;
    settle(cx).await;
    Ok(())
}

async fn linux(ui: &Ui, cx: &mut Cx, root: &Path, out: &Path) -> Result<String> {
    line(cx, "echo term=$TERM").await?;
    contains(ui, cx, "term=xterm-256color").await?;
    check_dimensions(ui, cx).await?;
    // Only the disposable OpenSSH guest enters raw mode. The sentinel is
    // assembled by printf so the echoed command cannot satisfy the wait.
    line(cx, "saved=$(stty -g); stty raw -echo; printf 'keys-%s\\r\\n' ready; timeout 8 dd bs=1 count=14 2>/dev/null | od -An -tx1; stty \"$saved\"").await?;
    contains(ui, cx, "keys-ready").await?;
    for key in ["tab", "up", "left", "f6", "ctrl-r", "ctrl-s"] {
        press(cx, key).await?;
    }
    contains(ui, cx, "09 1b 5b 41 1b 5b 44 1b 5b 31 37 7e 12 13").await?;
    eprintln!("PASS: local tools left Tab, arrows, F6, Ctrl+R and Ctrl+S with the PTY");
    line(cx, "vim notes.txt").await?;
    wait_frame(ui, cx, "Vim alternate screen", |f| {
        f.mode.alternate && f.text().contains("Nexterm")
    })
    .await?;
    let mode = ui.read_with(cx, |app, _| app.frame.as_ref().unwrap().mode)?;
    eprintln!("Vim mode {mode:?}");
    ensure!(
        mode.mouse == Tracking::Drag
            && mode.bracketed_paste
            && mode.application_cursor
            && mode.focus_reporting,
        "Vim did not request the expected terminal modes"
    );
    text(cx, "o").await?;
    contains(ui, cx, "INSERT").await?;
    compose(ui, cx, out, "vim-preedit.png").await?;
    contains(ui, cx, "中文输入测试").await?;
    clipboard(ui, cx, "\r\n第一行\r\n第二行")?;
    press(cx, PASTE).await?;
    press(cx, APPROVE).await?;
    contains(ui, cx, "第二行").await?;
    capture(cx, out, "vim.png").await?;
    press(cx, "escape").await?;
    settle(cx).await;
    press(cx, "up").await?;
    wait_frame(ui, cx, "Vim up", |f| f.cursor.is_some_and(|(_, y)| y == 2)).await?;
    let g = grid(ui, cx)?;
    drag(cx, g.point(4, 1), g.point(16, 1), 1, true)?;
    menu(cx, g.point(5, 1), true).await?;
    press(cx, "escape").await?;
    copied(ui, cx, "中文输入测试").await?;
    ensure!(
        ui.read_with(cx, |app, _| app
            .frame
            .as_ref()
            .unwrap()
            .cursor
            .is_some_and(|(_, y)| y == 2))?,
        "local selection moved Vim's cursor"
    );
    let target = g.point(4, 1) + point(px(2.), px(4.));
    drag(cx, target, target, 1, false)?;
    wait_frame(ui, cx, "Vim mouse", |f| {
        f.cursor == Some((4, 1)) && f.cursor_width == 2
    })
    .await?;
    press(cx, "right").await?;
    wait_frame(ui, cx, "Vim wide cursor", |f| f.cursor == Some((6, 1))).await?;
    eprintln!(
        "PASS: Shift drag copied CJK, normal click moved Vim cursor, arrow advanced by two cells"
    );
    press(cx, "ctrl-v").await?;
    contains(ui, cx, "VISUAL BLOCK").await?;
    press(cx, "escape").await?;
    text(cx, "u").await?;
    wait_frame(ui, cx, "Vim undo", |f| !f.text().contains("第二行")).await?;
    press(cx, "ctrl-r").await?;
    contains(ui, cx, "第二行").await?;
    toggle_files(ui, cx).await?;
    contains(ui, cx, "中文输入测试").await?;
    toggle_files(ui, cx).await?;
    resize(ui, cx, 940., 610.).await?;
    contains(ui, cx, "中文输入测试").await?;
    line(cx, ":wq").await?;
    wait_frame(ui, cx, "Vim exit", |f| {
        !f.mode.alternate
            && f.mode.mouse == Tracking::Off
            && !f.mode.application_cursor
            && !f.mode.focus_reporting
            && f.text().contains("demo@nexterm-lab")
    })
    .await?;
    check_dimensions(ui, cx).await?;
    ui.update_in(cx, |app, _, cx| {
        app.list_directory(".".into());
        cx.notify();
    })?;
    until(ui, cx, "Vim saved metadata", |app| {
        app.files.directory.as_ref().is_some_and(|dir| {
            dir.entries
                .iter()
                .any(|e| e.name == "notes.txt" && e.size == Some(47))
        })
    })
    .await?;
    ui.update_in(cx, |app, _, cx| {
        app.transfer(root.join("notes.txt"), Some("notes.txt".into()))?;
        cx.notify();
        Ok::<_, anyhow::Error>(())
    })??;
    until(ui, cx, "Vim file download", |app| {
        !app.files.transferring() && app.files.error.is_none()
    })
    .await?;
    ensure!(
        fs::read_to_string(root.join("notes.txt"))? == "Nexterm\n中文输入测试\n第一行\n第二行\n",
        "Vim saved unexpected text"
    );
    eprintln!("PASS: Vim edit and SFTP file");
    resize(ui, cx, 1120., 700.).await?;
    line(cx, "less -N history.log").await?;
    wait_frame(ui, cx, "less page 1", |f| {
        f.mode.alternate && f.text().contains("row-0001")
    })
    .await?;
    press(cx, "pagedown").await?;
    wait_frame(ui, cx, "less page down", |f| {
        !f.text().contains("row-0001") && f.text().contains("row-0031")
    })
    .await?;
    press(cx, "pageup").await?;
    contains(ui, cx, "row-0001").await?;
    let point = grid(ui, cx)?.point(7, 2);
    wheel(cx, point, -1., Modifiers::default())?;
    wait_frame(ui, cx, "less wheel", |f| !f.text().contains("row-0001")).await?;
    line(cx, "/row-0200").await?;
    wait_frame(ui, cx, "less search highlight", |f| {
        f.rows[0].iter().any(|r| {
            r.text.contains("row-0200") && r.style.background != nexterm_session::BACKGROUND
        })
    })
    .await?;
    capture(cx, out, "less.png").await?;
    text(cx, "q").await?;
    wait_frame(ui, cx, "less exit", |f| {
        !f.mode.alternate && f.text().contains("demo@nexterm-lab") && !f.text().contains("row-0200")
    })
    .await?;
    eprintln!("PASS: less pages, wheel and search");
    line(cx, "top -d 0.3").await?;
    wait_frame(ui, cx, "top screen", |f| {
        f.text().contains("Tasks:") && f.text().contains("PID")
    })
    .await?;
    let top = ui.read_with(cx, |app, _| app.frame.as_ref().unwrap().line(0))?;
    wait_frame(ui, cx, "top refresh", |f| {
        f.line(0) != top && f.text().contains("Tasks:")
    })
    .await?;
    text(cx, "z").await?;
    settle(cx).await;
    capture(cx, out, "top.png").await?;
    resize(ui, cx, 965., 620.).await?;
    contains(ui, cx, "Tasks:").await?;
    text(cx, "q").await?;
    wait_frame(ui, cx, "top exit", |f| {
        !f.mode.alternate && f.cursor.is_some() && f.text().contains("demo@nexterm-lab")
    })
    .await?;
    line(cx, "echo restored-prompt").await?;
    wait_frame(ui, cx, "shell after top", |f| {
        f.text().lines().any(|l| l.trim() == "restored-prompt")
    })
    .await?;
    check_dimensions(ui, cx).await?;
    toggle_files(ui, cx).await?;
    check_dimensions(ui, cx).await?;
    let zoom_at = grid(ui, cx)?.point(3, 2);
    wheel(
        cx,
        zoom_at,
        1.,
        Modifiers {
            control: !cfg!(target_os = "macos"),
            platform: cfg!(target_os = "macos"),
            ..Default::default()
        },
    )?;
    settle(cx).await;
    check_dimensions(ui, cx).await?;
    line(cx, "sleep 30").await?;
    contains(ui, cx, "sleep 30").await?;
    press(cx, "ctrl-c").await?;
    line(cx, "echo interrupted").await?;
    wait_frame(ui, cx, "Ctrl+C", |f| {
        f.text().lines().any(|l| l.trim() == "interrupted")
    })
    .await?;
    let mut programs = String::from("Vim + less + top");
    if root.join("fullscreen").is_file() {
        fullscreen(ui, cx, root, out).await?;
        programs.push_str(" + Nano + htop + tmux");
    }
    done(ui, cx).await?;
    Ok(format!("{programs} verified via a single SSH session"))
}

async fn returned(ui: &Ui, cx: &mut Cx, name: &str) -> Result<()> {
    wait_frame(ui, cx, name, |f| {
        !f.mode.alternate
            && f.mode.mouse == Tracking::Off
            && f.cursor.is_some()
            && f.text()
                .lines()
                .rev()
                .find(|s| !s.trim().is_empty())
                .is_some_and(|l| l.trim() == "demo@nexterm-lab:~$")
    })
    .await?;
    check_dimensions(ui, cx).await
}

async fn fullscreen(ui: &Ui, cx: &mut Cx, root: &Path, out: &Path) -> Result<()> {
    resize(ui, cx, 1150., 730.).await?;
    line(cx, "nano -I -m nano.txt").await?;
    wait_frame(ui, cx, "nano editor", |f| {
        f.mode.alternate && f.mode.mouse != Tracking::Off && f.text().contains("GNU nano")
    })
    .await?;
    text(cx, "终端测试 Nano").await?;
    contains(ui, cx, "终端测试 Nano").await?;
    press(cx, "left").await?;
    press(cx, "right").await?;
    toggle_files(ui, cx).await?;
    contains(ui, cx, "终端测试 Nano").await?;
    capture(cx, out, "nano.png").await?;
    press(cx, "ctrl-o").await?;
    contains(ui, cx, "Write to File: nano.txt").await?;
    press(cx, "enter").await?;
    wait_frame(ui, cx, "Nano write", |f| {
        f.text().contains("Wrote 1 line") || f.text().contains("Wrote one line")
    })
    .await?;
    press(cx, "ctrl-x").await?;
    returned(ui, cx, "Nano exit").await?;
    ui.update_in(cx, |app, _, cx| {
        app.list_directory(".".into());
        cx.notify();
    })?;
    super::files::entry(ui, cx, "nano.txt").await?;
    ui.update_in(cx, |app, _, cx| {
        app.transfer(root.join("nano.txt"), Some("nano.txt".into()))?;
        cx.notify();
        Ok::<_, anyhow::Error>(())
    })??;
    super::files::report(ui, cx, crate::files::Status::Success).await?;
    ensure!(fs::read_to_string(root.join("nano.txt"))? == "终端测试 Nano\n");
    toggle_files(ui, cx).await?;

    line(cx, "htop -d 3").await?;
    wait_frame(ui, cx, "htop process list", |f| {
        f.mode.alternate && f.text().contains("PID") && f.text().contains("htop")
    })
    .await?;
    press(cx, "f3").await?;
    text(cx, "sshd").await?;
    contains(ui, cx, "Search: sshd").await?;
    press(cx, "escape").await?;
    press(cx, "down").await?;
    resize(ui, cx, 1080., 670.).await?;
    contains(ui, cx, "sshd").await?;
    capture(cx, out, "htop.png").await?;
    text(cx, "q").await?;
    returned(ui, cx, "htop exit").await?;

    line(cx, "tmux -f /dev/null new-session -s nx").await?;
    wait_frame(ui, cx, "tmux status", |f| {
        f.mode.alternate && f.text().contains("[nx]")
    })
    .await?;
    line(cx, "printf 'tmux-%s\\n' first").await?;
    contains(ui, cx, "tmux-first").await?;
    press(cx, "ctrl-b").await?;
    text(cx, "\"").await?;
    settle(cx).await;
    line(cx, "printf 'tmux-%s\\n' second").await?;
    wait_frame(ui, cx, "tmux split", |f| {
        f.text().contains("tmux-first") && f.text().contains("tmux-second")
    })
    .await?;
    resize(ui, cx, 1180., 760.).await?;
    let size = grid(ui, cx)?.size;
    line(
        cx,
        "tmux display-message -p 'nx=#{window_width}x#{window_height}'",
    )
    .await?;
    let expected = format!("nx={}x{}", size.cols(), size.rows() - 1);
    contains(ui, cx, &expected).await?;
    capture(cx, out, "tmux.png").await?;
    line(cx, "exit").await?;
    wait_frame(ui, cx, "tmux single pane", |f| {
        f.text().contains("tmux-first") && !f.text().contains("tmux-second")
    })
    .await?;
    line(cx, "exit").await?;
    returned(ui, cx, "tmux exit").await
}
