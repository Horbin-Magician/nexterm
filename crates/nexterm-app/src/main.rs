#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod challenge;
mod field;
mod files;
mod host_key;
mod manager;
mod profiles;
mod profiles_view;
mod reconnect;
#[cfg(feature = "ui-smoke")]
mod smoke;
mod tab;
mod terminal_view;
mod ui;
mod workspace;

use gpui::{App, TitlebarOptions, WindowBounds, WindowOptions, prelude::*, px, size};
use workspace::Workspace;

gpui::actions!(nexterm, [FocusWorkspaceTools, QuitNexterm]);

fn main() -> anyhow::Result<()> {
    if matches!(
        std::env::args_os()
            .nth(1)
            .as_deref()
            .and_then(|s| s.to_str()),
        Some("--version" | "-V")
    ) {
        println!("Nexterm {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(3)
        .enable_all()
        .build()?;
    let handle = runtime.handle().clone();
    gpui_platform::application()
        .with_assets(ui::Icons)
        .run(move |cx: &mut App| {
            workspace::notifications::init(cx);
            // macOS keyboards need a path to local controls without
            // binding a shortcut that applications inside the PTY rely on.
            if cfg!(target_os = "macos") {
                use gpui::{Menu, MenuItem};
                cx.set_menus([
                    Menu::new("Nexterm").items([MenuItem::action("退出 Nexterm", QuitNexterm)]),
                    Menu::new("窗口")
                        .items([MenuItem::action("聚焦工作区工具栏", FocusWorkspaceTools)]),
                ]);
            }
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            let bounds = Workspace::initial_bounds(cx);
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
                    show: std::env::args_os()
                        .nth(1)
                        .is_none_or(|m| m != "--tabs-soak"),
                    inactive_frame_interval: None,
                    ..options
                }
            } else {
                options
            };
            let activate = options.focus;
            let task = cx.open_window(options, move |window, cx| {
                cx.new(|cx| Workspace::new(handle, true, window, cx))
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
