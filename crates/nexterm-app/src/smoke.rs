//! Only compiled with ui-smoke. The launcher generates a disposable local
//! SSH server, credentials, paths and binary test file for this run.
use anyhow::{Result, bail, ensure};
use gpui::{prelude::*, *};
use nexterm_session::{
    Input, Trust,
    profile::{Method, Profile, ProfileId},
};
use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};

use crate::{
    tab::{Login, Phase, Tab, Target},
    workspace::Workspace,
};

mod files;
mod profiles;
mod quality;
mod roadmap;
mod tabs;
pub(crate) mod targets;
mod terminal;

/// Redirect the entire profile store before loading or drawing the first
/// page. No local configuration participates in automated tests or demos.
pub(super) fn test_directory() -> Option<std::path::PathBuf> {
    let args = std::env::args_os().collect::<Vec<_>>();
    let [_, mode, root, _] = args.as_slice() else {
        return None;
    };
    matches!(
        mode.to_str()?,
        "--demo"
            | "--quality-echo"
            | "--quality-output"
            | "--quality-linux"
            | "--quality-start"
            | "--quality-idle"
            | "--bench"
            | "--smoke"
            | "--m5"
            | "--m6"
            | "--m7"
            | "--m7-mfa"
            | "--m6-production"
            | "--m9-events"
            | "--m8-pool"
            | "--m7-outage"
            | "--m6-organize"
            | "--m11-language"
            | "--native-window"
            | "--m11-tray"
            | "--m11-update"
            | "--m11-recover"
            | "--m11-link"
            | "--m11-backup"
            | "--m10"
            | "--m9-startup"
            | "--m9"
            | "--m8-manage"
            | "--m8-resume"
            | "--m7-lock"
            | "--m7-config"
            | "--m7-retry"
            | "--m6-restore"
            | "--terminal"
            | "--terminal-linux"
            | "--terminal-demo"
            | "--file-demo"
            | "--file-check"
            | "--file-linux"
            | "--file-large"
            | "--tabs-soak"
            | "--tabs-check"
            | "--tabs-restore"
            | "--tabs-bench"
            | "--tabs-lists"
            | "--tabs-linux"
            | "--tabs-demo"
            | "--profile-save"
            | "--profile-run"
            | "--profile-check"
            | "--profile-invalid"
            | "--profile-many"
            | "--profile-demo-check"
            | "--profile-demo"
    )
    .then(|| root.into())
}

pub(super) fn background_run() -> bool {
    std::env::var_os("NEXTERM_SMOKE_BACKGROUND").is_some()
        && test_directory().is_some()
        && std::env::args_os()
            .nth(1)
            .is_some_and(|m| !m.to_string_lossy().ends_with("-demo"))
}

pub fn start(window: &Window, cx: &mut Context<Workspace>) {
    let args = std::env::args_os().collect::<Vec<_>>();
    let [_, mode, root, output] = args.as_slice() else {
        return;
    };
    let demo = mode == "--demo"
        || mode == "--tabs-demo"
        || mode == "--profile-demo"
        || mode == "--terminal-demo"
        || mode == "--file-demo";
    let bench = mode == "--bench";
    // External platform events drive this test. Only the profile root and
    // local file panel start directory are redirected by the test build.
    if test_directory().is_none() || mode == "--native-window" {
        return;
    }
    let mode = mode.to_string_lossy().into_owned();
    let root = std::path::PathBuf::from(root);
    let output = std::path::PathBuf::from(output);
    cx.set_global(targets::Frames::default());
    cx.spawn_in(window, async move |ui, cx| {
        if std::env::var_os("NEXTERM_SMOKE_COMPACT").is_some()
            && background_run()
            && (!mode.starts_with("--quality-") || mode == "--quality-linux")
            && !mode.ends_with("-restore")
        {
            let _ = cx.update(|w, _| w.resize(size(px(1024.), px(653.))));
            settle(cx).await;
        }
        let result = if matches!(mode.as_str(), "--quality-start" | "--quality-idle") {
            quality::startup(&ui, cx, &root, mode == "--quality-idle").await
        } else if mode == "--quality-echo" {
            quality::echo(&ui, cx, &root, &output).await
        } else if mode == "--quality-linux" {
            quality::linux(&ui, cx, &root, &output).await
        } else if mode == "--quality-output" {
            quality::output(&ui, cx, &root, &output).await
        } else if mode == "--m5" {
            roadmap::terminal(&ui, cx, &root, &output).await
        } else if mode == "--m7-retry" {
            roadmap::retry(&ui, cx, &root, &output).await
        } else if mode == "--m7-config" {
            roadmap::config(&ui, cx, &root, &output).await
        } else if mode == "--m7-lock" {
            roadmap::lock(&ui, cx, &root, &output).await
        } else if mode == "--m8-resume" {
            roadmap::resume(&ui, cx, &root, &output).await
        } else if mode == "--m8-manage" {
            roadmap::manage(&ui, cx, &root, &output).await
        } else if mode == "--m9" {
            roadmap::commands(&ui, cx, &root, &output).await
        } else if mode == "--m9-startup" {
            roadmap::startup(&ui, cx, &root, &output).await
        } else if mode == "--m10" {
            roadmap::operate(&ui, cx, &root, &output).await
        } else if mode == "--m11-backup" {
            roadmap::backup(&ui, cx, &root, &output).await
        } else if mode == "--m11-link" {
            roadmap::link(&ui, cx, &root, &output).await
        } else if mode == "--m11-recover" {
            roadmap::interruption(&ui, cx, &root, &output).await
        } else if mode == "--m11-update" {
            roadmap::updater(&ui, cx, &root, &output).await
        } else if mode == "--m11-tray" {
            roadmap::tray(&ui, cx, &root, &output).await
        } else if mode == "--m11-language" {
            roadmap::language(&ui, cx, &root, &output).await
        } else if mode == "--m6-organize" {
            roadmap::organization::run(&ui, cx, &root, &output).await
        } else if mode == "--m7-outage" {
            roadmap::outage(&ui, cx, &root, &output).await
        } else if mode == "--m8-pool" {
            roadmap::pool::check(&ui, cx, &root, &output).await
        } else if mode == "--m9-events" {
            roadmap::events::check(&ui, cx, &root, &output).await
        } else if mode == "--m6-production" {
            roadmap::production::run(&ui, cx, &root, &output).await
        } else if mode == "--m7-mfa" {
            roadmap::mfa(&ui, cx, &root, &output).await
        } else if mode == "--m7" {
            roadmap::local(&ui, cx, &root, &output).await
        } else if mode == "--m6" || mode == "--m6-restore" {
            roadmap::panes(&ui, cx, &root, &output, mode == "--m6-restore").await
        } else if mode.starts_with("--tabs-") {
            tabs::run(&mode, &ui, cx, &root, &output).await
        } else if mode.starts_with("--file-") {
            files::run(&mode, &ui, cx, &root, &output).await
        } else if mode.starts_with("--terminal") {
            terminal::run(&mode, &ui, cx, &root, &output).await
        } else if mode.starts_with("--profile-") {
            profiles::run(&mode, &ui, cx, &root, &output).await
        } else {
            run(&ui, cx, &root, &output, demo, bench).await
        };
        if let Err(err) = &result {
            eprintln!("GUI smoke failure: {err:#}");
            // GUI subsystem executables may not have a console on Windows.
            // The report stays in the isolated smoke output directory.
            let _ = fs::write(output.join("failure.txt"), format!("{err:#}"));
        }
        // M4's main scenario must exit through Workspace's real shutdown
        // path with two uploads still running. Never short-circuit it here.
        if result.is_err() || (!demo && mode != "--tabs-check") {
            let _ = cx.update(|_, cx| cx.quit());
        }
    })
    .detach();
}

type Desk = WeakEntity<Workspace>;
type Ui = WeakEntity<Tab>;

fn active(ui: &Desk, cx: &mut Cx) -> Result<Ui> {
    ui.read_with(cx, |ui, cx| ui.active(cx).map(|tab| tab.downgrade()))?
        .ok_or_else(|| anyhow::anyhow!("no active tab"))
}

async fn until_root(
    ui: &Desk,
    cx: &mut Cx,
    name: &str,
    ok: impl Fn(&Workspace) -> bool,
) -> Result<()> {
    let start = Instant::now();
    loop {
        if ui.read_with(cx, |ui, _| ok(ui))? {
            return Ok(());
        }
        if start.elapsed().as_secs() >= 15 {
            let message = ui.read_with(cx, |ui, _| {
                ui.profiles
                    .error
                    .as_ref()
                    .map(|e| e.message.clone())
                    .or_else(|| ui.profiles.load_error.clone())
            })?;
            bail!("timeout at {name} {message:?}");
        }
        cx.background_executor()
            .timer(Duration::from_millis(15))
            .await;
    }
}
type Cx = AsyncWindowContext;

async fn until(ui: &Ui, cx: &mut Cx, name: &str, ok: impl Fn(&Tab) -> bool) -> Result<()> {
    let start = Instant::now();
    loop {
        if ui.read_with(cx, |app, _| ok(app))? {
            return Ok(());
        }
        if start.elapsed().as_secs() >= 15 {
            let status = ui.read_with(cx, |app, _| {
                app.retry_error
                    .as_ref()
                    .or(app.message.as_ref())
                    .or(app.files.error.as_ref())
                    .cloned()
                    .unwrap_or_default()
            })?;
            bail!("timeout at {name} {status}");
        }
        cx.background_executor()
            .timer(Duration::from_millis(15))
            .await;
    }
}

async fn settle(cx: &mut Cx) {
    cx.background_executor()
        .timer(Duration::from_millis(95))
        .await;
}

// A 1024 px virtual display may open terminal-only to keep 80 columns.
// Verify that policy before explicitly opening the panel for file controls.
// The compact-first-login regression in tabs.rs tests both states separately.
async fn show_files(tab: &Ui, cx: &mut Cx) -> Result<()> {
    if tab.read_with(cx, |t, _| t.files.hidden)? {
        ensure!(
            tab.update_in(cx, |t, w, _| t.surface.prefer_terminal_only(w))?,
            "unexpectedly hidden SFTP panel in wide viewport"
        );
        targets::click(cx, targets::Target::Button("toggle-files")).await?;
        until(tab, cx, "file pane visible and resized", |t| {
            !t.files.hidden
                && t.surface.size.is_some()
                && t.surface
                    .painted
                    .as_ref()
                    .is_some_and(|(frame, _)| Some(frame.size) == t.surface.size)
        })
        .await?;
        settle(cx).await;
    }
    Ok(())
}

async fn press(cx: &mut Cx, key: &'static str) -> Result<()> {
    settle(cx).await;
    let stroke = Keystroke::parse(key)?;
    ensure!(
        cx.update(|w, cx| w.dispatch_keystroke(stroke, cx))?,
        "key not handled: {key}"
    );
    Ok(())
}

// Leave the keystroke to the platform input method. Do not synthesize
// committed characters for unhandled keys during preedit.
fn composition_key(cx: &mut Cx, key: &'static str) -> Result<()> {
    let keystroke = Keystroke::parse(key)?;
    cx.update(|w, cx| {
        w.dispatch_event(
            PlatformInput::KeyDown(KeyDownEvent {
                keystroke,
                is_held: false,
                prefer_character_input: false,
            }),
            cx,
        )
    })?;
    Ok(())
}

fn release(cx: &mut Cx, key: &'static str) -> Result<()> {
    let keystroke = Keystroke::parse(key)?;
    cx.update(|w, cx| w.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke }), cx))?;
    Ok(())
}

async fn activate(cx: &mut Cx) -> Result<()> {
    press(cx, "space").await?;
    release(cx, "space")
}

async fn text(cx: &mut Cx, value: &str) -> Result<()> {
    settle(cx).await;
    type_now(cx, value)
}

fn type_now(cx: &mut Cx, value: &str) -> Result<()> {
    cx.update(|w, cx| {
        for ch in value.chars() {
            let stroke = Keystroke {
                key: ch.to_string(),
                key_char: Some(ch.to_string()),
                ..Default::default()
            };
            ensure!(w.dispatch_keystroke(stroke, cx), "text entry not handled");
        }
        Ok::<_, anyhow::Error>(())
    })?
}

async fn wait_for(
    ui: &Ui,
    cx: &mut AsyncWindowContext,
    name: &str,
    ok: impl Fn(&Tab) -> bool,
) -> Result<()> {
    wait_with_limit(ui, cx, name, Duration::from_secs(12), ok).await
}

async fn wait_with_limit(
    ui: &Ui,
    cx: &mut AsyncWindowContext,
    name: &str,
    limit: Duration,
    ok: impl Fn(&Tab) -> bool,
) -> Result<()> {
    let start = Instant::now();
    loop {
        let ready = ui.read_with(cx, |ui, _| {
            if let Some(e) = ui.message.as_ref().or(ui.files.error.as_ref()) {
                bail!("{name}: {e}");
            }
            if ui.phase == Phase::Closed && !ok(ui) {
                bail!("SSH disconnected during {name}");
            }
            Ok(ok(ui))
        })??;
        if ready {
            return Ok(());
        }
        ensure!(start.elapsed() < limit, "timeout during {name}");
        cx.background_executor()
            .timer(Duration::from_millis(10))
            .await;
    }
}

async fn capture(cx: &mut AsyncWindowContext, output: &Path, filename: &str) -> Result<()> {
    cx.background_executor()
        .timer(Duration::from_millis(220))
        .await;
    let (image, layout) = cx.update(|window, cx| -> Result<_> {
        let image = window.render_to_image()?;
        Ok((image, targets::snapshot(window, cx)?))
    })??;
    ensure!(
        image.width() > 400 && image.height() > 300,
        "invalid window dimensions"
    );
    ensure!(
        image.pixels().any(|p| p[1] > 190 && p[2] > 130),
        "blank frame"
    );
    image.save(output.join(filename))?;
    fs::write(output.join(filename).with_extension("layout.tsv"), layout)?;
    Ok(())
}

async fn run(
    ui: &Desk,
    cx: &mut AsyncWindowContext,
    root: &Path,
    output: &Path,
    demo: bool,
    bench: bool,
) -> Result<()> {
    cx.background_executor()
        .timer(Duration::from_millis(180))
        .await;
    let expected_fingerprint = fs::read_to_string(root.join("fingerprint"))?
        .trim()
        .to_owned();
    let profile = Profile {
        id: ProfileId::new_v4(),
        name: "本机演示".into(),
        group: String::new(),
        host: "127.0.0.1".into(),
        port: fs::read_to_string(root.join("port"))?.trim().parse()?,
        user: "demo".into(),
        auth: Method::Key,
        key_path: Some(root.join("client_key")),
    };
    let profile = if root.join("mfa").exists() {
        Profile {
            auth: Method::Interactive,
            key_path: None,
            ..profile
        }
    } else {
        profile
    };
    let port = profile.port;
    until_root(ui, cx, "empty profiles", |ui| !ui.profiles.busy).await?;
    if !demo && !bench {
        capture(cx, output, "login.png").await?;
        targets::click(cx, targets::Target::Button("save-profile")).await?;
        ensure!(
            ui.read_with(cx, |d, _| d.profiles.error.is_some()
                && d.profiles.book.entries().is_empty())?,
            "missing validation feedback"
        );
        capture(cx, output, "validation.png").await?;
        targets::center(cx, targets::Target::Error("profile"))?;
        let host = ui.read_with(cx, |d, _| d.profiles.editor.host.clone())?;
        targets::click_field(cx, host).await?;
        let form = login_form(ui, cx, root).await?;
        ensure!(
            form.host == profile.host && form.port == port && form.user == profile.user,
            "login field navigation failed"
        );
        cx.update(|w, cx| w.dispatch_keystroke(Keystroke::parse("enter").unwrap(), cx))?;
    } else {
        let target = Target {
            profile,
            ask_secret: false,
            trust: Trust::Pinned(expected_fingerprint.clone()),
        };
        ui.update_in(cx, |ui, w, cx| {
            ui.start_login(
                Login {
                    target,
                    secret: Default::default(),
                },
                w,
                cx,
            )
        })?;
    }
    if demo {
        return Ok(());
    }
    let ui = &active(ui, cx)?;
    if !bench {
        wait_for(ui, cx, "host key prompt", |ui| ui.pending_host.is_some()).await?;
        capture(cx, output, "fingerprint.png").await?;
        // Check the disposable host before allowing the real button click.
        cx.update(|w, cx| w.dispatch_keystroke(Keystroke::parse("enter").unwrap(), cx))?;
        ui.read_with(cx, |ui, _| {
            ensure!(
                ui.pending_host
                    .as_ref()
                    .is_some_and(|key| key.host == "127.0.0.1"
                        && key.port == port
                        && key.fingerprint == expected_fingerprint
                        && key.algorithm == "ssh-ed25519"),
                "wrong fingerprint or endpoint shown"
            );
            ensure!(!root.join("known_hosts").exists(), "saved before consent");
            Ok::<_, anyhow::Error>(())
        })??;
        targets::click(cx, targets::Target::Button("trust-key")).await?;
    }
    wait_for(ui, cx, "open PTY and SFTP", |ui| {
        ui.files.directory.is_some()
            && ui
                .frame
                .as_ref()
                .is_some_and(|f| f.text().contains("你好 123"))
    })
    .await?;
    if bench {
        return benchmark(ui, cx, root, output).await;
    }
    // Compare before opening a possibly hidden file pane changes the width.
    wait_for(ui, cx, "first live viewport", |ui| {
        ui.surface.size.is_some()
            && ui.surface.painted.as_ref().map(|(frame, _)| frame.size) == ui.surface.size
    })
    .await?;
    let first_size = ui.read_with(cx, |ui, _| ui.surface.size.unwrap())?;
    let first_pty = fs::read_to_string(root.join("initial-pty"))?;
    ensure!(
        first_pty == format!("{}x{}", first_size.cols(), first_size.rows()),
        "server opened the PTY at {first_pty}, first viewport was {first_size:?}"
    );
    fs::write(
        output.join("initial-pty.tsv"),
        format!(
            "columns	rows
{}	{}
",
            first_size.cols(),
            first_size.rows()
        ),
    )?;
    println!("First SSH PTY and painted grid agree: {first_pty}");
    show_files(ui, cx).await?;
    ensure!(
        fs::read_to_string(root.join("known_hosts"))?
            .starts_with(&format!("[127.0.0.1]:{port} ssh-ed25519 ")),
        "unknown saved host"
    );
    for (path, entry) in [("/docs", "readme.md"), ("/", "欢迎.txt")] {
        ui.update_in(cx, |ui, _, cx| {
            ui.list_directory(path.to_string());
            cx.notify();
        })?;
        wait_for(ui, cx, "directory navigation", |ui| {
            ui.files
                .directory
                .as_ref()
                .is_some_and(|dir| dir.path == path && dir.entries.iter().any(|e| e.name == entry))
        })
        .await?;
    }
    wait_for(ui, cx, "initial geometry", |ui| {
        ui.surface.size.is_some()
            && ui.surface.painted.as_ref().map(|(frame, _)| frame.size) == ui.surface.size
    })
    .await?;
    ui.update_in(cx, |ui, _, cx| {
        let result = ui.transfer(root.join("sample.bin"), None);
        cx.notify();
        result
    })??;
    wait_for(ui, cx, "upload started", |ui| ui.files.progress().is_some()).await?;
    let sent = Instant::now();
    cx.update(|window, cx| {
        for key in ["e", "c", "h", "o", "space"] {
            ensure!(
                window.dispatch_keystroke(Keystroke::parse(key)?, cx),
                "unhandled {key}"
            );
        }
        Ok::<_, anyhow::Error>(())
    })??;
    ui.update_in(cx, |ui, w, cx| {
        ui.replace_and_mark_text_in_range(None, "nex", None, w, cx);
        ui.replace_text_in_range(None, "中文回显", w, cx);
    })?;
    cx.update(|w, cx| w.dispatch_keystroke(Keystroke::parse("enter").unwrap(), cx))?;
    wait_for(ui, cx, "IME echo during transfer", |ui| {
        ui.frame.as_ref().is_some_and(|f| {
            f.text().contains("reply=中文回显") && !f.text().contains("nex中文回显")
        })
    })
    .await?;
    ensure!(
        ui.read_with(cx, |ui, _| ui.files.transferring())?,
        "upload ended before echo"
    );
    println!("GPUI key -> remote echo -> frame in {:?}", sent.elapsed());
    wait_for(ui, cx, "uploaded directory entry", |ui| {
        ui.files.directory.as_ref().is_some_and(|d| {
            d.entries
                .iter()
                .any(|e| e.name == "sample.bin" && e.size == Some(2_097_152))
        })
    })
    .await?;
    ui.update_in(cx, |ui, _, cx| {
        let result = ui.transfer(root.join("download.bin"), Some("sample.bin".into()));
        cx.notify();
        result
    })??;
    wait_for(ui, cx, "download", |ui| !ui.files.transferring()).await?;
    ui.update_in(cx, |ui, _, _| ui.send(Input::Text("ls\r".into())))?;
    wait_for(ui, cx, "directory reflected in shell", |ui| {
        ui.frame
            .as_ref()
            .is_some_and(|f| f.text().contains("sample.bin"))
    })
    .await?;
    capture(cx, output, "workspace.png").await?;
    targets::check_workspace(cx, true)?;
    let initial = ui.read_with(cx, |ui, _| ui.surface.size.unwrap())?;
    terminal::zoom_extremes(ui, cx, output).await?;
    cx.update(|w, _| w.resize(size(px(940.), px(600.))))?;
    wait_for(ui, cx, "resize", |ui| {
        ui.surface.size != Some(initial)
            && ui.surface.painted.as_ref().map(|(frame, _)| frame.size) == ui.surface.size
    })
    .await?;
    let size = ui.read_with(cx, |ui, _| ui.surface.size.unwrap())?;
    let expected = format!("size={}x{}", size.rows(), size.cols());
    ui.update_in(cx, |ui, _, _| ui.send(Input::Text("stty size\r".into())))?;
    wait_for(ui, cx, "server-side dimensions", |ui| {
        ui.frame
            .as_ref()
            .is_some_and(|f| f.text().contains(&expected))
    })
    .await?;
    capture(cx, output, "resized.png").await?;
    targets::check_workspace(cx, true)?;
    ensure!(
        ui.read_with(cx, |ui, _| ui.surface.size == Some(size)
            && ui.surface.painted.as_ref().is_some_and(
                |(f, _)| f.size == size && f.text().contains(&expected)
            ))?,
        "local/remote size mismatch after resize"
    );
    ui.update_in(cx, |ui, _, _| ui.send(Input::Text("exit\r".into())))?;
    wait_for(ui, cx, "end session", |ui| ui.phase == Phase::Closed).await?;
    fs::write(
        root.join("passed"),
        format!(
            "{}x{} -> {}x{} (cols × rows), PTY {expected}",
            initial.cols(),
            initial.rows(),
            size.cols(),
            size.rows()
        ),
    )?;
    Ok(())
}

async fn login_form(ui: &Desk, cx: &mut AsyncWindowContext, root: &Path) -> Result<Profile> {
    let port = fs::read_to_string(root.join("port"))?;
    let secret = zeroize::Zeroizing::new(fs::read_to_string(root.join("secret"))?);
    for (i, text) in ["127.0.0.1", &port, "demo", secret.as_str()]
        .into_iter()
        .enumerate()
    {
        if i != 0 {
            cx.update(|w, cx| w.dispatch_keystroke(Keystroke::parse("tab").unwrap(), cx))?;
            cx.background_executor()
                .timer(Duration::from_millis(90))
                .await;
        }
        cx.update(|w, cx| {
            if i == 1 {
                let select_all = if cfg!(target_os = "macos") {
                    "cmd-a"
                } else {
                    "ctrl-a"
                };
                w.dispatch_keystroke(Keystroke::parse(select_all).unwrap(), cx);
            }
            for c in text.chars() {
                let k = Keystroke {
                    key: c.to_string(),
                    key_char: Some(c.to_string()),
                    ..Default::default()
                };
                ensure!(w.dispatch_keystroke(k, cx), "unhandled login text");
            }
            Ok::<_, anyhow::Error>(())
        })??;
    }
    ui.update_in(cx, |ui, _, cx| ui.profiles.editor.profile(cx))?
        .map_err(|e| anyhow::anyhow!(e.message))
}

// Timestamp at the end of the paint callback, not at network receipt.
async fn benchmark(ui: &Ui, cx: &mut AsyncWindowContext, root: &Path, output: &Path) -> Result<()> {
    let mut raw = String::from("phase\tindex\tmilliseconds\n");
    let mut summary = String::new();
    for phase in ["idle", "upload"] {
        if phase == "upload" {
            ui.update_in(cx, |ui, _, cx| {
                ui.transfer(root.join("sample.bin"), None)?;
                cx.notify();
                Ok::<_, anyhow::Error>(())
            })??;
            wait_for(ui, cx, "transfer start", |ui| ui.files.progress().is_some()).await?;
        }
        summary.push_str(&sample_echo(ui, &[ui], cx, phase, &mut raw).await?);
    }
    // This fixture deliberately slows every server write. At 512 packets the
    // Windows timer granularity can stretch the full upload past 16 seconds.
    wait_with_limit(ui, cx, "upload completion", Duration::from_secs(35), |ui| {
        !ui.files.transferring()
    })
    .await?;
    ui.update_in(cx, |ui, _, _| ui.send(Input::Text("exit\r".into())))?;
    wait_for(ui, cx, "end session", |ui| ui.phase == Phase::Closed).await?;
    fs::write(output.join("latency.tsv"), raw)?;
    fs::write(root.join("passed"), summary)?;
    Ok(())
}

async fn sample_echo(
    ui: &Ui,
    sources: &[&Ui],
    cx: &mut Cx,
    phase: &str,
    raw: &mut String,
) -> Result<String> {
    sample_replies(ui, sources, cx, phase, raw, |token| format!("echo {token}")).await
}

async fn sample_replies(
    ui: &Ui,
    sources: &[&Ui],
    cx: &mut Cx,
    phase: &str,
    raw: &mut String,
    request: impl Fn(&str) -> String,
) -> Result<String> {
    let mut values = Vec::new();
    for n in 0..100 {
        let token = format!("{phase}-{n:03}");
        let marker = format!("reply={token}");
        let command = request(&token);
        ensure!(
            !command.contains(&marker),
            "cannot measure the echoed command"
        );
        let start = Instant::now();
        ui.update_in(cx, |ui, w, cx| {
            ui.replace_text_in_range(None, &command, w, cx)
        })?;
        cx.update(|w, cx| w.dispatch_keystroke(Keystroke::parse("enter").unwrap(), cx))?;
        wait_for(ui, cx, "painted reply", |ui| {
            ui.surface
                .painted
                .as_ref()
                .is_some_and(|(f, _)| f.text().contains(&marker))
        })
        .await?;
        let end = ui.read_with(cx, |t, _| t.surface.painted.as_ref().unwrap().1)?;
        for source in sources {
            let busy = source.read_with(cx, |t, _| t.files.transferring())?;
            ensure!(
                busy == (phase != "idle"),
                "unexpected transfer state for sample {n}"
            );
        }
        let milliseconds = (end - start).as_secs_f64() * 1000.;
        values.push(milliseconds);
        raw.push_str(&format!("{phase}\t{n}\t{milliseconds:.3}\n"));
    }
    values.sort_by(f64::total_cmp);
    Ok(format!(
        "{phase} n=100 p50={:.1}ms p95={:.1}ms max={:.1}ms\n",
        values[49], values[94], values[99]
    ))
}
