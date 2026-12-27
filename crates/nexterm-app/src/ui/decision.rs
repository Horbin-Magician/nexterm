//! Shared layout and two-choice keyboard focus. The owning pane retains
//! the request and revalidates it on release. Never use this to approve paste.
use super::*;

#[derive(Default)]
pub struct DecisionFocus {
    approve: bool,
    pressed: Option<bool>,
    scroll: ScrollHandle,
}

impl DecisionFocus {
    pub fn body(&self, id: &'static str) -> Stateful<Div> {
        body(id).track_scroll(&self.scroll)
    }

    pub fn select(&mut self, approve: bool) {
        self.approve = approve;
        self.pressed = None;
    }

    pub fn disarm(&mut self) {
        self.pressed = None;
    }

    pub fn selected(&self, approve: bool) -> bool {
        self.approve == approve
    }

    pub fn down(&mut self, e: &KeyDownEvent) -> Option<bool> {
        let key = &e.keystroke;
        let m = key.modifiers;
        self.pressed = None;
        if e.prefer_character_input
            || m.control
            || m.alt
            || m.platform
            || scroll(&self.scroll, &key.key)
            || e.is_held
        {
            return None;
        }
        match key.key.as_str() {
            "escape" => return Some(false),
            "tab" => self.approve = !self.approve,
            "space" if !m.shift => self.pressed = Some(self.approve),
            _ => {}
        }
        None
    }

    pub fn up(&mut self, e: &KeyUpEvent) -> Option<bool> {
        let key = &e.keystroke;
        let pressed = self.pressed.take()?;
        (key.key == "space" && key.modifiers == Modifiers::default() && self.selected(pressed))
            .then_some(pressed)
    }
}

/// The ring is an overlay, so moving focus never changes a hit target.
pub fn ring(radius: f32, primary: bool) -> Div {
    div()
        .absolute()
        .inset_0()
        .rounded(px(radius))
        .border_2()
        .border_color(rgb(FOCUS))
        .when(primary, |s| {
            s.child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(px((radius - 2.).max(0.)))
                    .border_1()
                    .border_color(rgb(INK)),
            )
        })
}

pub fn panel(
    id: &'static str,
    width: f32,
    glyph: &'static str,
    color: u32,
    title: impl Into<SharedString>,
) -> Div {
    col()
        .w(px(width))
        .max_w(relative(0.92))
        .max_h(relative(0.94))
        .gap(px(12.))
        .p(px(20.))
        .bg(rgb(PANEL))
        .border_1()
        .border_color(rgb(RULE))
        .rounded(px(8.))
        .child(
            row()
                .flex_shrink_0()
                .gap(px(8.))
                .child(icon(glyph, color, 18.))
                .child(
                    div()
                        .id(id)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(metrics::TITLE))
                        .child(title.into()),
                ),
        )
}

pub fn body(id: &'static str) -> Stateful<Div> {
    col().id(id).min_h_0().overflow_y_scroll().gap(px(8.))
}

/// Keep lengthy endpoints and paths readable without a pointing device.
pub fn scroll(handle: &ScrollHandle, key: &str) -> bool {
    let y = handle.offset().y;
    let page = handle.bounds().size.height.max(px(24.));
    let top = match key {
        "pageup" => y + page,
        "pagedown" => y - page,
        "up" => y + px(22.),
        "down" => y - px(22.),
        "home" => px(0.),
        "end" => -handle.max_offset().y,
        _ => return false,
    };
    handle.set_offset(point(px(0.), top.clamp(-handle.max_offset().y, px(0.))));
    true
}

pub fn help() -> Div {
    div()
        .flex_shrink_0()
        .text_size(px(metrics::META))
        .text_color(rgb(MUTED))
        .child(i18n::t("Tab 切换操作    空格选择    Esc 返回"))
}

pub fn actions() -> Div {
    row().flex_shrink_0().gap(px(8.)).justify_end()
}

pub fn overlay(scrim: u32) -> Div {
    col()
        .absolute()
        .inset_0()
        .items_center()
        .justify_center()
        .occlude()
        .bg(rgba(scrim))
        .cursor_default()
}

#[cfg(test)]
mod tests {
    use super::{DecisionFocus, KeyDownEvent, KeyUpEvent, Keystroke};

    fn down(key: &'static str) -> KeyDownEvent {
        KeyDownEvent {
            keystroke: Keystroke::parse(key).unwrap(),
            is_held: false,
            prefer_character_input: false,
        }
    }
    fn release(focus: &mut DecisionFocus) -> Option<bool> {
        focus.up(&KeyUpEvent {
            keystroke: Keystroke::parse("space").unwrap(),
        })
    }

    #[test]
    fn approval_requires_explicit_focus_and_a_matching_release() {
        let mut focus = DecisionFocus::default();
        assert!(focus.selected(false));
        assert_eq!(focus.down(&down("enter")), None);
        focus.down(&down("space"));
        assert_eq!(release(&mut focus), Some(false));
        focus.down(&down("tab"));
        for e in [
            down("enter"),
            down("ctrl-space"),
            KeyDownEvent {
                is_held: true,
                ..down("space")
            },
            KeyDownEvent {
                prefer_character_input: true,
                ..down("space")
            },
        ] {
            assert_eq!(focus.down(&e), None);
            assert_eq!(release(&mut focus), None);
        }
        focus.down(&down("space"));
        focus.down(&down("shift-tab"));
        assert_eq!(release(&mut focus), None);
        focus.down(&down("tab"));
        focus.down(&down("space"));
        assert_eq!(release(&mut focus), Some(true));
        assert_eq!(release(&mut focus), None);
    }
}
