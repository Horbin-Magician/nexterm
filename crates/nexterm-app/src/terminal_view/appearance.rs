use super::{Geometry, Surface};
use crate::{
    tab::{Page, Phase, Tab},
    ui::*,
};
use gpui::*;
use nexterm_session::{
    CellPoint, CursorShape, Frame, Hit, Input, Pattern, Snapshot, ViewAction,
    settings::{Appearance, Cursor, Theme},
};
use std::{net::IpAddr, sync::LazyLock, time::Duration};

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
        r"(?i)\b(?:error|warn(?:ing)?|(?:\d{1,3}\.){3}\d{1,3})\b",
        true,
        true,
    )
    .unwrap()
});
static LINKS: LazyLock<Pattern> = LazyLock::new(|| {
    Pattern::new(
        r#"https?://[^\s<>"']+|(?:[\da-f]*:){2,7}[\da-f]+|(?:\d{1,3}\.){3}\d{1,3}|/[^\s<>"']+"#,
        false,
        true,
    )
    .unwrap()
});

#[derive(Debug, PartialEq)]
enum Link {
    Web(String),
    Address(String),
    Remote(String),
}

fn link(text: &str) -> Option<Link> {
    if text.len() > 2048
        || text.chars().any(|ch| {
            ch.is_control()
                || matches!(ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\\')
        })
    {
        return None;
    }
    if let Ok(ip) = text.parse::<IpAddr>() {
        return Some(Link::Address(ip.to_string()));
    }
    if text.starts_with('/') && !text.starts_with("//") {
        return Some(Link::Remote(text.to_owned()));
    }
    let url = url::Url::parse(text.trim_end_matches(['.', ',', ';', '。', '，'])).ok()?;
    (matches!(url.scheme(), "http" | "https")
        && url.has_host()
        && url.username().is_empty()
        && url.password().is_none())
    .then(|| Link::Web(url.into()))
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
                } else if doc
                    .matched_text(m)
                    .is_some_and(|s| s.eq_ignore_ascii_case("error"))
                {
                    0xff667c55
                } else {
                    0xf0bf7544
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
            .keywords
            .iter()
            .flatten()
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

    pub(super) fn inspect_link(
        &mut self,
        hit: Hit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(frame) = &self.frame else {
            return false;
        };
        let doc = Snapshot::visible(frame);
        let point = CellPoint {
            line: hit.row as i32 - frame.offset as i32,
            column: hit.col as u16,
        };
        let Some(target) = doc.find(&LINKS, || false).and_then(|result| {
            result
                .matches
                .iter()
                .find(|m| m.contains(point))
                .and_then(|m| doc.matched_text(m))
                .and_then(link)
        }) else {
            return false;
        };
        let (text, action) = match &target {
            Link::Web(url) => (url, Some(i18n::t("打开网页"))),
            Link::Address(ip) => (ip, None),
            Link::Remote(path) => (
                path,
                (self.phase == Phase::Live).then_some(i18n::t("在文件面板定位")),
            ),
        };
        let mut buttons = vec![
            PromptButton::cancel(i18n::t("取消")),
            PromptButton::new(i18n::t("复制")),
        ];
        if let Some(action) = action {
            buttons.push(PromptButton::new(action));
        }
        let answer = window.prompt(
            PromptLevel::Info,
            i18n::t("核对终端输出中的目标"),
            Some(text),
            &buttons,
            cx,
        );
        let generation = self.generation;
        cx.spawn_in(window, async move |view, cx| {
            let choice = answer.await.ok();
            let _ = view.update_in(cx, |t, _, cx| {
                if !t.foreground
                    || t.generation != generation
                    || t.page != Page::Terminal
                    || t.blocked()
                {
                    return;
                }
                match (choice, target) {
                    (Some(1), Link::Web(s) | Link::Address(s) | Link::Remote(s)) => {
                        t.copy_local(s, i18n::t("已复制目标"), cx)
                    }
                    (Some(2), Link::Web(s)) => cx.open_url(&s),
                    (Some(2), Link::Remote(path)) if t.phase == Phase::Live => {
                        t.locate_remote_path(&path);
                        cx.notify();
                    }
                    _ => {}
                }
            });
        })
        .detach();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::{Link, link};
    #[test]
    fn untrusted_links_never_launch_arbitrary_protocols_or_hide_the_host() {
        for s in [
            "file:///tmp/x",
            "javascript:alert(1)",
            "https://user@example.org",
            "https://example.org/\u{202e}evil",
            "//server/share",
            "/a\nb",
        ] {
            assert_eq!(link(s), None);
        }
        assert_eq!(
            link("https://example.org."),
            Some(Link::Web("https://example.org/".into()))
        );
        assert_eq!(link("::1"), Some(Link::Address("::1".into())));
        assert_eq!(
            link("/var/log/warn"),
            Some(Link::Remote("/var/log/warn".into()))
        );
    }
}
