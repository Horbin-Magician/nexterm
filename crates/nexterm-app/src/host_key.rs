use gpui::{prelude::*, *};
use tokio::sync::oneshot;

use crate::{tab::Tab, ui::*};

pub(super) struct HostKey {
    pub host: String,
    pub port: u16,
    pub algorithm: String,
    pub fingerprint: String,
    pub reply: oneshot::Sender<bool>,
}

impl Tab {
    // The login form's Enter key must never affirm a new fingerprint.
    pub(super) fn decide_host_key(&mut self, accept: bool, cx: &mut Context<Self>) {
        if let Some(key) = self.pending_host.take() {
            let _ = key.reply.send(accept);
            cx.notify();
        }
    }

    pub(super) fn connecting_view(&self, cx: &mut Context<Self>) -> Div {
        let center = col().flex_1().items_center().justify_center().gap(px(14.));
        let Some(key) = &self.pending_host else {
            return center
                .text_color(rgb(SUBTLE))
                .child(icon("lock", ACCENT, 26.))
                .child("正在建立 SSH 连接…");
        };
        let fingerprint = key.fingerprint.clone();
        let details = col()
            .bg(rgb(BG))
            .p(px(15.))
            .gap(px(10.))
            .rounded(px(7.))
            .child(
                row()
                    .gap(px(10.))
                    .child(icon("server", SUBTLE, 16.))
                    .child(div().flex_1().min_w_0().child(key.host.clone()))
                    .child(
                        div()
                            .text_color(rgb(SUBTLE))
                            .child(format!("端口 {}", key.port)),
                    ),
            )
            .child(div().h(px(1.)).bg(rgb(RULE)))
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
                    .child(fingerprint),
            );
        let actions = row()
            .justify_end()
            .gap(px(10.))
            .child(
                button("reject-key", "close", "取消", false)
                    .on_click(cx.listener(|ui, _, _, cx| ui.decide_host_key(false, cx))),
            )
            .child(
                button("trust-key", "check", "信任并连接", true)
                    .on_click(cx.listener(|ui, _, _, cx| ui.decide_host_key(true, cx))),
            );
        center.child(
            col().w(px(514.)).p(px(24.)).gap(px(18.))
                .rounded(px(14.)).border_1().border_color(rgb(RULE)).bg(rgb(PANEL))
                .child(row().gap(px(10.))
                    .child(icon("lock", ACCENT, 21.))
                    .child(div().text_size(px(19.)).font_weight(FontWeight::SEMIBOLD).child("首次连接，请核对主机指纹")))
                .child(details)
                .child(div().text_color(rgb(SUBTLE)).child(
                    "请通过可信渠道核对以上指纹。确认后，Nexterm 会保存这台主机的公钥，再提交登录凭据。"))
                .child(actions)
        )
    }
}
