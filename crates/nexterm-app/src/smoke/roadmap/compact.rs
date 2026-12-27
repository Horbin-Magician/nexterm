//! Open the English tools at the smallest supported desktop size, from
//! a live session. Use real shortcuts and only observe painted targets.
use super::{Cx, Path, Result, capture, press, settle, targets};
use targets::{Target::Button, check_button, click};

async fn show(cx: &mut Cx, out: &Path, name: &str, buttons: &[&'static str]) -> Result<()> {
    settle(cx).await;
    capture(cx, out, &format!("narrow-{name}.png")).await?;
    for &id in buttons {
        check_button(cx, id)?;
    }
    Ok(())
}

pub(super) async fn english(cx: &mut Cx, out: &Path) -> Result<()> {
    let mac = cfg!(target_os = "macos");
    press(cx, if mac { "cmd-shift-b" } else { "ctrl-shift-b" }).await?;
    show(cx, out, "layout", &["layout-done", "save-workspace"]).await?;
    press(cx, "escape").await?;
    press(cx, if mac { "cmd-shift-u" } else { "ctrl-shift-u" }).await?;
    show(cx, out, "local", &["open-local", "cancel-local"]).await?;
    press(cx, "escape").await?;
    press(cx, if mac { "cmd-shift-i" } else { "ctrl-shift-i" }).await?;
    show(cx, out, "network", &["network-close", "network-apply"]).await?;
    press(cx, "escape").await?;
    press(cx, if mac { "cmd-shift-g" } else { "ctrl-shift-g" }).await?;
    show(
        cx,
        out,
        "files",
        &["manage-transfer", "manage-delete", "open-terminal-dir"],
    )
    .await?;
    press(cx, "escape").await?;
    press(cx, if mac { "cmd-shift-p" } else { "ctrl-shift-p" }).await?;
    show(cx, out, "palette", &["command-back", "command-new"]).await?;
    click(cx, Button("command-new")).await?;
    show(cx, out, "snippet", &["preview-insert", "preview-run"]).await?;
    press(cx, "escape").await?;
    press(cx, "escape").await?;
    press(cx, if mac { "cmd-shift-y" } else { "ctrl-shift-y" }).await?;
    show(cx, out, "ops", &["ops-back", "ops-batch", "ops-forwards"]).await?;
    click(cx, Button("ops-batch")).await?;
    show(
        cx,
        out,
        "batch",
        &["ops-back", "ops-audit", "batch-preview"],
    )
    .await?;
    press(cx, "escape").await?;
    Ok(())
}
