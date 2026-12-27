use super::*;
fn muted(text: impl Into<SharedString>) -> Div {
    div()
        .text_color(rgb(SUBTLE))
        .flex_shrink_0()
        .child(text.into())
}
fn warning(text: impl Into<SharedString>) -> Div {
    div()
        .text_color(rgb(AMBER))
        .flex_shrink_0()
        .child(text.into())
}
impl Workspace {
    fn release_actions(
        &self,
        state: &Hub,
        e: &Editor,
        release: &Release,
        cx: &Context<Self>,
    ) -> Div {
        let head = col()
            .gap_2()
            .flex_shrink_0()
            .child(format!(
                "{}   ·   {:.1} MiB",
                release.filename(),
                release.size() as f64 / 1048576.
            ))
            .child(muted(format!("SHA-256   {}", release.sha256())))
            .child(warning(if cfg!(windows) {
                "Windows 安装包未签名。请核对发布来源和摘要。"
            } else {
                "macOS 应用为临时签名，未公证。请核对发布来源和摘要。"
            }));
        if let Some((stop, n)) = &state.active {
            let stop = stop.clone();
            return head.child(
                row()
                    .gap_2()
                    .child(format!("正在下载并校验   {}%", n * 100 / release.size()))
                    .child(
                        Button::new("stop-update", "取消下载")
                            .on_click(cx.listener(move |_, _, _, _| stop.cancel())),
                    ),
            );
        }
        let receipt = state.package.as_ref().map(|p| {
            let path = p.path().to_owned();
            col()
                .gap_2()
                .flex_shrink_0()
                .child(
                    div()
                        .text_color(rgb(SUCCESS))
                        .child(format!("已通过校验    {}", path.display())),
                )
                .child(
                    row()
                        .gap_2()
                        .flex_wrap()
                        .child(
                            Button::new("show-package", "查看文件")
                                .on_click(cx.listener(move |_, _, _, cx| cx.reveal_path(&path))),
                        )
                        .child(
                            Button::new("review-install", "准备安装")
                                .primary(true)
                                .disabled_when(
                                    !self.can_install(cx),
                                    "请先关闭其他窗口和会话，保存或放弃表单修改并清空口令",
                                )
                                .on_click(cx.listener(|d, _, w, cx| d.installer(w, cx))),
                        ),
                )
        });
        head.when_some(receipt, |s, v| s.child(v))
            .child(
                row()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(e.directory.clone()))
                    .child(
                        Button::new("pick-update-folder", "选择目录")
                            .on_click(cx.listener(|d, _, w, cx| d.choose_directory(w, cx))),
                    ),
            )
            .child(
                row()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        Button::new(
                            "download-release",
                            if state.package.is_some() {
                                "重新下载"
                            } else {
                                "下载并校验"
                            },
                        )
                        .primary(state.package.is_none())
                        .disabled_when(state.busy(), "请等待当前操作完成")
                        .on_click(cx.listener(|d, _, _, cx| {
                            if let Some(Tool::Updates(e)) = &d.tool {
                                let dir = PathBuf::from(e.directory.read(cx).text());
                                download(dir, &d.runtime, cx)
                            }
                        })),
                    )
                    .child(
                        Button::new("update-later", "推迟 7 天")
                            .disabled_when(
                                state.busy() || state.unavailable.is_some(),
                                "无法保存偏好",
                            )
                            .on_click(cx.listener(|d, _, _, cx| {
                                let mut data = cx.global::<Hub>().options.data.clone();
                                data.later = now() + 7 * 86400;
                                save(data, &d.runtime, cx);
                            })),
                    ),
            )
    }
    fn update_info(&self, state: &Hub, e: &Editor, cx: &Context<Self>) -> Div {
        let automatic = state.options.data.automatic;
        let mut content=col().gap_3().flex_shrink_0()
            .child(format!("Nexterm {}    ·    GitHub Releases",env!("CARGO_PKG_VERSION")))
            .child(row().gap_2().flex_wrap()
                .child(Button::new("check-update","手动检查").primary(true)
                    .disabled_when(state.busy(),"更新任务进行中")
                    .on_click(cx.listener(|d,_,_,cx|check(&d.runtime,cx))))
                .child(Button::new("auto-check",if automatic{"启动时检查 ✓"} else {"启动时检查"}).selected(automatic)
                    .disabled_when(state.busy()||state.unavailable.is_some(),"暂时无法修改更新偏好")
                    .on_click(cx.listener(|d,_,_,cx|{
                        let mut data=cx.global::<Hub>().options.data.clone();
                        data.automatic = !data.automatic;
                        save(data,&d.runtime,cx);
                    })))
                .child(Button::new("release-site","发布页面").on_click(cx.listener(|_,_,_,cx|{
                    let page=cx.global::<Hub>().latest.as_ref().map_or(updates::RELEASES,Release::page);
                    cx.open_url(page);
                }))))
            .child(muted("启动时检查默认关闭。启用后每天最多自动检查一次，仅查询官方正式版。下载、安装都需要你确认。"))
            .when(state.deferred,|s|s.child(muted("已推迟自动提醒，仍可手动检查。")))
            .when(crate::launch::safe_mode(),|s|s.child(warning("本次安全启动已跳过自动检查。")))
            .when_some(state.unavailable.as_ref(),|s,msg|s.child(form::error(msg.clone())))
            .when_some(state.error.as_ref(),|s,msg|s.child(form::error(msg.clone())));
        if state.checking {
            return content.child("正在连接 GitHub…");
        }
        if !state.checked {
            return content;
        }
        let Some(release) = &state.latest else {
            return content.child("暂未找到已发布的正式版本");
        };
        content = content.child(div().font_weight(FontWeight::SEMIBOLD).child(
            if release.newer() {
                format!("有新版本   v{}", release.version())
            } else {
                format!("无需更新   ·   最新正式版 v{}", release.version())
            },
        ));
        if release.newer() {
            content = content.child(self.release_actions(state, e, release, cx))
        }
        content
            .child(muted("版本说明"))
            .child(release.notes().to_owned())
    }

    pub(in crate::workspace::tools) fn updates_view(
        &self,
        e: &Editor,
        _: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let state = cx.global::<Hub>();
        let panel =
            decision::panel("update-title", 690., "refresh", ACCENT, "检查更新").h(px(556.));
        if let Some(package) = e
            .review
            .as_ref()
            .filter(|p| state.package.as_ref().is_some_and(|v| Arc::ptr_eq(v, p)))
        {
            return panel.child(decision::body("install-body").flex_1()
                .child(package.path().display().to_string())
                .child(warning("打开前会再次检查 SHA-256 并保留当前会话配置副本。系统安装程序可能要求退出应用。"))
                .child("请保留可用的旧版安装包或便携包。若升级失败，请先启动旧版，必要时在“备份与恢复”中回退会话配置。")
                .child(muted("此操作只打开系统安装程序或磁盘映像，安装结果以系统反馈为准。")))
                .child(row().gap_2().justify_end()
                    .child(Button::new("install-back","返回").on_click(cx.listener(|d,_,_,cx|{
                        if !d.tool_busy && let Some(Tool::Updates(e))=&mut d.tool{
                            e.review=None;cx.notify();
                        }
                    })))
                    .child(Button::new("install-now","核验并打开安装包").primary(true)
                        .disabled_when(!self.can_install(cx),"请先关闭其他窗口和会话")
                        .on_click(cx.listener(|d,_,w,cx|d.installer(w,cx)))));
        }
        panel
            .child(
                decision::body("update-body")
                    .flex_1()
                    .child(self.update_info(state, e, cx)),
            )
            .child(
                row()
                    .gap_2()
                    .justify_end()
                    .when(state.active.is_some(), |s| {
                        s.child(muted("关闭此面板后会继续下载"))
                    })
                    .child(
                        Button::new("close-update", "关闭")
                            .on_click(cx.listener(|d, _, w, cx| d.close_tool(w, cx))),
                    ),
            )
    }
}
