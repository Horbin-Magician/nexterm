use super::{Geometry, Surface};
use crate::{tab::Tab, ui::*};
use gpui::*;
use nexterm_session::{
    CursorShape, Frame, Input, Pattern, Snapshot, ViewAction,
    settings::{Appearance, Cursor, Theme},
};
use std::{sync::LazyLock, time::Duration};

pub(crate) fn colors(style: &Appearance, window: &Window) -> (u32, u32) {
    match style.theme.unwrap_or_default() {
        Theme::Light => (0x182537, 0xf3f6fa),
        Theme::System
            if matches!(
                window.appearance(),
                WindowAppearance::Light | WindowAppearance::VibrantLight
            ) =>
        {
            (0x182537, 0xf3f6fa)
        }
        Theme::Custom => (
            style.foreground.unwrap_or(0xd5dce8),
            style.background.unwrap_or(BG),
        ),
        _ => (0xd5dce8, BG),
    }
}

static ALERTS: LazyLock<Pattern> = LazyLock::new(|| {
    Pattern::new(
        concat!(
            r"(?i)\b(?:error|warn(?:ing)?|(?:[0-9]{1,3}\.){3}[0-9]{1,3})\b",
            r"|(?:[0-9a-f]{0,4}:){2,7}[0-9a-f]{0,4}"
        ),
        true,
        true,
    )
    .unwrap()
});
fn alert_color(text: &str) -> Option<u32> {
    if text.eq_ignore_ascii_case("error") {
        Some(0xff667c55)
    } else if text.eq_ignore_ascii_case("warn")
        || text.eq_ignore_ascii_case("warning")
        || text.parse::<std::net::IpAddr>().is_ok()
    {
        Some(0xf0bf7544)
    } else {
        None
    }
}

impl Surface {
    pub(super) fn face(&self) -> Font {
        self.face.clone().unwrap_or_else(|| font(MONO))
    }

    pub(super) fn shape(&self, default: CursorShape) -> CursorShape {
        match self.style.cursor.unwrap_or_default() {
            Cursor::Terminal => default,
            Cursor::Block => CursorShape::Block,
            Cursor::Beam => CursorShape::Beam,
            Cursor::Underline => CursorShape::Underline,
        }
    }

    pub(super) fn paint_markers(&self, frame: &Frame, grid: Geometry, w: &mut Window) {
        if !self.style.highlights.unwrap_or(true) || frame.mode.alternate {
            return;
        }
        let doc = Snapshot::visible(frame);
        let first = -(frame.offset as i32);
        for (i, pattern) in std::iter::once(&*ALERTS).chain(&self.markers).enumerate() {
            let Some(hits) = doc.find(pattern, || false) else {
                continue;
            };
            for m in &hits.matches {
                let color = if i > 0 {
                    0x72e2c344
                } else if let Some(color) = doc.matched_text(m).and_then(alert_color) {
                    color
                } else {
                    continue;
                };
                for line in m.first.line..=m.last.line {
                    if let Some(cols) = m.columns(line, frame.size.cols() as usize) {
                        let bounds = Bounds::new(
                            grid.point(cols.start, (line - first) as usize),
                            size(grid.cell * cols.len() as f32, grid.height),
                        );
                        w.paint_quad(fill(bounds, rgba(color)));
                    }
                }
            }
        }
    }
}

impl Tab {
    pub(crate) fn apply_style(&mut self, style: Appearance, cx: &mut Context<Self>) {
        if self.surface.style == style {
            return;
        }
        let history = style.terminal().history;
        let history_changed = history != self.surface.style.terminal().history;
        if self.surface.style.size != style.size {
            self.surface.zoom = 0;
        }
        let mut face = font(MONO);
        if let Some(name) = &style.font
            && cx.text_system().all_font_names().iter().any(|f| f == name)
        {
            face = font(name.clone());
        }
        if let Some(list) = &style.fallback {
            let mut names: Vec<_> = list
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect();
            names.push(MONO.to_string());
            face.fallbacks = Some(FontFallbacks::from_fonts(names));
        }
        self.surface.face = Some(face);
        self.surface.markers = style
            .active_keywords()
            .filter_map(|s| Pattern::new(s, false, false).ok())
            .collect();
        self.surface.blink = None;
        self.surface.cursor_off = false;
        if style.blink.unwrap_or(false) {
            self.surface.blink = Some(cx.spawn(async move |view, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(550))
                        .await;
                    if view
                        .update(cx, |tab, cx| {
                            let off = tab.surface.focused && !tab.surface.cursor_off;
                            if off != tab.surface.cursor_off {
                                tab.surface.cursor_off = off;
                                cx.notify();
                            }
                        })
                        .is_err()
                    {
                        return;
                    }
                }
            }));
        }
        self.surface.style = style;
        if history_changed {
            if let Some(session) = &self.session {
                let _ = session.send(Input::View(ViewAction::History(history)));
            } else {
                self.view_action(ViewAction::History(history), cx);
            }
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::alert_color;
    #[test]
    fn markers_validate_addresses_before_painting() {
        for text in [
            "ERROR",
            "Warn",
            "warning",
            "127.0.0.1",
            "::1",
            "2001:db8::1",
        ] {
            assert!(alert_color(text).is_some(), "{text}");
        }
        for text in ["25:22:00", "999.222.4.5", "abc::def::45", "WARNX"] {
            assert!(alert_color(text).is_none(), "{text}");
        }
    }
}
