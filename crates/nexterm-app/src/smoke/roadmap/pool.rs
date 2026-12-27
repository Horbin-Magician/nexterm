//! Three live SSH sessions compete for a two-slot process-wide transfer pool.
use super::super::{Ui, files::progress, until_root};
use super::*;
use crate::{files::Status, workspace::notifications};
use nexterm_session::scheduler::TRANSFERS;
use targets::{Target::Button, click};

async fn begin(tab: &Ui, cx: &mut Cx, root: &Path, name: &str) -> Result<()> {
    tab.update_in(cx, |t, _, cx| {
        t.transfer(root.join(name), None)?;
        cx.notify();
        Ok::<_, anyhow::Error>(())
    })??;
    Ok(())
}
async fn reported(tab: &Ui, cx: &mut Cx, status: Status) -> Result<()> {
    until(tab, cx, "transfer report", |t| {
        t.files.report.as_ref().is_some_and(|r| r.status == status)
    })
    .await
}
pub(in crate::smoke) async fn check(ui: &Desk, cx: &mut Cx, root: &Path, out: &Path) -> Result<()> {
    ensure!(
        TRANSFERS.counts() == (0, 0, 2),
        "two slots expected at startup"
    );
    let mut tabs = Vec::new();
    for _ in 0..3 {
        run(ui, cx, root, out, true, false).await?;
        let tab = active(ui, cx)?;
        until(&tab, cx, "ready for transfer", |t| {
            t.phase == Phase::Live && t.files.directory.is_some()
        })
        .await?;
        tabs.push(tab);
    }
    let (a, b, c) = (&tabs[2], &tabs[0], &tabs[1]);
    super::super::show_files(a, cx).await?;
    click(cx, Button("checked-transfers")).await?;
    begin(a, cx, root, "a.bin").await?;
    progress(a, cx).await?;
    begin(b, cx, root, "b.bin").await?;
    progress(b, cx).await?;
    begin(c, cx, root, "c.bin").await?;
    until_root(ui, cx, "two active, one waiting", |_| {
        TRANSFERS.counts() == (2, 1, 2)
            && root.join("busy-a").is_file()
            && root.join("busy-b").is_file()
    })
    .await?;
    ensure!(!root.join("busy-c").exists() && c.read_with(cx, |t, _| t.files.progress().is_none())?);
    ui.update_in(cx, |d, w, cx| d.request_close(None, w, cx))?;
    ensure!(ui.read_with(cx, |d, cx| {
        d.confirmation.is_some()
            && d.tabs
                .iter()
                .map(|t| t.read(cx).files.outstanding())
                .sum::<usize>()
                == 3
    })?);
    capture(cx, out, "two-and-one.png").await?;
    press(cx, "escape").await?;
    click(cx, Button("pause-file")).await?;
    fs::remove_file(root.join("gate-a"))?;
    reported(a, cx, Status::Paused).await?;
    progress(c, cx).await?;
    until_root(ui, cx, "c takes free slot", |_| {
        TRANSFERS.counts() == (2, 0, 2) && root.join("busy-c").exists()
    })
    .await?;
    ensure!(ui.read_with(cx, |_, cx| notifications::count(cx) == 0)?);
    fs::remove_file(root.join("gate-b"))?;
    reported(b, cx, Status::Failed).await?;
    ensure!(
        ui.read_with(cx, |_, cx| notifications::count(cx) == 1)?,
        "expected one failure notification"
    );

    // No desktop notification may escape the lock, even though the
    // transfer itself is allowed to finish in the background.
    let mac = cfg!(target_os = "macos");
    let pass = "temporary-lock";
    press(cx, if mac { "cmd-shift-k" } else { "ctrl-shift-k" }).await?;
    text(cx, pass).await?;
    press(cx, "tab").await?;
    text(cx, pass).await?;
    press(cx, if mac { "cmd-enter" } else { "ctrl-enter" }).await?;
    until_root(ui, cx, "lock", |d| d.locked).await?;
    fs::remove_file(root.join("gate-c"))?;
    reported(c, cx, Status::Success).await?;
    ensure!(
        ui.read_with(cx, |d, cx| d.locked && notifications::count(cx) == 1)?,
        "notification while locked"
    );
    text(cx, pass).await?;
    press(cx, "enter").await?;
    until_root(ui, cx, "unlock", |d| !d.locked).await?;
    click(cx, Button("resume-file")).await?;
    reported(a, cx, Status::Success).await?;
    ensure!(ui.read_with(cx, |d, cx| {
        notifications::count(cx) == 2
            && d.tabs
                .iter()
                .all(|t| t.read(cx).phase == Phase::Live && !t.read(cx).files.busy())
    })?);
    ensure!(TRANSFERS.counts() == (0, 0, 2), "pool leak");
    fs::write(
        root.join("m8-pool.passed"),
        "M8 three sessions / two slots, waiting count, close guard, pause releases slot, disk full isolated, two notifications, locked completion silent, resume and drain",
    )?;
    Ok(())
}
