//! Reconnection replaces only the transport. An old queue, pending paste,
//! or an earlier input buffer must never become input on a fresh transport.
use super::*;
use nexterm_session::profile::ProfileBook;

impl Tab {
    pub(crate) fn configure_network(&mut self, book: &ProfileBook) {
        self.plan = book
            .network
            .plan(book, &self.target.profile)
            .map_err(|err| err.to_string());
        if self.has_credential() {
            self.target.ask_secret = false;
        }
    }
    pub(crate) fn has_credential(&self) -> bool {
        self.plan
            .as_ref()
            .ok()
            .and_then(|v| v.hops.last())
            .is_some_and(|h| h.reference.is_some())
    }
    pub(super) fn schedule_retry(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(delay) = self
            .plan
            .as_ref()
            .ok()
            .and_then(|p| p.policy().delay(self.retry_count))
        else {
            return false;
        };
        if self.local.is_some() || self.files.needs_decision() || self.blocked() {
            return false;
        }
        self.retry_count += 1;
        self.retry_delay = Some(delay.as_secs());
        self.phase = Phase::Connecting;
        self.page = Page::Terminal;
        self.files.cancel_waiting();
        self.surface.reset_input();
        self.clear_retry(cx);
        let generation = self.generation;
        self.retry_timer = Some(cx.spawn(async move |view, cx| {
            cx.background_executor().timer(delay).await;
            let Ok(owner) = view.read_with(cx, |t, _| t.owner) else {
                return;
            };
            let _ = owner.update(cx, |_, w, cx| {
                let _ = view.update(cx, |t, cx| {
                    if t.generation != generation || t.retry_delay.is_none() || t.session.is_some()
                    {
                        return;
                    }
                    if t.blocked() {
                        t.stop_retry(cx);
                        return;
                    }
                    t.retry_delay = None;
                    t.start_login(Zeroizing::default(), true, w, cx);
                });
            });
        }));
        true
    }
    pub(crate) fn stop_retry(&mut self, cx: &mut Context<Self>) {
        if self.retry_delay.take().is_none() {
            return;
        }
        self.retry_timer = None;
        self.retry_count = 0;
        self.phase = Phase::Closed;
        self.end = End::Disconnected;
        self.message = Some(i18n::t("已停止重连").into());
        cx.notify();
    }
}
