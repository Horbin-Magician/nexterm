//! A window keeps its own profile revision for conflict detection. Share only
//! the production IDs: a warning must reach the other windows without
//! replacing a draft, redirecting a live connection or accepting stale edits.
use super::{Profiles, Workspace};
use gpui::{App, Context, Global, Window};
use nexterm_session::profile::ProfileId;
use std::collections::HashSet;

#[derive(Default)]
struct Production {
    revision: u64,
    ids: HashSet<ProfileId>,
}

impl Global for Production {}

impl Profiles {
    pub(crate) fn is_production(&self, id: ProfileId, cx: &App) -> bool {
        self.book.details(id).production
            || cx
                .try_global::<Production>()
                .is_some_and(|p| p.ids.contains(&id))
    }
}

impl Workspace {
    pub(super) fn observe_production(w: &mut Window, cx: &mut Context<Self>) {
        cx.observe_global_in::<Production>(w, |ui, _, cx| {
            ui.mark_production(cx);
            cx.notify();
        })
        .detach();
    }

    pub(crate) fn production_revision(cx: &App) -> u64 {
        cx.try_global::<Production>().map_or(0, |p| p.revision)
    }

    pub(crate) fn publish_production(&self, from_read: Option<u64>, cx: &mut App) {
        let revision = Self::production_revision(cx);
        // A load started before another window's successful save may have
        // read the previous file. It cannot retract the new warning.
        if from_read.is_some_and(|initial| initial != revision) {
            return;
        }
        let book = &self.profiles.book;
        let ids = book
            .entries()
            .iter()
            .filter(|p| book.details(p.id).production)
            .map(|p| p.id)
            .collect::<HashSet<_>>();
        if cx
            .try_global::<Production>()
            .map_or(ids.is_empty(), |p| p.ids == ids)
        {
            return;
        }
        cx.set_global(Production {
            revision: revision.wrapping_add(1),
            ids,
        });
    }

    pub(crate) fn mark_production(&mut self, cx: &mut Context<Self>) {
        let mut changed = false;
        for tab in &self.tabs {
            let t = tab.read(cx);
            // Never downgrade an existing tab, even after deletion, reuse
            // of a profile ID, a move or a later edit in another window.
            if t.production || !self.profiles.is_production(t.target.profile.id, cx) {
                continue;
            }
            tab.update(cx, |t, cx| {
                t.production = true;
                if let Some(m) = &t.manager {
                    m.update(cx, |m, cx| m.mark_production(cx));
                }
                cx.notify();
            });
            changed = true;
        }
        if changed {
            self.invalidate_targets(cx);
            self.invalidate_batch_review(cx);
            cx.notify();
        }
    }
}
