use super::{
    Pane, Workspace,
    layout::{Axis, Group, Tree},
};
use crate::{
    tab::{Tab, TabId, Target},
    ui::*,
};
use gpui::{prelude::*, *};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_PANE: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, PartialEq)]
struct Divider(TabId, u64);
impl Render for Divider {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

impl Workspace {
    pub(super) fn create_pane(
        &mut self,
        target: Target,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<Tab> {
        let id = TabId(NEXT_PANE.fetch_add(1, Ordering::Relaxed));
        let runtime = self.runtime.clone();
        let production = self.profiles.book.details(target.profile.id).production;
        let style = self.preferences.data.resolve(&target.profile);
        let tab = cx.new(|cx| Tab::new(id, runtime, target, w, cx));
        tab.update(cx, |tab, cx| {
            tab.configure_network(&self.profiles.book);
            tab.production = production;
            tab.apply_style(style, cx);
        });
        self.attach(tab.clone(), w, cx);
        tab
    }

    pub(super) fn attach(&mut self, tab: Entity<Tab>, w: &mut Window, cx: &mut Context<Self>) {
        let lifecycle = cx.subscribe_in(&tab, w, Self::lifecycle);
        let mut badge = tab.read(cx).badge();
        let status = cx.observe(&tab, move |ui, tab, cx| {
            ui.invalidate_targets(cx);
            let current = tab.read(cx).badge();
            if current != badge
                || ui.pane == Pane::Queue
                || ui.confirmation.is_some()
                || matches!(ui.tool, Some(super::tools::Tool::Operations(_)))
            {
                badge = current;
                cx.notify();
            }
        });
        tab.update(cx, |t, cx| {
            t.move_to_window(w, cx);
            t.observers = Some((lifecycle, status));
        });
        self.tabs.push(tab);
    }

    pub(super) fn current_group(&self) -> Option<&Group> {
        let id = self.selected?;
        self.groups.iter().find(|g| g.tree.contains(id))
    }

    pub(super) fn remove_from_tree(&mut self, id: TabId) {
        let Some(index) = self.groups.iter().position(|g| g.tree.contains(id)) else {
            return;
        };
        let mut group = self.groups.remove(index);
        if let Some(tree) = group.tree.without(id) {
            if group.active == id {
                group.active = tree.ids()[0];
            }
            group.tree = tree;
            group.zoomed = false;
            self.groups.insert(index, group);
        }
        if self.selected == Some(id) {
            self.selected = self
                .groups
                .get(index)
                .or_else(|| self.groups.last())
                .map(|g| g.active);
        }
    }

    /// Visible peers receive repaint frames but never keyboard, IME or paste.
    pub(super) fn hide_siblings(&self, w: &mut Window, cx: &mut Context<Self>) {
        for tab in &self.tabs {
            if tab.read(cx).sibling_visible {
                tab.update(cx, |t, cx| {
                    t.sibling_visible = false;
                    t.terminal_activity(w, cx);
                });
            }
        }
    }

    pub(super) fn update_panes(&self, w: &mut Window, cx: &mut Context<Self>) {
        let visible = self
            .current_group()
            .filter(|g| !g.zoomed && self.pane == Pane::Terminal && !self.blocked());
        let multi = visible.is_some_and(|g| matches!(g.tree, Tree::Split { .. }));
        for tab in &self.tabs {
            let t = tab.read(cx);
            let in_tree = multi && visible.is_some_and(|g| g.tree.contains(t.id));
            let peer = in_tree && self.selected != Some(t.id);
            if t.sibling_visible != peer || t.split != in_tree {
                tab.update(cx, |t, cx| {
                    t.sibling_visible = peer;
                    t.split = in_tree;
                    t.terminal_activity(w, cx);
                    cx.notify();
                });
            }
        }
    }

    pub(super) fn duplicate(&mut self, axis: Option<Axis>, w: &mut Window, cx: &mut Context<Self>) {
        if self.blocked() {
            return;
        }
        let Some(source) = self.active(cx).cloned() else {
            return;
        };
        let origin = source.read(cx).id;
        let target = source.read(cx).target.clone();
        if source.read(cx).blocked() {
            return;
        }
        if let Some(axis) = axis {
            let Some(group) = self.current_group() else {
                return;
            };
            let mut next = group.tree.clone();
            next.split(origin, TabId(0), axis);
            let (min_w, min_h) = next.minimum();
            if next.ids().len() > 8
                || w.viewport_size().width < px(min_w)
                || w.viewport_size().height < px(min_h + metrics::TABS)
            {
                source.update(cx, |t, cx| {
                    t.terminal_notice(i18n::t("分屏空间不足，请扩大窗口或减少窗格"), cx)
                });
                return;
            }
        }
        let plan = source.read(cx).plan.clone();
        let production = source.read(cx).production;
        let local = source.read(cx).local.clone();
        let tab = self.create_pane(target, w, cx);
        tab.update(cx, |t, _| {
            t.plan = plan;
            t.production |= production;
            t.local = local;
            t.files.hidden |= t.local.is_some();
        });
        let id = tab.read(cx).id;
        if let Some(axis) = axis {
            let group = self
                .groups
                .iter_mut()
                .find(|g| g.tree.contains(origin))
                .unwrap();
            group.tree.split(origin, id, axis);
            group.zoomed = false;
            for pane in group.tree.ids() {
                if let Some(t) = self.tab(pane, cx) {
                    t.update(cx, |t, cx| {
                        if !t.files.needs_decision()
                            && !t.files.busy()
                            && t.files.editor_focus(cx).is_none()
                        {
                            t.files.hidden = true;
                        }
                        cx.notify();
                    });
                }
            }
        } else {
            self.groups.push(Group::new(id));
        }
        self.select_tab(id, w, cx);
        // New instance, new authentication. No password or queued input is copied.
        tab.update(cx, |t, cx| t.reconnect(w, cx));
    }

    pub(super) fn zoom_pane(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.blocked() {
            return;
        }
        if let Some(group) = self
            .groups
            .iter_mut()
            .find(|g| Some(g.active) == self.selected)
            && matches!(group.tree, Tree::Split { .. })
        {
            group.zoomed = !group.zoomed;
            self.update_panes(w, cx);
            w.refresh();
            cx.notify();
        }
    }

    pub(super) fn next_pane(&mut self, previous: bool, w: &mut Window, cx: &mut Context<Self>) {
        let Some(g) = self.current_group() else {
            return;
        };
        let ids = g.tree.ids();
        if let Some(index) = ids.iter().position(|&i| Some(i) == self.selected) {
            self.select_tab(
                ids[(index + if previous { ids.len() - 1 } else { 1 }) % ids.len()],
                w,
                cx,
            );
        }
    }

    pub(super) fn pane_tree(&self, w: &Window, cx: &Context<Self>) -> Div {
        let Some(g) = self.current_group() else {
            return div();
        };
        let (width, height) = g.tree.minimum();
        if g.zoomed
            || w.viewport_size().width < px(width)
            || w.viewport_size().height < px(height + metrics::TABS)
        {
            return div().size_full().children(self.active(cx).cloned());
        }
        self.render_tree(&g.tree, g.active, 1, cx)
    }

    fn render_tree(&self, tree: &Tree<TabId>, active: TabId, node: u64, cx: &Context<Self>) -> Div {
        match tree {
            Tree::Pane { value } => {
                let id = *value;
                let selected = id == active;
                let multi = node != 1;
                div()
                    .size_full()
                    .relative()
                    .min_w_0()
                    .min_h_0()
                    .overflow_hidden()
                    .when(multi, |s| {
                        s.border_1()
                            .border_color(rgb(if selected { ACCENT } else { RULE }))
                    })
                    .children(self.tab(id, cx).cloned())
                    .when(!selected, |s| {
                        s.child(
                            div()
                                .absolute()
                                .inset_0()
                                .occlude()
                                .bg(rgba(0x060c171a))
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |ui, _, w, cx| {
                                        cx.stop_propagation();
                                        ui.select_tab(id, w, cx);
                                    }),
                                ),
                        )
                    })
            }
            Tree::Split {
                first,
                second,
                axis,
                ratio,
            } => {
                let horizontal = *axis == Axis::Across;
                let dimension =
                    move |(width, height): (f32, f32)| if horizontal { width } else { height };
                let min_a = dimension(first.minimum());
                let min_b = dimension(second.minimum());
                let drag = Divider(active, node);
                let divider = div()
                    .id(("divider", node))
                    .flex_shrink_0()
                    .bg(rgb(RULE))
                    .hover(|s| s.bg(rgb(FOCUS)))
                    .when_else(
                        horizontal,
                        |s| s.w(px(5.)).h_full().cursor(CursorStyle::ResizeLeftRight),
                        |s| s.h(px(5.)).w_full().cursor(CursorStyle::ResizeUpDown),
                    )
                    .on_drag(drag, |d, _, _, cx| cx.new(|_| *d));
                let cell = |ratio: u16, minimum: f32, contents: Div| {
                    div()
                        .min_w_0()
                        .min_h_0()
                        .overflow_hidden()
                        .when_else(
                            horizontal,
                            |s| s.h_full().min_w(px(minimum)),
                            |s| s.w_full().min_h(px(minimum)),
                        )
                        .flex_basis(relative(ratio as f32 / 1000.))
                        .child(contents)
                };
                div()
                    .size_full()
                    .flex()
                    .when(!horizontal, |s| s.flex_col())
                    .min_w_0()
                    .min_h_0()
                    .child(cell(
                        *ratio,
                        min_a,
                        self.render_tree(first, active, node * 2, cx),
                    ))
                    .child(divider)
                    .child(cell(
                        1000 - *ratio,
                        min_b,
                        self.render_tree(second, active, node * 2 + 1, cx),
                    ))
                    .on_drag_move(
                        cx.listener(move |ui, event: &DragMoveEvent<Divider>, _, cx| {
                            if *event.drag(cx) != drag || ui.blocked() {
                                return;
                            }
                            let b = event.bounds;
                            let offset = event.event.position - b.origin;
                            let total = dimension((b.size.width.into(), b.size.height.into())) - 5.;
                            if total < min_a + min_b {
                                return;
                            }
                            let pos = dimension((offset.x.into(), offset.y.into()))
                                .clamp(min_a, total - min_b);
                            if let Some(group) = ui.groups.iter_mut().find(|g| g.active == active) {
                                group
                                    .tree
                                    .resize(1, node, (pos * 1000. / total).round() as u16);
                                cx.notify();
                            }
                        }),
                    )
            }
        }
    }
}
