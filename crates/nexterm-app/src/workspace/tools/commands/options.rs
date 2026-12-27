use super::*;
impl Workspace {
    fn save_library(&mut self, next: Library, w: &mut Window, cx: &mut Context<Self>) {
        if self.tool_busy {
            return;
        }
        let Some(dir) = self.directory.clone() else {
            self.tool_error = Some(i18n::t("配置目录不可用").into());
            cx.notify();
            return;
        };
        let Some(e) = self.editor() else { return };
        let old = e.library.clone();
        self.tool_busy = true;
        self.tool_error = None;
        let task = self.runtime.spawn_blocking(move || old.save(&dir, next));
        cx.spawn_in(w, async move |ui, cx| {
            let result = task.await.context(i18n::t("保存任务中断")).and_then(|v| v);
            let _ = ui.update_in(cx, |d, w, cx| {
                d.tool_busy = false;
                match result {
                    Ok(store) => {
                        if let Some(e) = d.palette() {
                            e.library = store;
                            e.page = Page::Search;
                            e.targets.clear();
                            e.broadcast = false;
                            e.expanded = None;
                            e.note = Some(i18n::t("已保存到本机").into());
                            e.search.update(cx, |f, cx| f.set("", cx));
                            focus(&e.search, w, cx);
                            d.refresh_suggestions(cx);
                        }
                    }
                    Err(err) => d.tool_error = Some(err.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    pub(super) fn save_snippet(&mut self, remove: bool, w: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.editor() else { return };
        let mut next = e.library.data.clone();
        if remove {
            next.snippets.retain(|s| Some(s.id) != e.id);
        } else {
            let saved = Snippet {
                id: e.id.unwrap_or_else(ProfileId::new_v4),
                name: string(&e.name, cx).trim().to_owned(),
                group: string(&e.group, cx).trim().to_owned(),
                favorite: e.favorite,
                body: string(&e.body, cx),
            };
            if let Err(err) = next.insert(saved) {
                self.tool_error = Some(err.to_string());
                cx.notify();
                return;
            }
        }
        self.save_library(next, w, cx)
    }
    pub(super) fn configure_login(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let id = if self.in_profiles() {
            Some(self.profiles.editor.id)
        } else {
            self.active(cx).map(|t| t.read(cx).target.profile.id)
        };
        let Some(profile) = id.and_then(|id| self.profiles.book.get(id)).cloned() else {
            self.tool_error = Some(i18n::t("请先选择一个已保存的 SSH 会话").into());
            return;
        };
        let Some(e) = self.palette() else { return };
        let launch = e.library.data.launch(&profile);
        let cwd = field(
            cx,
            1,
            i18n::t("可选的远程绝对路径"),
            launch.map_or("", |v| &v.cwd),
        );
        let environment = Field::multiline(cx, 2, launch.map_or("", |v| &v.environment));
        let command = Field::multiline(cx, 3, launch.map_or("", |v| &v.command));
        focus(&cwd, w, cx);
        e.startup = Some(Startup {
            profile,
            cwd,
            command,
            environment,
            review: None,
        });
        e.page = Page::Startup;
    }
    pub(super) fn update_startup(&mut self, remove: bool, w: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.palette() else { return };
        let Some(d) = e.startup.as_mut() else { return };
        let mut next = e.library.data.clone();
        if remove {
            next.startup.remove(&d.profile.id);
        } else if e.page == Page::Enable {
            let Some(review) = d.review.take() else {
                return;
            };
            next.startup.insert(d.profile.id, review);
        } else {
            let launch = Launch {
                profile: d.profile.clone(),
                cwd: string(&d.cwd, cx),
                environment: string(&d.environment, cx),
                command: string(&d.command, cx),
            };
            match launch.render() {
                Ok(_) => {
                    d.review = Some(launch);
                    e.page = Page::Enable;
                    self.tool_error = None;
                    self.tool_focus.focus(w, cx);
                }
                Err(err) => self.tool_error = Some(err.to_string()),
            }
            cx.notify();
            return;
        }
        self.save_library(next, w, cx)
    }
    pub(super) fn command_owner(&self, cx: &App) -> Option<Entity<Tab>> {
        let target = self.editor()?.original.as_ref()?;
        self.tab(target.id, cx)
            .filter(|t| t.read(cx).generation == target.generation)
            .cloned()
    }
    pub(super) fn log_options(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.command_owner(cx) else {
            return;
        };
        let recording = tab
            .read(cx)
            .output_log
            .as_ref()
            .is_some_and(|log| log.active());
        let folder = tab
            .read(cx)
            .output_log
            .as_ref()
            .and_then(|log| {
                log.status
                    .borrow()
                    .path
                    .as_ref()?
                    .parent()?
                    .parent()
                    .map(|p| p.to_path_buf())
            })
            .or_else(|| {
                directories::UserDirs::new()
                    .map(|u| u.document_dir().unwrap_or(u.home_dir()).to_owned())
            })
            .unwrap_or_default();
        let Some(e) = self.palette() else { return };
        let dir = field(
            cx,
            1,
            i18n::t("已有的本地目录"),
            &folder.display().to_string(),
        );
        if !recording {
            focus(&dir, w, cx);
        }
        e.log = Some(LogForm {
            dir,
            mib: field(cx, 2, "MiB", "8"),
            days: field(cx, 3, i18n::t("天数"), "7"),
            time: true,
        });
        e.page = Page::Log;
        if recording {
            self.tool_focus.focus(w, cx);
        }
    }
    pub(super) fn start_log(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let result = (|| {
            let settings = self
                .editor()
                .and_then(|e| e.log.as_ref())
                .context(i18n::t("请重新打开日志设置"))?;
            let options = nexterm_session::recording::Options {
                directory: string(&settings.dir, cx).into(),
                timestamp: settings.time,
                mib: string(&settings.mib, cx)
                    .parse()
                    .context(i18n::t("请输入有效的单卷大小"))?,
                days: string(&settings.days, cx)
                    .parse()
                    .context(i18n::t("请输入有效的保留天数"))?,
            };
            let tab = self.command_owner(cx).context(i18n::t("连接已更换"))?;
            let t = tab.read(cx);
            ensure!(
                t.phase == Phase::Live
                    && !t.blocked()
                    && t.output_log.as_ref().is_none_or(|l| !l.active()),
                i18n::t("终端已关闭或正在记录")
            );
            let log = t
                .session
                .as_ref()
                .context(i18n::t("终端已关闭"))?
                .record(&self.runtime, options)?;
            let mut updates = log.status.clone();
            tab.update(cx, |t, cx| {
                t.output_log = Some(log);
                cx.notify();
            });
            let tab = tab.downgrade();
            cx.spawn(async move |d, cx| {
                while updates.changed().await.is_ok() {
                    let closed = updates.borrow().closed;
                    let _ = d.update(cx, |d, cx| {
                        if d.editor().is_some_and(|e| e.page == Page::Log) {
                            cx.notify();
                        }
                    });
                    if closed {
                        let _ = tab.update(cx, |_, cx| cx.notify());
                        break;
                    }
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(350))
                        .await;
                }
            })
            .detach();
            Ok::<_, anyhow::Error>(())
        })();
        if result.is_ok() {
            // The start button and the directory field both leave the tree.
            self.tool_focus.focus(w, cx);
        }
        self.tool_error = result.err().map(|e| e.to_string());
        cx.notify();
    }
    pub(super) fn log_action(&mut self, op: &'static str, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.command_owner(cx) {
            tab.update(cx, |t, cx| {
                if let Some(log) = &t.output_log {
                    match op {
                        "pause" => log.pause(!log.paused()),
                        "stop" => {
                            log.stop();
                            self.tool_focus.focus(w, cx);
                        }
                        "show" => {
                            if let Some(path) = log.status.borrow().path.as_ref() {
                                cx.reveal_path(path);
                            }
                        }
                        _ => {}
                    }
                }
                cx.notify();
            });
            cx.notify();
        }
    }
}
