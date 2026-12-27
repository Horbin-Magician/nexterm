//! A finder belongs to exactly one terminal, including its disconnected
//! scrollback. Neither search text nor navigation keystrokes enter the PTY.
use super::Geometry;
use crate::{
    field::{Edited, Field},
    tab::{Page, Phase, Tab},
    ui::*,
};
use gpui::{prelude::*, *};
use nexterm_session::{
    CancellationToken, Frame, Input, Pattern, SearchResult, Snapshot, ViewAction,
};
use std::{sync::Arc, time::Duration};
use tokio::sync::oneshot;

pub(super) struct Finder {
    pub field: Entity<Field>,
    sensitive: bool,
    regex: bool,
    sequence: u64,
    revision: Option<u64>,
    document: Option<Arc<Snapshot>>,
    result: SearchResult,
    current: usize,
    error: Option<&'static str>,
    cancel: CancellationToken,
    loading: bool,
    job: Option<Task<()>>,
    refresh: Option<Task<()>>,
    _subscription: Subscription,
}

impl Drop for Finder {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

impl Finder {
    fn new(cx: &mut Context<Tab>) -> Self {
        let field = Field::search(cx, "查找终端和回滚历史");
        let subscription = cx.subscribe(&field, |ui, _, _: &Edited, cx| ui.query_changed(cx));
        Self {
            field,
            sensitive: false,
            regex: false,
            sequence: 0,
            revision: None,
            document: None,
            result: SearchResult::default(),
            current: 0,
            error: None,
            cancel: CancellationToken::new(),
            loading: false,
            job: None,
            refresh: None,
            _subscription: subscription,
        }
    }

    fn status(&self) -> String {
        if let Some(e) = self.error {
            e.into()
        } else if self.loading {
            i18n::t("查找中…").into()
        } else if self.result.matches.is_empty() {
            "0 / 0".into()
        } else {
            format!(
                "{} / {}{}",
                self.current + 1,
                self.result.matches.len(),
                if self.result.truncated { "+" } else { "" }
            )
        }
    }

    pub(super) fn paint(&self, frame: &Frame, grid: Geometry, window: &mut Window) {
        if self.revision != Some(frame.revision) {
            return;
        }
        let first = -(frame.offset as i32);
        let rows = frame.size.rows() as usize;
        for (index, m) in self.result.visible(first, rows) {
            let active = index == self.current;
            for line in first.max(m.first.line)..=m.last.line.min(first + rows as i32 - 1) {
                if let Some(cols) = m.columns(line, frame.size.cols() as usize) {
                    let bounds = Bounds::new(
                        grid.point(cols.start, (line - first) as usize),
                        size(grid.cell * cols.len() as f32, grid.height),
                    );
                    window.paint_quad(fill(
                        bounds,
                        rgba(if active { 0xfbb95678 } else { 0xf9d5723d }),
                    ));
                    if active {
                        window.paint_quad(outline(bounds, rgb(AMBER), BorderStyle::Solid));
                    }
                }
            }
        }
    }
}

impl Tab {
    #[cfg(feature = "ui-smoke")]
    pub(crate) fn find_status(&self) -> String {
        self.surface
            .find
            .as_ref()
            .map(Finder::status)
            .unwrap_or_default()
    }

    pub(crate) fn find_open(&self) -> bool {
        self.surface.find.is_some()
    }

    pub(crate) fn focus_find(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(find) = &self.surface.find {
            find.field.read(cx).clone_focus().focus(window, cx);
        }
    }

    pub(crate) fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.foreground
            || self.page != Page::Terminal
            || self.blocked()
            || self.surface.pending_paste.is_some()
            || self.surface.ime.active()
            || self.files.in_dialog()
            || self.frame.is_none()
            || self.phase == Phase::Connecting
        {
            return;
        }
        self.exit_tools(window, cx);
        self.surface.reset_input();
        let find = self.surface.find.get_or_insert_with(|| Finder::new(cx));
        find.field.update(cx, |f, cx| f.select_all(cx));
        self.focus_find(window, cx);
        cx.notify();
    }

    fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.surface.find = None;
        if self.foreground {
            self.focus.focus(window, cx);
        }
        cx.notify();
    }

    // Output faster than the input debounce must not continuously cancel
    // the same query. Search one snapshot, label it when stale and re-run
    // once the stream settles. A stale match never addresses the live grid.
    pub(crate) fn sync_find(&mut self, cx: &mut Context<Self>) {
        let (Some(find), Some(frame)) = (&mut self.surface.find, &self.frame) else {
            return;
        };
        if !self.foreground
            || find.loading
            || find.refresh.is_some()
            || find.revision == Some(frame.revision)
            || find.field.read(cx).text().is_empty()
        {
            return;
        }
        let mut revision = frame.revision;
        find.refresh = Some(cx.spawn(async move |tab, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(220))
                    .await;
                let running = tab.update(cx, |tab, cx| {
                    let Some(find) = &mut tab.surface.find else {
                        return false;
                    };
                    if let Some(frame) = &tab.frame
                        && tab.foreground
                        && frame.revision != revision
                    {
                        revision = frame.revision;
                        return true;
                    }
                    find.refresh = None;
                    if tab.foreground && find.revision != Some(revision) {
                        tab.query_changed(cx);
                    }
                    false
                });
                if !matches!(running, Ok(true)) {
                    break;
                }
            }
        }));
    }

    pub(crate) fn find_is_snapshot(&self) -> bool {
        self.surface.find.as_ref().is_some_and(|f| {
            f.document.is_some()
                && self
                    .frame
                    .as_ref()
                    .is_some_and(|frame| f.revision != Some(frame.revision))
        })
    }

    fn query_changed(&mut self, cx: &mut Context<Self>) {
        let Some(find) = &mut self.surface.find else {
            return;
        };
        find.cancel.cancel();
        find.job = None;
        find.refresh = None;
        find.cancel = CancellationToken::new();
        find.sequence += 1;
        find.result = SearchResult::default();
        find.current = 0;
        find.error = None;
        find.loading = false;
        let query = find.field.read(cx).text().to_owned();
        let revision = self.frame.as_ref().map(|frame| frame.revision);
        if find.revision != revision {
            find.document = None;
        }
        find.revision = revision;
        cx.notify();
        if query.is_empty() || !self.foreground {
            find.document = None;
            return;
        }
        let generation = self.generation;
        let sequence = find.sequence;
        let (case, regex) = (find.sensitive, find.regex);
        let cancel = find.cancel.clone();
        find.loading = true;
        find.job = Some(cx.spawn(async move |ui, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(85))
                .await;
            let outcome = async {
                let pattern = cx
                    .background_executor()
                    .spawn(async move { Pattern::new(&query, case, regex) })
                    .await?;
                let (tx, rx) = oneshot::channel();
                let cached = ui
                    .update(cx, |t, _| {
                        if let Some(doc) = t
                            .surface
                            .find
                            .as_ref()
                            .and_then(|find| find.document.clone())
                        {
                            return Some(doc);
                        }
                        if let Some(history) = &t.surface.history {
                            let _ = tx.send(history.snapshot(|| cancel.is_cancelled()));
                        } else if let Some(session) = &t.session {
                            let _ = session.send(Input::Snapshot(tx));
                        }
                        None
                    })
                    .map_err(|_| i18n::t("终端已关闭"))?;
                let doc = match cached {
                    Some(doc) => doc,
                    None => Arc::new(rx.await.map_err(|_| i18n::t("暂时无法获取终端历史"))??),
                };
                let stop = cancel.clone();
                cx.background_executor()
                    .spawn(async move {
                        let result = doc
                            .find(&pattern, || stop.is_cancelled())
                            .ok_or(i18n::t("已取消搜索"))?;
                        Ok::<_, &'static str>((doc, result))
                    })
                    .await
            }
            .await;
            if cancel.is_cancelled() {
                return;
            }
            let _ = ui.update(cx, |ui, cx| {
                let Some(find) = &mut ui.surface.find else {
                    return;
                };
                if generation != ui.generation || sequence != find.sequence {
                    return;
                }
                find.loading = false;
                match outcome {
                    Ok((doc, result)) => {
                        find.revision = Some(doc.revision);
                        find.document = Some(doc);
                        find.result = result;
                        ui.reveal_find(cx);
                    }
                    Err(message) => find.error = Some(message),
                }
                cx.notify();
            });
        }));
    }

    fn reveal_find(&mut self, cx: &mut Context<Self>) {
        if let Some(f) = &self.surface.find
            && let Some(m) = f.result.matches.get(f.current)
            && let Some(revision) = f.revision
            && self
                .frame
                .as_ref()
                .is_some_and(|frame| frame.revision == revision)
        {
            self.view_action(
                ViewAction::Reveal {
                    revision,
                    line: m.first.line,
                },
                cx,
            );
        }
    }

    pub(crate) fn move_find(&mut self, reverse: bool, cx: &mut Context<Self>) {
        if let Some(f) = &mut self.surface.find
            && let Some(next) = f.result.advance(f.current, reverse)
        {
            f.current = next;
            self.reveal_find(cx);
            cx.notify();
        }
    }

    fn copy_match(&mut self, cx: &mut Context<Self>) {
        if let Some(f) = &self.surface.find
            && let Some(m) = f.result.matches.get(f.current)
            && let Some(text) = f.document.as_ref().and_then(|doc| doc.matched_text(m))
        {
            self.copy_local(text.to_owned(), i18n::t("已复制匹配文本"), cx);
        }
    }

    pub(super) fn find_key(
        &mut self,
        e: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(f) = &self.surface.find else {
            return false;
        };
        let field = f.field.read(cx);
        let key = e.keystroke.key.as_str();
        if !field.clone_focus().is_focused(window) && key != "escape" {
            return false;
        }
        if !e.prefer_character_input && !field.composing() {
            match key {
                "escape" => self.close_find(window, cx),
                "enter" | "f3" => self.move_find(e.keystroke.modifiers.shift, cx),
                _ => return true,
            }
            window.prevent_default();
            cx.stop_propagation();
        }
        true
    }

    pub(crate) fn find_bar(&self, cx: &mut Context<Self>) -> Div {
        let Some(f) = &self.surface.find else {
            return div();
        };
        row()
            .w_full()
            .h(px(46.))
            .flex_shrink_0()
            .bg(rgb(PANEL))
            .border_b_1()
            .border_color(rgb(RULE))
            .px(px(10.))
            .gap(px(5.))
            .child(div().flex_1().min_w(px(80.)).child(f.field.clone()))
            .child(
                Button::new("find-case", "Aa")
                    .compact()
                    .selected(f.sensitive)
                    .on_click(cx.listener(|t, _, w, cx| {
                        if let Some(f) = &mut t.surface.find {
                            f.sensitive = !f.sensitive;
                        }
                        t.query_changed(cx);
                        t.focus_find(w, cx);
                    }))
                    .tooltip(hint(i18n::t("区分大小写"))),
            )
            .child(
                Button::new("find-regex", ".*")
                    .compact()
                    .selected(f.regex)
                    .on_click(cx.listener(|t, _, w, cx| {
                        if let Some(f) = &mut t.surface.find {
                            f.regex = !f.regex;
                        }
                        t.query_changed(cx);
                        t.focus_find(w, cx);
                    }))
                    .tooltip(hint(i18n::t("正则表达式"))),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .mx(px(4.))
                    .text_size(px(metrics::META))
                    .text_color(rgb(if f.error.is_some() { RED } else { SUBTLE }))
                    .child(f.status()),
            )
            .when(self.find_is_snapshot(), |s| {
                let excerpt = f
                    .document
                    .as_ref()
                    .zip(f.result.matches.get(f.current))
                    .and_then(|(doc, m)| doc.excerpt(m))
                    .unwrap_or_default();
                s.child(
                    div()
                        .id("find-snapshot")
                        .text_color(rgb(AMBER))
                        .text_size(px(metrics::META))
                        .flex_shrink_0()
                        .child(i18n::t("快照"))
                        .tooltip(hint(format!(
                            "{}\n{}",
                            i18n::t("输出仍在更新，暂时显示快照匹配。"),
                            excerpt
                        ))),
                )
            })
            .child(
                Button::new("find-prev", "↑")
                    .compact()
                    .ghost()
                    .on_click(cx.listener(|t, _, w, cx| {
                        t.move_find(true, cx);
                        t.focus_find(w, cx);
                    }))
                    .tooltip(hint(i18n::t("上一个  Shift+Enter"))),
            )
            .child(
                Button::new("find-next", "↓")
                    .compact()
                    .ghost()
                    .on_click(cx.listener(|t, _, w, cx| {
                        t.move_find(false, cx);
                        t.focus_find(w, cx);
                    }))
                    .tooltip(hint(i18n::t("下一个  Enter"))),
            )
            .child(
                Button::icon("find-copy", "copy")
                    .disabled_when(f.result.matches.is_empty(), i18n::t("没有匹配项"))
                    .on_click(cx.listener(|t, _, w, cx| {
                        t.copy_match(cx);
                        t.focus_find(w, cx);
                    }))
                    .map(smoke_target!(Button("find-copy")))
                    .when(!f.result.matches.is_empty(), |s| {
                        s.tooltip(hint(i18n::t("复制当前匹配")))
                    }),
            )
            .child(
                Button::icon("find-close", "close")
                    .on_click(cx.listener(|t, _, w, cx| t.close_find(w, cx)))
                    .tooltip(hint(i18n::t("关闭查找  Esc"))),
            )
    }
}
