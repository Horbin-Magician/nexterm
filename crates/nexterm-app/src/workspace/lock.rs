//! A process-wide privacy lock. Only an in-memory verifier is retained.
//! Background connections stay alive, with no accessible PTY input surface.
use super::*;
use crate::field::Field;
use nexterm_session::profile::ProfileId;
use std::{
    cell::Cell,
    sync::Arc,
    time::{Duration, Instant},
};
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

struct Verifier {
    salt: ProfileId,
    digest: Zeroizing<[u8; 32]>,
}
impl Verifier {
    fn derive(salt: ProfileId, value: Zeroizing<String>) -> Option<Self> {
        let mut digest = Zeroizing::new([0u8; 32]);
        argon2::Argon2::default()
            .hash_password_into(value.as_bytes(), salt.as_bytes(), digest.as_mut())
            .ok()?;
        Some(Self { salt, digest })
    }
    fn check(&self, value: Zeroizing<String>) -> bool {
        Self::derive(self.salt, value)
            .is_some_and(|v| bool::from(self.digest.as_ref().ct_eq(v.digest.as_ref())))
    }
}
struct Guard {
    verifier: Option<Arc<Verifier>>,
    timeout: Option<Duration>,
    last: Cell<Instant>,
    locked: bool,
    unlock_epoch: u64,
    checking: bool,
    attempts: u32,
    not_before: Instant,
}
impl Global for Guard {}
impl Guard {
    fn expired(&self) -> bool {
        !self.locked
            && self.verifier.is_some()
            && self
                .timeout
                .is_some_and(|limit| self.last.get().elapsed() >= limit)
    }
}
// An input event can arrive before the next one-second idle timer tick.
// Enforce the deadline before extending it or dispatching the event.
pub(super) fn allow_input(w: &mut Window, cx: &mut App) -> bool {
    let state = cx.global::<Guard>();
    if state.locked || state.expired() {
        if !state.locked {
            cx.global_mut::<Guard>().locked = true;
        }
        cx.stop_propagation();
        w.prevent_default();
        return false;
    }
    if state.timeout.is_some() {
        state.last.set(Instant::now());
    }
    true
}

pub(super) fn pointer_activity<E>(_: &E, w: &mut Window, cx: &mut App) {
    allow_input(w, cx);
}

pub(crate) fn active(cx: &App) -> bool {
    cx.try_global::<Guard>()
        .is_some_and(|g| g.locked || g.expired())
}

// A native dialog can remain open while a different window locks and
// unlocks the application. Only accept a choice from the same interval.
pub(crate) fn unlocked_epoch(cx: &App) -> Option<u64> {
    let state = cx.global::<Guard>();
    (!state.locked && !state.expired()).then_some(state.unlock_epoch)
}

pub(in crate::workspace) struct Setup {
    first: Entity<Field>,
    confirm: Entity<Field>,
    minutes: Entity<Field>,
}
impl Workspace {
    pub(super) fn init_lock(w: &mut Window, cx: &mut Context<Self>) {
        if !cx.has_global::<Guard>() {
            cx.set_global(Guard {
                verifier: None,
                timeout: None,
                last: Cell::new(Instant::now()),
                locked: false,
                unlock_epoch: 0,
                checking: false,
                attempts: 0,
                not_before: Instant::now(),
            });
            cx.spawn(async move |_, cx| {
                loop {
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                    cx.update(|cx| {
                        if cx.global::<Guard>().expired() {
                            cx.global_mut::<Guard>().locked = true;
                        }
                    });
                }
            })
            .detach();
        }
        cx.observe_global_in::<Guard>(w, |ui, w, cx| ui.refresh_guard(w, cx))
            .detach();
    }
    pub(super) fn refresh_guard(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let enabled = active(cx);
        if self.locked != enabled {
            self.locked = enabled;
            self.unlock_message = None;
            self.unlock.update(cx, |f, cx| {
                f.take(cx);
            });
            if enabled {
                self.leave(w, cx);
                // Disarm any stale choices and dismiss editors that may hold
                // transient credentials. A started worker owns its own result.
                self.tool = None;
                self.tool_error = None;
                self.confirmation = None;
                for tab in &self.tabs {
                    tab.update(cx, |t, cx| {
                        if let Some(r) = &t.challenge {
                            r.clear(cx)
                        }
                        t.retry_secret.update(cx, |f, cx| {
                            f.take(cx);
                        });
                        t.surface.reset_input();
                        t.set_foreground(false, w, cx);
                    });
                }
                self.unlock.read(cx).clone_focus().focus(w, cx);
            } else {
                self.restore(w, cx);
            }
            w.refresh();
        }
        cx.notify();
    }
    pub(super) fn request_lock(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.locked || self.quitting {
            return;
        }
        if cx.global::<Guard>().verifier.is_some() {
            cx.global_mut::<Guard>().locked = true;
            self.refresh_guard(w, cx);
        } else if !self.tool_busy {
            let first = Field::new(cx, 1, "至少 6 个字符", "", true);
            let focus = first.read(cx).clone_focus();
            let setup = Setup {
                first,
                confirm: Field::new(cx, 2, "再次输入", "", true),
                minutes: Field::new(cx, 3, "0 仅手动", "15", false),
            };
            self.open_tool(tools::Tool::Lock(setup), Some(focus), w, cx);
        }
    }
    pub(super) fn start_guard(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.tool_busy || cx.global::<Guard>().checking {
            return;
        }
        let Some(tools::Tool::Lock(form)) = &self.tool else {
            return;
        };
        let first = form.first.update(cx, |f, cx| f.take(cx));
        let confirm = form.confirm.update(cx, |f, cx| f.take(cx));
        let minutes = form
            .minutes
            .read(cx)
            .text()
            .trim()
            .parse::<u64>()
            .ok()
            .filter(|n| *n <= 1440);
        if first.chars().count() < 6 || first != confirm || minutes.is_none() {
            self.tool_error =
                Some(i18n::t("口令至少 6 个字符且两次一致。空闲时间应为 0–1440 分钟。").into());
            form.first.read(cx).clone_focus().focus(w, cx);
            cx.notify();
            return;
        }
        self.tool_busy = true;
        cx.global_mut::<Guard>().checking = true;
        let job = self
            .runtime
            .spawn_blocking(move || Verifier::derive(ProfileId::new_v4(), first));
        cx.spawn_in(w, async move |view, cx| {
            let result = job.await.ok().flatten();
            let _ = view.update_in(cx, |ui, w, cx| {
                ui.tool_busy = false;
                let state = cx.global_mut::<Guard>();
                state.checking = false;
                if state.verifier.is_some() {
                    ui.tool_error = Some(i18n::t("另一窗口已设置应用锁").into());
                    cx.notify();
                    return;
                }
                if let Some(code) = result {
                    state.verifier = Some(Arc::new(code));
                    state.timeout = minutes
                        .filter(|n| *n != 0)
                        .map(|n| Duration::from_secs(n * 60));
                    state.last.set(Instant::now());
                    state.locked = true;
                    ui.refresh_guard(w, cx);
                } else {
                    ui.tool_error = Some(i18n::t("无法设置本次锁定口令").into());
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }
    pub(super) fn setup_guard(&self, form: &Setup, w: &Window, cx: &Context<Self>) -> Div {
        decision::panel("guard-title",470.,"lock",ACCENT,i18n::t("锁定所有窗口"))
            .child(decision::body("lock-fields")
                .child(div().text_color(rgb(SUBTLE)).child(i18n::t("此口令只用于本次运行，退出后失效。锁定期间连接和文件传输继续，所有窗口隐藏内容。")))
                .child(form::labeled(i18n::t("解锁口令"),&form.first,false,w,cx))
                .child(form::labeled(i18n::t("确认口令"),&form.confirm,false,w,cx))
                .child(form::labeled(i18n::t("空闲自动锁定（分钟，0 仅手动）"),&form.minutes,false,w,cx)))
            .child(decision::actions()
                .child(Button::action("guard-cancel",i18n::t("取消")).on_click(cx.listener(|ui,_,w,cx|ui.close_tool(w,cx))))
                .child(Button::action("guard-start",i18n::t("设置并锁定")).primary(true).on_click(cx.listener(|ui,_,w,cx|ui.start_guard(w,cx)))))
    }
    fn try_unlock(&mut self, disable: bool, w: &mut Window, cx: &mut Context<Self>) {
        let state = cx.global::<Guard>();
        if !self.locked || !state.locked || state.checking {
            return;
        }
        if Instant::now() < state.not_before {
            self.unlock_message = Some(i18n::t("请稍候再试").into());
            cx.notify();
            return;
        }
        let Some(expected) = state.verifier.clone() else {
            return;
        };
        let value = self.unlock.update(cx, |f, cx| f.take(cx));
        if value.is_empty() {
            return;
        }
        cx.global_mut::<Guard>().checking = true;
        self.unlock_message = None;
        let job = self.runtime.spawn_blocking(move || expected.check(value));
        cx.spawn_in(w, async move |view, cx| {
            let success = job.await.unwrap_or(false);
            let _ = view.update_in(cx, |ui, w, cx| {
                let state = cx.global_mut::<Guard>();
                state.checking = false;
                if success {
                    state.locked = false;
                    state.unlock_epoch += 1;
                    state.attempts = 0;
                    state.last.set(Instant::now());
                    if disable {
                        state.verifier = None;
                        state.timeout = None;
                    }
                    ui.refresh_guard(w, cx);
                } else {
                    state.attempts = state.attempts.saturating_add(1);
                    let delay = (1u64 << state.attempts.min(5)) / 2;
                    state.not_before = Instant::now() + Duration::from_secs(delay);
                    ui.unlock_message = Some(i18n::fmt!(
                        "口令不正确，请在 {delay} 秒后重试",
                        "Incorrect passphrase. Try again in {delay} s."
                    ));
                    ui.unlock.read(cx).clone_focus().focus(w, cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }
    pub(super) fn locked_view(&self, w: &Window, cx: &Context<Self>) -> Div {
        let state = cx.global::<Guard>();
        col()
            .size_full()
            .bg(rgb(BG))
            .text_color(rgb(TEXT))
            .text_size(px(metrics::BODY))
            .map(smoke_target!(Frame))
            .items_center()
            .justify_center()
            .track_focus(&self.root_focus)
            .on_key_down(cx.listener(|ui, e: &KeyDownEvent, w, cx| {
                if e.keystroke.key == "enter"
                    && !e.is_held
                    && !e.prefer_character_input
                    && !ui.unlock.read(cx).composing()
                {
                    ui.try_unlock(false, w, cx);
                    cx.stop_propagation();
                    w.prevent_default();
                }
            }))
            .child(
                decision::panel("locked", 430., "lock", ACCENT, i18n::t("Nexterm 已锁定"))
                    .child(div().text_color(rgb(SUBTLE)).child(if state.checking {
                        i18n::t("正在验证口令…")
                    } else {
                        i18n::t("连接保持运行，输入本次锁定口令以继续。")
                    }))
                    .child(form::labeled(
                        i18n::t("解锁口令"),
                        &self.unlock,
                        false,
                        w,
                        cx,
                    ))
                    .when_some(self.unlock_message.clone(), |s, err| {
                        s.child(form::error(err))
                    })
                    .child(
                        decision::actions()
                            .child(
                                Button::new("guard-disable", i18n::t("解锁并停用应用锁"))
                                    .ghost()
                                    .on_click(
                                        cx.listener(|ui, _, w, cx| ui.try_unlock(true, w, cx)),
                                    ),
                            )
                            .child(
                                Button::new("guard-stop", i18n::t("解锁"))
                                    .primary(true)
                                    .on_click(
                                        cx.listener(|ui, _, w, cx| ui.try_unlock(false, w, cx)),
                                    ),
                            ),
                    ),
            )
    }
    #[cfg(feature = "ui-smoke")]
    pub(crate) fn simulate_idle(&self, cx: &App) {
        cx.global::<Guard>()
            .last
            .set(Instant::now() - Duration::from_secs(1000));
    }
}
