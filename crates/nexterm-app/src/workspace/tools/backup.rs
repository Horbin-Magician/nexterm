//! Explicit portable export, staged import and byte-exact local rollback.
//! The preview owns an immutable profile snapshot. Only the final button
//! commits a reviewed transaction. Closing or locking drops the editor.
mod view;
use super::*;
use anyhow::{Context as _, Result, ensure};
use nexterm_session::profile::{
    ProfileBook,
    backup::{self, Choice, Import, Restoration, Rollback},
};
use std::path::PathBuf;

pub(in crate::workspace) struct Editor {
    page: Page,
    path: Entity<Field>,
    pass: Entity<Field>,
    repeat: Entity<Field>,
    index: usize,
    import: Option<Import>,
}

enum Page {
    Export,
    Open,
    Local(Vec<String>),
    Revert(Box<Rollback>),
    Preview,
    Confirm(Box<Restoration>),
    Done(String),
}

enum Outcome {
    Page(Page),
    Loaded(Box<Import>),
    Applied(&'static str),
}

impl Workspace {
    pub(super) fn open_backup(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let path = Field::new(cx, 1, "选择 .nxb 文件或输入完整路径", "", false);
        let focus = path.read(cx).clone_focus();
        let e = Editor {
            page: Page::Export,
            path,
            pass: Field::new(cx, 2, "至少 8 个字符", "", true),
            repeat: Field::new(cx, 3, "再次输入独立备份口令", "", true),
            index: 0,
            import: None,
        };
        self.open_tool(Tool::Backup(Box::new(e)), Some(focus), w, cx);
    }

    fn backup_job(
        &mut self,
        job: impl FnOnce(PathBuf, ProfileBook) -> Result<Outcome> + Send + 'static,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tool_busy || !matches!(self.tool, Some(Tool::Backup(_))) {
            return;
        }
        let Some(dir) = self.directory.clone() else {
            self.tool_error = Some(i18n::t("配置目录不可用").into());
            cx.notify();
            return;
        };
        let book = self.profiles.book.clone();
        self.tool_error = None;
        self.tool_busy = true;
        let task = self.runtime.spawn_blocking(move || job(dir, book));
        cx.spawn_in(w, async move |this, cx| {
            let result = task.await.context(i18n::t("备份任务中断")).and_then(|r| r);
            let _ = this.update_in(cx, |d, w, cx| {
                d.tool_busy = false;
                if matches!(result, Ok(Outcome::Applied(_))) {
                    // May have locked while writing. Reload even if there is
                    // no longer a panel to show the result in.
                    d.profiles.clear_search(cx);
                    d.sync_profiles(None, w, cx);
                }
                if let Some(Tool::Backup(e)) = &mut d.tool {
                    match result {
                        Ok(Outcome::Loaded(v)) => {
                            e.index = 0;
                            e.import = Some(*v);
                            e.page = Page::Preview;
                        }
                        Ok(Outcome::Page(p)) => {
                            if matches!(p, Page::Local(_) | Page::Revert(_)) {
                                e.index = 0;
                                e.import = None;
                            }
                            e.page = p;
                        }
                        Ok(Outcome::Applied(reason)) => {
                            e.import = None;
                            e.page = Page::Done(reason.into());
                        }
                        Err(err) => d.tool_error = Some(err.to_string()),
                    }
                    d.tool_focus.focus(w, cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn backup_mode(&mut self, mode: Page, w: &mut Window, cx: &mut Context<Self>) {
        if self.tool_busy {
            return;
        }
        let Some(Tool::Backup(e)) = &mut self.tool else {
            return;
        };
        e.pass.update(cx, |f, cx| f.take(cx));
        e.repeat.update(cx, |f, cx| f.take(cx));
        self.tool_error = None;
        if matches!(mode, Page::Local(_)) {
            self.backup_job(
                |dir, _| {
                    let names = Rollback::available(&dir)?;
                    Ok(Outcome::Page(Page::Local(names)))
                },
                w,
                cx,
            );
        } else {
            if !matches!(mode, Page::Preview) {
                e.import = None;
                e.path.update(cx, |f, cx| f.select_all(cx));
                e.path.read(cx).clone_focus().focus(w, cx);
            }
            e.page = mode;
        }
        cx.notify();
    }

    fn backup_path(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.tool_busy {
            return;
        }
        let Some(Tool::Backup(e)) = &self.tool else {
            return;
        };
        let save = matches!(e.page, Page::Export);
        let field = e.path.clone();
        let pick = (!save).then(|| {
            cx.prompt_for_paths(PathPromptOptions {
                files: true,
                directories: false,
                multiple: false,
                prompt: Some(i18n::t("打开备份").into()),
            })
        });
        let new = save.then(|| {
            let home = directories::UserDirs::new()
                .map(|d| d.document_dir().unwrap_or(d.home_dir()).to_owned())
                .unwrap_or_default();
            cx.prompt_for_new_path(&home, Some("Nexterm.nxb"))
        });
        cx.spawn_in(w, async move|ui,cx| {
            let path = if let Some(pick) = pick {
                pick.await.context(i18n::t("无法打开选择器")).and_then(|r|r).map(|v|v.and_then(|mut files| files.pop()))
            } else if let Some(new) = new {
                new.await.context(i18n::t("无法选择保存位置")).and_then(|r|r)
            } else {return};
            let _=ui.update_in(cx,|d,w,cx|{
                if d.tool_busy || !matches!(&d.tool,Some(Tool::Backup(e)) if e.path==field && matches!(e.page,Page::Export)==save) {return}
                match path {
                    Ok(Some(file)) => match file.to_str() {
                        Some(text) => {
                            field.update(cx, |f,cx|f.set(text,cx));
                            field.read(cx).clone_focus().focus(w,cx);
                            d.tool_error=None;
                        }
                        None=>d.tool_error=Some(i18n::t("请选择 UTF-8 文件路径").into()),
                    },
                    Ok(None)=>{},
                    Err(err)=>d.tool_error=Some(err.to_string()),
                }
                cx.notify();
            });
        }).detach();
    }

    fn backup_ready(&mut self, change: bool, cx: &mut Context<Self>) -> bool {
        if self.tool_busy {
            return false;
        }
        self.tool_error = if self.profiles.busy || self.profiles.load_error.is_some() {
            Some(i18n::t("请等待会话加载完成或先解决读取错误").into())
        } else if change
            && (self.profiles.modified(cx)
                || !self.profiles.editor.secret.read(cx).text().is_empty())
        {
            Some(i18n::t("请先保存或放弃会话改动，并清空登录口令").into())
        } else {
            None
        };
        cx.notify();
        self.tool_error.is_none()
    }

    fn portable(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.backup_ready(false, cx) {
            return;
        }
        let Some(Tool::Backup(e)) = &self.tool else {
            return;
        };
        let path = PathBuf::from(e.path.read(cx).text());
        if !path.is_absolute() || path.file_name().is_none() {
            self.tool_error = Some(i18n::t("请选择完整的文件路径").into());
            return;
        }
        let save = matches!(e.page, Page::Export);
        let pass = e.pass.update(cx, |f, cx| f.take(cx));
        let repeat = e.repeat.update(cx, |f, cx| f.take(cx));
        self.backup_job(
            move |_, book| {
                if save {
                    ensure!(pass == repeat, i18n::t("两次备份口令不一致"));
                    backup::export(&book, &path, &pass)?;
                    Ok(Outcome::Page(Page::Done(i18n::fmt!(
                        "加密备份已保存到 {}",
                        "Encrypted backup saved to {}",
                        path.display()
                    ))))
                } else {
                    Ok(Outcome::Loaded(Box::new(backup::open(
                        &book, &path, &pass,
                    )?)))
                }
            },
            w,
            cx,
        );
    }

    fn review_backup(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.backup_ready(true, cx) {
            return;
        }
        let Some(Tool::Backup(e)) = &self.tool else {
            return;
        };
        let Some(import) = e.import.clone() else {
            return;
        };
        self.backup_job(
            move |_, _| Ok(Outcome::Page(Page::Confirm(Box::new(import.review()?)))),
            w,
            cx,
        );
    }
    fn apply_backup(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.backup_ready(true, cx) {
            return;
        }
        let Some(Tool::Backup(e)) = &mut self.tool else {
            return;
        };
        match &e.page {
            Page::Revert(old) => {
                let old = old.clone();
                self.backup_job(
                    move |dir, current| {
                        old.commit(&current, &dir)?;
                        Ok(Outcome::Applied(i18n::t(
                            "会话配置已回退。请在其他打开的窗口重新加载会话。",
                        )))
                    },
                    w,
                    cx,
                );
            }
            Page::Confirm(_) => {
                let Page::Confirm(r) = std::mem::replace(&mut e.page, Page::Preview) else {
                    return;
                };
                self.backup_job(move|dir,_|{
                    r.commit(&dir)?;
                    Ok(Outcome::Applied(i18n::t("已导入。请逐项检查跳板、代理和认证方式，保存后再连接。其他窗口需重新加载。")))
                },w,cx);
            }
            _ => {}
        }
    }
}
