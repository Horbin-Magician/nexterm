use super::{Pane, Workspace};
use crate::{
    files::hint,
    tab::{Phase, Tab},
    ui::*,
};
use gpui::{prelude::*, *};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Badge {
    status: &'static str,
    pending: usize,
    percent: Option<u8>,
    attention: bool,
}

impl Tab {
    pub(super) fn badge(&self) -> Badge {
        Badge {
            status: self.status(),
            pending: self.files.outstanding(),
            percent: self.files.percent(),
            attention: self.files.attention() || self.pending_host.is_some(),
        }
    }
}

fn page(count: usize, index: usize, width: f32) -> std::ops::Range<usize> {
    let capacity = (((width - 282.) / 138.).floor() as usize).max(1);
    let start = (index / capacity) * capacity;
    start..(start + capacity).min(count)
}

fn adjacent(index: usize, count: usize, backwards: bool) -> usize {
    if count == 0 {
        return 0;
    }
    (index + if backwards { count - 1 } else { 1 }) % count
}

impl Workspace {
    fn selected_index(&self, cx: &App) -> usize {
        self.tabs
            .iter()
            .position(|t| Some(t.read(cx).id) == self.selected)
            .unwrap_or_default()
    }

    fn select_index(&mut self, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(t) = self.tabs.get(index) {
            self.select_tab(t.read(cx).id, w, cx);
        }
    }

    fn cycle(&mut self, backwards: bool, w: &mut Window, cx: &mut Context<Self>) {
        self.select_index(
            adjacent(self.selected_index(cx), self.tabs.len(), backwards),
            w,
            cx,
        );
    }

    pub(super) fn shortcut(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let name = e.keystroke.key.as_str();
        let m = e.keystroke.modifiers;
        let mac = cfg!(target_os = "macos");
        let command = if mac {
            m.platform && !m.control
        } else {
            m.control && !m.platform
        };
        if self.blocked() {
            if name == "escape" {
                self.answer_close(false, w, cx);
            }
        } else if e.prefer_character_input || m.alt {
            return;
        } else if m.control && !m.platform && name == "tab" {
            self.cycle(m.shift, w, cx);
        } else if command && (mac || m.shift) && name == "t" {
            self.show_profiles(w, cx);
        } else if command && (mac || m.shift) && name == "w" {
            // An auto-repeat must never close the next tab after this one.
            if e.is_held {
                cx.stop_propagation();
                w.prevent_default();
                return;
            }
            if self.pane == Pane::Terminal {
                self.request_close(self.selected, w, cx);
            } else if self.pane == Pane::Queue {
                self.toggle_queue(w, cx);
            } else {
                self.show_terminal(w, cx);
            }
        } else if (command && m.shift && name == "j")
            || (self.pane == Pane::Queue && name == "escape")
        {
            self.toggle_queue(w, cx);
        } else if command
            && !m.shift
            && matches!(name, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9")
        {
            self.select_index(usize::from(name.as_bytes()[0] - b'1'), w, cx);
        } else if self.pane != Pane::Queue {
            return;
        }
        cx.stop_propagation();
        w.prevent_default();
    }

    fn tab_button(&self, tab: &Tab, position: usize, cx: &Context<Self>) -> Stateful<Div> {
        let id = tab.id;
        let selected = Some(id) == self.selected && self.pane == Pane::Terminal;
        let badge = tab.badge();
        let profile = &tab.target.profile;
        let dot = if badge.attention || tab.phase == Phase::Connecting {
            AMBER
        } else if tab.phase == Phase::Live {
            ACCENT
        } else {
            MUTED
        };
        let mut tip = format!(
            "#{}   {}   ·   {}   ·   {}",
            id.0,
            profile.name,
            profile.address(),
            tab.status()
        );
        if position < 9 {
            tip.push_str(&format!(
                "    {}{}",
                if cfg!(target_os = "macos") {
                    "⌘"
                } else {
                    "Ctrl+"
                },
                position + 1
            ));
        }
        row()
            .id(("session-tab", id.0))
            .map(smoke_target!(Tab(id)))
            .h(px(34.))
            .flex_1()
            .min_w_0()
            .max_w(px(208.))
            .pl(px(10.))
            .pr(px(5.))
            .gap(px(6.))
            .rounded(px(7.))
            .when_else(
                selected,
                |s| {
                    s.bg(rgb(0x203b3c))
                        .border_1()
                        .border_color(rgb(0x36615d))
                        .text_color(rgb(ACCENT))
                },
                |s| s.text_color(rgb(SUBTLE)).hover(|s| s.bg(rgb(RAISED))),
            )
            .cursor_pointer()
            .tooltip(hint(tip))
            .child(
                div()
                    .size(px(7.))
                    .rounded_full()
                    .flex_shrink_0()
                    .bg(rgb(dot)),
            )
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(rgb(if selected { ACCENT } else { MUTED }))
                    .child(format!("#{}", id.0)),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .child(profile.name.clone()),
            )
            .when_some(badge.percent, |s, percent| {
                s.child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(ACCENT))
                        .child(format!("{percent}%")),
                )
            })
            .when(badge.attention, |s| s.child(icon("alert", AMBER, 14.)))
            .child(
                row()
                    .id(("close-tab", id.0))
                    .map(smoke_target!(CloseTab(id)))
                    .size(px(21.))
                    .flex_shrink_0()
                    .rounded(px(4.))
                    .justify_center()
                    .hover(|s| s.bg(rgb(0x414d5d)))
                    .child(icon("close", SUBTLE, 14.))
                    .tooltip(hint(if cfg!(target_os = "macos") {
                        "关闭标签  ⌘W"
                    } else {
                        "关闭标签  Ctrl+Shift+W"
                    }))
                    .on_click(cx.listener(move |ui, _, w, cx| {
                        cx.stop_propagation();
                        ui.request_close(Some(id), w, cx);
                    })),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |ui, _, w, cx| {
                    cx.stop_propagation();
                    ui.request_close(Some(id), w, cx);
                }),
            )
            .on_click(cx.listener(move |ui, _, w, cx| ui.select_tab(id, w, cx)))
    }

    pub(super) fn tab_bar(&self, w: &Window, cx: &mut Context<Self>) -> Div {
        let mut pending = 0;
        let mut attention = false;
        for tab in &self.tabs {
            let t = tab.read(cx);
            pending += t.files.outstanding();
            attention |= t.files.attention();
        }
        let range = page(
            self.tabs.len(),
            self.selected_index(cx),
            w.viewport_size().width.into(),
        );
        let overflow = range.len() < self.tabs.len();
        let next = if range.end == self.tabs.len() {
            0
        } else {
            range.end
        };
        let prev = range.start.checked_sub(1).unwrap_or(self.tabs.len() - 1);
        let mut group = row().flex_1().min_w_0().gap(px(4.));
        if overflow {
            group = group.child(
                small_button("back")
                    .tooltip(hint("上一组标签"))
                    .on_click(cx.listener(move |ui, _, w, cx| ui.select_index(prev, w, cx))),
            );
        }
        for i in range {
            group = group.child(self.tab_button(self.tabs[i].read(cx), i, cx));
        }
        if overflow {
            group = group.child(
                small_button("arrow")
                    .tooltip(hint("下一组标签"))
                    .on_click(cx.listener(move |ui, _, w, cx| ui.select_index(next, w, cx))),
            );
        }
        let mac = cfg!(target_os = "macos");
        row()
            .w_full()
            .flex_shrink_0()
            .h(px(46.))
            .px(px(11.))
            .gap(px(8.))
            .bg(rgb(0x10161e))
            .border_b_1()
            .border_color(rgb(RULE))
            .child(
                button("profiles", "list", "会话", self.in_profiles())
                    .px(px(10.))
                    .h(px(31.))
                    .on_click(cx.listener(|ui, _, w, cx| ui.show_profiles(w, cx))),
            )
            .child(
                group.child(
                    small_button("plus")
                        .tooltip(hint(if mac {
                            "新标签  ⌘T"
                        } else {
                            "新标签  Ctrl+Shift+T"
                        }))
                        .on_click(cx.listener(|ui, _, w, cx| ui.show_profiles(w, cx))),
                ),
            )
            .child(
                button(
                    "transfer-queue",
                    "queue",
                    "传输队列",
                    self.pane == Pane::Queue,
                )
                .px(px(10.))
                .h(px(31.))
                .tooltip(hint(if mac {
                    "传输队列  ⇧⌘J"
                } else {
                    "传输队列  Ctrl+Shift+J"
                }))
                .when(pending > 0, |s| {
                    s.child(div().text_size(px(12.)).child(pending.to_string()))
                })
                .when(attention, |s| {
                    s.child(
                        div()
                            .size(px(7.))
                            .rounded_full()
                            .bg(rgb(if self.pane == Pane::Queue { INK } else { AMBER })),
                    )
                })
                .on_click(cx.listener(|ui, _, w, cx| ui.toggle_queue(w, cx))),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{adjacent, page};
    #[test]
    fn current_tab_is_visible_in_every_page_and_wraps() {
        for n in 1..=50 {
            for i in 0..n {
                for w in [760., 880., 1120., 1600., 3840.] {
                    let range = page(n, i, w);
                    assert!(range.contains(&i) && range.end <= n);
                }
                assert_eq!(adjacent(adjacent(i, n, true), n, false), i);
            }
            assert_eq!(adjacent(0, n, true), n - 1);
            assert_eq!(adjacent(n - 1, n, false), 0);
        }
    }
}
