//! Release-only measurements driven by tests/quality.py in isolated roots.
//! Time the real GPUI keystroke path. No SSH fixture is used here.
use super::{Cx, Desk, targets};
use anyhow::{Result, ensure};
use gpui::Keystroke;
use std::{
    fs,
    path::Path,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

pub(super) async fn startup(ui: &Desk, cx: &mut Cx, root: &Path, idle: bool) -> Result<()> {
    let start = Instant::now();
    let host = targets::Target::Field {
        index: 3,
        focused: true,
    };
    // A visible and focused host field must have reached the paint callback.
    while ui.read_with(cx, |d, _| d.profiles.busy)? || targets::center(cx, host).is_err() {
        ensure!(
            start.elapsed() < Duration::from_secs(15),
            "first interactive frame timed out"
        );
        cx.background_executor()
            .timer(Duration::from_millis(1))
            .await;
    }
    let key = Keystroke::parse("x")?;
    ensure!(
        cx.update(|w, cx| w.dispatch_keystroke(key, cx))?,
        "first key not handled"
    );
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    ui.update_in(cx, |d, w, cx| {
        ensure!(
            d.tabs.is_empty() && d.profiles.book.entries().is_empty(),
            "unexpected saved sessions"
        );
        let field = &d.profiles.editor.host;
        ensure!(
            field.read(cx).text() == "x",
            "first key did not reach the form"
        );
        field.update(cx, |f, cx| f.set("", cx));
        let viewport = w.viewport_size();
        let details = format!(
            "{now}\t{}\t{}\t{}\t{}\n",
            f32::from(viewport.width),
            f32::from(viewport.height),
            w.scale_factor(),
            crate::desktop::available(cx)
        );
        fs::write(root.join("started.tmp"), details)?;
        fs::rename(root.join("started.tmp"), root.join("started.tsv"))?;
        Ok::<_, anyhow::Error>(())
    })??;
    if idle {
        // No per-frame poller or sampling inside the app. Leave time for
        // the external monitor's warm-up and 5-minute sampling window.
        cx.background_executor()
            .timer(Duration::from_secs(365))
            .await;
        ensure!(
            ui.read_with(cx, |d, _| d.tabs.is_empty())?,
            "unexpected session during idle probe"
        );
        fs::write(root.join("idle.passed"), "single empty workspace")?;
    }
    Ok(())
}
