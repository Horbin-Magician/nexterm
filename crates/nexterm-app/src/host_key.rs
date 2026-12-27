use gpui::{prelude::*, *};
use tokio::sync::oneshot;

use crate::{tab::Tab, ui::*};

pub(super) struct HostKey {
    pub focus: DecisionFocus,
    pub user: String,
    pub host: String,
    pub port: u16,
    pub algorithm: String,
    pub fingerprint: String,
    pub reply: oneshot::Sender<bool>,
}

impl Tab {
    // The login form's Enter key must never affirm a new fingerprint.
    pub(super) fn decide_host_key(&mut self, accept: bool, cx: &mut Context<Self>) {
        if self.foreground
            && !self.blocked()
            && let Some(key) = self.pending_host.take()
        {
            let _ = key.reply.send(accept);
            cx.notify();
        }
    }

    pub(super) fn connecting_view(&self, cx: &mut Context<Self>) -> Div {
        let center = col()
            .flex_1()
            .min_h_0()
            .items_center()
            .justify_center()
            .gap(px(12.));
        if let Some(round) = &self.challenge {
            return center.child(self.challenge_view(round, cx));
        }
        if let Some(delay) = self.retry_delay {
            let max = self
                .plan
                .as_ref()
                .ok()
                .and_then(|plan| plan.policy().retries)
                .unwrap_or(0);
            return center
                .child(icon("server", AMBER, 22.))
                .child(i18n::fmt!(
                    "网络中断，{delay} 秒后进行第 {} / {max} 次重连",
                    "Connection lost. Retry {} of {max} in {delay} s",
                    self.retry_count
                ))
                .child(
                    div()
                        .text_color(rgb(SUBTLE))
                        .child(i18n::t("重新校验主机，不重新发送命令或传输队列")),
                )
                .child(
                    Button::new("stop-retry", i18n::t("停止重试"))
                        .on_click(cx.listener(|ui, _, _, cx| ui.stop_retry(cx))),
                );
        }
        let Some(key) = &self.pending_host else {
            return center
                .when(self.local.is_none(), |s| {
                    s.child(
                        div()
                            .text_color(rgb(SUBTLE))
                            .child(self.plan.as_ref().map(|v| v.describe()).unwrap_or_default()),
                    )
                })
                .text_color(rgb(SUBTLE))
                .child(icon("lock", ACCENT, 22.))
                .child(if self.local.is_some() {
                    i18n::t("正在启动本地终端…")
                } else {
                    i18n::t("正在建立 SSH 连接…")
                });
        };
        let generation = self.generation;
        let endpoint = endpoint::address(&key.user, &key.host, key.port);
        let details = key
            .focus
            .body("trust-details")
            .child(
                div()
                    .font_family(MONO)
                    .child(format!("#{}   {endpoint}", self.id.0)),
            )
            .child(
                col()
                    .gap(px(6.))
                    .p(px(12.))
                    .rounded(px(4.))
                    .bg(rgb(BG))
                    .flex_shrink_0()
                    .child(div().text_color(rgb(SUBTLE)).child(i18n::fmt!(
                        "{}  主机密钥指纹",
                        "{}  host key fingerprint",
                        key.algorithm
                    )))
                    .child(
                        div()
                            .font_family(MONO)
                            .text_size(px(metrics::FIELD))
                            .text_color(rgb(ACCENT))
                            .child(key.fingerprint.clone()),
                    ),
            )
            .child(div().text_color(rgb(SUBTLE)).child(i18n::t(
                "请通过可信渠道核对完整指纹。确认后，Nexterm 会保存此主机的公钥，再提交登录凭据。",
            )));
        let actions = decision::actions()
            .child(
                Button::new("reject-key", i18n::t("取消"))
                    .glyph("close")
                    .focused(key.focus.selected(false))
                    .on_click(cx.listener(move |ui, _, _, cx| {
                        if ui.generation == generation {
                            ui.decide_host_key(false, cx);
                        }
                    })),
            )
            .child(
                Button::new("trust-key", i18n::t("信任并连接"))
                    .glyph("check")
                    .primary(true)
                    .focused(key.focus.selected(true))
                    .on_click(cx.listener(move |ui, _, _, cx| {
                        if ui.generation == generation {
                            ui.decide_host_key(true, cx);
                        }
                    })),
            );
        center.child(
            decision::panel(
                "trust-title",
                514.,
                "lock",
                ACCENT,
                i18n::t("首次连接，请核对主机指纹"),
            )
            .child(details)
            .child(decision::help())
            .child(actions),
        )
    }
}
