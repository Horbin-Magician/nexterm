use super::*;

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Focus {
    #[default]
    Filters,
    Rows,
    Command(Action),
    Back,
    Clear,
}

#[derive(Debug, PartialEq, Eq)]
enum Press {
    Task(Key, Action),
    Back,
    Clear(Vec<Key>),
}

#[derive(Default)]
pub(in crate::workspace) struct QueueView {
    pub(super) filter: Filter,
    pub(super) focus: Focus,
    pub(super) scroll: UniformListScrollHandle,
    selected: Option<Key>,
    last_index: Option<usize>,
    pressed: Option<Press>,
    pub(super) details: Option<(Key, DecisionFocus)>,
    pub(super) copied: Option<Key>,
}

impl QueueView {
    pub(in crate::workspace) fn blur(&mut self) {
        self.pressed = None;
        if let Some((_, focus)) = &mut self.details {
            *focus = DecisionFocus::default();
        }
    }

    pub(in crate::workspace) fn in_details(&self) -> bool {
        self.details.is_some()
    }
    pub(super) fn reset_focus(&mut self) {
        self.focus = Focus::Filters;
        self.selected = None;
        self.last_index = None;
        self.pressed = None;
        self.details = None;
        self.copied = None;
    }

    pub(super) fn set_filter(&mut self, filter: Filter) {
        self.filter = filter;
        self.reset_focus();
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
    }

    pub(super) fn selected(&self, key: Key) -> bool {
        self.selected == Some(key)
    }

    pub(super) fn select(&mut self, key: Key) {
        self.focus = Focus::Rows;
        self.selected = Some(key);
        self.pressed = None;
        self.copied = None;
        self.last_index = None;
    }

    // A row can move between keydown, progress, a paint and keyup. Retain
    // only an exact identity, never the occupant of its former index.
    pub(super) fn reconcile(&mut self, p: &Projection) {
        if self.focus == Focus::Clear && p.clear.is_empty() {
            self.focus = Focus::Back;
            self.pressed = None;
        }
        let Some(key) = self.selected else { return };
        let Some(i) = p.index(key) else {
            self.reset_focus();
            return;
        };
        if let Focus::Command(action) = self.focus
            && action != Action::Details
            && Some(action) != p.entries[i].action
        {
            self.focus = Focus::Rows;
            self.pressed = None;
        }
        if matches!(self.focus, Focus::Rows | Focus::Command(_)) && self.last_index != Some(i) {
            self.scroll.scroll_to_item(i, ScrollStrategy::Nearest);
            self.last_index = Some(i);
        }
    }

    fn move_row(&mut self, p: &Projection, key: &str) {
        let n = p.entries.len();
        if n == 0 {
            return;
        }
        let current = self.selected.and_then(|key| p.index(key));
        let i = match key {
            "home" => 0,
            "end" => n - 1,
            "up" => current.map_or(n - 1, |i| (i + n - 1) % n),
            "down" => current.map_or(0, |i| (i + 1) % n),
            _ => current.unwrap_or(0),
        };
        self.select(p.entries[i].key);
    }

    fn change_group(&mut self, p: &Projection, backwards: bool) {
        let rows = !p.entries.is_empty();
        let index = self.selected.and_then(|key| p.index(key)).unwrap_or(0);
        let command = || Focus::Command(p.entries[index].action.unwrap_or(Action::Details));
        self.focus = match (self.focus, backwards) {
            (Focus::Filters, false) if rows => Focus::Rows,
            (Focus::Rows, false) => command(),
            (Focus::Rows, true) => Focus::Filters,
            (Focus::Command(_), true) => Focus::Rows,
            (Focus::Back | Focus::Clear, false) => Focus::Filters,
            (Focus::Back | Focus::Clear, true) if rows => command(),
            (Focus::Back | Focus::Clear, true) => Focus::Filters,
            _ => Focus::Back,
        };
        if matches!(self.focus, Focus::Rows | Focus::Command(_)) {
            self.selected = Some(p.entries[index].key);
            self.last_index = None;
        }
    }

    fn current_press(&self, p: &Projection) -> Option<Press> {
        match self.focus {
            Focus::Command(action) => {
                let key = self.selected?;
                let i = p.index(key)?;
                (action == Action::Details || p.entries[i].action == Some(action))
                    .then_some(Press::Task(key, action))
            }
            Focus::Clear if !p.clear.is_empty() => Some(Press::Clear(p.clear.clone())),
            Focus::Back => Some(Press::Back),
            _ => None,
        }
    }

    fn key(&mut self, e: &KeyDownEvent, p: &Projection) -> Option<Key> {
        self.pressed = None;
        self.copied = None;
        let m = e.keystroke.modifiers;
        let name = e.keystroke.key.as_str();
        if m.alt
            || m.platform
            || m.control
            || e.prefer_character_input
            || (m.shift && name != "tab")
        {
            return None;
        }
        self.reconcile(p);
        match name {
            "tab" => self.change_group(p, m.shift),
            "up" | "down" | "home" | "end" => self.move_row(p, name),
            "left" | "right" => match self.focus {
                Focus::Filters => {
                    let i = self.filter as usize;
                    let delta = if name == "left" { 4 } else { 1 };
                    self.set_filter(FILTERS[(i + delta) % FILTERS.len()].0);
                }
                Focus::Command(active) => {
                    let i = p.index(self.selected?)?;
                    let next = if active == Action::Details {
                        p.entries[i].action.unwrap_or(Action::Details)
                    } else {
                        Action::Details
                    };
                    self.focus = Focus::Command(next);
                }
                Focus::Rows => self.change_group(p, false),
                Focus::Back if !p.clear.is_empty() => self.focus = Focus::Clear,
                Focus::Back | Focus::Clear => self.focus = Focus::Back,
            },
            "enter" if !e.is_held && matches!(self.focus, Focus::Rows | Focus::Command(_)) => {
                return self.selected;
            }
            "space" if !e.is_held => self.pressed = self.current_press(p),
            _ => {}
        }
        None
    }

    fn release(&mut self, e: &KeyUpEvent, p: &Projection) -> Option<Press> {
        let armed = self.pressed.take()?;
        (e.keystroke.key == "space"
            && e.keystroke.modifiers == Modifiers::default()
            && self.current_press(p).as_ref() == Some(&armed))
        .then_some(armed)
    }
}

impl Workspace {
    fn visit_from_keyboard(&mut self, key: Key, w: &mut Window, cx: &mut Context<Self>) {
        self.queue_action(key, Action::Visit, w, cx);
        if self.pane == Pane::Terminal
            && self.selected == Some(key.tab)
            && let Some(tab) = self.active(cx)
        {
            tab.update(cx, |t, cx| t.focus_tools(Some(key.job), w, cx));
        }
    }

    pub(in crate::workspace) fn queue_key(
        &mut self,
        e: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((_, focus)) = &mut self.queue.details {
            if focus.down(e).is_some() {
                self.queue.details = None;
            }
        } else {
            let projection = Projection::read(self, cx);
            if let Some(key) = self.queue.key(e, &projection) {
                self.visit_from_keyboard(key, w, cx);
            }
        }
        cx.notify();
    }

    pub(in crate::workspace) fn queue_release(
        &mut self,
        e: &KeyUpEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some((key, focus)) = &mut self.queue.details {
            if let Some(copy) = focus.up(e) {
                let expected = *key;
                self.answer_queue_details(expected, copy, cx);
            }
        } else if self.queue.pressed.is_some() {
            let projection = Projection::read(self, cx);
            match self.queue.release(e, &projection) {
                Some(Press::Task(key, Action::Visit)) => self.visit_from_keyboard(key, w, cx),
                Some(Press::Task(key, action)) => self.queue_action(key, action, w, cx),
                Some(Press::Clear(expected)) => self.clear_queue(&expected, cx),
                Some(Press::Back) => self.toggle_queue(w, cx),
                None => {}
            }
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{Action, Entry, Filter, Focus, JobId, Key, Press, Projection, QueueView, TabId};
    use gpui::{KeyDownEvent, KeyUpEvent, Keystroke};

    fn down(name: &'static str) -> KeyDownEvent {
        KeyDownEvent {
            keystroke: Keystroke::parse(name).unwrap(),
            is_held: false,
            prefer_character_input: false,
        }
    }
    fn release() -> KeyUpEvent {
        KeyUpEvent {
            keystroke: down("space").keystroke,
        }
    }
    fn item(n: u64) -> Entry {
        Entry {
            key: Key {
                tab: TabId(n),
                generation: 1,
                job: JobId(n),
            },
            filter: Filter::Active,
            action: Some(Action::Cancel),
        }
    }

    #[test]
    fn reordered_rows_never_inherit_a_pending_action() {
        let mut view = QueueView::default();
        let mut p = Projection {
            entries: vec![item(1), item(2)],
            ..Default::default()
        };
        for key in ["tab", "tab", "space"] {
            view.key(&down(key), &p);
        }
        p.entries.reverse();
        view.reconcile(&p);
        assert_eq!(view.last_index, Some(1));
        assert_eq!(
            view.release(&release(), &p),
            Some(Press::Task(item(1).key, Action::Cancel))
        );
        assert_eq!(view.release(&release(), &p), None);
        for mutation in 0..4 {
            let mut replacement = item(1);
            match mutation {
                0 => replacement.key.tab = TabId(7),
                1 => replacement.key.generation += 1,
                2 => replacement.key.job = JobId(33),
                _ => replacement.action = Some(Action::Retry),
            }
            p.entries[1] = item(1);
            view.select(item(1).key);
            view.key(&down("tab"), &p);
            view.key(&down("space"), &p);
            p.entries[1] = replacement;
            view.reconcile(&p);
            assert!(view.release(&release(), &p).is_none());
            assert!(!matches!(view.focus, Focus::Command(_)));
        }
    }

    #[test]
    fn repeat_blur_and_scope_changes_disarm_clear() {
        let mut view = QueueView::default();
        let mut p = Projection {
            clear: vec![item(1).key],
            ..Default::default()
        };
        for key in ["shift-tab", "left", "space"] {
            view.key(&down(key), &p);
        }
        assert_eq!(view.focus, Focus::Clear);
        p.clear.push(item(2).key);
        assert_eq!(view.release(&release(), &p), None);
        view.key(&down("space"), &p);
        view.blur();
        assert_eq!(view.release(&release(), &p), None);
        view.key(&down("space"), &p);
        view.key(
            &KeyDownEvent {
                is_held: true,
                ..down("space")
            },
            &p,
        );
        assert_eq!(view.release(&release(), &p), None);
    }
}
