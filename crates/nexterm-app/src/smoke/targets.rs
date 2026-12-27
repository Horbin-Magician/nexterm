//! Native smoke tests only. Read the last painted frame, including the clip
//! of a virtual list or an anchored menu. Never synthesize an action directly.
use std::{cell::RefCell, collections::HashMap, fmt::Write, rc::Rc};

use anyhow::{Context as _, Result, ensure};
use gpui::{prelude::*, *};
use nexterm_session::profile::{Profile, ProfileId};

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
    Results(usize, bool),
    Region(&'static str),
    Button(&'static str),
    Field { index: isize, focused: bool },
    Profile { selected: bool, candidate: bool },
    Error(&'static str),
    ProfileId(ProfileId),
    GroupLevel(usize),
    Tab(TabId),
    CloseTab(TabId),
    Navigation(&'static str),
    Command(usize),
    Recipient(TabId),
    Managed(usize, usize),
    Column(usize),
    Favorite(usize),
    Entry(TabId, u64, usize),
    Crumb(usize),
    QueueRow(Key),
    QueueResults(usize, usize),
    QueueOwner(Key),
    QueueAction(Key, Action),
    AttentionFilter,
    CopyMenuItem,
}

#[derive(Default)]
pub(super) struct Frame {
    hits: RefCell<Vec<(Target, Bounds<Pixels>)>>,
    clipped: RefCell<Vec<Target>>,
    pub(super) queue: std::cell::Cell<Option<(usize, usize, std::time::Instant)>>,
    pub(super) expected_query: std::cell::Cell<Option<&'static str>>,
    pub(super) results: std::cell::Cell<Option<(usize, std::time::Instant)>>,
}

// Windows can paint in either order. Keep hit testing, queue timings and
// screenshots tied to the window that actually produced the frame.
#[derive(Default)]
pub(super) struct Frames(RefCell<HashMap<WindowId, Rc<Frame>>>);
impl Global for Frames {}

impl Frames {
    fn for_window(&self, window: &Window) -> Rc<Frame> {
        let id = window.window_handle().window_id();
        self.0.borrow_mut().entry(id).or_default().clone()
    }
}

impl Frame {
    pub(super) fn current(window: &Window, cx: &App) -> Rc<Self> {
        cx.global::<Frames>().for_window(window)
    }
}

impl Target {
    pub(crate) fn results(count: usize, query: &str, window: &Window, cx: &App) -> Self {
        let matches = cx
            .try_global::<Frames>()
            .is_some_and(|frames| frames.for_window(window).expected_query.get() == Some(query));
        Self::Results(count, matches)
    }
}

// The first child of the workspace starts a new sample. Absolute canvases
// have no hitbox and don't add a flex item, padding or a focus stop.
pub(crate) fn mark<E: ParentElement>(element: E, target: Target) -> E {
    element.child(
        canvas(
            |_, _, _| (),
            move |bounds, _, window, cx| {
                let Some(frames) = cx.try_global::<Frames>() else {
                    return;
                };
                let frame = frames.for_window(window);
                if let Target::QueueResults(filter, count) = target {
                    if frame.queue.get().is_none_or(|(last, _, _)| last != filter) {
                        frame
                            .queue
                            .set(Some((filter, count, std::time::Instant::now())));
                    }
                    return;
                }
                if let Target::Results(count, matches) = target {
                    if matches && frame.results.get().is_none() {
                        frame.results.set(Some((count, std::time::Instant::now())));
                    }
                    return;
                }
                let mut hits = frame.hits.borrow_mut();
                if target == Target::Frame {
                    hits.clear();
                    frame.clipped.borrow_mut().clear();
                }
                let visible = bounds
                    .intersect(&window.content_mask().bounds)
                    .intersect(&Bounds::new(point(px(0.), px(0.)), window.viewport_size()));
                if !visible.is_empty() {
                    // Rounding to a device pixel can cost a fraction of a
                    // logical pixel, even if the whole button is visible.
                    if matches!(target, Target::Button(_))
                        && (bounds.size.width - visible.size.width > px(1.)
                            || bounds.size.height - visible.size.height > px(1.))
                    {
                        frame.clipped.borrow_mut().push(target);
                    }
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
        let hits = self.hits.borrow();
        let mut matches = hits.iter().filter(|(key, _)| *key == target);
        let (_, bounds) = matches
            .next()
            .with_context(|| format!("missing or clipped {target:?} in current frame: {hits:?}"))?;
        ensure!(matches.next().is_none(), "ambiguous target {target:?}");
        Ok(*bounds)
    }

    fn append_bounds(&self, report: &mut String, profiles: &[Profile]) -> Result<()> {
        for (target, bounds) in self.hits.borrow().iter() {
            // Retain the identity and ordering of the fixture rows across
            // captures, even when each run creates fresh random profile IDs.
            if let Target::ProfileId(id) = target {
                let index = profiles
                    .iter()
                    .position(|p| p.id == *id)
                    .context("painted profile missing from the current book")?;
                write!(report, "ProfileRow({index})")?;
            } else {
                write!(report, "{target:?}")?;
            }
            let b = bounds.map(f32::from);
            writeln!(
                report,
                "\t{}\t{}\t{}\t{}",
                b.origin.x, b.origin.y, b.size.width, b.size.height
            )?;
        }
        Ok(())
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
    let frame = Frame::current(window, cx);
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
    frame.append_bounds(&mut report, desk.profiles.book.entries())?;
    Ok(report)
}

/// Assert the painted split, independent of the terminal's current zoom.
/// Marker canvases inside a border may be one logical pixel smaller.
pub(super) fn check_workspace(cx: &mut Cx, files_visible: bool) -> Result<()> {
    cx.update(|window, cx| {
        let frame = Frame::current(window, cx);
        let size = window.viewport_size().map(f32::from);
        let desk = window
            .root::<Workspace>()
            .flatten()
            .context("missing workspace")?;
        let tab = desk.read(cx).active(cx).context("no current tab")?.read(cx);
        let grid = tab.surface.grid.context("no grid")?.bounds.map(f32::from);
        for (name, expected) in [("tab-strip", 40.), ("connection", 36.), ("status", 24.)] {
            let b = frame.find(Target::Region(name))?.map(f32::from);
            ensure!(
                (b.size.height - expected).abs() <= 1.,
                "{name} height: {b:?}"
            );
        }
        let panel = if !files_visible {
            0.
        } else if size.width < 1024. {
            280.
        } else {
            304.
        };
        ensure!(tab.files.hidden != files_visible);
        if files_visible {
            let files = frame.find(Target::Region("sftp"))?.map(f32::from);
            ensure!(
                (files.size.width - panel).abs() <= 1.,
                "SFTP width: {files:?}"
            );
        } else {
            ensure!(
                !frame
                    .hits
                    .borrow()
                    .iter()
                    .any(|(t, _)| *t == Target::Region("sftp"))
            );
        }
        let close = frame.find(Target::CloseTab(tab.id))?.map(f32::from);
        ensure!(
            close.size.width >= 23. && close.size.height >= 23.,
            "clipped tab close: {close:?}"
        );
        ensure!(
            (grid.origin.x - 12.).abs() <= 1.
                && (grid.origin.y - 86.).abs() <= 1.
                && (grid.size.width - (size.width - panel - 28.)).abs() <= 1.
                && (grid.size.height - (size.height - 120.)).abs() <= 1.,
            "grid {grid:?} did not respect viewport {size:?} or scrollbar gutter"
        );
        Ok(())
    })?
}

/// Draw the second window last, as on a desktop where it covers the
/// original. Require independent lock controls in both painted frames.
pub(super) fn check_locks(cx: &mut Cx) -> Result<()> {
    fn locked(window: &Window, cx: &App) -> Result<Rc<Frame>> {
        let frame = Frame::current(window, cx);
        ensure!(frame.find(Target::Frame)?.size == window.viewport_size());
        frame.find(Target::Button("guard-stop"))?;
        ensure!(
            !frame.hits.borrow().iter().any(|(target, _)| {
                matches!(
                    target,
                    Target::Region("profile-sidebar" | "tab-strip" | "sftp")
                )
            }),
            "workspace visible behind lock"
        );
        Ok(frame)
    }
    cx.update(|w, cx| {
        let other = cx
            .windows()
            .into_iter()
            .find(|h| *h != w.window_handle())
            .context("no second lock window")?;
        let second = other.update(cx, |_, w, cx| {
            w.simulate_next_frame(cx);
            w.draw(cx).clear(cx);
            locked(w, cx)
        })??;
        let first = locked(w, cx)?;
        ensure!(!Rc::ptr_eq(&first, &second), "shared window hit targets");
        Ok(())
    })?
}

pub(super) fn check_queue(cx: &mut Cx) -> Result<()> {
    cx.update(|window, cx| {
        let frame = Frame::current(window, cx);
        let hits = frame.hits.borrow();
        let rows = hits
            .iter()
            .filter(|(target, bounds)| {
                matches!(target, Target::QueueRow(_)) && bounds.size.height >= px(63.)
            })
            .count();
        ensure!(rows >= 5, "only {rows} complete queue rows at minimum size");
        Ok(())
    })?
}

pub(super) fn check_passphrase(cx: &mut Cx) -> Result<()> {
    cx.update(|w, cx| {
        let frame = Frame::current(w, cx);
        let field = frame.find(Target::Field {
            index: 6,
            focused: true,
        })?;
        let save = frame.find(Target::Button("save-profile"))?;
        ensure!(
            field.size.height >= px(34.) && field.bottom() < save.top(),
            "focused passphrase field clipped: {field:?}"
        );
        Ok(())
    })?
}

pub(super) fn check_profile(cx: &mut Cx, long_path: bool) -> Result<()> {
    cx.update(|w, cx| {
        let frame = Frame::current(w, cx);
        let sidebar = frame.find(Target::Region("profile-sidebar"))?;
        let form = frame.find(Target::Region("profile-form"))?;
        let expected = if w.viewport_size().width < px(960.) {
            232.
        } else {
            264.
        };
        ensure!(
            (sidebar.size.width - px(expected)).abs() <= px(1.),
            "sidebar width {sidebar:?}"
        );
        ensure!(form.size.width <= px(532.) && form.left() >= sidebar.right() + px(20.));
        let save = frame.find(Target::Button("save-profile"))?;
        let connect = frame.find(Target::Button("connect"))?;
        let picker = frame.find(Target::Button("choose-key"))?;
        ensure!(
            save.size.height == px(32.)
                && connect.size.height == px(32.)
                && save.right() < connect.left()
                && connect.right() <= form.right(),
            "profile actions clipped or overlapping"
        );
        ensure!(
            picker.size.height == px(32.) && picker.bottom() < save.top(),
            "key picker outside scroll viewport"
        );
        if long_path {
            let path = frame.find(Target::Region("key-path"))?;
            ensure!(
                path.top() > picker.bottom()
                    && path.bottom() < save.top()
                    && path.size.height >= px(32.),
                "long identity not readable: {path:?}"
            );
        } else {
            let secret = frame.find(Target::Field {
                index: 6,
                focused: false,
            })?;
            ensure!(
                secret.size.height >= px(34.),
                "credential input clipped {secret:?}"
            );
        }
        Ok(())
    })?
}

pub(super) fn check_candidate(cx: &mut Cx) -> Result<()> {
    cx.update(|window, cx| {
        let candidate = Frame::current(window, cx).find(Target::Profile {
            selected: false,
            candidate: true,
        })?;
        ensure!(
            candidate.size.height >= px(51.),
            "clipped result {candidate:?}"
        );
        Ok(())
    })?
}

pub(super) fn center(cx: &mut Cx, target: Target) -> Result<Point<Pixels>> {
    cx.update(|window, cx| {
        let frame = Frame::current(window, cx);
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

pub(super) fn check_button(cx: &mut Cx, id: &'static str) -> Result<()> {
    let target = Target::Button(id);
    center(cx, target)?;
    let clipped = cx.update(|window, cx| {
        Frame::current(window, cx)
            .clipped
            .borrow()
            .contains(&target)
    })?;
    ensure!(!clipped, "partially clipped {target:?}");
    Ok(())
}

pub(super) async fn click(cx: &mut Cx, target: Target) -> Result<()> {
    settle(cx).await;
    let at = center(cx, target)?;
    terminal::drag(cx, at, at, 1, false)
}

/// Each file-manager column uses the same IDs. Require a single visible
/// hit inside the selected column instead of relying on the paint order.
pub(super) async fn column_click(
    cx: &mut Cx,
    side: usize,
    target: Target,
    shift: bool,
) -> Result<()> {
    settle(cx).await;
    let at = cx.update(|window, cx| {
        let frame = Frame::current(window, cx);
        let column = frame.find(Target::Column(side))?;
        let hits = frame.hits.borrow();
        let mut matches = hits
            .iter()
            .filter(|(key, bounds)| *key == target && column.contains(&bounds.center()));
        let (_, bounds) = matches
            .next()
            .with_context(|| format!("missing {target:?} in column {side}"))?;
        ensure!(
            matches.next().is_none(),
            "ambiguous {target:?} in column {side}"
        );
        Ok::<_, anyhow::Error>(bounds.center())
    })??;
    terminal::drag_with(
        cx,
        at,
        at,
        1,
        Modifiers {
            shift,
            ..Default::default()
        },
    )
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
    fn profile_report_uses_book_position_even_when_row_order_changes() {
        use nexterm_session::profile::{Method, Profile, ProfileId};
        let profile = || Profile {
            id: ProfileId::new_v4(),
            name: "test".into(),
            group: String::new(),
            host: "127.0.0.1".into(),
            port: 22,
            user: "test".into(),
            auth: Method::Agent,
            key_path: None,
        };
        let rect = Bounds::new(point(px(4.), px(6.)), size(px(30.), px(20.)));
        for _ in 0..2 {
            let mut book = [profile(), profile()];
            let frame = Frame::default();
            let target = Target::ProfileId(book[1].id);
            frame.hits.borrow_mut().push((target, rect));
            let mut report = String::new();
            frame.append_bounds(&mut report, &book).unwrap();
            assert_eq!(report, "ProfileRow(1)\t4\t6\t30\t20\n");
            book.swap(0, 1);
            report.clear();
            frame.append_bounds(&mut report, &book).unwrap();
            assert_eq!(report, "ProfileRow(0)\t4\t6\t30\t20\n");
            assert_eq!(frame.find(target).unwrap(), rect);
            assert!(frame.append_bounds(&mut report, &book[1..]).is_err());
        }
    }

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
        frame.hits.borrow_mut().push((target, rect));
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
        frame.hits.borrow_mut().push((target, rect));
        assert!(frame.find(target).is_err());
    }
}
