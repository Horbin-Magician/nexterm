use super::*;
use anyhow::bail;
use zeroize::Zeroizing;

impl Manager {
    pub(super) fn entered(&self, i: usize, cx: &App) -> Location {
        let path = self.sides[i].address.read(cx).text();
        if i == 0 {
            Location::Local(PathBuf::from(path))
        } else {
            Location::Remote(path.to_owned())
        }
    }
    pub(crate) fn select(
        &mut self,
        i: usize,
        row: usize,
        add: bool,
        range: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.ready() {
            return;
        }
        let s = &mut self.sides[i];
        let Some(&index) = s.rows.get(row) else {
            return;
        };
        self.side = i;
        if !add {
            s.selected.clear();
        }
        if range {
            s.selected
                .extend(&s.rows[row.min(s.anchor)..=row.max(s.anchor)]);
        } else {
            if !s.selected.insert(index) {
                s.selected.remove(&index);
            }
            s.anchor = row;
        }
        self.focus.focus(w, cx);
        cx.notify();
    }
    pub(crate) fn goto(&mut self, i: usize, dir: Location, cx: &mut Context<Self>) {
        if self.ready() && i == usize::from(dir.remote()) {
            self.side = i;
            self.start(Request::List(dir), cx);
        }
    }
    pub(crate) fn scan(&mut self, cx: &mut Context<Self>) {
        let Some(destination) = self.sides[1 - self.side].location() else {
            self.fail(i18n::t("请先打开目标目录"), cx);
            return;
        };
        let selection = self.sides[self.side].selected_items();
        if selection.is_empty() {
            self.fail(i18n::t("请先选择文件或目录"), cx);
            return;
        }
        self.start(
            Request::Scan {
                selection,
                destination,
            },
            cx,
        );
    }
    pub(super) fn search(&mut self, i: usize, cx: &mut Context<Self>) {
        if let Some(root) = self.sides[i].location() {
            self.side = i;
            let query = self.sides[i].filter.read(cx).text().to_owned();
            self.start(
                if query.trim().is_empty() {
                    Request::List(root)
                } else {
                    Request::Search { root, query }
                },
                cx,
            );
        }
    }
    pub(super) fn key_name(&self) -> String {
        if self.side == 0 {
            "local".into()
        } else {
            self.peer.clone()
        }
    }
    pub(super) fn bookmark(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.sides[self.side].location() else {
            return;
        };
        let mut next = self.prefs.data.clone();
        let paths = next.paths.entry(self.key_name()).or_default();
        let path = path.display();
        if let Some(i) = paths.iter().position(|s| s == &path) {
            paths.remove(i);
        } else {
            paths.push(path);
        }
        if let Err(e) = self.persist(next) {
            self.fail(e.to_string(), cx);
        }
        cx.notify();
    }
    fn persist(&mut self, data: Favorites) -> Result<()> {
        let dir = self.folder.as_ref().context(i18n::t("配置目录不可用"))?;
        self.prefs = self.prefs.save(dir, data)?;
        TRANSFERS.set_limit(self.prefs.data.parallel)?;
        Ok(())
    }
    pub(super) fn one(&self) -> Option<Item> {
        let side = &self.sides[self.side];
        if side.selected.len() != 1 {
            return None;
        }
        side.data
            .as_ref()?
            .items
            .get(*side.selected.first()?)
            .cloned()
    }
    pub(crate) fn ask(&mut self, command: Command, w: &mut Window, cx: &mut Context<Self>) {
        if !self.ready() {
            return;
        }
        let field = match &command {
            Command::Create(_) => Some((i18n::t("名称，不含路径"), String::new())),
            Command::Rename(item) => Some((i18n::t("新名称"), item.path.name().to_owned())),
            Command::Mode(item) => Some((
                i18n::t("八进制权限 000–777"),
                format!("{:03o}", item.mode.unwrap_or(0) & 0o777),
            )),
            Command::Limit => Some((i18n::t("并发数 1–16"), TRANSFERS.counts().2.to_string())),
            Command::SaveAs => Some((
                i18n::t("新的远程绝对路径"),
                self.draft
                    .as_ref()
                    .map(|d| d.document.item().path.display())
                    .unwrap_or_default(),
            )),
            _ => None,
        }
        .map(|(hint, value)| Field::new(cx, 5, hint, &value, false));
        self.error = None;
        if let Some(field) = &field {
            field.update(cx, |f, cx| {
                f.select_all(cx);
                f.clone_focus().focus(w, cx);
            });
        } else {
            self.focus.focus(w, cx);
        }
        self.dialog = Some(Dialog { command, field });
        cx.notify();
    }
    fn confirm_inner(&mut self, cx: &mut Context<Self>) -> Result<Option<Request>> {
        let dialog = self.dialog.as_ref().context(i18n::t("操作已过期"))?;
        let arg = dialog
            .field
            .as_ref()
            .map(|f| f.read(cx).text().to_owned())
            .unwrap_or_default();
        let request = match &dialog.command {
            Command::Link(link) => {
                self.send_shell(link.clone(), cx)?;
                return Ok(None);
            }
            Command::Create(folder) => {
                let dir = self.sides[self.side]
                    .location()
                    .context(i18n::t("请打开目录"))?;
                Request::Create {
                    path: dir.child(&arg)?,
                    folder: *folder,
                }
            }
            Command::Mode(item) => {
                ensure!(
                    arg.len() == 3 && arg.bytes().all(|v| (b'0'..=b'7').contains(&v)),
                    i18n::t("请填写 000–777 的三位数字")
                );
                Request::Mode {
                    item: item.clone(),
                    bits: u32::from_str_radix(&arg, 8)?,
                }
            }
            Command::Rename(item) => Request::Rename {
                item: item.clone(),
                name: arg,
            },
            Command::Delete(items) => Request::Delete(items.clone()),
            Command::Copy(plan) => Request::Copy(plan.clone()),
            Command::Save | Command::SaveAs => {
                let draft = self.draft.as_ref().context(i18n::t("草稿已关闭"))?;
                ensure!(
                    !draft.input.read(cx).composing(),
                    i18n::t("请先结束输入法编辑")
                );
                let original =
                    matches!(&dialog.command, Command::Save).then(|| draft.document.clone());
                let path = original
                    .as_ref()
                    .map_or(Location::Remote(arg), |v| v.item().path.clone());
                Request::Save {
                    original,
                    path,
                    content: Zeroizing::new(draft.input.read(cx).text().to_owned()),
                }
            }
            Command::Limit => {
                let mut data = self.prefs.data.clone();
                data.parallel = arg.trim().parse().context(i18n::t("请输入 1–16"))?;
                self.persist(data)?;
                return Ok(None);
            }
            Command::Discard => {
                self.draft = None;
                self.status = None;
                self.refresh_both(cx);
                return Ok(None);
            }
            Command::Bookmarks => bail!(i18n::t("请选择收藏目录")),
        };
        Ok(Some(request))
    }
    pub(crate) fn confirm(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.ready() {
            return;
        }
        match self.confirm_inner(cx) {
            Ok(request) => {
                self.dialog = None;

                self.error = None;
                self.focus.focus(w, cx);
                if let Some(req) = request {
                    self.start(req, cx);
                }
                self.update_tab(cx);
                cx.notify();
            }
            Err(e) => self.fail(e.to_string(), cx),
        }
    }
    pub(crate) fn back(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.error = None;
        if self.dialog.take().is_some() {
            self.status = None;
        } else if self.report_open {
            self.report_open = false;
        } else if let Some(draft) = self.draft.as_ref() {
            if !self.ready() {
                return;
            }
            if draft.changed(cx) {
                self.ask(Command::Discard, w, cx);
                return;
            }
            self.draft = None;
            self.status = None;
            self.refresh_both(cx);
        } else {
            cx.emit(Close);
            return;
        }
        self.focus.focus(w, cx);
        self.follow_if_ready(cx);
        cx.notify();
    }
    pub(crate) fn key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let key = e.keystroke.key.as_str();
        let mods = e.keystroke.modifiers;
        let cmd = mods.platform || mods.control;
        let focused = |f: &Entity<Field>| f.read(cx).clone_focus().is_focused(w);
        if e.prefer_character_input || mods.alt {
            return false;
        }
        if key == "escape" {
            if !e.is_held {
                self.back(w, cx);
            }
            return true;
        }
        if !self.ready() || (Button::has_focus(w, cx) && !cmd) {
            return false;
        }
        if let Some(dialog) = &self.dialog {
            if key == "enter"
                && cmd
                && !e.is_held
                && !matches!(dialog.command, Command::Bookmarks)
                && !dialog
                    .field
                    .as_ref()
                    .is_some_and(|f| f.read(cx).composing())
            {
                self.confirm(w, cx);
                return true;
            }
            return false;
        }
        if self.report_open {
            return false;
        }
        if self.draft.is_some() {
            if cmd && key == "s" && !e.is_held {
                self.ask(
                    if mods.shift {
                        Command::SaveAs
                    } else {
                        Command::Save
                    },
                    w,
                    cx,
                );
                return true;
            }
            return false;
        }
        for i in 0..2 {
            let side = &self.sides[i];
            if focused(&side.address) || focused(&side.filter) {
                if key == "enter"
                    && !side.address.read(cx).composing()
                    && !side.filter.read(cx).composing()
                {
                    if focused(&side.address) {
                        self.goto(i, self.entered(i, cx), cx);
                    } else {
                        self.search(i, cx);
                    }
                    self.focus.focus(w, cx);
                    return true;
                }
                return false;
            }
        }
        let i = self.side;
        let side = &mut self.sides[i];
        match key {
            "up" | "down" if !side.rows.is_empty() => {
                let row = if key == "up" {
                    side.anchor.saturating_sub(1)
                } else if side.selected.is_empty() {
                    0
                } else {
                    (side.anchor + 1).min(side.rows.len() - 1)
                };
                side.scroll.scroll_to_item(row, ScrollStrategy::Top);
                self.select(i, row, cmd, mods.shift, w, cx);
            }
            "left" => self.side = 0,
            "right" => self.side = 1,
            "a" if cmd => {
                side.selected = side.rows.iter().copied().collect();
            }
            "f" if cmd => side.filter.read(cx).clone_focus().focus(w, cx),
            "l" if cmd => side.address.read(cx).clone_focus().focus(w, cx),
            "enter" if cmd && !e.is_held => self.scan(cx),
            "enter" if !e.is_held => {
                if let Some(item) = self.one() {
                    if item.kind == EntryKind::Folder {
                        self.goto(i, item.path, cx);
                    } else if i == 1 {
                        self.start(Request::Read(item), cx);
                    }
                }
            }
            "delete" if !e.is_held && !side.selected.is_empty() => {
                let items = side.selected_items();
                self.ask(Command::Delete(items), w, cx);
            }
            "f2" => {
                if let Some(item) = self.one() {
                    self.ask(Command::Rename(item), w, cx);
                }
            }
            "f5" => self.refresh_both(cx),
            _ => return false,
        }
        cx.notify();
        true
    }
}
