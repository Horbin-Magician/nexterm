#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod challenge;
mod desktop;
mod field;
mod files;
mod host_key;
mod language;
mod launch;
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

use gpui::{
    App, Bounds, Pixels, TitlebarOptions, WindowBounds, WindowOptions, prelude::*, px, size,
};
use workspace::Workspace;

gpui::actions!(
    nexterm,
    [FocusWorkspaceTools, QuitNexterm, HideNexterm, ShowNexterm]
);

fn main() -> anyhow::Result<()> {
    if std::env::args_os().len() == 2 {
        match std::env::args_os()
            .nth(1)
            .as_deref()
            .and_then(|s| s.to_str())
        {
            Some("--version" | "-V") => {
                let kind = if cfg!(feature = "ui-smoke") {
                    " (ui-smoke)"
                } else {
                    ""
                };
                println!("Nexterm {}{kind}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            Some("--help" | "-h") => {
                println!("{}", launch::HELP);
                return Ok(());
            }
            _ => {}
        }
    }
    let initial = launch::initial();
    launch::prepare(&initial);
    language::initialize();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(3)
        .enable_all()
        .build()?;
    let handle = runtime.handle().clone();
    let app = gpui_platform::application().with_assets(ui::Icons);
    #[cfg(target_os = "macos")]
    let mut links = launch::register(&app);
    #[cfg(target_os = "macos")]
    app.on_reopen(|cx| desktop::request(desktop::Command::Show, cx));
    app.run(move |cx: &mut App| {
        cx.on_app_quit(|_| async { nexterm_session::recovery::shutdown() })
            .detach();
        desktop::install(cx);
        workspace::notifications::init(cx);
        install_menus(cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        #[cfg(target_os = "macos")]
        let initial = initial.or_else(|| links.try_recv().ok());
        open(cx, handle.clone(), true, initial);
        #[cfg(target_os = "macos")]
        cx.spawn(async move |cx| {
            while let Some(request) = links.recv().await {
                cx.update(|cx| {
                    // Never replace a running pane or an unsaved editor.
                    if !workspace::lock::active(cx) {
                        open(cx, handle.clone(), false, Some(request));
                    }
                });
            }
        })
        .detach();
    });
    nexterm_session::recovery::shutdown();
    runtime.shutdown_timeout(std::time::Duration::from_secs(3));
    Ok(())
}

fn install_menus(cx: &mut App) {
    // macOS keyboards need a path to local controls without
    // binding a shortcut that applications inside the PTY rely on.
    if cfg!(target_os = "macos") {
        use gpui::{Menu, MenuItem};
        cx.set_dock_menu(vec![MenuItem::action(i18n::t("显示 Nexterm"), ShowNexterm)]);
        cx.set_menus([
            Menu::new("Nexterm").items([
                MenuItem::action(i18n::t("显示 Nexterm"), ShowNexterm),
                MenuItem::action(i18n::t("隐藏窗口，保持连接"), HideNexterm),
                MenuItem::action(i18n::t("退出 Nexterm"), QuitNexterm),
            ]),
            Menu::new(i18n::t("窗口")).items([MenuItem::action(
                i18n::t("聚焦工作区工具栏"),
                FocusWorkspaceTools,
            )]),
        ]);
    }
}

fn window_options(bounds: Bounds<Pixels>) -> WindowOptions {
    WindowOptions {
        titlebar: Some(TitlebarOptions {
            appears_transparent: cfg!(windows),
            title: Some("Nexterm".into()),
            ..Default::default()
        }),
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(760.), px(550.))),
        ..Default::default()
    }
}

fn open(
    cx: &mut App,
    handle: tokio::runtime::Handle,
    primary: bool,
    request: Option<launch::Request>,
) {
    let bounds = Workspace::initial_bounds(cx);
    let options = window_options(bounds);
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
        cx.new(|cx| {
            let mut d = Workspace::new(handle, primary, window, cx);
            d.launch = request;
            d
        })
    });
    cx.spawn(async move |cx| {
        if let Err(error) = task.await {
            eprintln!(
                "{}",
                i18n::fmt!(
                    "无法打开 Nexterm 窗口 {error:#}",
                    "Cannot open Nexterm window {error:#}"
                )
            );
            if primary {
                cx.update(|cx| cx.quit());
            }
        }
    })
    .detach();
    if activate {
        cx.activate(true);
    }
}
