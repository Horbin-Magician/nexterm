//! Native menu and tray callbacks only enqueue actions. All window access,
//! including the ordinary close guards, stays in GPUI's foreground loop.
use crate::workspace::Workspace;
#[cfg(windows)]
use gpui::Window;
use gpui::{App, Global};
use std::sync::Arc;
use tokio::sync::mpsc;
use tray_icon::{
    Icon, TrayIcon, TrayIconBuilder,
    menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
};

#[derive(Clone, Copy)]
pub(crate) enum Command {
    Show,
    Hide,
    Quit,
}

struct Desktop {
    icon: Option<TrayIcon>,
    sender: mpsc::Sender<Command>,
}
impl Global for Desktop {}

pub(crate) fn available(cx: &App) -> bool {
    cx.try_global::<Desktop>().is_some_and(|d| d.icon.is_some())
}

fn menu() -> anyhow::Result<Menu> {
    Ok(Menu::with_items(&[
        &MenuItem::with_id("show", i18n::t("显示 Nexterm"), true, None),
        &MenuItem::with_id("hide", i18n::t("隐藏窗口，保持连接"), true, None),
        &PredefinedMenuItem::separator(),
        &MenuItem::with_id("quit", i18n::t("退出 Nexterm"), true, None),
    ])?)
}

pub(crate) fn refresh_menu(cx: &App) {
    if let Some(tray) = cx
        .try_global::<Desktop>()
        .and_then(|desktop| desktop.icon.as_ref())
        && let Ok(menu) = menu()
    {
        tray.set_menu(Some(Box::new(menu)));
    }
}

fn create() -> anyhow::Result<TrayIcon> {
    #[cfg(windows)]
    let icon = Icon::from_resource(1, Some((32, 32)))?;
    #[cfg(target_os = "macos")]
    let icon = {
        let image = image::load_from_memory_with_format(
            include_bytes!("../../../packaging/Nexterm.png"),
            image::ImageFormat::Png,
        )?;
        let pixels = image.thumbnail_exact(36, 36).into_rgba8().into_raw();
        Icon::from_rgba_with_scale(pixels, 36, 36, 2.)?
    };
    Ok(TrayIconBuilder::new()
        .with_menu(Box::new(menu()?))
        .with_tooltip("Nexterm")
        .with_menu_on_left_click(cfg!(target_os = "macos"))
        .with_icon(icon)
        .build()?)
}

pub(crate) fn install(cx: &mut App) {
    let (sender, mut receiver) = mpsc::channel(16);
    #[cfg(feature = "ui-smoke")]
    let enabled = crate::smoke::test_directory().is_none()
        || std::env::args_os()
            .nth(1)
            .is_some_and(|s| s == "--m11-tray" || s == "--quality-start" || s == "--quality-idle");
    #[cfg(not(feature = "ui-smoke"))]
    let enabled = true;
    let icon = enabled.then(create).and_then(Result::ok);
    if icon.is_some() {
        let events = sender.clone();
        let _ = MenuEvent::set_event_handler(Some(Arc::new(move |e| {
            let command = match e.id().0.as_str() {
                "show" => Command::Show,
                "hide" => Command::Hide,
                "quit" => Command::Quit,
                _ => return,
            };
            let _ = events.try_send(command);
        })));
        #[cfg(windows)]
        {
            use tray_icon::{MouseButton, MouseButtonState, TrayIconEvent};
            let clicks = sender.clone();
            TrayIconEvent::set_event_handler(Some(move |event| {
                if matches!(
                    event,
                    TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    }
                ) {
                    let _ = clicks.try_send(Command::Show);
                }
            }));
        }
    }
    cx.set_global(Desktop { icon, sender });
    cx.spawn(async move |cx| {
        while let Some(command) = receiver.recv().await {
            cx.update(|cx| dispatch(command, cx));
        }
    })
    .detach();
    cx.on_app_quit(|cx| {
        cx.global_mut::<Desktop>().icon = None;
        async {}
    })
    .detach();
}
pub(crate) fn request(command: Command, cx: &App) {
    if let Some(state) = cx.try_global::<Desktop>() {
        let _ = state.sender.try_send(command);
    }
}

#[cfg(windows)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Presentation {
    Show,
    Hide,
    Minimize,
}

#[cfg(windows)]
impl Presentation {
    pub(crate) fn hide(icon: Option<&TrayIcon>) -> Self {
        // tray-icon keeps its callback window alive after a failed NIM_ADD
        // so it can retry when Explorer restarts. Confirm registration with
        // NIM_MODIFY before removing the user's last taskbar entry.
        if icon.is_some_and(|icon| icon.set_tooltip(Some("Nexterm")).is_ok()) {
            Self::Hide
        } else {
            Self::Minimize
        }
    }

    pub(crate) fn apply(self, w: &Window) {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            IsIconic, SW_HIDE, SW_SHOWMINNOACTIVE, SW_SHOWNA, SW_SHOWNOACTIVATE, ShowWindowAsync,
        };
        let Ok(raw) = HasWindowHandle::window_handle(w) else {
            return;
        };
        if let RawWindowHandle::Win32(handle) = raw.as_raw() {
            // SAFETY: GPUI lends its own live HWND for this foreground call.
            // Never cast an external integer or hold it across a callback.
            unsafe {
                let hwnd = handle.hwnd.get() as _;
                let mode = match self {
                    Self::Show if IsIconic(hwnd) != 0 => SW_SHOWNOACTIVATE,
                    Self::Show => SW_SHOWNA,
                    Self::Hide => SW_HIDE,
                    Self::Minimize => SW_SHOWMINNOACTIVE,
                };
                ShowWindowAsync(hwnd, mode);
            }
        }
    }
}

fn dispatch(command: Command, cx: &mut App) {
    let show = !matches!(command, Command::Hide);
    #[cfg(windows)]
    let presentation = if show {
        Presentation::Show
    } else {
        Presentation::hide(cx.global::<Desktop>().icon.as_ref())
    };
    #[cfg(target_os = "macos")]
    if !show {
        cx.hide();
        return;
    }
    #[cfg(feature = "ui-smoke")]
    let focus = !crate::smoke::background_run();
    #[cfg(not(feature = "ui-smoke"))]
    let focus = true;
    if show && (focus || cfg!(target_os = "macos")) {
        cx.activate(focus)
    }
    let save_layout = std::rc::Rc::new(std::cell::Cell::new(false));
    for h in cx
        .windows()
        .into_iter()
        .filter_map(|h| h.downcast::<Workspace>())
    {
        let _ = h.update(cx, |d, w, cx| {
            #[cfg(windows)]
            presentation.apply(w);
            if show && focus {
                w.activate_window()
            }
            if matches!(command, Command::Quit) {
                d.desktop_quit(save_layout.clone(), w, cx);
            }
        });
    }
}

#[cfg(all(feature = "ui-smoke", windows))]
pub(crate) fn presentation(w: &Window) -> Option<Presentation> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::UI::WindowsAndMessaging::{IsIconic, IsWindowVisible};
    if let Ok(handle) = HasWindowHandle::window_handle(w)
        && let RawWindowHandle::Win32(raw) = handle.as_raw()
    {
        // SAFETY: same foreground borrow as Presentation::apply.
        unsafe {
            let hwnd = raw.hwnd.get() as _;
            return Some(if IsWindowVisible(hwnd) == 0 {
                Presentation::Hide
            } else if IsIconic(hwnd) != 0 {
                Presentation::Minimize
            } else {
                Presentation::Show
            });
        }
    }
    None
}
