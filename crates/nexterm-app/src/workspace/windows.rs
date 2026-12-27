use super::{
    Pane, Workspace,
    layout::{Group, Layout, SavedGroup, SavedPane},
};
use crate::{
    tab::{Tab, TabId, Target},
    ui::*,
};
use gpui::{prelude::*, *};
use nexterm_session::{
    Trust,
    profile::{Method, Profile},
};

#[derive(Clone)]
pub(super) struct TabDrag {
    pub source: AnyWindowHandle,
    pub id: TabId,
    pub title: String,
}

impl Render for TabDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        row()
            .p(px(8.))
            .max_w(px(230.))
            .bg(rgb(SELECTED))
            .text_color(rgb(TEXT))
            .rounded(px(6.))
            .child(div().truncate().child(self.title.clone()))
    }
}

struct Detached {
    group: Group,
    panes: Vec<Entity<Tab>>,
}

impl Workspace {
    pub(crate) fn initial_bounds(cx: &App) -> Bounds<Pixels> {
        if crate::launch::safe_mode() {
            return Bounds::centered(None, size(px(1120.), px(700.)), cx);
        }
        let state = Self::config_directory().and_then(|dir| {
            nexterm_session::settings::Store::<super::layout::Layouts>::load(&dir).ok()
        });
        if let Some(state) = state
            && state.data.restore_on_start
            && let Some(layout) = state.data.last
        {
            return safe_bounds(layout.bounds, cx);
        }
        Bounds::centered(None, size(px(1120.), px(700.)), cx)
    }

    fn detach_group(
        &mut self,
        id: TabId,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Detached> {
        if self.blocked() || self.profiles.pending.is_some() {
            return None;
        }
        let index = self.groups.iter().position(|g| g.tree.contains(id))?;
        let ids = self.groups[index].tree.ids();
        if ids.iter().any(|&key| {
            self.tab(key, cx).is_none_or(|t| {
                let tab = t.read(cx);
                tab.blocked() || tab.files.picking
            })
        }) {
            return None;
        }
        let selected = self.selected.is_some_and(|key| ids.contains(&key));
        if selected && self.pane == Pane::Terminal {
            self.leave(w, cx);
        }
        let group = self.groups.remove(index);
        let mut panes = Vec::new();
        self.tabs.retain(|tab| {
            if !ids.contains(&tab.read(cx).id) {
                return true;
            }
            tab.update(cx, |t, cx| {
                t.set_foreground(false, w, cx);
                t.observers = None;
            });
            panes.push(tab.clone());
            false
        });
        if selected {
            self.selected = self
                .groups
                .get(index)
                .or_else(|| self.groups.last())
                .map(|g| g.active);
            self.restore(w, cx);
        }
        cx.notify();
        Some(Detached { group, panes })
    }

    pub(super) fn drop_group(
        &mut self,
        drag: &TabDrag,
        before: Option<TabId>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        if self.blocked() || self.profiles.pending.is_some() {
            return;
        }
        let place = |groups: &[Group]| {
            before
                .and_then(|key| groups.iter().position(|g| g.tree.contains(key)))
                .unwrap_or(groups.len())
        };
        if drag.source == w.window_handle() {
            if let Some(index) = self.groups.iter().position(|g| g.tree.contains(drag.id)) {
                let to = place(&self.groups);
                if to != index {
                    let group = self.groups.remove(index);
                    self.groups.insert(to.min(self.groups.len()), group);
                    cx.notify();
                }
            }
            return;
        }
        let Some(source) = drag.source.downcast::<Workspace>() else {
            return;
        };
        if let Ok(Some(Detached { group, panes })) =
            source.update(cx, |ui, w, cx| ui.detach_group(drag.id, w, cx))
        {
            let id = group.active;
            for t in panes {
                self.attach(t, w, cx);
            }
            self.groups.insert(place(&self.groups), group);
            self.select_tab(id, w, cx);
            #[cfg(feature = "ui-smoke")]
            if crate::smoke::background_run() {
                return;
            }
            w.activate_window();
        }
    }

    pub(super) fn new_window(&self, detach: Option<TabId>, w: &Window, cx: &Context<Self>) {
        let drag = detach.map(|id| TabDrag {
            source: w.window_handle(),
            id,
            title: String::new(),
        });
        self.spawn_window(None, drag, cx);
    }

    fn spawn_window(&self, layout: Option<Layout>, drag: Option<TabDrag>, cx: &Context<Self>) {
        let runtime = self.runtime.clone();
        cx.spawn(async move |_, cx| {
            let task = cx.update(|cx| {
                let bounds = layout
                    .as_ref()
                    .map(|l| safe_bounds(l.bounds, cx))
                    .unwrap_or_else(|| Bounds::centered(None, size(px(1120.), px(700.)), cx));
                let options = WindowOptions {
                    titlebar: Some(TitlebarOptions {
                        title: Some("Nexterm".into()),
                        ..Default::default()
                    }),
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(px(760.), px(550.))),
                    #[cfg(feature = "ui-smoke")]
                    focus: !crate::smoke::background_run(),
                    ..Default::default()
                };
                cx.open_window(options, move |w, cx| {
                    cx.new(|cx| {
                        let mut desk = Workspace::new(runtime, false, w, cx);
                        desk.pending_layout = layout;
                        desk
                    })
                })
            });
            if let Ok(handle) = task.await
                && let Some(drag) = drag
            {
                let _ = handle.update(cx, |dest, w, cx| dest.drop_group(&drag, None, w, cx));
            }
        })
        .detach();
    }

    pub(super) fn capture_layout(&self, w: &Window, cx: &App) -> Option<Layout> {
        let active = self
            .groups
            .iter()
            .position(|g| Some(g.active) == self.selected)?;
        let groups = self
            .groups
            .iter()
            .map(|group| {
                let focus = group
                    .tree
                    .ids()
                    .iter()
                    .position(|id| *id == group.active)
                    .unwrap_or_default();
                SavedGroup {
                    focus,
                    title: group.title.clone(),
                    tint: group.tint,
                    tree: group.tree.map(&mut |id| {
                        let t = self
                            .tab(*id, cx)
                            .expect("layout pane is owned by workspace")
                            .read(cx);
                        SavedPane {
                            profile: t.target.profile.id,
                            local_program: t.local.as_ref().map(|l| l.program.label.clone()),
                            files_hidden: t.files.hidden,
                            files_width: t.files_width,
                        }
                    }),
                }
            })
            .collect();
        let b = w.bounds();
        let bounds = [b.origin.x, b.origin.y, b.size.width, b.size.height]
            .map(|p| f32::from(p).round() as i32);
        Some(Layout {
            groups,
            active,
            bounds,
        })
    }

    pub(crate) fn take_pending_layout(&mut self) -> Option<Layout> {
        self.pending_layout.take()
    }

    pub(crate) fn restore_layout(
        &mut self,
        layout: Layout,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.groups.is_empty() || self.profiles.modified(cx) {
            self.spawn_window(Some(layout), None, cx);
            return;
        }
        let Some(directory) = &self.directory else {
            return;
        };
        let trust = Trust::KnownHosts(directory.join("known_hosts"));
        nexterm_session::recovery::record(nexterm_session::recovery::Code::LayoutRestored);
        self.leave(w, cx);
        for saved in layout.groups {
            let tree = saved.tree.map(&mut |pane| {
                if let Some(label) = &pane.local_program
                    && let Some(program) = nexterm_session::LocalProgram::available()
                        .into_iter()
                        .find(|p| p.label == *label)
                {
                    let tab = self.create_pane(
                        super::tools::local::target(&program, pane.profile),
                        w,
                        cx,
                    );
                    return tab.update(cx, |t, _| {
                        t.local = Some(nexterm_session::LocalShell {
                            program,
                            directory: None,
                            clean_start: true,
                        });
                        t.files.hidden = true;
                        t.id
                    });
                }
                let item = self
                    .profiles
                    .book
                    .get(pane.profile)
                    .filter(|_| pane.local_program.is_none());
                let missing = item.is_none();
                let profile = item.cloned().unwrap_or_else(|| Profile {
                    id: pane.profile,
                    name: i18n::t("缺失的会话").into(),
                    group: String::new(),
                    host: String::new(),
                    port: 22,
                    user: String::new(),
                    auth: Method::Password,
                    key_path: None,
                });
                let tab = self.create_pane(
                    Target {
                        ask_secret: profile.auth == Method::Password,
                        profile,
                        trust: trust.clone(),
                    },
                    w,
                    cx,
                );
                tab.update(cx, |t, _| {
                    t.files.hidden = pane.files_hidden;
                    t.files_width = pane.files_width;
                    if missing {
                        t.message = Some(i18n::t("配置缺失，请从工作空间重新选择会话").into());
                    }
                    t.id
                })
            });
            self.groups.push(Group {
                active: tree.ids()[saved.focus],
                tree,
                title: saved.title,
                tint: saved.tint,
                zoomed: false,
            });
        }
        self.selected = self.groups.get(layout.active).map(|g| g.active);
        self.pane = Pane::Terminal;
        self.restore(w, cx);
    }

    /// Only the primary window, after explicit opt-in, checkpoints its
    /// offline layout. Editing a named workspace in another window wins.
    pub(crate) fn track_layout(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.primary || crate::launch::safe_mode() || !self.layouts.data.restore_on_start {
            self.checkpoint = None;
            return;
        }
        if self.checkpoint.is_some() {
            return;
        }
        let Some(dir) = self.directory.clone() else {
            return;
        };
        let runtime = self.runtime.clone();
        self.checkpoint = Some(cx.spawn_in(w, async move |ui, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(6))
                    .await;
                let Ok(changed) = ui.update_in(cx, |d, w, cx| {
                    if d.quitting
                        || d.blocked()
                        || d.profiles.busy
                        || d.layout_error.is_some()
                        || !d.layouts.data.restore_on_start
                        || d.groups.is_empty()
                    {
                        return None;
                    }
                    let layout = d.capture_layout(w, cx)?;
                    if d.layouts.data.last.as_ref() == Some(&layout) {
                        return None;
                    }
                    Some((d.layouts.clone(), layout))
                }) else {
                    break;
                };
                let Some((old, layout)) = changed else {
                    continue;
                };
                let previous = old.data.clone();
                let mut next = previous.clone();
                next.last = Some(layout);
                let path = dir.clone();
                let result = runtime.spawn_blocking(move || old.save(&path, next)).await;
                if ui
                    .update_in(cx, |d, _, cx| {
                        if d.layouts.data != previous || d.quitting {
                            return;
                        }
                        match result {
                            Ok(Ok(state)) => d.layouts = state,
                            _ => {
                                // Never retry through a stale snapshot or replace
                                // settings written by a concurrent instance.
                                d.layout_error =
                                    Some(i18n::t("无法自动保存布局，请重新加载后检查配置").into());
                                nexterm_session::recovery::record(
                                    nexterm_session::recovery::Code::LayoutUnavailable,
                                );
                                cx.notify();
                            }
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        }));
    }

    pub(super) fn remember_layout(&self, w: &Window, cx: &App) {
        if crate::launch::safe_mode()
            || !self.primary
            || self.layout_error.is_some()
            || !self.layouts.data.restore_on_start
        {
            return;
        }
        let (Some(directory), Some(layout)) = (self.directory.clone(), self.capture_layout(w, cx))
        else {
            return;
        };
        let original = self.layouts.clone();
        let mut data = original.data.clone();
        data.last = Some(layout);
        self.runtime.spawn_blocking(move || {
            if original.save(&directory, data).is_err() {
                eprintln!("{}", i18n::t("工作空间未保存，原文件保持不变"));
            }
        });
    }
}

pub(crate) fn safe_bounds([x, y, width, height]: [i32; 4], cx: &App) -> Bounds<Pixels> {
    let size = size(
        px(width.clamp(760, 8192) as f32),
        px(height.clamp(550, 8192) as f32),
    );
    let bounds = Bounds::new(point(px(x as f32), px(y as f32)), size);
    if cx
        .displays()
        .iter()
        .any(|d| d.bounds().contains(&bounds.origin) && d.bounds().contains(&bounds.bottom_right()))
    {
        return bounds;
    }
    if let Some(screen) = cx.primary_display() {
        let max = screen.bounds().size;
        return Bounds::centered(
            None,
            gpui::size(size.width.min(max.width), size.height.min(max.height)),
            cx,
        );
    }
    Bounds::centered(None, size, cx)
}
