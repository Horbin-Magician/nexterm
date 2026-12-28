//! Release-only measurements driven by tests/quality.py in isolated roots.
//! Time real GPUI keystrokes on the local PTY, and load a loopback SSH stream.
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

use super::{
    Phase, Ui, active, press, run, settle, text, until, until_root, wait_for, wait_with_limit,
};
use nexterm_session::{Input, Pattern, ViewAction};
use std::fmt::Write as _;

pub(super) async fn echo(ui: &Desk, cx: &mut Cx, root: &Path, out: &Path) -> Result<()> {
    until_root(ui, cx, "empty book", |d| !d.profiles.busy).await?;
    let path = out.join(if cfg!(windows) {
        "key_echo.exe"
    } else {
        "key_echo"
    });
    ensure!(path.is_absolute() && path.is_file());
    press(
        cx,
        if cfg!(target_os = "macos") {
            "cmd-shift-u"
        } else {
            "ctrl-shift-u"
        },
    )
    .await?;
    text(cx, root.to_str().unwrap()).await?;
    press(cx, "shift-tab").await?;
    text(cx, path.to_str().unwrap()).await?;
    press(
        cx,
        if cfg!(target_os = "macos") {
            "cmd-enter"
        } else {
            "ctrl-enter"
        },
    )
    .await?;
    until_root(ui, cx, "local tab", |d| d.tabs.len() == 1).await?;
    let tab = &active(ui, cx)?;
    wait_for(tab, cx, "native echo ready", |t| {
        t.local.is_some()
            && t.surface
                .painted
                .as_ref()
                .is_some_and(|(frame, _)| frame.text().contains("probe-ready"))
    })
    .await?;
    let active_start = cx.update(|w, _| w.is_window_active())?;
    let mut data = String::from("sample\tms\n");
    let mut latencies = Vec::with_capacity(100);
    for i in 0..100 {
        // Vary the inter-key interval so input isn't phase-locked to vsync.
        cx.background_executor()
            .timer(Duration::from_millis(21 + 17 * i % 29))
            .await;
        let expected = format!("local-{i:03}=x");
        let key = Keystroke::parse("x")?;
        let start = Instant::now();
        ensure!(cx.update(|w, cx| w.dispatch_keystroke(key, cx))?);
        wait_for(tab, cx, "local paint", |t| {
            t.surface
                .painted
                .as_ref()
                .is_some_and(|(frame, _)| frame.text().contains(&expected))
        })
        .await?;
        let elapsed = tab
            .read_with(cx, |t, _| t.surface.painted.as_ref().unwrap().1 - start)?
            .as_secs_f64()
            * 1000.;
        writeln!(data, "{i}\t{elapsed:.3}")?;
        latencies.push(elapsed);
    }
    let active_end = cx.update(|w, _| w.is_window_active())?;
    fs::write(out.join("echo.tsv"), data)?;
    latencies.sort_by(f64::total_cmp);
    press(cx, "q").await?;
    until(tab, cx, "local exit", |t| t.phase == Phase::Closed).await?;
    fs::write(
        root.join("echo.passed"),
        format!(
            "Q03 native PTY echo n=100 p50={:.3}ms p95={:.3}ms max={:.3}ms pass={} active_start={active_start} active_end={active_end}",
            latencies[49],
            latencies[94],
            latencies[99],
            latencies[94] < 16.
        ),
    )?;
    Ok(())
}

fn trace_positions(
    path: &Path,
    begin: Instant,
    duration: Duration,
    trace: Vec<(usize, Instant)>,
) -> Result<(usize, Duration)> {
    let mut previous = begin;
    let mut data = String::from("offset\telapsed_ms\tgap_ms\n");
    let mut max_gap = Duration::ZERO;
    let mut count = 0;
    for (line, at) in trace {
        if line == 0 || at < begin || at > begin + duration {
            continue;
        }
        let gap = at - previous;
        previous = at;
        max_gap = max_gap.max(gap);
        count += 1;
        writeln!(
            data,
            "{line}\t{:.3}\t{:.3}",
            (at - begin).as_secs_f64() * 1000.,
            gap.as_secs_f64() * 1000.
        )?;
    }
    max_gap = max_gap.max(begin + duration - previous);
    fs::write(path, data)?;
    Ok((count, max_gap))
}

// Isolate this clock to the test input generator. Both thread::sleep
// and mach_wait_until often coalesced 8 ms ticks into 70 ms waits on
// the hosted Mac. Request a low-leeway timer without spinning or changing
// the priority of any thread. Keep one queue per 30 s trace.
#[cfg(target_os = "macos")]
fn wheel_timer() -> std::io::Result<impl Fn(Instant) -> std::io::Result<()>> {
    use std::{
        io,
        os::fd::{AsRawFd, FromRawFd, OwnedFd},
        ptr,
    };
    // SAFETY: kqueue takes no arguments and returns a new descriptor or -1.
    let fd = unsafe { libc::kqueue() };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the fresh descriptor has no other owner.
    let queue = unsafe { OwnedFd::from_raw_fd(fd) };
    Ok(move |target: Instant| {
        loop {
            let delay = target.saturating_duration_since(Instant::now());
            if delay.is_zero() {
                return Ok(());
            }
            let tick = libc::kevent64_s {
                ident: 1,
                filter: libc::EVFILT_TIMER,
                flags: libc::EV_ADD | libc::EV_ONESHOT,
                fflags: libc::NOTE_NSECONDS | libc::NOTE_CRITICAL,
                data: i64::try_from(delay.as_nanos()).expect("8 ms tick"),
                udata: 0,
                ext: [0; 2],
            };
            let mut event = tick;
            // SAFETY: queue lives across the call. The input and output each
            // point to one distinct event. A null timeout waits for the timer.
            let result = unsafe {
                libc::kevent64(queue.as_raw_fd(), &tick, 1, &mut event, 1, 0, ptr::null())
            };
            if result < 0 {
                let error = io::Error::last_os_error();
                if error.kind() != io::ErrorKind::Interrupted {
                    return Err(error);
                }
            } else if result == 1 && event.flags & libc::EV_ERROR != 0 {
                return Err(io::Error::from_raw_os_error(event.data as i32));
            }
        }
    })
}

// Measure actual distinct painted scroll positions. Do not count queued
// wheel events, draws of the same frame or unrelated UI repaints.
async fn scrolling(ui: &Desk, tab: &Ui, cx: &mut Cx, out: &Path) -> Result<String> {
    tab.update_in(cx, |t, _, _| {
        t.surface.scroll_trace = Some(crate::terminal_view::ScrollTrace {
            received: Vec::with_capacity(4096),
            painted: Vec::with_capacity(4096),
        })
    })?;
    let point = tab
        .read_with(cx, |t, _| t.surface.grid)?
        .ok_or_else(|| anyhow::anyhow!("terminal not painted before scrolling"))?
        .point(4, 5);
    let runtime = ui.read_with(cx, |d, _| d.runtime.clone())?;
    let mut events = Vec::with_capacity(4096);
    // Keep the input clock independent of the foreground executor and
    // compositor. One waiting tick at most, never replay a delayed burst.
    let (tx, mut rx) = tokio::sync::mpsc::channel::<Instant>(1);
    #[cfg(target_os = "macos")]
    let wait_for_wheel = wheel_timer()?;
    #[cfg(not(target_os = "macos"))]
    let wait_for_wheel = |target: Instant| {
        std::thread::sleep(target.saturating_duration_since(Instant::now()));
        Ok::<_, std::io::Error>(())
    };
    let active_start = cx.update(|w, _| w.is_window_active())?;
    fs::write(out.join("scroll-start"), [])?;
    let begin = Instant::now();
    let duration = Duration::from_secs(30);
    // The Windows async timer can round 8 ms to a ~16 ms timeout.
    // Do not change the system clock resolution or spin the CPU.
    let source = runtime.spawn_blocking(move || {
        let mut next = begin;
        let period = Duration::from_millis(8);
        let mut produced = 0;
        loop {
            wait_for_wheel(next)?;
            let at = Instant::now();
            next += period;
            if next <= at {
                next = at + period;
            }
            if at >= begin + duration || tx.is_closed() {
                break;
            }
            produced += 1;
            let _ = tx.try_send(at);
        }
        Ok::<_, std::io::Error>(produced)
    });
    while let Some(tick) = rx.recv().await {
        let sent = Instant::now();
        if sent >= begin + duration {
            break;
        }
        super::terminal::wheel(cx, point, 1., gpui::Modifiers::default())?;
        events.push((tick, sent));
    }
    let produced = source.await??;
    let active_end = cx.update(|w, _| w.is_window_active())?;
    let trace = tab.update_in(cx, |t, _, _| t.surface.scroll_trace.take().unwrap())?;
    let delivered = events.len();
    let mut inputs = String::from("generated_ms\tdispatched_ms\n");
    for (tick, sent) in events {
        writeln!(
            inputs,
            "{:.3}\t{:.3}",
            (tick - begin).as_secs_f64() * 1e3,
            (sent - begin).as_secs_f64() * 1e3
        )?;
    }
    fs::write(out.join("wheel.tsv"), inputs)?;
    let (received, max_delay) =
        trace_positions(&out.join("received.tsv"), begin, duration, trace.received)?;
    let (count, max_gap) =
        trace_positions(&out.join("scroll.tsv"), begin, duration, trace.painted)?;
    ensure!(count > 0 && received > 0, "no scroll frames");
    Ok(format!(
        "Q03 scroll frames={count} seconds=30 fps={:.2} longest={:.2}ms pass={} wheel_inputs={delivered}/{produced} received={received} longest_receive_gap={:.2}ms active_start={active_start} active_end={active_end}",
        count as f64 / 30.,
        max_gap.as_secs_f64() * 1000.,
        count >= 1800,
        max_delay.as_secs_f64() * 1000.
    ))
}

pub(super) async fn output(ui: &Desk, cx: &mut Cx, root: &Path, out: &Path) -> Result<()> {
    run(ui, cx, root, out, true, false).await?;
    let tab = &active(ui, cx)?;
    wait_for(tab, cx, "active terminal", |t| {
        t.phase == Phase::Live && t.files.directory.is_some()
    })
    .await?;
    tab.update_in(cx, |t, _, cx| {
        t.files.hidden = true;
        t.surface.test_clipboard = Some(String::new());
        cx.notify();
    })?;
    settle(cx).await;
    let mac = cfg!(target_os = "macos");
    let find = if mac { "cmd-f" } else { "ctrl-shift-f" };
    text(cx, "q05-stream").await?;
    let started = Instant::now();
    press(cx, "enter").await?;
    wait_for(tab, cx, "first 4000 lines", |t| {
        t.frame.as_ref().is_some_and(|f| f.history >= 4000)
    })
    .await?;
    press(cx, find).await?;
    text(cx, "q05-000143").await?;
    let requested = Instant::now();
    wait_for(tab, cx, "match during output", |t| {
        t.find_status() == "1 / 1" && t.find_is_snapshot()
    })
    .await?;
    let latency = requested.elapsed().as_millis();
    targets::click(cx, targets::Target::Button("find-copy")).await?;
    ensure!(tab.read_with(cx, |t, _| t.surface.test_clipboard.as_deref()
        == Some("q05-000143"))?);
    press(cx, if mac { "cmd-a" } else { "ctrl-a" }).await?;
    text(cx, "q05-").await?;
    super::composition_key(cx, "escape")?;
    ensure!(tab.read_with(cx, |t, _| !t.find_open())?);
    tab.update_in(cx, |t, _, _| t.send(Input::View(ViewAction::PageUp)))?;
    wait_for(tab, cx, "scroll in stream", |t| {
        t.frame.as_ref().is_some_and(|f| f.offset > 0)
    })
    .await?;
    tab.update_in(cx, |t, _, _| t.send(Input::View(ViewAction::Bottom)))?;
    wait_for(tab, cx, "return live", |t| {
        t.frame.as_ref().is_some_and(|f| f.offset == 0)
    })
    .await?;
    wait_with_limit(tab, cx, "full history", Duration::from_secs(62), |t| {
        t.frame.as_ref().is_some_and(|f| f.history == 100_000)
    })
    .await?;
    // Keep this search open. At quiescence it must automatically update
    // to the final revision and jump to a row that survived eviction.
    press(cx, find).await?;
    text(cx, "q05-090000").await?;
    wait_for(tab, cx, "late match", |t| {
        t.find_status() == "1 / 1" && t.find_is_snapshot()
    })
    .await?;
    ensure!(
        !root.join("stream-seconds").exists(),
        "match starved until stream ended"
    );
    wait_with_limit(
        tab,
        cx,
        "automatic refresh after output",
        Duration::from_secs(21),
        |t| {
            root.join("stream-seconds").exists()
                && !t.find_is_snapshot()
                && t.find_status() == "1 / 1"
                && t.frame
                    .as_ref()
                    .is_some_and(|f| f.text().contains("q05-090000"))
        },
    )
    .await?;
    // Inspect the fixed geometry at saturation. Closing the find bar
    // grows the viewport and legitimately moves history rows into view.
    tab.update_in(cx, |t, _, _| t.send(Input::View(ViewAction::Bottom)))?;
    wait_for(tab, cx, "last painted line", |t| {
        t.surface
            .painted
            .as_ref()
            .is_some_and(|(f, _)| f.text().contains("q05-complete"))
    })
    .await?;
    let elapsed = started.elapsed().as_secs_f64();
    let (tx, rx) = tokio::sync::oneshot::channel();
    let (history, rows, cols) = tab.read_with(cx, |t, _| {
        t.session.as_ref().unwrap().send(Input::Snapshot(tx))?;
        let f = t.frame.as_ref().unwrap();
        Ok::<_, anyhow::Error>((f.history, f.size.rows(), f.size.cols()))
    })??;
    ensure!(
        history == 100_000 && cols > 80,
        "unexpected geometry {cols}x{rows}, history {history}"
    );
    let snapshot = rx.await?.map_err(anyhow::Error::msg)?;
    let count = cx
        .background_executor()
        .spawn(async move {
            let pattern = Pattern::new(r"^q05-[0-9]{6} [0-9]{69}$", true, true)
                .map_err(anyhow::Error::msg)?;
            let hits = snapshot.find(&pattern, || false).unwrap();
            let count = hits.matches.len();
            ensure!(
                count >= history && count <= history + rows as usize,
                "only {count} numbered 80-column rows retained"
            );
            for (i, m) in hits.matches.iter().enumerate() {
                let n = 120_000 - count + i;
                let expected = format!("q05-{n:06} {n:069}");
                ensure!(snapshot.matched_text(m) == Some(&expected), "gap at {n}");
            }
            Ok::<_, anyhow::Error>(count)
        })
        .await?;
    let summary = format!(
        "Q05 120000 rows x 80 columns in {}s, checked {count} consecutive rows through 119999, {cols}x{rows}, history={history}, first search={latency}ms, refreshed in {elapsed:.3}s",
        fs::read_to_string(root.join("stream-seconds"))?
    );
    fs::write(out.join("stream.txt"), &summary)?;
    press(cx, "escape").await?;
    settle(cx).await;
    ensure!(
        tab.read_with(cx, |t, _| t.frame.as_ref().is_some_and(|f| f.history
            + f.size.rows() as usize
            == history + rows as usize))?,
        "find bar resize lost retained rows"
    );
    ensure!(
        tab.update_in(cx, |t, w, _| !t.find_open() && t.focus.is_focused(w))?,
        "focus not restored after search"
    );
    let scroll = scrolling(ui, tab, cx, out).await?;
    fs::write(out.join("scroll.txt"), &scroll)?;
    tab.update_in(cx, |t, _, _| t.send(Input::View(ViewAction::Bottom)))?;
    wait_for(tab, cx, "back at prompt", |t| {
        t.surface
            .painted
            .as_ref()
            .is_some_and(|(f, _)| f.offset == 0 && f.text().contains("q05-complete"))
    })
    .await?;
    super::files::shell(tab, cx, "echo responsive", "reply=responsive").await?;
    text(cx, "exit").await?;
    press(cx, "enter").await?;
    until(tab, cx, "stream exit", |t| t.phase == Phase::Closed).await?;
    fs::write(root.join("output.passed"), format!("{summary}\n{scroll}"))?;
    Ok(())
}

/// OpenSSH in the restricted QEMU guest. The shell must evaluate printf:
/// terminal echo of the command itself never contains the expected marker.
pub(super) async fn linux(ui: &Desk, cx: &mut Cx, root: &Path, out: &Path) -> Result<()> {
    use super::files;
    use crate::files::Status;
    run(ui, cx, root, out, true, false).await?;
    let tab = &active(ui, cx)?;
    files::directory(tab, cx, "/home/demo").await?;
    // Use the same pane layout for the idle and both transfer samples.
    super::show_files(tab, cx).await?;
    let expected = fs::read_to_string(root.join("expected"))?;
    let mut data = String::from("phase\tindex\tmilliseconds\n");
    let mut summary =
        String::from("Q04 OpenSSH over the isolated virtual NIC (TCG), 64 MiB per direction\n");
    for phase in ["idle", "upload", "download"] {
        let started = Instant::now();
        match phase {
            "upload" => files::pick(tab, cx, Some(root.join("payload.bin")), None).await?,
            "download" => {
                files::pick(
                    tab,
                    cx,
                    Some(root.join("download.bin")),
                    Some("payload.bin"),
                )
                .await?
            }
            _ => {}
        }
        if phase != "idle" {
            files::progress(tab, cx).await?;
        }
        let stats = super::sample_replies(tab, &[tab], cx, phase, &mut data, |token| {
            format!("printf 'reply=%s\\n' '{token}'")
        })
        .await?;
        summary.push_str(&stats);
        fs::write(out.join("linux.tsv"), &data)?;
        if phase != "idle" {
            wait_with_limit(tab, cx, "OpenSSH transfer", Duration::from_secs(150), |t| {
                !t.files.transferring()
            })
            .await?;
            files::report(tab, cx, Status::Success).await?;
            writeln!(summary, "{phase} {:.3}s", started.elapsed().as_secs_f64())?;
            files::shell(tab, cx, "sha256sum payload.bin", &expected).await?;
        }
    }
    text(cx, "exit").await?;
    press(cx, "enter").await?;
    until(tab, cx, "OpenSSH exit", |t| t.phase == Phase::Closed).await?;
    fs::write(
        root.join("linux.passed"),
        format!("{summary}SHA-256 {expected}"),
    )?;
    Ok(())
}
