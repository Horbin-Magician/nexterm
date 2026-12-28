use super::{Pane, Workspace};
use crate::{
    tab::{Phase, Tab},
    ui::*,
};
use gpui::{prelude::*, *};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Badge {
    status: &'static str,
    pending: usize,
    percent: Option<u8>,
    attention: Option<&'static str>,
}

impl Tab {
    pub(super) fn badge(&self) -> Badge {
        Badge {
            status: self.status(),
            pending: self.files.outstanding(),
            percent: self.files.percent(),
            attention: if self.challenge.is_some() {
                Some(i18n::t("等待交互认证"))
            } else if self.pending_host.is_some() {
                Some(i18n::t("等待核对主机指纹"))
            } else {
                self.files
                    .attention_label()
                    .or_else(|| self.connection_issue())
            },
        }
    }
}

#[cfg(windows)]
const CAPTION_BUTTON: f32 = 46.;
#[cfg(windows)]
const DRAG_MIN: f32 = 48.;

// Native hit tests preserve snap layouts, double-click and WM_CLOSE.
#[cfg(windows)]
fn controls(w: &Window) -> Div {
    let button = |area, glyph, hover| {
        row()
            .w(px(CAPTION_BUTTON))
            .h_full()
            .justify_center()
            .window_control_area(area)
            .hover(move |s| s.bg(rgb(hover)))
            .child(icon(glyph, TEXT, 16.))
    };
    let zoom = if w.is_maximized() {
        "window-restore"
    } else {
        "window-max"
    };
    row()
        .flex_shrink_0()
        .h_full()
        .child(button(WindowControlArea::Min, "window-min", HOVER))
        .child(button(WindowControlArea::Max, zoom, HOVER))
        .child(button(WindowControlArea::Close, "close", 0xc42b1c))
}

fn strip() -> Div {
    row()
        .w_full()
        .flex_shrink_0()
        .h(px(metrics::TABS))
        .bg(rgb(PANEL))
        .border_b_1()
        .border_color(rgb(RULE))
}

#[cfg(windows)]
pub(super) fn caption(w: &Window) -> Div {
    strip()
        .child(
            row()
                .flex_1()
                .h_full()
                .pl(px(12.))
                .window_control_area(WindowControlArea::Drag)
                .text_color(rgb(TEXT))
                .child(brand()),
        )
        .child(controls(w))
}

// The available width has already excluded the measured session, new-tab
// and queue buttons. Pagination controls consume space only on overflow.
fn page(count: usize, index: usize, available: f32) -> std::ops::Range<usize> {
    let overflow = count as f32 * metrics::TAB_MIN > available;
    let budget = available - if overflow { 2. * metrics::COMPACT } else { 0. };
    let capacity = ((budget / metrics::TAB_MIN).floor() as usize).max(1);
    let start = (index / capacity) * capacity;
    start..(start + capacity).min(count)
}

fn measure(w: &Window, label: &str, size: f32) -> f32 {
    let mut face = w.text_style().font();
    face.weight = FontWeight::MEDIUM;
    f32::from(line(w, label, face, size, TEXT, None).width).ceil()
}

fn adjacent(index: usize, count: usize, backwards: bool) -> usize {
    if count == 0 {
        return 0;
    }
    (index + if backwards { count - 1 } else { 1 }) % count
}

impl Workspace {
    fn selected_index(&self, _cx: &App) -> usize {
        self.groups
            .iter()
            .position(|g| Some(g.active) == self.selected)
            .unwrap_or_default()
    }

    fn select_index(&mut self, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(g) = self.groups.get(index) {
            self.select_tab(g.active, w, cx);
        }
    }

    fn cycle(&mut self, backwards: bool, w: &mut Window, cx: &mut Context<Self>) {
        self.select_index(
            adjacent(self.selected_index(cx), self.groups.len(), backwards),
            w,
            cx,
        );
    }

    pub(super) fn decision_key_up(
        &mut self,
        e: &KeyUpEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !super::lock::allow_input(w, cx) || self.tool.is_some() {
            return;
        }
        if let Some(request) = &mut self.confirmation {
            if let Some(approve) = request.focus.up(e) {
                self.answer_close(approve, w, cx);
            }
        } else if self.in_profiles() && self.profiles.pending.is_some() {
            match self.profiles.decision.up(e) {
                Some(true) => self.confirm_navigation(w, cx),
                Some(false) => self.cancel_navigation(w, cx),
                None => {}
            }
        } else if self.pane == Pane::Queue && !self.quitting {
            self.queue_release(e, w, cx);
        } else {
            return;
        }
        cx.stop_propagation();
        w.prevent_default();
    }

    pub(super) fn shortcut(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if !super::lock::allow_input(w, cx) {
            return;
        }
        let name = e.keystroke.key.as_str();
        let m = e.keystroke.modifiers;
        let mac = cfg!(target_os = "macos");
        let command = if mac {
            m.platform && !m.control
        } else {
            m.control && !m.platform
        };
        if command && m.shift && !m.alt && !e.is_held && name == "k" {
            self.request_lock(w, cx);
            cx.stop_propagation();
            w.prevent_default();
            return;
        }
        if self.tool.is_some() {
            self.tool_key(e, w, cx);
            return;
        }
        if self.quitting {
            // Cleanup cannot be interrupted.
        } else if let Some(request) = &mut self.confirmation {
            if let Some(approve) = request.focus.down(e) {
                self.answer_close(approve, w, cx);
            }
            cx.notify();
        } else if self.in_profiles() && self.profiles.pending.is_some() {
            if self.profiles.decision.down(e).is_some() {
                self.cancel_navigation(w, cx);
            }
            cx.notify();
        } else if self.pane == Pane::Queue && self.queue.in_details() {
            self.queue_key(e, w, cx);
        } else if e.prefer_character_input || m.alt {
            return;
        } else if command && m.shift && self.run_binding(name, e.is_held, w, cx) {
            // Command+Shift bindings are resolved against the current owner.
        } else if self.pane == Pane::Terminal
            && command
            && m.shift
            && !e.is_held
            && matches!(name, "[" | "]")
        {
            self.next_pane(name == "[", w, cx);
        } else if command && !m.shift && name == "," {
            self.open_settings(w, cx);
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
        } else if self.pane == Pane::Queue && name == "escape" {
            if !e.is_held {
                self.toggle_queue(w, cx);
            }
        } else if command
            && !m.shift
            && matches!(name, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9")
        {
            self.select_index(usize::from(name.as_bytes()[0] - b'1'), w, cx);
        } else if self.pane == Pane::Queue {
            self.queue_key(e, w, cx);
        } else {
            return;
        }
        cx.stop_propagation();
        w.prevent_default();
    }

    fn tab_button(
        &self,
        tab: &Tab,
        position: usize,
        width: f32,
        w: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let id = tab.id;
        let selected = Some(id) == self.selected && self.pane == Pane::Terminal;
        let badge = tab.badge();
        let profile = &tab.target.profile;
        let group = &self.groups[position];
        let production = group
            .tree
            .ids()
            .iter()
            .any(|id| self.tab(*id, cx).is_some_and(|t| t.read(cx).production));
        let count = group.tree.ids().len();
        let number = if count > 1 {
            format!("#{} ×{}", id.0, count)
        } else {
            format!("#{}", id.0)
        };
        let title = if group.title.is_empty() {
            &profile.name
        } else {
            &group.title
        };
        let mut tip = format!(
            "{number}   {}\n{}   ·   {}",
            profile.name,
            endpoint::full(profile),
            badge.status
        );
        if let Some(note) = badge.attention.filter(|note| *note != badge.status) {
            tip.push_str(&format!("   ·   {note}"));
        }
        if let Some(percent) = badge.percent {
            tip.push_str(&format!("   ·   {percent}%"));
        }
        if position < 9 {
            tip.push_str(&format!("    {}{}", shortcut::POSITION, position + 1));
        }
        let percent = badge.percent.filter(|_| !production).filter(|_| {
            // Reserve the status, stable number and close target first. Use
            // a fixed 99% budget so a digit change cannot push the name around.
            badge.attention.is_none()
                && measure(w, &profile.name, metrics::BODY)
                    + measure(w, &number, metrics::META)
                    + 108.
                    <= width
        });
        let marker = if badge.attention.is_some() {
            icon("alert", AMBER, 14.).into_any_element()
        } else {
            match tab.phase {
                Phase::Live => status::dot(SUCCESS).into_any_element(),
                Phase::Connecting => status::dot(AMBER).into_any_element(),
                Phase::Finishing | Phase::Closed => {
                    icon("disconnect", MUTED, 12.).into_any_element()
                }
            }
        };
        row()
            .id(("session-tab", id.0))
            .map(smoke_target!(Tab(id)))
            .relative()
            .w(px(width))
            .h_full()
            .flex_shrink_0()
            .pl(px(10.))
            .pr(px(4.))
            .gap(px(5.))
            .cursor_pointer()
            .when_else(
                selected,
                |s| {
                    s.bg(rgb(BG))
                        .text_color(rgb(TEXT))
                        .child(status::underline())
                },
                |s| s.text_color(rgb(SUBTLE)).hover(|s| s.bg(rgb(HOVER))),
            )
            .tooltip(hint(tip))
            .on_drag(
                super::windows::TabDrag {
                    id,
                    source: w.window_handle(),
                    title: title.clone(),
                },
                |value, _, _, cx| cx.new(|_| value.clone()),
            )
            .on_drop(
                cx.listener(move |ui, drag: &super::windows::TabDrag, w, cx| {
                    ui.drop_group(drag, Some(id), w, cx)
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |ui, _, w, cx| {
                    ui.select_tab(id, w, cx);
                    ui.open_layout_tools(w, cx);
                }),
            )
            .child(
                row()
                    .w(px(14.))
                    .flex_shrink_0()
                    .justify_center()
                    .child(marker),
            )
            .when(production, |s| s.child(production_label()))
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(px(metrics::META))
                    .text_color(rgb(group.tint.unwrap_or(if selected {
                        ACCENT
                    } else {
                        MUTED
                    })))
                    .child(number),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .font_weight(if selected {
                        FontWeight::SEMIBOLD
                    } else {
                        FontWeight::MEDIUM
                    })
                    .child(title.clone()),
            )
            .when_some(percent, |s, n| {
                s.child(
                    div()
                        .text_size(px(metrics::META))
                        .w(px(28.))
                        .text_right()
                        .text_color(rgb(INFO))
                        .child(format!("{n}%")),
                )
            })
            .child(
                row()
                    .id(("close-tab", id.0))
                    .map(smoke_target!(CloseTab(id)))
                    .size(px(metrics::TAB_CLOSE))
                    .flex_shrink_0()
                    .rounded(px(4.))
                    .justify_center()
                    .hover(|s| s.bg(rgb(RAISED)))
                    .active(|s| s.bg(rgb(SELECTED)))
                    .child(icon("close", SUBTLE, 14.))
                    .tooltip(hint(if count > 1 {
                        i18n::t("关闭整个分屏标签")
                    } else {
                        i18n::t(shortcut::CLOSE_TAB)
                    }))
                    .on_click(cx.listener(move |ui, _, w, cx| {
                        cx.stop_propagation();
                        ui.close_group(id, w, cx);
                    })),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |ui, _, w, cx| {
                    cx.stop_propagation();
                    ui.close_group(id, w, cx);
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
        let count = if pending > 999 {
            "999+".into()
        } else {
            pending.to_string()
        };
        let profiles_width = measure(w, i18n::t("会话"), metrics::BODY) + 44.;
        let queue_width = measure(w, i18n::t("传输队列"), metrics::BODY)
            + 44.
            + if pending > 0 {
                measure(w, &count, metrics::META) + 6.
            } else {
                0.
            }
            + if attention { 20. } else { 0. };
        let padding = 6.;
        let available = f32::from(w.viewport_size().width)
            - profiles_width
            - queue_width
            - 2. * padding
            - 4. * metrics::COMPACT;
        #[cfg(windows)]
        let available = available - 3. * CAPTION_BUTTON - DRAG_MIN;
        let range = page(self.groups.len(), self.selected_index(cx), available);
        let overflow = range.len() < self.groups.len();
        let width = ((available - if overflow { 2. * metrics::COMPACT } else { 0. })
            / range.len().max(1) as f32)
            .min(metrics::TAB_MAX);
        let pager = |previous| {
            let (id, glyph, mut tip, page, outside) = if previous {
                (
                    "tab-prev",
                    "back",
                    i18n::t("上一组标签").to_owned(),
                    range.start.checked_sub(1).unwrap_or(self.groups.len() - 1),
                    0..range.start,
                )
            } else {
                (
                    "tab-next",
                    "arrow",
                    i18n::t("下一组标签").to_owned(),
                    range.end % self.groups.len(),
                    range.end..self.groups.len(),
                )
            };
            let mut warn = false;
            for index in outside {
                let t = self.tab(self.groups[index].active, cx).unwrap().read(cx);
                if let Some(reason) = t.badge().attention {
                    warn = true;
                    tip.push_str(&format!("\n#{} · {reason}", t.id.0));
                }
            }
            Button::icon(id, glyph)
                .build()
                .relative()
                .tooltip(hint(tip))
                .map(smoke_target!(Button(id)))
                .when(warn, |s| {
                    s.child(icon("alert", AMBER, 12.).absolute().right_0().top_0())
                })
                .on_click(cx.listener(move |ui, _, w, cx| ui.select_index(page, w, cx)))
        };
        let mut group = row().flex_1().min_w_0().h_full().on_drop(cx.listener(
            |ui, drag: &super::windows::TabDrag, w, cx| ui.drop_group(drag, None, w, cx),
        ));
        if overflow {
            group = group.child(pager(true));
        }
        for i in range.clone() {
            group = group.child(self.tab_button(
                self.tab(self.groups[i].active, cx).unwrap().read(cx),
                i,
                width,
                w,
                cx,
            ));
        }
        if overflow {
            group = group.child(pager(false));
        }
        let navigation = |id, glyph, label, width, selected| {
            Button::new(id, label)
                .glyph(glyph)
                .compact()
                .ghost()
                .build()
                .relative()
                .rounded_none()
                .h_full()
                .w(px(width))
                .when(selected, |s| {
                    s.text_color(rgb(TEXT))
                        .bg(rgb(BG))
                        .child(status::underline())
                })
        };
        let group = group.child(
            Button::icon("new-tab", "plus")
                .build()
                .map(smoke_target!(Button("new-tab")))
                .tooltip(hint(i18n::t(shortcut::NEW_TAB)))
                .on_click(cx.listener(|ui, _, w, cx| ui.show_profiles(w, cx))),
        );
        #[cfg(windows)]
        let group = group.child(
            div()
                .flex_1()
                .min_w(px(DRAG_MIN))
                .h_full()
                .window_control_area(WindowControlArea::Drag),
        );
        let bar = strip()
            .map(smoke_target!(Region("tab-strip")))
            .pl(px(padding))
            .child(
                navigation(
                    "profiles",
                    "list",
                    i18n::t("会话"),
                    profiles_width,
                    self.in_profiles(),
                )
                .on_click(cx.listener(|ui, _, w, cx| ui.show_profiles(w, cx))),
            )
            .child(group)
            .child(self.command_button(false, cx))
            .child(self.layout_button(false, cx))
            .child(self.tools_button(false, cx))
            .child(
                navigation(
                    "transfer-queue",
                    "queue",
                    i18n::t("传输队列"),
                    queue_width,
                    self.pane == Pane::Queue,
                )
                .tooltip(hint(i18n::fmt!(
                    "传输队列  {}{}",
                    "Transfer queue  {}{}",
                    super::bindings::label("queue", cx),
                    if attention {
                        i18n::t(" · 有任务需要处理")
                    } else {
                        ""
                    }
                )))
                .when(pending > 0, |s| {
                    s.child(
                        div()
                            .text_size(px(metrics::META))
                            .text_color(rgb(INFO))
                            .child(count),
                    )
                })
                .when(attention, |s| s.child(icon("alert", AMBER, 14.)))
                .on_click(cx.listener(|ui, _, w, cx| ui.toggle_queue(w, cx))),
            );
        #[cfg(windows)]
        let bar = bar.child(controls(w).ml(px(padding)));
        #[cfg(not(windows))]
        let bar = bar.pr(px(padding));
        bar
    }
}

#[cfg(test)]
mod tests {
    use super::{adjacent, page};
    #[test]
    fn current_tab_is_visible_in_every_page_and_wraps() {
        for n in 1..=50 {
            for i in 0..n {
                for w in [450., 500., 648., 890., 1370., 3610.] {
                    let range = page(n, i, w);
                    assert!(range.contains(&i) && range.end <= n);
                    let pagers = if range.len() < n { 56. } else { 0. };
                    assert!(range.len() as f32 * 138. + pagers <= w);
                }
                assert_eq!(adjacent(adjacent(i, n, true), n, false), i);
            }
            assert_eq!(adjacent(0, n, true), n - 1);
            assert_eq!(adjacent(n - 1, n, false), 0);
        }
    }
}
