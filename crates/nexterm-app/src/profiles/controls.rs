//! Local tab stops start after the last input. No global key binding is added.
use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Slot {
    Name,
    Group,
    Host,
    Port,
    User,
    Identity,
    Secret,
}

impl Slot {
    pub fn row(self, key: bool) -> usize {
        match self {
            Self::Name | Self::Group => 0,
            Self::Host | Self::Port => 1,
            Self::User => 2,
            Self::Identity => 4,
            Self::Secret => 4 + usize::from(key),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Area {
    Auth,
    Identity,
    Actions,
    Manage,
    Sidebar,
    Groups,
    Return,
}

const AREAS: [Area; 7] = [
    Area::Auth,
    Area::Identity,
    Area::Actions,
    Area::Manage,
    Area::Sidebar,
    Area::Groups,
    Area::Return,
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Side {
    Local,
    New,
    Clear,
    Organize,
    Palette,
    Layout,
    Settings,
    Reload,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Manage {
    Connection,
    Duplicate,
    Delete,
}

fn cycle<T: Copy + Eq>(options: &[T], from: T, delta: isize) -> T {
    let Some(pos) = options.iter().position(|v| *v == from) else {
        return options[0];
    };
    options[(pos as isize + delta).rem_euclid(options.len() as isize) as usize]
}

impl Side {
    fn step(self, delta: isize, can_clear: bool) -> Self {
        use Side::*;
        let actions = [
            Local, New, Clear, Organize, Palette, Layout, Settings, Reload,
        ];
        let next = cycle(&actions, self, delta);
        if !can_clear && next == Clear {
            cycle(&actions, Clear, delta)
        } else {
            next
        }
    }
}

pub(crate) struct Controls {
    handles: [FocusHandle; AREAS.len()],
    entered: Option<Area>,
    pub scroll: ScrollHandle,
    pub connect: bool,
    pub manage: Manage,
    pub retry: bool,
    pub side: Side,
    pub group: usize,
}

impl Controls {
    pub(super) fn new(cx: &mut App) -> Self {
        Self {
            handles: std::array::from_fn(|i| {
                cx.focus_handle().tab_index(7 + i as isize).tab_stop(true)
            }),
            scroll: ScrollHandle::new(),
            entered: None,
            connect: false,
            manage: Manage::Connection,
            retry: false,
            side: Side::New,
            group: 0,
        }
    }

    pub fn handle(&self, area: Area) -> &FocusHandle {
        &self.handles[area as usize]
    }

    pub fn active(&self, w: &Window) -> Option<Area> {
        AREAS
            .into_iter()
            .find(|area| self.handle(*area).is_focused(w))
    }
}

impl Profiles {
    pub(crate) fn composing(&self, w: &Window, cx: &App) -> bool {
        let e = &self.editor;
        [
            &self.search,
            &e.name,
            &e.group,
            &e.host,
            &e.port,
            &e.user,
            &e.secret,
        ]
        .into_iter()
        .any(|f| {
            let field = f.read(cx);
            field.composing() && field.clone_focus().is_focused(w)
        })
    }

    fn at(&self, slot: Slot, cx: &App) -> FocusHandle {
        let e = &self.editor;
        match slot {
            Slot::Name => &e.name,
            Slot::Group => &e.group,
            Slot::Host => &e.host,
            Slot::Port => &e.port,
            Slot::User => &e.user,
            Slot::Secret => &e.secret,
            Slot::Identity => return self.controls.handle(Area::Identity).clone(),
        }
        .read(cx)
        .clone_focus()
    }

    pub(super) fn observe_controls(&self, w: &mut Window, cx: &mut Context<Workspace>) {
        let fields = [
            Slot::Name,
            Slot::Group,
            Slot::Host,
            Slot::Port,
            Slot::User,
            Slot::Secret,
        ];
        let mut previous = w.viewport_size();
        cx.observe_window_bounds(w, move |d, w, cx| {
            let size = w.viewport_size();
            if std::mem::replace(&mut previous, size) == size || !d.in_profiles() {
                return;
            }
            let p = &d.profiles;
            if let Some(slot) = fields.iter().find(|slot| p.at(**slot, cx).is_focused(w)) {
                p.reveal(*slot);
            } else if p.controls.handle(Area::Identity).is_focused(w) {
                p.reveal(Slot::Identity);
            } else if p.controls.handle(Area::Auth).is_focused(w) {
                p.controls.scroll.scroll_to_item(3);
            }
        })
        .detach();
        for slot in fields {
            cx.on_focus(&self.at(slot, cx), w, move |d, _, cx| {
                d.profiles.reveal(slot);
                cx.notify();
            })
            .detach();
        }
        for area in AREAS {
            let handle = self.controls.handle(area);
            cx.on_focus(handle, w, |d, w, cx| {
                d.profiles.enter_control(w, cx);
                cx.notify();
            })
            .detach();
            cx.on_blur(handle, w, |d, w, cx| {
                d.profiles.enter_control(w, cx);
            })
            .detach();
        }
    }

    // GPUI changes the focused handle immediately, but focus callbacks run
    // after drawing. Tab followed by a quick arrow or Enter must work before
    // that draw, and the later callback must not reset the user's choice.
    fn enter_control(&mut self, w: &Window, cx: &App) -> Option<Area> {
        let area = self.controls.active(w);
        if self.controls.entered == area {
            return area;
        }
        self.controls.entered = area;
        match area? {
            Area::Auth => self.controls.scroll.scroll_to_item(3),
            Area::Identity => self.reveal(Slot::Identity),
            Area::Actions => self.controls.connect = self.load_error.is_some(),
            Area::Manage => {
                self.controls.manage = if self.book.get(self.editor.id).is_some() {
                    Manage::Duplicate
                } else {
                    Manage::Connection
                };
            }
            Area::Sidebar => self.controls.side = Side::New,
            Area::Return => self.controls.retry = false,
            Area::Groups => self.reveal_group(cx),
        }
        area
    }

    pub(super) fn reveal(&self, slot: Slot) {
        self.controls
            .scroll
            .scroll_to_item(slot.row(self.editor.method == Method::Key));
    }

    pub fn report(&mut self, issue: Issue, w: &mut Window, cx: &mut Context<Workspace>) {
        if let Some(slot) = issue.field {
            self.reveal(slot);
            self.at(slot, cx).focus(w, cx);
        }
        self.error = Some(issue);
        self.notice = None;
    }

    pub fn change_method(&mut self, method: Method, cx: &mut Context<Workspace>) {
        if method != self.editor.method && !self.busy && self.pending.is_none() {
            self.editor.method = method;
            self.editor
                .clear_secret(Some("认证方式已切换，凭据已清空"), cx);
            self.clear_feedback();
            cx.notify();
        }
    }
}

/// Only the field location is presentation data. Validation and its message
/// continue to come from the original parse and Profile::validate.
#[derive(Debug)]
pub(crate) struct Issue {
    pub field: Option<Slot>,
    pub message: String,
}

impl Issue {
    pub fn at(field: Slot, message: impl ToString) -> Self {
        Self {
            field: Some(field),
            message: message.to_string(),
        }
    }

    pub fn general(message: impl ToString) -> Self {
        Self {
            field: None,
            message: message.to_string(),
        }
    }
}

impl Profiles {
    // Only group headings have a stop. Search keeps Up/Down and Enter.
    fn groups(&self, cx: &App) -> Vec<(usize, String)> {
        self.rows(cx)
            .1
            .into_iter()
            .enumerate()
            .filter_map(|(index, row)| match row {
                ProfileRow::Group { name, .. } => Some((index, name)),
                _ => None,
            })
            .collect()
    }

    fn reveal_group(&mut self, cx: &App) {
        let groups = self.groups(cx);
        self.controls.group = self.controls.group.min(groups.len().saturating_sub(1));
        if let Some((index, _)) = groups.get(self.controls.group) {
            self.reveal_result(*index);
        }
    }

    pub fn toggle_group(&mut self, group: &str, cx: &mut Context<Workspace>) {
        if !self.search.read(cx).text().trim().is_empty() {
            return;
        }
        if !self.collapsed.remove(group) {
            self.collapsed.insert(group.to_owned());
        }
        self.highlighted = None;
        cx.notify();
    }
}

impl Workspace {
    pub(crate) fn profile_control_key(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let m = event.keystroke.modifiers;
        let key = event.keystroke.key.as_str();
        if m.control || m.platform || m.alt || (m.shift && key != "tab") {
            return false;
        }
        let p = &mut self.profiles;
        let Some(area) = p.enter_control(w, cx) else {
            return false;
        };
        if key == "tab" {
            if m.shift {
                w.focus_prev(cx)
            } else {
                w.focus_next(cx)
            }
            p.enter_control(w, cx);
            return true;
        }
        let next = match key {
            "left" | "up" => -1isize,
            "right" | "down" => 1,
            "enter" | "space" if event.is_held => return true,
            "enter" | "space" => 0,
            _ => return false,
        };
        let run = next == 0;
        match area {
            Area::Auth => {
                let methods = [
                    Method::Password,
                    Method::Key,
                    Method::Agent,
                    Method::Interactive,
                ];
                let idx = methods
                    .iter()
                    .position(|m| *m == p.editor.method)
                    .unwrap_or_default();
                let method = match key {
                    "left" | "up" => methods[(idx + 3) % 4],
                    "right" | "down" => methods[(idx + 1) % 4],
                    _ => p.editor.method,
                };
                p.change_method(method, cx);
            }
            Area::Identity => {
                if run && p.editor.method == Method::Key && !p.busy {
                    self.choose_identity(w, cx);
                }
            }
            Area::Actions => {
                if !run {
                    p.controls.connect = p.load_error.is_some() || !p.controls.connect;
                } else if p.controls.connect {
                    self.submit(w, cx);
                } else if p.load_error.is_none() {
                    self.save_profile(w, cx);
                }
            }
            Area::Manage => {
                use Manage::*;
                let actions: &[Manage] = if p.book.get(p.editor.id).is_none() {
                    &[Connection]
                } else if p.load_error.is_some() {
                    &[Connection, Duplicate]
                } else {
                    &[Connection, Duplicate, Delete]
                };
                let chosen = p.controls.manage;
                if !run || !actions.contains(&chosen) {
                    p.controls.manage = cycle(actions, chosen, next);
                } else {
                    match chosen {
                        Connection => self.open_network(w, cx),
                        Duplicate => self.navigate(Navigation::Duplicate, w, cx),
                        Delete => self.navigate(Navigation::Delete, w, cx),
                    }
                }
            }
            Area::Sidebar => {
                if !run {
                    p.controls.side = p
                        .controls
                        .side
                        .step(next, !p.search.read(cx).text().is_empty());
                } else {
                    match p.controls.side {
                        Side::Local => self.open_local(w, cx),
                        Side::New => self.navigate(Navigation::New, w, cx),
                        Side::Organize => self.open_organize(w, cx),
                        Side::Palette => self.open_commands(w, cx),
                        Side::Layout => self.open_layout_tools(w, cx),
                        Side::Settings => self.open_settings(w, cx),
                        Side::Reload => self.navigate(Navigation::Reload, w, cx),
                        Side::Clear => {
                            p.clear_search(cx);
                            p.search.read(cx).clone_focus().focus(w, cx);
                        }
                    }
                }
            }
            Area::Groups => {
                let groups = p.groups(cx);
                if groups.is_empty() {
                    return true;
                }
                if matches!(key, "up" | "down") {
                    p.controls.group = (p.controls.group as isize + next)
                        .rem_euclid(groups.len() as isize)
                        as usize;
                }
                if let Some((index, name)) = groups.get(p.controls.group) {
                    let collapsed = p.collapsed.contains(name);
                    if run || (key == "left" && !collapsed) || (key == "right" && collapsed) {
                        p.toggle_group(name, cx);
                    }
                    p.reveal_result(*index);
                }
            }
            Area::Return => {
                let can_retry = self
                    .active(cx)
                    .is_some_and(|t| t.read(cx).session.is_none());
                let c = &mut self.profiles.controls;
                if !run {
                    c.retry = can_retry && !c.retry;
                } else if c.retry && can_retry {
                    self.reconnect(w, cx);
                } else {
                    self.show_terminal(w, cx);
                }
            }
        }
        true
    }
}
