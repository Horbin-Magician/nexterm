//! Layout only. Input, composition and secret ownership stay in Field.
use super::*;
use crate::field::Field;

pub fn labeled(
    label: &'static str,
    input: &Entity<Field>,
    invalid: bool,
    w: &Window,
    cx: &App,
) -> Div {
    col()
        .min_w_0()
        .gap(px(4.))
        .child(
            div()
                .text_size(px(metrics::META))
                .text_color(rgb(if invalid { RED } else { SUBTLE }))
                .child(label),
        )
        .child(div().relative().child(input.clone()).when(invalid, |s| {
            let r = metrics::CONTROL_RADIUS;
            s.child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(px(r))
                    .border_2()
                    .border_color(rgb(RED)),
            )
            .when(input.read(cx).clone_focus().is_focused(w), |s| {
                s.child(decision::ring(r + 4., false).inset(px(-4.)))
            })
        }))
}

pub fn error(message: String) -> Div {
    row()
        .flex_shrink_0()
        .gap(px(6.))
        .text_color(rgb(RED))
        .text_size(px(metrics::META))
        .child(icon("alert", RED, metrics::SMALL_ICON))
        .child(div().flex_1().min_w_0().child(message))
}
