//! Status indicators always accompany text or an accessible detail action.
use super::*;

pub fn dot(color: u32) -> Div {
    div()
        .size(px(6.))
        .flex_shrink_0()
        .rounded_full()
        .bg(rgb(color))
}

pub fn underline() -> Div {
    div()
        .absolute()
        .bottom_0()
        .left_0()
        .right_0()
        .h(px(2.))
        .bg(rgb(ACCENT))
}

pub fn divider() -> Div {
    div().w(px(1.)).h(px(16.)).bg(rgb(RULE)).flex_shrink_0()
}
