use super::*;
use crate::{tab::Target, workspace::layout::Group};
use nexterm_session::{
    LocalProgram, LocalShell, Trust,
    profile::{Method, Profile, ProfileId},
};
use std::path::PathBuf;

pub(in crate::workspace) struct Editor {
    available: Vec<LocalProgram>,
    program: Entity<Field>,
    cwd: Entity<Field>,
    selected: Option<usize>,
    clean: bool,
}

pub(in crate::workspace) fn target(program: &LocalProgram, id: ProfileId) -> Target {
    // This placeholder never enters the profile book or the SSH login path.
    Target {
        profile: Profile {
            id,
            name: program.label.clone(),
            group: String::new(),
            host: "localhost".into(),
            port: 22,
            user: i18n::t("本机").into(),
            auth: Method::Password,
            key_path: None,
        },
        ask_secret: false,
        trust: Trust::Pinned(String::new()),
    }
}

impl Workspace {
    pub(crate) fn local_button(&self, focused: bool, cx: &Context<Self>) -> Stateful<Div> {
        Button::icon("local-terminal", "terminal")
            .focused(focused)
            .on_click(cx.listener(|d, _, w, cx| d.open_local(w, cx)))
            .tooltip(hint(i18n::fmt!(
                "本地终端  {}",
                "Local terminal  {}",
                crate::workspace::bindings::label("local", cx)
            )))
    }

    pub(crate) fn open_local(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.blocked() || self.profiles.busy {
            return;
        }
        let available = LocalProgram::available();
        let selected = (!available.is_empty()).then_some(0);
        let program = Field::new(cx, 1, "填写可执行文件的绝对路径，不含参数", "", false);
        let cwd = Field::new(cx, 2, "默认使用当前用户的主目录", "", false);
        let focus = cwd.read(cx).clone_focus();
        self.open_tool(
            Tool::Local(Editor {
                available,
                program,
                cwd,
                selected,
                clean: true,
            }),
            Some(focus),
            w,
            cx,
        );
    }

    pub(super) fn launch_shell(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(Tool::Local(e)) = &self.tool else {
            return;
        };
        let selection = e.program.read(cx).text().trim();
        let program = if selection.is_empty() {
            let Some(p) = e.selected.and_then(|i| e.available.get(i)) else {
                self.tool_error = Some(i18n::t("请选择本地程序").into());
                cx.notify();
                return;
            };
            p.clone()
        } else {
            let path = PathBuf::from(selection);
            if !path.is_absolute() || !path.is_file() {
                self.tool_error = Some(i18n::t("请选择本机可访问的程序绝对路径").into());
                cx.notify();
                return;
            }
            LocalProgram::custom(path)
        };
        let cwd = e.cwd.read(cx).text().trim();
        let directory = (!cwd.is_empty()).then(|| PathBuf::from(cwd));
        if directory
            .as_ref()
            .is_some_and(|p| !p.is_absolute() || !p.is_dir())
        {
            self.tool_error = Some(i18n::t("启动目录无效，请填写本机完整目录路径").into());
            cx.notify();
            return;
        }
        let target = target(&program, ProfileId::new_v4());
        let shell = LocalShell {
            program,
            directory,
            clean_start: e.clean,
        };
        self.close_tool(w, cx);
        let tab = self.create_pane(target, w, cx);
        let id = tab.update(cx, |t, _| {
            t.local = Some(shell);
            t.files.hidden = true;
            t.id
        });
        self.groups.push(Group::new(id));
        self.select_tab(id, w, cx);
        tab.update(cx, |t, cx| t.start_login(Default::default(), false, w, cx));
    }

    pub(super) fn local_view(&self, e: &Editor, w: &Window, cx: &Context<Self>) -> Div {
        let custom = !e.program.read(cx).text().trim().is_empty();
        let body = self
            .tool_scroll
            .body("local-options")
            .gap(px(12.))
            .px(px(2.))
            .py(px(4.))
            .child(
                div()
                    .text_color(rgb(SUBTLE))
                    .child(i18n::t("在本机运行所选程序。此窗格不提供 SFTP。")),
            )
            .children(e.available.iter().enumerate().map(|(i, program)| {
                row()
                    .id(("shell", i))
                    .gap(px(8.))
                    .flex_shrink_0()
                    .p(px(9.))
                    .rounded(px(5.))
                    .cursor_pointer()
                    .when_else(
                        e.selected == Some(i) && !custom,
                        |s| s.bg(rgb(SELECTED)).child(icon("check", ACCENT, 16.)),
                        |s| {
                            s.bg(rgb(RAISED))
                                .hover(|s| s.bg(rgb(HOVER)))
                                .child(icon("terminal", MUTED, 16.))
                        },
                    )
                    .child(div().flex_shrink_0().child(program.label.clone()))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(metrics::META))
                            .text_color(rgb(SUBTLE))
                            .child(program.path.display().to_string()),
                    )
                    .tooltip(hint(program.path.display().to_string()))
                    .on_click(cx.listener(move |ui, _, _, cx| {
                        if let Some(Tool::Local(e)) = &mut ui.tool {
                            e.selected = Some(i);
                            e.program.update(cx, |f, cx| f.set("", cx));
                            cx.notify();
                        }
                    }))
            }))
            .child(
                form::labeled(
                    i18n::t("自定义程序 · 填写后优先使用"),
                    &e.program,
                    false,
                    w,
                    cx,
                )
                .flex_shrink_0(),
            )
            .child(form::labeled(i18n::t("工作目录"), &e.cwd, false, w, cx).flex_shrink_0())
            .child(
                row()
                    .gap(px(8.))
                    .flex_shrink_0()
                    .child(
                        Button::action("clean-start", i18n::t("跳过 Shell 启动脚本"))
                            .compact()
                            .selected(e.clean)
                            .on_click(cx.listener(|ui, _, _, cx| {
                                if let Some(Tool::Local(e)) = &mut ui.tool {
                                    e.clean = !e.clean;
                                    cx.notify();
                                }
                            })),
                    )
                    .child(
                        div()
                            .text_size(px(metrics::META))
                            .text_color(rgb(SUBTLE))
                            .child(i18n::t("适用于 PowerShell、CMD、zsh 和 Bash")),
                    ),
            );
        decision::panel("local-title", 566., "terminal", ACCENT, i18n::t("本地终端"))
            .child(body)
            .child(
                decision::actions()
                    .child(
                        Button::action("cancel-local", i18n::t("取消"))
                            .on_click(cx.listener(|ui, _, w, cx| ui.close_tool(w, cx))),
                    )
                    .child(
                        Button::action("open-local", i18n::t("启动"))
                            .primary(true)
                            .on_click(cx.listener(|ui, _, w, cx| ui.launch_shell(w, cx))),
                    ),
            )
    }
}
