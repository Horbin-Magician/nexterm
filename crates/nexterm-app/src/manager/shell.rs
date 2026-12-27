use super::*;
use nexterm_session::{
    Mode,
    shell::{Installation, Shell, Signal, change_directory},
};

#[derive(Clone)]
pub(crate) struct Link {
    pub(super) kind: Kind,
    mode: Mode,
}
#[derive(Clone)]
pub(super) enum Kind {
    Start(Installation),
    Stop(Installation),
    Directory(String),
}
impl Link {
    pub(super) fn preview(&self) -> String {
        match &self.kind {
            Kind::Start(h) => h.command(),
            Kind::Stop(h) => h.remove().into(),
            Kind::Directory(command) => command.clone(),
        }
    }
}

impl Tab {
    pub(crate) fn signal(&mut self, signal: Signal, cx: &mut Context<Self>) {
        if self.phase != Phase::Live
            || self.local.is_some()
            || self.integration.as_ref() != Some(&signal.source)
            || self
                .signal
                .as_ref()
                .is_some_and(|s| s.sequence >= signal.sequence)
        {
            return;
        }
        let previous = self.signal.as_ref().and_then(|s| s.directory.as_ref());
        if let Some(path) = &signal.directory
            && previous != Some(path)
        {
            self.list_directory(path.clone());
            if let Some(p) = self.manager.clone() {
                let path = path.clone();
                let epoch = self.generation;
                let source = signal.source.clone();
                cx.defer(move |cx| {
                    p.update(cx, |m, cx| {
                        if m.epoch == epoch
                            && m.tab.upgrade().is_some_and(|t| {
                                let t = t.read(cx);
                                t.generation == epoch
                                    && t.integration.as_ref() == Some(&source)
                                    && t.signal.as_ref().and_then(|s| s.directory.as_ref())
                                        == Some(&path)
                            })
                        {
                            m.follow = Some(path);
                            m.follow_if_ready(cx);
                        }
                    });
                });
            }
        }
        if let Some(done) = &signal.last
            && self
                .signal
                .as_ref()
                .and_then(|s| s.last.as_ref())
                .is_none_or(|d| d.number != done.number)
        {
            crate::workspace::notifications::post(
                self.id,
                self.generation,
                crate::workspace::notifications::Notice::Command(done.elapsed),
                cx,
            );
        }
        self.signal = Some(signal);
        cx.notify();
    }
}

impl Manager {
    pub(super) fn follow_if_ready(&mut self, cx: &mut Context<Self>) {
        if self.ready()
            && self.dialog.is_none()
            && self.draft.is_none()
            && !self.report_open
            && let Some(path) = self.follow.take()
        {
            let dir = Location::Remote(path);
            if self.sides[1].location() != Some(dir.clone()) {
                self.start(Request::List(dir), cx);
            }
        }
    }
    pub(super) fn shell_dialog(
        &mut self,
        choice: Option<Shell>,
        cd: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.tab.upgrade() else {
            return;
        };
        let t = tab.read(cx);
        let Some(mode) = t
            .frame
            .as_ref()
            .map(|f| f.mode)
            .filter(|m| !m.alternate && t.phase == Phase::Live && t.generation == self.epoch)
        else {
            self.fail(i18n::t("请连接并切回普通 Shell 提示符"), cx);
            return;
        };
        let kind = if cd {
            let path = self
                .one()
                .filter(|i| self.side == 1 && i.kind == EntryKind::Folder)
                .map(|i| i.path)
                .or_else(|| self.sides[1].location());
            let Some(Location::Remote(path)) = path else {
                return;
            };
            match change_directory(&path) {
                Ok(command) => Kind::Directory(command),
                Err(e) => {
                    self.fail(e.to_string(), cx);
                    return;
                }
            }
        } else if let Some(h) = &t.integration {
            Kind::Stop(h.clone())
        } else {
            Kind::Start(Installation::new(choice.unwrap_or(Shell::Bash)))
        };
        self.ask(Command::Link(Link { kind, mode }), w, cx);
    }
    pub(super) fn send_shell(&mut self, link: Link, cx: &mut Context<Self>) -> Result<()> {
        let tab = self.tab.upgrade().context(i18n::t("窗格已关闭"))?;
        let epoch = self.epoch;
        let reply = tab.update(cx, |t, cx| {
            ensure!(
                t.phase == Phase::Live
                    && !t.blocked()
                    && t.generation == epoch
                    && t.frame
                        .as_ref()
                        .is_some_and(|f| f.mode.same_paste_mode(link.mode)),
                i18n::t("终端已变化，请重新确认")
            );
            let session = t.session.as_ref().context(i18n::t("连接已关闭"))?;
            let answer = match link.kind {
                Kind::Start(h) => {
                    let rx = session.integrate(&h, link.mode, true)?;
                    t.integration = Some(h);
                    t.signal = None;
                    rx
                }
                Kind::Stop(h) => {
                    ensure!(t.integration.as_ref() == Some(&h), i18n::t("联动已变化"));
                    let rx = session.integrate(&h, link.mode, false)?;
                    t.integration = None;
                    t.signal = None;
                    rx
                }
                Kind::Directory(command) => {
                    session.submit(zeroize::Zeroizing::new(command), link.mode, true)?
                }
            };
            cx.notify();
            Ok::<_, anyhow::Error>(answer)
        })?;
        self.follow = None;
        self.status = Some(i18n::t("正在提交到当前终端…").into());
        cx.spawn(async move |weak, cx| {
            let result = reply
                .await
                .context(i18n::t("连接已关闭，请核对终端状态"))
                .and_then(|v| v);
            let _ = weak.update(cx, |m, cx| {
                if m.epoch != epoch {
                    return;
                }
                match result {
                    Ok(()) => {
                        m.status = Some(i18n::t("已提交到终端。请在终端核对执行结果。").into())
                    }
                    Err(err) => m.error = Some(err.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        Ok(())
    }
    pub(super) fn shell_view(&self, link: &Link, cx: &mut Context<Self>) -> Div {
        let mut body = col()
            .flex_1()
            .min_h_0()
            .gap_2()
            .child(div().text_color(rgb(AMBER)).child(i18n::t(
                "仅在对应 Shell 的空白命令提示符下确认。以下命令将发到当前窗格并执行。",
            )));
        match &link.kind {
            Kind::Start(h) => {
                body=body.child(row().gap_2().children([Shell::Bash,Shell::Zsh].into_iter().map(|kind|
                    Button::new(if kind==Shell::Bash{"shell-bash"}else{"shell-zsh"},kind.label()).selected(h.shell==kind)
                    .on_click(cx.listener(move|m,_,w,cx|m.shell_dialog(Some(kind),false,w,cx)))
                ))).child(div().child(i18n::t("只修改当前 Shell 的提示符钩子，跟随远端工作目录，并记录命令耗时与退出码。请勿对不受信任的主机启用。")));
            }
            Kind::Stop(_) => {
                body = body.child(div().child(i18n::t("停止接收当前 Shell 事件，移除钩子。")))
            }
            Kind::Directory(_) => {
                body = body.child(div().child(i18n::t("在 Bash 或 zsh 中切换到所选目录。")))
            }
        }
        body.child(
            div()
                .id("shell-preview")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .bg(rgb(BG))
                .rounded_md()
                .p_3()
                .font_family(MONO)
                .text_color(rgb(ACCENT))
                .child(link.preview()),
        )
    }
}
