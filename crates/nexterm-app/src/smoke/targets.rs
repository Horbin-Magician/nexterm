//! Native smoke tests only. Read the last painted frame, including the clip
//! of a virtual list or an anchored menu. Never synthesize an action directly.
use std::{cell::RefCell, fmt::Write};

use anyhow::{Context as _, Result, ensure};
use gpui::{prelude::*, *};

use super::{Cx, settle, terminal};
use crate::{
    tab::TabId,
    workspace::{
        Workspace,
        queue::{Action, Key},
    },
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Target {
    Frame,
    Button(&'static str),
    Field { index: isize, focused: bool },
    Profile { selected: bool, candidate: bool },
    Error(&'static str),
    Tab(TabId),
    CloseTab(TabId),
    Navigation(&'static str),
    Entry(TabId, u64, usize),
    Crumb(usize),
    QueueOwner(Key),
    QueueAction(Key, Action),
    AttentionFilter,
    CopyMenuItem,
}

#[derive(Default)]
pub(super) struct Frame(RefCell<Vec<(Target, Bounds<Pixels>)>>);

impl Global for Frame {}

// The first child of the workspace starts a new sample. Absolute canvases
// have no hitbox and don't add a flex item, padding or a focus stop.
pub(crate) fn mark<E: ParentElement>(element: E, target: Target) -> E {
    element.child(
        canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                let Some(frame) = cx.try_global::<Frame>() else {
                    return;
                };
                let mut hits = frame.0.borrow_mut();
                if target == Target::Frame {
                    hits.clear();
                }
                let visible = bounds
                    .intersect(&window.content_mask().bounds)
                    .intersect(&Bounds::new(point(px(0.), px(0.)), window.viewport_size()));
                if !visible.is_empty() {
                    hits.push((target, visible));
                }
            },
        )
        .absolute()
        .inset_0(),
    )
}

impl Frame {
    fn find(&self, target: Target) -> Result<Bounds<Pixels>> {
        let hits = self.0.borrow();
        let mut matches = hits.iter().filter(|(key, _)| *key == target);
        let (_, bounds) = matches
            .next()
            .with_context(|| format!("missing or clipped {target:?} in current frame: {hits:?}"))?;
        ensure!(matches.next().is_none(), "ambiguous target {target:?}");
        Ok(*bounds)
    }

    fn append_bounds(&self, report: &mut String) {
        for (target, bounds) in self.0.borrow().iter() {
            let b = bounds.map(f32::from);
            writeln!(
                report,
                "{target:?}\t{}\t{}\t{}\t{}",
                b.origin.x, b.origin.y, b.size.width, b.size.height
            )
            .unwrap();
        }
    }
}

// Only roles and geometry go to disk. Never include credentials, user text,
// profile IDs, remote paths, clipboard contents or the terminal buffer.
pub(super) fn snapshot(window: &Window, cx: &App) -> Result<String> {
    let entity = window
        .root::<Workspace>()
        .flatten()
        .context("no workspace")?;
    let desk = entity.read(cx);
    let frame = cx.global::<Frame>();
    let view = frame.find(Target::Frame)?;
    ensure!(
        view.size == window.viewport_size(),
        "frame has stale bounds"
    );
    let mut report = format!(
        "scale\t{}\npane\t{:?}\t{:?}\tclose={}\n",
        window.scale_factor(),
        desk.pane,
        desk.selected,
        desk.confirmation.is_some(),
    );
    if let Some(tab) = desk.active(cx) {
        let tab = tab.read(cx);
        writeln!(
            report,
            "tab\t{}\t{}\t{:?}\tforeground={}\tfocus={}",
            tab.id.0,
            tab.generation,
            tab.phase,
            tab.foreground,
            tab.focus.is_focused(window)
        )?;
        if tab.foreground
            && let Some(grid) = tab.surface.size
        {
            writeln!(report, "grid\t{}\t{}", grid.cols(), grid.rows())?;
        }
    }
    frame.append_bounds(&mut report);
    Ok(report)
}

pub(super) fn center(cx: &mut Cx, target: Target) -> Result<Point<Pixels>> {
    cx.update(|window, cx| {
        let frame = cx.global::<Frame>();
        let bounds = frame.find(target)?;
        let view = frame.find(Target::Frame)?;
        ensure!(
            view.size == window.viewport_size(),
            "stale viewport for {target:?}"
        );
        let p = bounds.center();
        ensure!(view.contains(&p), "offscreen target {target:?}: {bounds:?}");
        Ok(p)
    })?
}

pub(super) async fn click(cx: &mut Cx, target: Target) -> Result<()> {
    settle(cx).await;
    let at = center(cx, target)?;
    terminal::drag(cx, at, at, 1, false)
}

pub(super) async fn click_field(cx: &mut Cx, field: Entity<crate::field::Field>) -> Result<()> {
    let focus = field.read_with(cx, |f, _| f.clone_focus());
    let target = Target::Field {
        index: focus.tab_index,
        focused: cx.update(|w, _| focus.is_focused(w))?,
    };
    click(cx, target).await?;
    ensure!(
        cx.update(|w, _| focus.is_focused(w))?,
        "wrong focus after clicking {target:?}"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{Action, Bounds, Frame, Key, TabId, Target, point, px, size};

    #[test]
    fn missing_ambiguous_and_stale_targets_fail_closed() {
        use crate::files::JobId;
        let key = Key {
            tab: TabId(2),
            generation: 3,
            job: JobId(5),
        };
        let target = Target::QueueAction(key, Action::Cancel);
        let rect = Bounds::new(point(px(4.), px(6.)), size(px(30.), px(20.)));
        let frame = Frame::default();
        assert!(frame.find(target).is_err());
        frame.0.borrow_mut().push((target, rect));
        assert_eq!(frame.find(target).unwrap(), rect);
        assert!(frame.find(Target::QueueAction(key, Action::Retry)).is_err());
        for stale in [
            Key {
                generation: 4,
                ..key
            },
            Key {
                tab: TabId(1),
                ..key
            },
            Key {
                job: JobId(6),
                ..key
            },
        ] {
            assert!(
                frame
                    .find(Target::QueueAction(stale, Action::Cancel))
                    .is_err()
            );
        }
        frame.0.borrow_mut().push((target, rect));
        assert!(frame.find(target).is_err());
    }
}
