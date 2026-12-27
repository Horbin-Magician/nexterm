use super::*;
use tunnel::{Destination, Kind, Spec, Stage};

pub(super) struct Form {
    mode: u8,
    name: Entity<Field>,
    address: Entity<Field>,
    port: Entity<Field>,
    host: Entity<Field>,
    destination: Entity<Field>,
    restore: bool,
}
impl Form {
    pub(super) fn new(cx: &mut App) -> Self {
        Self {
            mode: 0,
            name: field(cx, 1, i18n::t("隧道名称"), ""),
            address: field(cx, 2, i18n::t("监听 IP"), "127.0.0.1"),
            port: field(cx, 3, i18n::t("自动分配填 0"), "0"),
            host: field(cx, 4, i18n::t("目标主机"), "127.0.0.1"),
            destination: field(cx, 5, i18n::t("目标端口"), ""),
            restore: false,
        }
    }
    fn spec(&self, cx: &App) -> Result<Spec> {
        let address = string(&self.address, cx)
            .parse()
            .context(i18n::t("请输入监听 IP 地址"))?;
        let port = string(&self.port, cx)
            .parse()
            .context(i18n::t("监听端口为 0–65535"))?;
        let kind = if self.mode == 2 {
            Kind::Dynamic
        } else {
            let d = Destination {
                host: string(&self.host, cx),
                port: string(&self.destination, cx)
                    .parse()
                    .context(i18n::t("请输入 1–65535 的目标端口"))?,
            };
            if self.mode == 0 {
                Kind::Local(d)
            } else {
                Kind::Remote(d)
            }
        };
        let result = Spec {
            name: string(&self.name, cx),
            listen: std::net::SocketAddr::new(address, port),
            kind,
            restore: self.restore,
        };
        result.validate()?;
        Ok(result)
    }
}
pub(super) struct Request {
    host: Host,
    plan: Plan,
    trust: Trust,
    spec: Spec,
}
fn route(s: &Spec) -> String {
    format!(
        "{}    {}   →   {}",
        s.kind.label(),
        s.listen,
        s.kind.destination()
    )
}
fn traffic(n: u64) -> String {
    if n < 1024 {
        format!("{n} B")
    } else if n < 1024 * 1024 {
        format!("{:.1} KiB", n as f64 / 1024.)
    } else {
        format!("{:.2} MiB", n as f64 / 1048576.)
    }
}

impl Workspace {
    fn prepare_tunnel(&self, cx: &App) -> Result<Request> {
        let e = self.ops_editor().context(i18n::t("窗口已关闭"))?;
        let host = self
            .ops_current(e, cx)
            .context(i18n::t("请先选择在线 SSH 会话"))?;
        let t = self
            .tab(host.id, cx)
            .context(i18n::t("连接已关闭"))?
            .read(cx);
        let plan = t.plan.clone().map_err(anyhow::Error::msg)?;
        let spec = e.tunnel.spec(cx)?;
        ensure!(
            self.ops.forwards.len() < 32,
            i18n::t("本窗口最多保留 32 个隧道，请先移除已停止项")
        );
        ensure!(
            !self
                .ops
                .forwards
                .iter()
                .any(|f| f.control.live() && f.spec.name == spec.name),
            i18n::t("已有同名隧道")
        );
        Ok(Request {
            host,
            spec,
            plan,
            trust: t.target.trust.clone(),
        })
    }
    fn review_tunnel(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        match self.prepare_tunnel(cx) {
            Ok(request) => {
                if let Some(e) = self.ops_mut() {
                    e.step = Step::ReviewTunnel(Box::new(request), false);
                }
                self.tool_focus.focus(w, cx);
                self.tool_error = None;
                cx.notify();
            }
            Err(err) => self.ops_error(err, cx),
        }
    }
    fn launch_tunnel(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if lock::active(cx) {
            return;
        }
        let Some(e) = self.ops_mut() else {
            return;
        };
        let token = e.token;
        let Step::ReviewTunnel(req, expanded) = std::mem::replace(&mut e.step, Step::Home) else {
            return;
        };
        let approved = match (req.spec.exposed(), expanded) {
            (true, false) => {
                e.step = Step::ReviewTunnel(req, true);
                cx.notify();
                return;
            }
            (true, true) => Some(req.spec.listen),
            _ => None,
        };
        if !self
            .ops_host(req.host.id, cx)
            .is_some_and(|now| req.host.same(&now))
        {
            return self.ops_error(i18n::t("连接已变更，请重新核对"), cx);
        }
        let key = ProfileId::new_v4();
        let nodes = req
            .plan
            .hops
            .iter()
            .map(|h| endpoint::full(&h.profile))
            .collect();
        let owner = req.plan.describe();
        let (control, mut prompts) =
            match req.spec.start(&self.runtime, req.plan, req.trust, approved) {
                Ok(c) => c,
                Err(err) => return self.ops_error(err, cx),
            };
        self.tool_error = None;
        let mut changes = control.status.clone();
        self.ops.forwards.insert(
            0,
            Forward {
                key,
                owner,
                nodes,
                spec: req.spec,
                control,
            },
        );
        cx.spawn_in(w, async move |ui, cx| {
            while let Some(request) = prompts.recv().await {
                if ui
                    .update_in(cx, |d, w, cx| {
                        if lock::active(cx) {
                            return false;
                        }
                        let Some(e) = d.ops_mut().filter(|e| {
                            e.token == token
                                && e.view == View::Forwards
                                && matches!(e.step, Step::Home)
                        }) else {
                            return false;
                        };
                        let round = Round::new(request, cx);
                        round.focus(w, cx);
                        e.step = Step::Challenge(key, round);
                        cx.notify();
                        true
                    })
                    .ok()
                    != Some(true)
                {
                    break;
                }
            }
        })
        .detach();
        cx.spawn_in(w, async move |ui, cx| {
            loop {
                let done = changes.borrow_and_update().stage.ended();
                if ui
                    .update_in(cx, |d, w, cx| {
                        if done
                            && let Some(e) = d.ops_mut()
                            && let Step::Challenge(k, r) = &e.step
                            && *k == key
                        {
                            r.clear(cx);
                            e.step = Step::Home;
                        }
                        d.finish_when_idle(w, cx);
                        cx.notify();
                    })
                    .is_err()
                    || done
                    || changes.changed().await.is_err()
                {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }
    fn answer_tunnel(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if lock::active(cx) {
            return;
        }
        let Some(e) = self.ops_mut() else {
            return;
        };
        if let Step::Challenge(_, round) = std::mem::replace(&mut e.step, Step::Home) {
            let values = round
                .fields
                .iter()
                .map(|v| v.update(cx, |f, cx| f.take(cx)))
                .collect();
            let _ = round.request.reply.send(values);
            self.tool_focus.focus(w, cx);
            cx.notify();
        }
    }
    pub(super) fn forwards_view(&self, e: &Editor, cx: &Context<Self>) -> Div {
        let body = col().gap_2().flex_1().min_h_0();
        match &e.step{
            Step::Challenge(_,round)=>{
                let r=&round.request;
                body.child(muted(i18n::t("独立隧道需要单独认证。离开面板将取消本次认证。")))
                    .child(div().child(endpoint::address(&r.user,&r.host,r.port)))
                    .child(self.tool_scroll.body("tunnel-challenge").flex_1()
                        .child(muted(r.name.clone())).child(muted(r.instructions.clone()))
                        .children(round.fields.iter().zip(&r.prompts).map(|(f,p)|col().gap_1().child(muted(p.text.clone())).child(f.clone()))))
                    .child(row().child(btn("forward-login",i18n::t("提交认证")).primary(true).on_click(cx.listener(|d,_,w,cx|d.answer_tunnel(w,cx)))))
            }
            Step::DraftTunnel=>{
                let f=&e.tunnel;
                body.child(self.host_picker(e,cx))
                    .child(self.tool_scroll.body("new-tunnel").flex_1()
                        .child(row().gap_2().flex_wrap().children([("kind-local",i18n::t("本地 -L")),("kind-remote",i18n::t("远程 -R")),("kind-dynamic",i18n::t("动态 -D"))].into_iter().enumerate().map(|(mode,(id,label))|{
                            btn(id,label).selected(f.mode==mode as u8).on_click(cx.listener(move|d,_,_,cx|{
                                if let Some(e)=d.ops_mut(){e.tunnel.mode=mode as u8;cx.notify();}
                            }))
                        })))
                        .child(f.name.clone())
                        .child(muted(if f.mode==1{i18n::t("远程监听 IP 和端口，0 为自动分配")}else{i18n::t("本机监听 IP 和端口，0 为自动分配")}))
                        .child(row().gap_2().child(div().flex_1().child(f.address.clone())).child(div().w(px(120.)).child(f.port.clone())))
                        .when_else(f.mode!=2,|s|s.child(muted(if f.mode==1{i18n::t("从本机连接至")}else{i18n::t("从远端连接至")}))
                            .child(row().gap_2().child(div().flex_1().child(f.host.clone())).child(div().w(px(120.)).child(f.destination.clone()))),
                            |s|s.child(risk(i18n::t("仅支持 SOCKS5 CONNECT。监听端无需密码。"))))
                        .child(row().child(btn("forward-restore",i18n::t("断线自动恢复")).selected(f.restore)
                            .glyph(if f.restore{"check"}else{"plus"}).on_click(cx.listener(|d,_,_,cx|{
                                if let Some(e)=d.ops_mut(){e.tunnel.restore = !e.tunnel.restore;cx.notify();}
                            }))))
                        .child(muted(i18n::t("按连接策略有限次重试，默认 3 次。需要重新输入凭据或主机验证失败时停止。"))))
                    .child(row().child(btn("preview-forward",i18n::t("预览隧道")).primary(true).on_click(cx.listener(|d,_,w,cx|d.review_tunnel(w,cx)))))
            }
            Step::ReviewTunnel(request,expanded)=>{
                let action=if *expanded{btn("expand-forward",i18n::t("确认扩大监听范围")).danger()}
                    else{btn("start-forward",if request.spec.exposed(){i18n::t("核对监听范围")}else{i18n::t("建立隧道")}).primary(true)};
                body.child(self.tool_scroll.body("confirm-tunnel").flex_1()
                    .child(host_row(&request.host)).child(muted(request.plan.describe()))
                    .child(block().child(request.spec.name.clone()).child(route(&request.spec))
                        .child(muted(if request.spec.restore{i18n::t("允许有限次自动恢复")}else{i18n::t("断开不恢复")})))
                    .child(muted(i18n::t("将另建 SSH 连接并再次验证各跳。关闭终端后，隧道会保持运行，直至手动停止或关闭窗口。")))
                    .when(matches!(request.spec.kind,Kind::Remote(_)),|s|s.child(risk(i18n::t("远程监听取决于 SSH 服务端配置，请核对实际监听范围。"))))
                    .when(*expanded,|s|s.child(risk(i18n::fmt!("{} 不是回环地址。其他设备可能无需认证即可使用这个转发，请确认监听范围及网络访问限制。", "{} is not a loopback address. Other devices may use this forward without authentication. Verify the scope and network access rules.",request.spec.listen)))))
                    .child(row().child(action.on_click(cx.listener(|d,_,w,cx|d.launch_tunnel(w,cx)))))
            }
            _=>{
                body.child(row().gap_2().child(muted(i18n::t("独立连接 · 当前窗口")).flex_1())
                    .child(btn("new-forward",i18n::t("新建隧道")).glyph("plus").primary(true)
                        .disabled_when(self.ops_current(e,cx).is_none(),i18n::t("请先选择在线 SSH 连接"))
                        .on_click(cx.listener(|d,_,w,cx|{
                            if let Some(e)=d.ops_mut(){
                                e.tunnel=Form::new(cx);
                                e.step=Step::DraftTunnel;
                                e.tunnel.name.read(cx).clone_focus().focus(w,cx);
                                d.tool_error=None;cx.notify();
                            }
                        }))))
                    .child(self.host_picker(e,cx))
                    .child(self.tool_scroll.body("forwards").flex_1()
                        .when(self.ops.forwards.is_empty(),|s|s.child(block()
                            .child(i18n::t("尚未建立隧道"))
                            .child(muted(i18n::t("选择在线主机，新建本地转发、远程转发或 SOCKS5 动态转发。默认仅在回环地址监听。")))))
                        .children(self.ops.forwards.iter().enumerate().map(|(i,f)|self.forward_row(i,f,cx))))
            }
        }
    }
    fn forward_row(&self, i: usize, f: &Forward, cx: &Context<Self>) -> Stateful<Div> {
        let status = f.control.status.borrow().clone();
        let traffic_now = f.control.traffic();
        let (state, color) = match status.stage {
            Stage::Connecting => (i18n::t("正在验证").into(), INFO),
            Stage::Listening(a) => (i18n::fmt!("监听 {a}", "Listening on {a}"), SUCCESS),
            Stage::Backoff(n) => (i18n::fmt!("{n} 秒后重试", "Retry in {n} s"), AMBER),
            Stage::Stopped => (i18n::t("已停止").into(), MUTED),
            Stage::Failed => (i18n::t("连接失败").into(), RED),
        };
        let key = f.key;
        let ended = status.stage.ended();
        let nodes = f
            .nodes
            .iter()
            .enumerate()
            .map(|(j, v)| format!("{} {v}", if j < status.verified { "✓" } else { "·" }))
            .collect::<Vec<_>>()
            .join("  →  ");
        block()
            .id(("forward", i))
            .child(
                row()
                    .gap_2()
                    .flex_wrap()
                    .child(div().flex_1().child(f.spec.name.clone()))
                    .child(div().text_color(rgb(color)).child(state))
                    .child(
                        btn(
                            "stop-forward",
                            if ended {
                                i18n::t("移除")
                            } else {
                                i18n::t("停止")
                            },
                        )
                        .danger()
                        .on_click(cx.listener(move |d, _, _, cx| {
                            if let Some(f) = d.ops.forwards.iter().find(|f| f.key == key) {
                                if ended {
                                    d.ops.forwards.retain(|f| f.key != key);
                                } else {
                                    f.control.stop();
                                }
                                cx.notify();
                            }
                        })),
                    ),
            )
            .child(muted(route(&f.spec)))
            .child(muted(f.owner.clone()))
            .child(muted(nodes))
            .child(muted(i18n::fmt!(
                "已恢复 {} 次    活动 {}   累计 {}   失败 {}    发往 SSH {}   接收 {}",
                "Recoveries {}   Active {}   Total {}   Failed {}   Sent to SSH {}   Received {}",
                status.retries,
                traffic_now.active,
                traffic_now.accepted,
                traffic_now.failed,
                traffic(traffic_now.sent),
                traffic(traffic_now.received)
            )))
            .when_some(status.warning, |s, msg| s.child(risk(msg)))
    }
}
