use gpui::{prelude::*, *};
use tokio::sync::oneshot;

use crate::{tab::Tab, ui::*};

pub(super) struct HostKey {
    pub focus: DecisionFocus,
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

    pub(super) fn tab_key_up(&mut self, e: &KeyUpEvent, w: &mut Window, cx: &mut Context<Self>) {
        if !self.foreground || self.blocked() {
            return;
        }
        if let Some(key) = &mut self.pending_host {
            if let Some(approve) = key.focus.up(e) {
                self.decide_host_key(approve, cx);
            }
            w.prevent_default();
            cx.stop_propagation();
        }
    }

    pub(super) fn connecting_view(&self, cx: &mut Context<Self>) -> Div {
        let center = col()
            .flex_1()
            .min_h_0()
            .items_center()
            .justify_center()
            .gap(px(12.));
        let Some(key) = &self.pending_host else {
            return center
                .text_color(rgb(SUBTLE))
                .child(icon("lock", ACCENT, 22.))
                .child("正在建立 SSH 连接…");
        };
        let generation = self.generation;
        let endpoint = endpoint::address(&self.target.profile.user, &key.host, key.port);
        let details = decision::body("trust-details")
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
                    .child(
                        div()
                            .text_color(rgb(SUBTLE))
                            .child(format!("{}  主机密钥指纹", key.algorithm)),
                    )
                    .child(
                        div()
                            .font_family(MONO)
                            .text_size(px(metrics::FIELD))
                            .text_color(rgb(ACCENT))
                            .child(key.fingerprint.clone()),
                    ),
            )
            .child(div().text_color(rgb(SUBTLE)).child(
                "请通过可信渠道核对完整指纹。确认后，Nexterm 会保存此主机的公钥，再提交登录凭据。",
            ));
        let actions = decision::actions()
            .child(
                Button::new("reject-key", "取消")
                    .glyph("close")
                    .focused(key.focus.selected(false))
                    .on_click(cx.listener(move |ui, _, _, cx| {
                        if ui.generation == generation {
                            ui.decide_host_key(false, cx);
                        }
                    })),
            )
            .child(
                Button::new("trust-key", "信任并连接")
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
                "首次连接，请核对主机指纹",
            )
            .child(details)
            .child(decision::help())
            .child(actions),
        )
    }
}
