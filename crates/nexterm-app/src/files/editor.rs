use anyhow::{Context as _, Result, ensure};
use gpui::{prelude::*, *};
use nexterm_session::Collision;

use crate::{
    field::Field,
    tab::{Page, Tab},
};

use super::{
    Status,
    navigation::address,
    transfer::{name, renamed},
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Edit {
    Path,
    Rename,
}

pub(super) struct Editor {
    pub kind: Edit,
    pub field: Entity<Field>,
    pub error: Option<String>,
    base: String,
}

impl Tab {
    pub(super) fn open_editor(&mut self, kind: Edit, window: &mut Window, cx: &mut Context<Self>) {
        if !self.browse_available() || self.page != Page::Terminal {
            return;
        }
        self.exit_tools(window, cx);
        if let Some(editor) = &self.files.editor
            && (editor.kind == kind || self.files.hidden)
        {
            self.files.hidden = false;
            self.surface.reset_input();
            editor.field.read(cx).clone_focus().focus(window, cx);
            cx.notify();
            return;
        }
        let base = self.files.path().to_owned();
        let (hint, initial) = match kind {
            Edit::Path => (i18n::t("远程路径"), base.as_str()),
            Edit::Rename => {
                let Some(report) = &self.files.report else {
                    return;
                };
                if report.status != Status::Conflict || report.cleanup.is_some() {
                    return;
                }
                (i18n::t("新文件名"), name(&report.operation))
            }
        };
        let field = Field::new(cx, 0, hint, initial, false);
        self.files.hidden = false;
        self.surface.reset_input();
        field.update(cx, |field, cx| {
            field.select_all(cx);
            field.clone_focus().focus(window, cx);
        });
        self.files.editor = Some(Editor {
            kind,
            field,
            error: None,
            base,
        });
        cx.notify();
    }

    pub(super) fn close_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.files.dismiss_editor();
        self.focus.focus(window, cx);
        cx.notify();
    }

    fn apply_file_edit(&mut self, cx: &App) -> Result<()> {
        let editor = self
            .files
            .editor
            .as_ref()
            .context(i18n::t("输入框已关闭"))?;
        let value = editor.field.read(cx).text();
        match editor.kind {
            Edit::Path => self.list_directory(address(&editor.base, value)?),
            Edit::Rename => {
                let report = self.files.report.as_ref().context(i18n::t("任务已结束"))?;
                ensure!(
                    report.status == Status::Conflict && report.cleanup.is_none(),
                    i18n::t("此任务无法另存为")
                );
                let operation = renamed(&report.operation, value)?;
                self.start_transfer(operation, Collision::Ask)?;
            }
        }
        Ok(())
    }

    pub(super) fn submit_file_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.apply_file_edit(cx) {
            Ok(()) => self.close_editor(window, cx),
            Err(error) => {
                if let Some(editor) = self.files.editor.as_mut() {
                    editor.error = Some(error.to_string());
                    editor.field.read(cx).clone_focus().focus(window, cx);
                }
                cx.notify();
            }
        }
    }

    // Field consumes its own text and composition events. Never send any
    // unhandled keys to the SSH shell while focus belongs to a file editor.
    pub(crate) fn file_editor_key(
        &mut self,
        e: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.page != Page::Terminal || self.blocked() {
            return false;
        }
        let k = &e.keystroke;
        let m = k.modifiers;
        let command = if cfg!(target_os = "macos") {
            m.platform
        } else {
            m.control
        };
        let focused = self
            .files
            .editor
            .as_ref()
            .is_some_and(|v| v.field.read(cx).clone_focus().is_focused(window));
        if focused {
            if e.prefer_character_input
                || self
                    .files
                    .editor
                    .as_ref()
                    .is_some_and(|v| v.field.read(cx).composing())
            {
                return true;
            }
            match k.key.as_str() {
                "enter" => self.submit_file_edit(window, cx),
                "escape" => self.close_editor(window, cx),
                _ => return true,
            }
        } else if command
            && m.shift
            && !m.alt
            && k.key == "l"
            && !e.prefer_character_input
            && self.browse_available()
        {
            self.open_editor(Edit::Path, window, cx);
        } else {
            return false;
        }
        window.prevent_default();
        cx.stop_propagation();
        true
    }
}
