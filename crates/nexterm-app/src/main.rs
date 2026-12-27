#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod field;
mod files;
mod host_key;
mod profiles;
mod profiles_view;
mod reconnect;
#[cfg(feature = "ui-smoke")]
mod smoke;
mod tab;
mod terminal_view;
mod ui;
mod workspace;

use gpui::{App, Bounds, TitlebarOptions, WindowBounds, WindowOptions, prelude::*, px, size};
use workspace::Workspace;

fn main() -> anyhow::Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(3)
        .enable_all()
        .build()?;
    let handle = runtime.handle().clone();
    gpui_platform::application()
        .with_assets(ui::Icons)
        .run(move |cx: &mut App| {
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            let bounds = Bounds::centered(None, size(px(1120.), px(700.)), cx);
            let options = WindowOptions {
                titlebar: Some(TitlebarOptions {
                    title: Some("Nexterm".into()),
                    ..Default::default()
                }),
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(760.), px(550.))),
                ..Default::default()
            };
            // Native UI regression captures must not take keyboard input
            // away from the desktop while the scripted events are running.
            #[cfg(feature = "ui-smoke")]
            let options = if smoke::background_run() {
                WindowOptions {
                    focus: false,
                    inactive_frame_interval: None,
                    ..options
                }
            } else {
                options
            };
            let activate = options.focus;
            let task = cx.open_window(options, move |window, cx| {
                cx.new(|cx| Workspace::new(handle, window, cx))
            });
            cx.spawn(async move |cx| {
                if let Err(error) = task.await {
                    eprintln!("无法打开 Nexterm 窗口 {error:#}");
                    cx.update(|cx| cx.quit());
                }
            })
            .detach();
            if activate {
                cx.activate(true);
            }
        });
    runtime.shutdown_timeout(std::time::Duration::from_secs(3));
    Ok(())
}
