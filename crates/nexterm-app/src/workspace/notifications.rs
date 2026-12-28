//! Opt-in desktop notifications. Toasts contain no remote strings, command
//! output or paths. Clicks locate live pane ids, never reconnect a session.
use super::{Workspace, lock};
use crate::{tab::TabId, ui::*};
use gpui::{prelude::*, *};
use nexterm_session::{
    profile::ProfileId,
    settings::{Settings, Store},
};
use serde::{Deserialize, Serialize};
use std::{collections::VecDeque, time::Duration};

#[derive(Clone, Copy, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Options {
    transfers: bool,
    failures: bool,
    seconds: u32,
}
impl Settings for Options {
    const FILE: &'static str = "notifications.toml";
    fn validate(&self) -> anyhow::Result<()> {
        anyhow::ensure!(self.seconds <= 86400, i18n::t("命令通知阈值不能超过一天"));
        Ok(())
    }
}

pub(crate) enum Notice {
    Complete,
    Check,
    Command(Duration),
}
impl Notice {
    fn title(&self, config: &Options) -> Option<&'static str> {
        match self {
            Self::Complete if config.transfers => Some(i18n::t("文件传输完成")),
            Self::Check if config.failures => Some(i18n::t("文件传输需要核对")),
            Self::Command(d) if config.seconds > 0 && d.as_secs() >= u64::from(config.seconds) => {
                Some(i18n::t("长时间运行的命令已结束"))
            }
            _ => None,
        }
    }
}
#[derive(Default)]
struct Hub {
    config: Store<Options>,
    routes: VecDeque<(SharedString, TabId, u64)>,
    warning: Option<String>,
}
impl Global for Hub {}

const ROUTE_LIMIT: usize = 128;

impl Hub {
    fn remember(&mut self, tag: SharedString, id: TabId, generation: u64) -> Option<SharedString> {
        self.routes.push_front((tag, id, generation));
        if self.routes.len() > ROUTE_LIMIT {
            return self.routes.pop_back().map(|(tag, _, _)| tag);
        }
        None
    }
}

fn dismiss(tag: &str, cx: &App) {
    #[cfg(feature = "ui-smoke")]
    if crate::smoke::test_directory().is_some() {
        return;
    }
    // GPUI retains a native toast until it is explicitly dismissed.
    cx.dismiss_system_notification(tag).detach();
}

pub(crate) fn init(cx: &mut App) {
    cx.set_app_identity("io.github.horbin-magician.nexterm", "Nexterm");
    let mut hub = Hub::default();
    if crate::launch::safe_mode() {
        hub.warning = Some(i18n::t("安全启动期间已暂停通知").into());
    } else if let Some(dir) = Workspace::config_directory() {
        match Store::<Options>::load(&dir) {
            Ok(config) => hub.config = config,
            Err(err) => hub.warning = Some(err.to_string()),
        }
    }
    cx.set_global(hub);
    cx.on_system_notification_response(|answer, cx| respond(&answer.tag, cx));
}

fn respond(tag: &str, cx: &mut App) {
    let hub = cx.global_mut::<Hub>();
    let Some(i) = hub.routes.iter().position(|(t, _, _)| t.as_ref() == tag) else {
        return;
    };
    let Some((tag, id, generation)) = hub.routes.remove(i) else {
        return;
    };
    dismiss(&tag, cx);
    if lock::active(cx) {
        return;
    }
    for handle in cx
        .windows()
        .into_iter()
        .filter_map(|w| w.downcast::<Workspace>())
    {
        if handle
            .update(cx, |ui, w, cx| {
                if ui
                    .tab(id, cx)
                    .is_none_or(|tab| tab.read(cx).generation != generation)
                {
                    return false;
                }
                if !ui.blocked()
                    && ui.profiles.pending.is_none()
                    && (!ui.in_profiles() || !ui.profiles.modified(cx))
                {
                    ui.select_tab(id, w, cx);
                }
                // Activating a window on Windows does not undo SW_HIDE.
                // Restore only this login's window, never the whole desktop.
                #[cfg(windows)]
                crate::desktop::Presentation::Show.apply(w);
                #[cfg(feature = "ui-smoke")]
                if crate::smoke::background_run() {
                    return true;
                }
                w.activate_window();
                true
            })
            .unwrap_or(false)
        {
            break;
        }
    }
}

#[cfg(feature = "ui-smoke")]
pub(crate) fn respond_latest(cx: &mut App) {
    let tag = cx.global::<Hub>().routes.front().unwrap().0.clone();
    cx.defer(move |cx| respond(&tag, cx));
}

pub(crate) fn post(id: TabId, generation: u64, notice: Notice, cx: &mut App) {
    if lock::active(cx) {
        return;
    }
    let Some(title) = notice.title(&cx.global::<Hub>().config.data) else {
        return;
    };
    let tag: SharedString = ProfileId::new_v4().simple().to_string()[..16]
        .to_owned()
        .into();
    if let Some(expired) = cx.global_mut::<Hub>().remember(tag.clone(), id, generation) {
        dismiss(&expired, cx);
    }
    #[cfg(feature = "ui-smoke")]
    if crate::smoke::test_directory().is_some() {
        return;
    }
    cx.show_system_notification(SystemNotification {
        tag,
        title: title.into(),
        body: i18n::t("返回 Nexterm 查看结果").into(),
        actions: vec![],
    });
}

impl Workspace {
    fn save_notification(&mut self, kind: u8, cx: &mut Context<Self>) {
        let Some(dir) = self.directory.as_ref() else {
            return;
        };
        let hub = cx.global_mut::<Hub>();
        let mut next = hub.config.data;
        match kind {
            0 => next.transfers = !next.transfers,
            1 => next.failures = !next.failures,
            _ => {
                next.seconds = match next.seconds {
                    0 => 15,
                    15 => 60,
                    60 => 300,
                    _ => 0,
                }
            }
        }
        match hub.config.save(dir, next) {
            Ok(new) => {
                hub.config = new;
                hub.warning = None;
            }
            Err(e) => hub.warning = Some(e.to_string()),
        }
        cx.notify();
    }
    pub(super) fn notification_controls(&self, cx: &Context<Self>) -> Div {
        let hub = cx.global::<Hub>();
        let config = hub.config.data;
        let label = match config.seconds {
            0 => i18n::t("命令静音"),
            15 => i18n::t("命令 ≥ 15 秒"),
            60 => i18n::t("命令 ≥ 1 分钟"),
            _ => i18n::t("命令 ≥ 5 分钟"),
        };
        col()
            .gap_1()
            .child(
                row()
                    .flex_wrap()
                    .gap_1()
                    .child(div().text_color(rgb(SUBTLE)).child(i18n::t("桌面通知")))
                    .children(
                        [
                            ("success-toast", i18n::t("传输完成"), config.transfers),
                            ("failure-toast", i18n::t("传输异常"), config.failures),
                            ("command-toast", label, config.seconds != 0),
                        ]
                        .into_iter()
                        .enumerate()
                        .map(|(i, (id, label, on))| {
                            Button::action(id, label)
                                .compact()
                                .selected(on)
                                .glyph(if on { "check" } else { "plus" })
                                .on_click(
                                    cx.listener(move |d, _, _, cx| {
                                        d.save_notification(i as u8, cx)
                                    }),
                                )
                        }),
                    ),
            )
            .child(
                div()
                    .text_color(rgb(MUTED))
                    .text_size(px(13.))
                    .child(i18n::t(
                        "通知设置立即生效。锁定时静音。命令通知需要打开目录联动。",
                    )),
            )
            .when_some(hub.warning.as_ref(), |s, e| s.child(form::error(e.clone())))
    }
}
#[cfg(feature = "ui-smoke")]
pub(crate) fn count(cx: &App) -> usize {
    cx.global::<Hub>().routes.len()
}
#[cfg(test)]
mod tests {
    use super::{Duration, Hub, Notice, Options, ROUTE_LIMIT, TabId};

    #[test]
    fn retire_native_notifications_in_posting_order() {
        let mut hub = Hub::default();
        for i in 0..(3 * ROUTE_LIMIT) {
            let expired = hub.remember(i.to_string().into(), TabId(42), 7);
            let expected = i.checked_sub(ROUTE_LIMIT).map(|n| n.to_string());
            assert_eq!(expired.as_deref(), expected.as_deref());
            assert!(hub.routes.len() <= ROUTE_LIMIT);
        }
        assert_eq!(hub.routes.len(), ROUTE_LIMIT);
    }

    #[test]
    fn silent_defaults_and_explicit_thresholds() {
        let mut policy = Options::default();
        for n in [
            Notice::Complete,
            Notice::Check,
            Notice::Command(Duration::from_secs(3600)),
        ] {
            assert_eq!(n.title(&policy), None);
        }
        policy.seconds = 60;
        assert!(
            Notice::Command(Duration::from_secs(59))
                .title(&policy)
                .is_none()
        );
        assert!(
            Notice::Command(Duration::from_secs(60))
                .title(&policy)
                .is_some()
        );
    }
}
