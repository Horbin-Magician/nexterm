use crate::{field::Field, tab::Tab, ui::*};
use gpui::{prelude::*, *};
use nexterm_session::Challenge;

pub(crate) struct Round {
    pub request: Challenge,
    pub fields: Vec<Entity<Field>>,
    token: FocusHandle,
}
impl Round {
    pub(crate) fn new(request: Challenge, cx: &mut App) -> Self {
        let fields = request
            .prompts
            .iter()
            .enumerate()
            .map(|(i, p)| {
                Field::new(
                    cx,
                    (i + 1) as isize,
                    if p.echo {
                        "可见输入"
                    } else {
                        "隐藏输入"
                    },
                    "",
                    !p.echo,
                )
            })
            .collect();
        Self {
            request,
            fields,
            token: cx.focus_handle(),
        }
    }
    pub(crate) fn focus(&self, w: &mut Window, cx: &mut App) {
        if let Some(field) = self.fields.first() {
            field.read(cx).clone_focus().focus(w, cx);
        } else {
            self.token.focus(w, cx);
        }
    }
    pub(crate) fn clear(&self, cx: &mut App) {
        for field in &self.fields {
            field.update(cx, |f, cx| {
                f.take(cx);
            });
        }
    }
}
impl Tab {
    fn answer_challenge(&mut self, answer: bool, w: &mut Window, cx: &mut Context<Self>) {
        if !self.foreground || self.blocked() {
            return;
        }
        let Some(round) = self.challenge.take() else {
            return;
        };
        if answer {
            let values = round
                .fields
                .iter()
                .map(|f| f.update(cx, |f, cx| f.take(cx)))
                .collect();
            let _ = round.request.reply.send(values);
        } else {
            round.clear(cx);
            self.disconnect(w, cx);
        }
        self.focus.focus(w, cx);
        cx.notify();
    }

    pub(crate) fn challenge_key(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(round) = &self.challenge else { return };
        if event.prefer_character_input || round.fields.iter().any(|f| f.read(cx).composing()) {
            return;
        }
        match event.keystroke.key.as_str() {
            "escape" => self.answer_challenge(false, w, cx),
            "enter" if !event.is_held => {
                let next = round
                    .fields
                    .iter()
                    .position(|field| field.read(cx).clone_focus().is_focused(w))
                    .and_then(|i| round.fields.get(i + 1));
                if let Some(field) = next {
                    field.read(cx).clone_focus().focus(w, cx)
                } else {
                    self.answer_challenge(true, w, cx)
                }
            }
            _ => return,
        }
        cx.stop_propagation();
        w.prevent_default();
    }

    pub(crate) fn challenge_view(&self, round: &Round, cx: &Context<Self>) -> Div {
        let info = &round.request;
        let body = decision::body("authentication-body")
            .gap(px(9.))
            .child(
                div()
                    .font_family(MONO)
                    .child(endpoint::address(&info.user, &info.host, info.port)),
            )
            .child(
                div()
                    .text_color(rgb(SUBTLE))
                    .child("下列提示由服务器提供。只提交此主机所需的认证信息。"),
            )
            .when(!info.name.is_empty(), |s| {
                s.child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(info.name.clone()),
                )
            })
            .when(!info.instructions.is_empty(), |s| {
                s.child(div().child(info.instructions.clone()))
            })
            .children(
                info.prompts
                    .iter()
                    .zip(&round.fields)
                    .map(|(prompt, field)| {
                        col()
                            .gap(px(5.))
                            .flex_shrink_0()
                            .child(div().child(prompt.text.clone()))
                            .child(field.clone())
                    }),
            );
        let submitted = round.token.clone();
        let cancel = round.token.clone();
        let actions = decision::actions()
            .child(
                Button::new("cancel-challenge", "取消").on_click(cx.listener(
                    move |t, _, w, cx| {
                        if t.challenge.as_ref().is_some_and(|r| r.token == cancel) {
                            t.answer_challenge(false, w, cx)
                        }
                    },
                )),
            )
            .child(
                Button::new("submit-challenge", "提交本轮")
                    .primary(true)
                    .on_click(cx.listener(move |t, _, w, cx| {
                        if t.challenge.as_ref().is_some_and(|r| r.token == submitted) {
                            t.answer_challenge(true, w, cx)
                        }
                    })),
            );
        decision::panel("challenge-title", 490., "lock", ACCENT, "SSH 交互认证")
            .track_focus(&round.token)
            .capture_key_down(cx.listener(|tab, event: &KeyDownEvent, w, cx| {
                if event.keystroke.key != "tab" || event.prefer_character_input {
                    return;
                }
                let Some(round) = &tab.challenge else { return };
                let count = round.fields.len();
                if count > 0 {
                    let current = round
                        .fields
                        .iter()
                        .position(|f| f.read(cx).clone_focus().is_focused(w))
                        .unwrap_or(0);
                    let next = if event.keystroke.modifiers.shift {
                        (current + count - 1) % count
                    } else {
                        (current + 1) % count
                    };
                    round.fields[next].read(cx).clone_focus().focus(w, cx);
                }
                w.prevent_default();
                cx.stop_propagation();
            }))
            .child(body)
            .child(actions)
    }
}
