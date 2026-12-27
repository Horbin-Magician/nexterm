//! The GPUI surface renders cell coordinates, including wide glyphs and
//! selection spans. Network I/O and VT parsing stay in nexterm-session.
pub(crate) mod appearance;
mod commands;
mod find;
mod ime;
mod links;
mod menu;
mod pointer;

use std::sync::Arc;

use gpui::{prelude::*, *};
use nexterm_session::{CursorShape, Frame, Input, Scrollback, Size as GridSize, ViewAction};

use crate::{tab::Tab, ui::*};
use commands::QueuedPaste;
use ime::Composition;
use menu::Menu;
use pointer::Drag;

const FONT_SIZE: u16 = 15;

#[derive(Clone, Copy)]
pub(super) struct Geometry {
    pub bounds: Bounds<Pixels>,
    pub cell: Pixels,
    pub height: Pixels,
    pub size: GridSize,
}

impl Geometry {
    pub fn point(self, col: usize, row: usize) -> Point<Pixels> {
        point(
            self.bounds.left() + self.cell * col as f32,
            self.bounds.top() + self.height * row as f32,
        )
    }
}

#[cfg(feature = "ui-smoke")]
pub(crate) struct ScrollTrace {
    pub received: Vec<(usize, std::time::Instant)>,
    pub painted: Vec<(usize, std::time::Instant)>,
}

#[derive(Default)]
pub struct Surface {
    pub(crate) style: nexterm_session::settings::Appearance,
    pub(crate) encoding: nexterm_session::Encoding,
    face: Option<Font>,
    markers: Vec<nexterm_session::Pattern>,
    blink: Option<Task<()>>,
    cursor_off: bool,
    pub size: Option<GridSize>,
    pub(super) grid: Option<Geometry>,
    ime: Composition,
    history: Option<Box<Scrollback>>,
    find: Option<find::Finder>,
    drag: Option<Drag>,
    drag_scroll: Option<Task<()>>,
    last_mouse: Option<nexterm_session::Mouse>,
    scroll: f32,
    zoom: i32,
    pending_paste: Option<QueuedPaste>,
    menu: Option<Menu>,
    pub(super) notice: Option<String>,
    notice_timer: Option<Task<()>>,
    focused: bool,
    #[cfg(feature = "ui-smoke")]
    pub painted: Option<(Arc<Frame>, std::time::Instant)>,
    #[cfg(feature = "ui-smoke")]
    pub scroll_trace: Option<ScrollTrace>,
    // Only the M2 test driver opts in. Automated checks never read from or
    // replace the user's system clipboard.
    #[cfg(feature = "ui-smoke")]
    pub(super) test_clipboard: Option<String>,
    #[cfg(feature = "ui-smoke")]
    pub(super) link_prompt: Option<(usize, String)>,
}

impl Surface {
    pub(crate) fn has_local_input(&self) -> bool {
        self.pending_paste.is_some() || self.ime.active() || self.menu.is_some()
    }

    #[cfg(feature = "ui-smoke")]
    pub(crate) fn waiting_for_paste(&self) -> bool {
        self.pending_paste.is_some()
    }

    #[cfg(feature = "ui-smoke")]
    pub(crate) fn paste_preview_visible(&self) -> bool {
        self.pending_paste
            .as_ref()
            .is_some_and(|p| p.preview_visible())
    }

    pub(super) fn prefer_terminal_only(&self, window: &Window) -> bool {
        let cell = line(window, "M", self.face(), self.font_size(), TEXT, None)
            .width
            .max(px(1.));
        metrics::prefer_terminal_only(window.viewport_size().width.into(), cell.into())
    }

    fn zoomed_size(&self, steps: i32) -> i32 {
        (i32::from(self.style.size.unwrap_or(FONT_SIZE)) + steps).clamp(10, 48)
    }

    fn font_size(&self) -> f32 {
        self.zoomed_size(self.zoom) as f32
    }

    fn adjust_zoom(&mut self, delta: i32) {
        let steps = if delta == 0 {
            0
        } else {
            (self.zoom + delta).clamp(-5, 17)
        };
        // Retain only the visible change. Reversing the wheel at an absolute
        // limit must resize on the first tick, even with a custom base size.
        self.zoom = self.zoomed_size(steps) - self.zoomed_size(0);
    }

    fn end_drag(&mut self) {
        self.drag = None;
        self.drag_scroll = None;
    }

    pub(super) fn reset_input(&mut self) {
        self.ime.clear();
        self.end_drag();
        self.last_mouse = None;
        self.pending_paste = None;
        self.menu = None;
        self.scroll = 0.;
        self.notice = None;
        self.notice_timer = None;
    }

    pub(super) fn reset_session(&mut self) {
        let zoom = self.zoom;
        *self = Self {
            zoom,
            style: self.style.clone(),
            encoding: self.encoding,
            face: self.face.clone(),
            markers: std::mem::take(&mut self.markers),
            blink: self.blink.take(),
            #[cfg(feature = "ui-smoke")]
            test_clipboard: self.test_clipboard.as_ref().map(|_| String::new()),
            ..Self::default()
        };
    }

    pub(super) fn stop(&mut self, mut history: Box<Scrollback>) -> Arc<Frame> {
        self.reset_input();
        if let Some(size) = self.size {
            history.resize(size);
        }
        let frame = Arc::new(history.frame());
        self.history = Some(history);
        frame
    }
}

impl Tab {
    pub(super) fn view_action(&mut self, action: ViewAction, cx: &mut Context<Self>) {
        if let Some(history) = &mut self.surface.history {
            if history.view(action) {
                self.frame = Some(Arc::new(history.frame()));
                cx.notify();
            }
        } else {
            self.send(Input::View(action));
        }
    }

    pub(super) fn terminal_view(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let entity = cx.entity();
        div()
            .relative()
            .flex_1()
            .min_w_0()
            .bg(rgb(appearance::colors(&self.surface.style, window).1))
            .pl(px(metrics::TERM_LEFT))
            .pr(px(metrics::TERM_RIGHT))
            .py(px(metrics::TERM_VERTICAL))
            .overflow_hidden()
            .cursor(CursorStyle::IBeam)
            .on_any_mouse_down(cx.listener(Self::terminal_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::terminal_up))
            .on_mouse_up(MouseButton::Right, cx.listener(Self::terminal_up))
            .on_mouse_up(MouseButton::Middle, cx.listener(Self::terminal_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::terminal_up))
            .on_mouse_up_out(MouseButton::Right, cx.listener(Self::terminal_up))
            .on_mouse_up_out(MouseButton::Middle, cx.listener(Self::terminal_up))
            .on_mouse_move(cx.listener(Self::terminal_move))
            .on_scroll(cx.listener(Self::terminal_wheel))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        entity.update(cx, |ui, cx| ui.paint_terminal(bounds, window, cx));
                    },
                )
                .size_full(),
            )
            .when(
                self.phase == crate::tab::Phase::Closed && self.frame.is_none(),
                |s| s.child(self.no_session(cx)),
            )
            .when(self.surface.pending_paste.is_some(), |s| {
                s.child(self.paste_prompt(cx))
            })
            .when_some(self.surface.menu.as_ref(), |s, menu| {
                s.child(menu.render(cx))
            })
    }

    pub(super) fn terminal_geometry(&self, bounds: Bounds<Pixels>, window: &Window) -> Geometry {
        let font_size = self.surface.font_size();
        let cell = line(window, "M", self.surface.face(), font_size, TEXT, None)
            .width
            .max(px(1.));
        let cell = (cell + px(self.surface.style.spacing.unwrap_or(0) as f32)).max(px(1.));
        let height =
            px((font_size * self.surface.style.height.unwrap_or(145) as f32 / 100.).round());
        let dimensions = GridSize::new(
            (bounds.size.width / cell) as u16,
            (bounds.size.height / height) as u16,
        );
        Geometry {
            bounds,
            cell,
            height,
            size: dimensions,
        }
    }

    fn paint_terminal(
        &mut self,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let grid = self.terminal_geometry(bounds, window);
        let Geometry {
            size: dimensions,
            cell,
            height,
            ..
        } = grid;
        let font_size = self.surface.font_size();
        let face = self.surface.face();
        self.surface.grid = Some(grid);
        if self.surface.size != Some(dimensions) {
            self.surface.end_drag();
            self.surface.last_mouse = None;
            self.surface.scroll = 0.;
            self.surface.size = Some(dimensions);
            if let Some(history) = &mut self.surface.history {
                history.resize(dimensions);
                self.frame = Some(Arc::new(history.frame()));
                cx.notify();
            } else if let Some(session) = &self.session {
                session.resize(dimensions);
            }
        }
        let accepts = self.accepts_text() && self.focus.is_focused(window);
        if accepts {
            window.handle_input(
                &self.focus,
                ElementInputHandler::new(bounds, cx.entity()),
                cx,
            );
        }
        let Some(frame) = &self.frame else { return };
        let previous_caret = self.surface.ime.caret();
        // Explicit masking avoids a stale wide frame spilling into the file
        // pane during the round trip for SSH window-change.
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            paint_cells(
                frame,
                grid,
                &face,
                font_size,
                appearance::colors(&self.surface.style, window),
                window,
                cx,
            );
            self.surface.paint_markers(frame, grid, window);
            if let Some(find) = &self.surface.find {
                find.paint(frame, grid, window);
            }
            let (x, y) = frame.input_position;
            let origin = grid.point(
                x.min(dimensions.cols() as usize - 1),
                y.min(dimensions.rows() as usize - 1),
            );
            let caret = Bounds::new(origin, size(cell * frame.cursor_width as f32, height));
            self.surface.ime.set_caret(Some(caret));
            if accepts && frame.offset == 0 {
                if self.surface.ime.active() {
                    self.surface
                        .ime
                        .paint(grid, caret.origin, font_size, &face, window, cx);
                } else if frame.cursor.is_some()
                    && frame.size == dimensions
                    && !self.surface.cursor_off
                {
                    paint_cursor(caret, self.surface.shape(frame.cursor_shape), window);
                }
            }
        });
        if accepts && window.is_window_active() && previous_caret != self.surface.ime.caret() {
            // Native candidate panels need the freshly shaped caret after a
            // resize, a PTY echo or a partial change to the marked text.
            window.invalidate_character_coordinates();
        }
        if let Some(bar) = grid.thumb(frame) {
            let active = frame.offset > 0 || matches!(self.surface.drag, Some(Drag::Scrollbar(_)));
            window.paint_quad(
                fill(
                    bar,
                    if active {
                        rgb(ACCENT)
                    } else {
                        rgb(CONTROL_LINE)
                    },
                )
                .corner_radii(px(3.)),
            );
        }
        #[cfg(feature = "ui-smoke")]
        if self
            .surface
            .painted
            .as_ref()
            .is_none_or(|(old, _)| !Arc::ptr_eq(old, frame))
        {
            let painted = std::time::Instant::now();
            if let Some(trace) = self.surface.scroll_trace.as_mut()
                && trace
                    .painted
                    .last()
                    .is_none_or(|&(at, _)| at != frame.offset)
            {
                trace.painted.push((frame.offset, painted));
            }
            self.surface.painted = Some((frame.clone(), painted));
        }
    }
}

fn paint_cells(
    frame: &Frame,
    grid: Geometry,
    face: &Font,
    font_size: f32,
    (fg, bg): (u32, u32),
    window: &mut Window,
    cx: &mut App,
) {
    for (y, spans) in frame
        .rows
        .iter()
        .take(grid.size.rows() as usize)
        .enumerate()
    {
        for span in spans {
            let origin = grid.point(span.column, y);
            let width = grid.cell * span.width as f32;
            let style = span.style;
            if !style.default_background && style.background != bg {
                window.paint_quad(fill(
                    Bounds::new(origin, size(width, grid.height)),
                    rgb(style.background),
                ));
            }
            let mut font = face.clone();
            if style.bold {
                font = font.bold();
            }
            if style.italic {
                font = font.italic();
            }
            let force = span.text.is_ascii().then_some(grid.cell);
            let color = if style.default_foreground {
                fg
            } else {
                style.foreground
            };
            let glyphs = line(window, &span.text, font, font_size, color, force);
            let _ = glyphs.paint(origin, grid.height, TextAlign::Left, None, window, cx);
            for offset in [
                style.underline.then_some(grid.height - px(3.)),
                style.strike.then_some(grid.height * 0.5),
            ]
            .into_iter()
            .flatten()
            {
                window.paint_quad(fill(
                    Bounds::new(point(origin.x, origin.y + offset), size(width, px(1.))),
                    rgb(color),
                ));
            }
        }
        if let Some(range) = &frame.highlights[y] {
            window.paint_quad(fill(
                Bounds::new(
                    grid.point(range.start, y),
                    size(grid.cell * range.len() as f32, grid.height),
                ),
                rgba(TERMINAL_SELECTION),
            ));
        }
    }
}

fn paint_cursor(bounds: Bounds<Pixels>, shape: CursorShape, window: &mut Window) {
    let mut caret = bounds;
    if !window.is_window_active() || shape == CursorShape::HollowBlock {
        window.paint_quad(outline(bounds, rgb(ACCENT), BorderStyle::Solid));
        return;
    }
    match shape {
        CursorShape::Block => {
            window.paint_quad(fill(bounds, rgba(TERMINAL_CURSOR)));
            window.paint_quad(outline(bounds, rgb(ACCENT), BorderStyle::Solid));
            return;
        }
        CursorShape::Underline => {
            caret.origin.y = bounds.bottom() - px(2.);
            caret.size.height = px(2.);
        }
        CursorShape::Beam => caret.size.width = px(2.),
        _ => return,
    }
    window.paint_quad(fill(caret, rgb(ACCENT)));
}

#[cfg(test)]
mod tests {
    use super::Surface;

    #[test]
    fn zoom_reverses_on_the_first_step_at_both_limits() {
        for base in 10u16..=40 {
            let mut surface = Surface::default();
            surface.style.size = Some(base);
            let size = f32::from(base);
            for (step, bound) in [(-1, (size - 5.).max(10.)), (1, (size + 17.).min(48.))] {
                for _ in 0..25 {
                    surface.adjust_zoom(step);
                }
                assert_eq!(surface.font_size(), bound);
                surface.adjust_zoom(-step);
                assert_eq!(
                    surface.font_size(),
                    bound - step as f32,
                    "base {base}, step {step}"
                );
                surface.adjust_zoom(0);
                assert_eq!(surface.font_size(), size);
            }
        }
    }
}
