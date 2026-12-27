//! One entity owns exactly one SSH target. The entity identity stays stable
//! across reconnects, while each connection has its own event generation.
mod recovery;
mod view;
use crate::{field::Field, files::Explorer, host_key::HostKey, terminal_view::Surface};
use gpui::{prelude::*, *};
use nexterm_session::{Event, Frame, Input, Session, Size as GridSize, Trust, profile::Profile};
use std::sync::Arc;
use tokio::runtime::Handle;
use zeroize::Zeroizing;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct TabId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Connecting,
    Live,
    Finishing,
    Closed,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Page {
    Terminal,
    Reconnect,
}

// Derive closed-state labels from the lifecycle, never from server text.
#[derive(Clone, Copy, PartialEq, Eq)]
enum End {
    Disconnected,
    Exited,
    LoginFailed,
    Interrupted,
}

/// The endpoint is a snapshot, independent of later edits.
/// Neither password nor key passphrase is retained.
#[derive(Clone)]
pub(super) struct Target {
    pub profile: Profile,
    pub trust: Trust,
    pub ask_secret: bool,
}

pub(super) struct Login {
    pub target: Target,
    pub secret: Zeroizing<String>,
}

struct Attempt {
    retry: bool,
    first_frame: Option<Arc<Frame>>,
}

enum Closing {
    Disconnect,
    Reconnect(Zeroizing<String>),
    Remove { allow_decision_loss: bool },
}

pub(crate) enum TabEvent {
    Offer(nexterm_session::commands::Launch),
    Manage,
    Operations,
    Connected,
    Remove,
    Retain,
    FirstLoginFailed(Option<String>),
}

pub(crate) struct Tab {
    pub id: TabId,
    pub foreground: bool,
    pub(crate) production: bool,
    pub(crate) sibling_visible: bool,
    pub(crate) split: bool,
    pub(crate) files_width: Option<u16>,
    owner: AnyWindowHandle,
    awaiting_echo: Option<std::time::Instant>,
    pub(crate) observers: Option<(Subscription, Subscription)>,
    runtime: Handle,
    pub target: Target,
    pub(crate) plan: Result<nexterm_session::network::Plan, String>,
    pub(crate) retry_count: u8,
    retry_timer: Option<Task<()>>,
    pub(crate) retry_delay: Option<u64>,
    pub(crate) local: Option<nexterm_session::LocalShell>,
    pub page: Page,
    pub retry_secret: Entity<Field>,
    pub retry_error: Option<String>,
    pub(super) retry_focus: crate::ui::DecisionFocus,
    pub(super) retry_actions: [FocusHandle; 2],
    attempt: Option<Attempt>,
    task: Option<Task<()>>,
    closing: Option<Closing>,
    confirming_close: bool,
    resume_field: bool,
    pub(crate) challenge: Option<crate::challenge::Round>,
    pub pending_host: Option<HostKey>,
    pub phase: Phase,
    end: End,
    pub session: Option<Session>,
    pub generation: u64,
    pub integration: Option<nexterm_session::shell::Installation>,
    pub signal: Option<nexterm_session::shell::Signal>,
    pub(crate) monitor: Option<nexterm_session::ops::metrics::Monitor>,
    pub(crate) offer: Option<nexterm_session::commands::Launch>,
    pub(crate) history: Option<std::collections::VecDeque<std::rc::Rc<Zeroizing<String>>>>,
    pub(crate) history_epoch: u64,
    pub(crate) output_log: Option<nexterm_session::recording::Log>,
    pub frame: Option<Arc<Frame>>,
    pub surface: Surface,
    pub files: Explorer,
    pub(crate) manager: Option<Entity<crate::manager::Manager>>,
    pub focus: FocusHandle,
    // Releasing a tab must also remove its window listeners, including
    // when the window stays active through many open/close cycles.
    _listeners: [Subscription; 3],
    pub message: Option<String>,
}

impl EventEmitter<TabEvent> for Tab {}

impl Tab {
    pub fn new(
        id: TabId,
        runtime: Handle,
        target: Target,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        let listeners = [
            cx.observe_window_activation(window, Self::terminal_activity),
            cx.on_focus(&focus, window, Self::terminal_activity),
            cx.on_blur(&focus, window, Self::terminal_activity),
        ];
        Self {
            id,
            runtime,
            target,
            foreground: false,
            plan: Err(i18n::t("尚未加载连接路径").into()),
            retry_count: 0,
            retry_timer: None,
            retry_delay: None,
            production: false,
            local: None,
            awaiting_echo: None,
            sibling_visible: false,
            split: false,
            files_width: None,
            owner: window.window_handle(),
            observers: None,
            page: Page::Terminal,
            retry_secret: Field::new(cx, 1, "", "", true),
            retry_error: None,
            retry_focus: Default::default(),
            retry_actions: std::array::from_fn(|i| {
                cx.focus_handle().tab_index(i as isize + 2).tab_stop(true)
            }),
            attempt: None,
            focus,
            _listeners: listeners,
            task: None,
            pending_host: None,
            challenge: None,
            closing: None,
            confirming_close: false,
            resume_field: false,
            session: None,
            generation: 0,
            integration: None,
            signal: None,
            monitor: None,
            offer: None,
            history: None,
            history_epoch: 0,
            output_log: None,
            phase: Phase::Closed,
            end: End::Disconnected,
            frame: None,
            surface: Surface::default(),
            files: Explorer::default(),
            manager: None,
            message: None,
        }
    }

    pub(crate) fn move_to_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.owner != window.window_handle() {
            self.owner = window.window_handle();
            self._listeners = [
                cx.observe_window_activation(window, Self::terminal_activity),
                cx.on_focus(&self.focus, window, Self::terminal_activity),
                cx.on_blur(&self.focus, window, Self::terminal_activity),
            ];
        }
    }

    pub fn blocked(&self) -> bool {
        self.closing.is_some() || self.confirming_close
    }

    pub fn set_foreground(&mut self, visible: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.foreground == visible {
            return;
        }
        self.foreground = visible;
        if visible {
            self.restore_focus(window, cx);
        } else {
            if let Some(round) = &self.challenge {
                round.clear(cx);
            }
            if let Some(key) = &mut self.pending_host {
                key.focus = Default::default();
            }
            if self.page == Page::Terminal {
                self.remember_editor(window, cx);
            } else {
                self.retry_focus = Default::default();
            }
            self.retry_secret.update(cx, |field, cx| {
                field.clear_secret(Some("切换页面后已清空凭据"), cx);
            });
            self.files.close_details();
            self.files.leave_tools();
            self.surface.reset_input();
        }
        self.terminal_activity(window, cx);
        cx.notify();
    }

    pub(super) fn remember_editor(&mut self, window: &Window, cx: &App) {
        self.resume_field = self
            .files
            .editor_focus(cx)
            .is_some_and(|f| f.is_focused(window));
    }

    pub fn restore_focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.foreground {
            return;
        }
        if let Some(round) = &self.challenge {
            round.focus(window, cx);
        } else if self.page == Page::Reconnect {
            if self.local.is_some() || !self.target.profile.auth.accepts_secret() {
                self.retry_actions[0].focus(window, cx);
            } else {
                self.retry_secret.read(cx).clone_focus().focus(window, cx);
            }
        } else if self.find_open() {
            self.focus_find(window, cx);
        } else if self.resume_field
            && !self.files.hidden
            && let Some(field) = self.files.editor_focus(cx)
        {
            field.focus(window, cx);
        } else {
            self.focus.focus(window, cx);
        }
    }

    pub(super) fn toggle_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.local.is_some() {
            return;
        }
        self.files.hidden = !self.files.hidden;
        if self.foreground {
            if !self.files.hidden
                && let Some(field) = self.files.editor_focus(cx)
            {
                self.exit_tools(window, cx);
                self.surface.reset_input();
                field.focus(window, cx);
            } else {
                self.focus.focus(window, cx);
            }
        }
        cx.notify();
    }

    pub(super) fn show_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.blocked() {
            return;
        }
        self.clear_retry(cx);
        self.page = Page::Terminal;
        self.restore_focus(window, cx);
        self.terminal_activity(window, cx);
        cx.notify();
    }

    fn initial_files_hidden(&self, retry: bool, window: &Window) -> bool {
        // A transfer awaiting a decision survives a same-target retry only.
        if self.local.is_some() {
            true
        } else if retry {
            self.files.hidden && !self.files.needs_decision()
        } else {
            self.split || self.surface.prefer_terminal_only(window)
        }
    }

    pub fn start_login(
        &mut self,
        secret: Zeroizing<String>,
        retry: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.session.is_some() || self.blocked() {
            return;
        }
        self.monitor = None;
        self.generation += 1;
        if retry {
            self.offer = None;
        }
        self.integration = None;
        self.signal = None;
        let generation = self.generation;
        let result = if let Some(shell) = &self.local {
            Ok(Session::start_local(
                &self.runtime,
                shell.clone(),
                self.surface.size.unwrap_or(GridSize::new(90, 26)),
                self.surface.style.terminal(),
            ))
        } else {
            self.plan
                .as_ref()
                .map_err(|s| anyhow::anyhow!(s.clone()))
                .and_then(|plan| {
                    plan.route(secret, self.target.trust.clone(), self.retry_count > 0)
                })
                .and_then(|config| {
                    Session::start_route(
                        &self.runtime,
                        config,
                        self.surface.size.unwrap_or(GridSize::new(90, 26)),
                        self.surface.style.terminal(),
                    )
                })
        };
        let (session, mut updates) = match result {
            Ok(pair) => pair,
            Err(error) => {
                self.login_failed(retry, Some(error.to_string()), window, cx);
                return;
            }
        };
        self.phase = Phase::Connecting;
        self.awaiting_echo = None;
        self.page = Page::Terminal;
        self.attempt = Some(Attempt {
            retry,
            first_frame: None,
        });
        self.challenge = None;
        self.pending_host = None;
        self.message = None;
        self.clear_retry(cx);
        session.set_visible(self.foreground || self.sibling_visible);
        self.session = Some(session);
        if self.foreground {
            self.focus.focus(window, cx);
        }
        // Resolve the current window on every delivery. Moving the pane never
        // transfers the network task to a different entity or changes its generation.
        self.task = Some(cx.spawn(async move |view, cx| {
            loop {
                let event = updates.next().await.unwrap_or_else(|| {
                    Event::Closed(Err(anyhow::anyhow!(i18n::t("会话事件通道已关闭"))))
                });
                let Ok(owner) = view.read_with(cx, |tab, _| tab.owner) else {
                    return;
                };
                let keep = owner.update(cx, |_, window, cx| {
                    view.update(cx, |this, cx| {
                        this.route_event(generation, event, window, cx)
                    })
                    .unwrap_or(false)
                });
                if !matches!(keep, Ok(true)) {
                    return;
                }
            }
        }));
        cx.notify();
    }

    pub(crate) fn route_event(
        &mut self,
        generation: u64,
        event: Event,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.generation != generation || self.session.is_none() {
            return false;
        }
        let finished = matches!(event, Event::Closed(_));
        // Ready can follow login before the new child is tracked by the
        // window. Mark the window dirty at lifecycle boundaries even if
        // there is no next PTY frame. Ordinary output stays incremental.
        let transition = matches!(
            event,
            Event::Challenge(_)
                | Event::HostKey { .. }
                | Event::Ready
                | Event::ShellExited
                | Event::Closed(_)
        );
        let echo = matches!(event, Event::Frame(_))
            && self
                .awaiting_echo
                .take()
                .is_some_and(|sent| sent.elapsed() < std::time::Duration::from_millis(50));
        self.event(event, window, cx);
        if echo && self.foreground && self.page == Page::Terminal && self.phase == Phase::Live {
            // Prepare the first reply while waiting for the compositor. Release
            // all entity borrows first. GPUI will present this scene on vsync
            // unless a later change supersedes it. Bulk output is still paced.
            window.defer(cx, |w, cx| {
                if w.is_visible() {
                    w.draw(cx).clear(cx);
                }
            });
        }
        if self.phase == Phase::Live
            && self.frame.is_some()
            && let Some(offer) = self.offer.take()
            && self.foreground
            && !self.blocked()
            && self.generation == 1
            && offer.profile == self.target.profile
        {
            cx.emit(TabEvent::Offer(offer));
        }
        if transition {
            window.refresh();
        }
        !finished
    }

    fn login_failed(
        &mut self,
        retry: bool,
        error: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.phase = Phase::Closed;
        self.end = if error.is_some() {
            End::LoginFailed
        } else {
            End::Disconnected
        };
        if self.frame.is_none() && !self.has_files_toggle() {
            self.files.hidden = true;
        }
        self.message = error.clone();
        if !retry {
            cx.emit(TabEvent::FirstLoginFailed(error));
        } else if let Some(error) = error {
            self.retry_error = Some(error);
            self.page = Page::Reconnect;
            self.restore_focus(window, cx);
        } else {
            self.show_terminal(window, cx);
        }
        cx.notify();
    }

    fn event(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        // A lost transport or a normal shell exit both remove the file
        // editor. Keep this tab's key bindings accessible after it disappears.
        if matches!(event, Event::ShellExited | Event::Closed(_))
            && self.foreground
            && self
                .files
                .editor_focus(cx)
                .is_some_and(|f| f.is_focused(window))
        {
            self.focus.focus(window, cx);
        }
        match event {
            Event::Challenge(request) => {
                if self.closing.is_none() {
                    let round = crate::challenge::Round::new(request, cx);
                    if self.foreground {
                        round.focus(window, cx);
                    }
                    self.challenge = Some(round);
                }
            }
            Event::HostKey {
                user,
                host,
                port,
                algorithm,
                fingerprint,
                reply,
            } => {
                if self.closing.is_none() {
                    self.pending_host = Some(HostKey {
                        user,
                        focus: Default::default(),
                        host,
                        port,
                        algorithm,
                        fingerprint,
                        reply,
                    });
                }
            }
            Event::Ready => {
                if self.closing.is_some() {
                    return;
                }
                let Some(attempt) = self.attempt.take() else {
                    return;
                };
                self.retry_count = 0;
                self.phase = Phase::Live;
                nexterm_session::recovery::record(nexterm_session::recovery::Code::Connected);
                cx.emit(TabEvent::Connected);
                // A watch update may arrive before the Ready event. Publish only
                // this attempt's first frame and discard the previous screen.
                self.frame = attempt.first_frame;
                // Decide once, before the first live frame. Keep listing the
                // directory even when it is initially outside the viewport.
                let hidden = self.initial_files_hidden(attempt.retry, window);
                self.files.connected(attempt.retry);
                self.files.hidden = hidden;
                self.surface.encoding = if self.local.is_some() {
                    nexterm_session::Encoding::Utf8
                } else {
                    self.surface.style.terminal().encoding
                };
                self.surface.reset_session();
                if self.foreground {
                    self.focus.focus(window, cx);
                }
                self.terminal_activity(window, cx);
                if self.local.is_none() {
                    self.list_directory(".".into());
                }
            }
            Event::ShellExited => {
                self.monitor = None;
                self.offer = None;
                self.phase = Phase::Finishing;
                self.files.cancel_waiting();
                self.files.dismiss_editor();
                if self.files.transferring() {
                    self.files.hidden = false;
                }
            }
            Event::Integration(signal) => self.signal(signal, cx),
            Event::PasteCancelled => self.paste_cancelled(cx),
            Event::Unrepresentable(enc) => self.terminal_notice(
                i18n::fmt!(
                    "{} 无法表示本次输入，未发送",
                    "{} cannot encode this input. Nothing sent.",
                    enc.name()
                ),
                cx,
            ),
            Event::Scrollback(history) => {
                if self.attempt.is_none() {
                    self.frame = Some(self.surface.stop(history));
                }
            }
            Event::Frame(frame) => {
                if let Some(attempt) = self.attempt.as_mut() {
                    attempt.first_frame = Some(frame);
                    return;
                } else {
                    #[cfg(feature = "ui-smoke")]
                    if let Some(trace) = self.surface.scroll_trace.as_mut()
                        && trace
                            .received
                            .last()
                            .is_none_or(|&(at, _)| at != frame.offset)
                    {
                        trace
                            .received
                            .push((frame.offset, std::time::Instant::now()));
                    }
                    self.check_paste_mode(frame.mode, cx);
                    self.frame = Some(frame);
                    if !(self.foreground || self.sibling_visible) || self.page != Page::Terminal {
                        // An in-flight frame can cross a visibility change.
                        return;
                    }
                }
            }
            file @ (Event::Directory(_)
            | Event::FileError(_)
            | Event::TransferStarted { .. }
            | Event::Progress { .. }
            | Event::Finalizing { .. }
            | Event::Transferred { .. }) => {
                self.file_event(file, cx);
                if self.closing.is_some()
                    && !self.files.transferring()
                    && let Some(session) = &self.session
                {
                    session.close();
                }
            }

            Event::Closed(result) => {
                use nexterm_session::recovery::{Code, record};
                record(if result.is_err() {
                    Code::ConnectionFailed
                } else {
                    Code::Disconnected
                });
                self.monitor = None;
                self.offer = None;
                self.pending_host.take();
                self.challenge.take();
                self.session = None;
                self.integration = None;
                // A closed PTY has no way to deliver the missing completion.
                // A previous command's exit code must not stand in for it.
                if let Some(signal) = &mut self.signal
                    && signal.running
                {
                    signal.running = false;
                    signal.last = None;
                }
                self.files.stop(self.closing.is_some());
                let attempt = self.attempt.take();
                let action = self.closing.take();
                self.end = if action.is_some() {
                    End::Disconnected
                } else if result.is_err() {
                    End::Interrupted
                } else if self.phase == Phase::Finishing {
                    End::Exited
                } else {
                    End::Disconnected
                };
                self.phase = Phase::Closed;
                self.message = None;
                if action.is_none()
                    && result.as_ref().is_err_and(nexterm_session::retryable)
                    && self.schedule_retry(cx)
                {
                    cx.notify();
                    return;
                }
                self.retry_count = 0;
                match action {
                    Some(Closing::Remove {
                        allow_decision_loss,
                    }) => {
                        if !allow_decision_loss && self.files.needs_decision() {
                            self.message = Some(i18n::t("关闭前请核对文件任务").into());
                            self.page = Page::Terminal;
                            self.restore_focus(window, cx);
                            cx.emit(TabEvent::Retain);
                        } else {
                            cx.emit(TabEvent::Remove);
                        }
                    }
                    Some(Closing::Reconnect(secret)) => self.start_login(secret, true, window, cx),
                    action if attempt.is_some() => {
                        let err = if action.is_some() {
                            None
                        } else {
                            result.err().map(|e| format!("{e:#}"))
                        };
                        self.login_failed(attempt.unwrap().retry, err, window, cx);
                    }
                    Some(Closing::Disconnect) => self.message = Some(i18n::t("连接已断开").into()),
                    None => self.message = result.err().map(|e| format!("{e:#}")),
                }
            }
        }
        cx.notify();
    }

    pub fn send(&mut self, input: Input) {
        if self.foreground
            && self.phase == Phase::Live
            && self.page == Page::Terminal
            && self.closing.is_none()
            && let Some(session) = &self.session
        {
            let interactive = matches!(input, Input::Text(_) | Input::Key { .. });
            match session.send(input) {
                Ok(()) if interactive => self.awaiting_echo = Some(std::time::Instant::now()),
                Ok(()) => {}
                Err(e) => self.message = Some(e.to_string()),
            }
        }
    }

    pub fn disconnect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.blocked() {
            return;
        }
        if self.retry_delay.is_some() {
            self.stop_retry(cx);
            return;
        }
        if !self.files.busy() {
            self.begin_close(Closing::Disconnect, cx);
            return;
        }
        self.confirming_close = true;
        let generation = self.generation;
        let message = if self.files.committing() {
            i18n::t("文件已进入提交阶段，将等待提交结果，再取消排队任务并断开。")
        } else {
            i18n::t("将取消此标签内的传输和排队任务。已提交的文件会保留。")
        };
        let details = i18n::fmt!(
            "#{}   {}\n共 {} 个任务\n{message}",
            "#{}   {}\n{} tasks\n{message}",
            self.id.0,
            crate::ui::endpoint::full(&self.target.profile),
            self.files.outstanding()
        );
        let answer = window.prompt(
            PromptLevel::Warning,
            i18n::t("文件仍在传输"),
            Some(&details),
            &[
                PromptButton::cancel(i18n::t("返回")),
                PromptButton::new(i18n::t("断开连接")),
            ],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            let approved = answer.await == Ok(1);
            let _ = this.update_in(cx, |ui, _, cx| {
                ui.confirming_close = false;
                if approved
                    && ui.generation == generation
                    && ui.session.is_some()
                    && ui.closing.is_none()
                {
                    ui.begin_close(Closing::Disconnect, cx);
                } else {
                    ui.pump_queue();
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn replace_session(
        &mut self,
        secret: Zeroizing<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.session.is_some() {
            self.begin_close(Closing::Reconnect(secret), cx);
        } else {
            self.start_login(secret, true, window, cx);
        }
    }

    pub fn remove(&mut self, allow_decision_loss: bool, cx: &mut Context<Self>) {
        if self.session.is_none() {
            self.stop_retry(cx);
            cx.emit(TabEvent::Remove);
            return;
        }
        self.begin_close(
            Closing::Remove {
                allow_decision_loss,
            },
            cx,
        );
    }

    fn begin_close(&mut self, action: Closing, cx: &mut Context<Self>) {
        self.pending_host.take();
        self.challenge.take();
        self.closing = Some(action);
        self.surface.reset_input();
        self.message = Some(i18n::t("正在关闭会话…").into());
        self.files.cancel_waiting();
        // Let the worker finish cleanup, or learn the result of a publication
        // which already won the cancellation race, before closing SSH.
        if self.files.transferring() {
            self.cancel_transfer();
        } else if let Some(session) = &self.session {
            session.close();
        }
        cx.notify();
    }

    pub(crate) fn connection_issue(&self) -> Option<&'static str> {
        (self.phase == Phase::Closed && matches!(self.end, End::LoginFailed | End::Interrupted))
            .then(|| self.status())
    }

    pub fn status(&self) -> &'static str {
        if self.closing.is_some() {
            i18n::t("正在断开")
        } else if self.retry_delay.is_some() {
            i18n::t("等待重连")
        } else if self.challenge.is_some() {
            i18n::t("等待交互认证")
        } else if self.pending_host.is_some() {
            i18n::t("等待核对指纹")
        } else {
            match self.phase {
                Phase::Live => i18n::t("已连接"),
                Phase::Finishing => i18n::t("终端已退出"),
                Phase::Connecting => i18n::t("连接中"),
                Phase::Closed => match self.end {
                    End::Disconnected => i18n::t("已断开"),
                    End::Exited => i18n::t("终端已退出"),
                    End::LoginFailed => i18n::t("连接失败"),
                    End::Interrupted => i18n::t("连接中断"),
                },
            }
        }
    }
}
