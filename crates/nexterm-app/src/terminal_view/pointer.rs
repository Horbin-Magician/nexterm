use std::time::Duration;

use gpui::*;
use nexterm_session::{Button, Frame, Hit, Input, Mode, Mouse, MouseAction, Tracking, ViewAction};

use super::Geometry;
use crate::tab::Tab;

#[derive(Clone, Copy)]
pub(super) enum Drag {
    Selection(Hit),
    Remote(Button),
    Scrollbar(Pixels),
}

impl Geometry {
    pub(crate) fn hit(self, p: Point<Pixels>) -> Hit {
        let x = (p.x - self.bounds.left()) / self.cell;
        let y = (p.y - self.bounds.top()) / self.height;
        let cols = self.size.cols() as usize;
        Hit {
            col: (x.floor() as usize).min(cols - 1),
            row: (y.floor() as usize).min(self.size.rows() as usize - 1),
            right: x >= cols as f32 || x.fract() >= 0.5,
        }
    }

    /// Signed history rows per tick. Moving further beyond the edge
    /// increases speed while keeping one row at a time easy to select.
    fn edge_scroll(self, p: Point<Pixels>) -> i32 {
        let top = self.bounds.top();
        let bottom = top + self.height * self.size.rows() as f32;
        let outside = if p.y < top {
            top - p.y
        } else if p.y > bottom {
            bottom - p.y
        } else {
            return 0;
        };
        let rows = outside / self.height;
        (rows.signum() * rows.abs().ceil().min(8.)) as i32
    }

    pub(super) fn thumb(self, frame: &Frame) -> Option<Bounds<Pixels>> {
        if frame.history == 0 || frame.mode.alternate {
            return None;
        }
        let rows = frame.size.rows() as f32;
        let length = self.bounds.size.height;
        let height = (length * (rows / (frame.history as f32 + rows)))
            .max(px(25.))
            .min(length);
        let progress = 1. - frame.offset as f32 / frame.history as f32;
        let top = self.bounds.top() + (length - height) * progress;
        Some(Bounds::new(
            point(self.bounds.right() + px(8.), top),
            size(px(5.), height),
        ))
    }

    fn scrollbar_offset(self, frame: &Frame, y: Pixels, grab: Pixels) -> Option<usize> {
        let thumb = self.thumb(frame)?;
        let track = (self.bounds.size.height - thumb.size.height).max(px(1.));
        let progress = ((y - self.bounds.top() - grab) / track).clamp(0., 1.);
        Some(((1. - progress) * frame.history as f32).round() as usize)
    }
}

fn button(raw: MouseButton) -> Option<Button> {
    match raw {
        MouseButton::Left => Some(Button::Left),
        MouseButton::Middle => Some(Button::Middle),
        MouseButton::Right => Some(Button::Right),
        MouseButton::Navigate(_) => None,
    }
}

impl Tab {
    fn start_drag_scroll(&mut self, window: &Window, cx: &mut Context<Self>) {
        // The pointer can stay still just outside the terminal. Read its
        // actual window position instead of depending on further move events.
        self.surface.drag_scroll = Some(cx.spawn_in(window, async move |ui, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(48))
                    .await;
                let keep = ui.update_in(cx, |ui, window, cx| {
                    let (Some(Drag::Selection(_)), Some(grid), Some(frame)) =
                        (ui.surface.drag, ui.surface.grid, &ui.frame)
                    else {
                        return false;
                    };
                    let p = window.mouse_position();
                    let steps = grid.edge_scroll(p);
                    if (steps > 0 && frame.offset < frame.history)
                        || (steps < 0 && frame.offset > 0)
                    {
                        let hit = grid.hit(p);
                        ui.surface.drag = Some(Drag::Selection(hit));
                        ui.view_action(ViewAction::Scroll(steps), cx);
                        ui.view_action(ViewAction::Extend(hit), cx);
                    }
                    true
                });
                if !matches!(keep, Ok(true)) {
                    break;
                }
            }
        }));
    }

    fn pointer_mode(&self) -> Mode {
        if !self.accepts_text() || self.frame.as_ref().is_none_or(|f| f.offset > 0) {
            return Mode::default();
        }
        self.frame.as_ref().map(|f| f.mode).unwrap_or_default()
    }

    fn report_mouse(&mut self, hit: Hit, action: MouseAction, m: Modifiers) {
        let report = Mouse {
            col: hit.col,
            row: hit.row,
            action,
            ctrl: m.control,
            alt: m.alt,
        };
        if matches!(action, MouseAction::Move(_)) && self.surface.last_mouse == Some(report) {
            return;
        }
        self.surface.last_mouse = Some(report);
        self.send(Input::Mouse(report));
    }

    pub(super) fn terminal_down(
        &mut self,
        e: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.blocked() || self.surface.pending_paste.is_some() {
            return;
        }
        let (Some(grid), Some(button)) = (self.surface.grid, button(e.button)) else {
            return;
        };
        if self.find_open() {
            self.focus_find(window, cx);
        } else {
            self.focus.focus(window, cx);
        }
        self.surface.notice = None;
        self.surface.end_drag();
        if button == Button::Left
            && e.position.x >= grid.bounds.right()
            && let Some(frame) = &self.frame
            && let Some(thumb) = grid.thumb(frame)
        {
            let grab = if (thumb.top()..=thumb.bottom()).contains(&e.position.y) {
                e.position.y - thumb.top()
            } else {
                thumb.size.height / 2.
            };
            self.surface.drag = Some(Drag::Scrollbar(grab));
            if let Some(offset) = grid.scrollbar_offset(frame, e.position.y, grab) {
                self.view_action(ViewAction::Offset(offset), cx);
            }
        } else {
            let hit = grid.hit(e.position);
            if button == Button::Left
                && (if cfg!(target_os = "macos") {
                    e.modifiers.platform
                } else {
                    e.modifiers.control
                })
                && !e.modifiers.alt
                && self.inspect_link(hit, window, cx)
            {
                return;
            }
            if self.pointer_mode().mouse != Tracking::Off && !e.modifiers.shift && !e.modifiers.alt
            {
                self.surface.drag = Some(Drag::Remote(button));
                self.view_action(ViewAction::Clear, cx);
                self.report_mouse(hit, MouseAction::Press(button), e.modifiers);
            } else if button == Button::Right && !self.surface.ime.active() {
                self.open_menu(e.position, cx);
            } else if button == Button::Left {
                self.surface.drag = Some(Drag::Selection(hit));
                self.view_action(
                    if e.modifiers.alt {
                        ViewAction::Block(hit)
                    } else {
                        ViewAction::Start(hit, e.click_count)
                    },
                    cx,
                );
                if self.frame.as_ref().is_some_and(|f| !f.mode.alternate) {
                    self.start_drag_scroll(window, cx);
                }
            }
        }
        cx.notify();
    }

    pub(super) fn terminal_move(
        &mut self,
        e: &MouseMoveEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(grid) = self.surface.grid else {
            return;
        };
        let hit = grid.hit(e.position);
        match self.surface.drag {
            Some(Drag::Selection(last)) if e.pressed_button == Some(MouseButton::Left) => {
                if hit != last {
                    self.surface.drag = Some(Drag::Selection(hit));
                    self.view_action(ViewAction::Extend(hit), cx);
                }
            }
            Some(Drag::Scrollbar(grab)) => {
                if let Some(frame) = &self.frame
                    && let Some(offset) = grid.scrollbar_offset(frame, e.position.y, grab)
                {
                    self.view_action(ViewAction::Offset(offset), cx);
                }
            }
            Some(Drag::Remote(button))
                if matches!(self.pointer_mode().mouse, Tracking::Drag | Tracking::Motion) =>
            {
                self.report_mouse(hit, MouseAction::Move(Some(button)), e.modifiers);
            }
            None if self.pointer_mode().mouse == Tracking::Motion && !e.modifiers.shift => {
                self.report_mouse(hit, MouseAction::Move(None), e.modifiers);
            }
            _ => {}
        }
    }

    pub(super) fn terminal_up(&mut self, e: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some(grid) = self.surface.grid else {
            return;
        };
        let hit = grid.hit(e.position);
        match self.surface.drag {
            Some(Drag::Selection(_)) if e.button == MouseButton::Left => {
                self.view_action(ViewAction::Extend(hit), cx);
            }
            Some(Drag::Remote(b)) if button(e.button) == Some(b) => {
                self.report_mouse(hit, MouseAction::Release(b), e.modifiers);
            }
            Some(Drag::Scrollbar(grab)) if e.button == MouseButton::Left => {
                if let Some(frame) = &self.frame
                    && let Some(offset) = grid.scrollbar_offset(frame, e.position.y, grab)
                {
                    self.view_action(ViewAction::Offset(offset), cx);
                }
            }
            _ => return,
        }
        self.surface.end_drag();
        cx.notify();
    }

    pub(super) fn terminal_wheel(
        &mut self,
        event: &ScrollEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.surface.pending_paste.is_some() || self.surface.menu.is_some() || self.blocked() {
            return;
        }
        let Some(grid) = self.surface.grid else {
            return;
        };
        let mode = self.pointer_mode();
        let remote = !event.modifiers.shift && (mode.mouse != Tracking::Off || mode.alternate);
        let zoom = if cfg!(target_os = "macos") {
            event.modifiers.platform
        } else {
            event.modifiers.control
        };
        let multiplier = if mode.mouse != Tracking::Off || zoom {
            1.
        } else {
            3.
        };
        let delta = event.delta.pixel_delta(grid.height * multiplier).y / grid.height;
        if delta == 0. {
            return;
        }
        if self.surface.scroll.signum() != delta.signum() {
            self.surface.scroll = 0.;
        }
        self.surface.scroll += delta;
        let lines = self.surface.scroll.trunc() as i32;
        cx.stop_propagation();
        if lines == 0 {
            return;
        }
        self.surface.scroll -= lines as f32;
        if zoom && mode.mouse == Tracking::Off {
            self.zoom_by(lines.signum(), cx);
        } else if remote {
            self.report_mouse(
                grid.hit(event.position),
                MouseAction::Wheel(lines),
                event.modifiers,
            );
        } else {
            self.view_action(ViewAction::Scroll(lines), cx);
            if let Some(Drag::Selection(hit)) = self.surface.drag {
                self.view_action(ViewAction::Extend(hit), cx);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Geometry;
    use gpui::{Bounds, point, px, size};
    use nexterm_session::Size;

    fn grid() -> Geometry {
        Geometry {
            bounds: Bounds::new(point(px(18.25), px(71.5)), size(px(664.), px(528.))),
            cell: px(8.28125),
            height: px(22.),
            size: Size::new(80, 24),
        }
    }

    #[test]
    fn fractional_pixel_round_trips_preserve_mouse_columns_and_half_cells() {
        let g = grid();
        for scale in [1.25_f32, 1.5, 2.] {
            let snap = |p: gpui::Pixels| px((p.as_f32() * scale).round() / scale);
            for col in 0..80 {
                for (part, right) in [(0.22, false), (0.78, true)] {
                    let p = g.point(col, 16) + point(g.cell * part, g.height * 0.5);
                    let hit = g.hit(point(snap(p.x), snap(p.y)));
                    assert_eq!((hit.col, hit.row, hit.right), (col, 16, right));
                }
            }
        }
    }

    #[test]
    fn edge_drag_clamps_hits_and_accelerates_only_outside_the_grid() {
        let g = grid();
        let upper = g.bounds.origin - point(px(9.), px(1.));
        let lower = g.bounds.bottom_right() + point(px(9.), px(200.));
        assert_eq!(g.hit(upper), Default::default());
        assert_eq!(
            g.hit(lower),
            nexterm_session::Hit {
                col: 79,
                row: 23,
                right: true
            }
        );
        assert_eq!(g.edge_scroll(g.point(1, 0)), 0);
        assert_eq!(g.edge_scroll(upper), 1);
        assert_eq!(g.edge_scroll(lower), -8);
    }
}
