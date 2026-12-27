use gpui::{prelude::*, *};
use nexterm_session::ViewAction;

use crate::{tab::Tab, ui::*};

#[derive(Clone, Copy, PartialEq)]
enum Item {
    Copy,
    Paste,
    All,
    Bottom,
}

impl Item {
    fn label(self) -> (&'static str, &'static str) {
        match self {
            Self::Copy => ("复制", shortcut::COPY),
            Self::Paste => ("粘贴", shortcut::PASTE),
            Self::All => ("全选", shortcut::SELECT_ALL),
            Self::Bottom => ("回到底部", shortcut::BOTTOM),
        }
    }
}

pub(super) struct Menu {
    at: Point<Pixels>,
    items: Vec<Item>,
    selected: Option<usize>,
}

impl Menu {
    pub(super) fn render(&self, cx: &mut Context<Tab>) -> impl IntoElement + use<> {
        let mut menu = col()
            .w(px(208.))
            .p(px(5.))
            .rounded(px(9.))
            .border_1()
            .border_color(rgb(RULE))
            .bg(rgb(PANEL))
            .shadow_md()
            .occlude()
            .cursor_default()
            .on_mouse_down_out(cx.listener(|ui, _, _, cx| {
                ui.surface.menu = None;
                cx.notify();
            }));
        for (i, &item) in self.items.iter().enumerate() {
            let (label, key) = item.label();
            menu = menu.child(
                row()
                    .id(("term-menu", i))
                    .when(item == Item::Copy, smoke_target!(CopyMenuItem))
                    .h(px(33.))
                    .px(px(10.))
                    .rounded(px(5.))
                    .justify_between()
                    .when(self.selected == Some(i), |s| s.bg(rgb(RAISED)))
                    .hover(|s| s.bg(rgb(RAISED)))
                    .cursor_pointer()
                    .child(label)
                    .child(
                        div()
                            .text_color(rgb(SUBTLE))
                            .text_size(px(metrics::META))
                            .child(key),
                    )
                    .on_click(cx.listener(move |ui, _, _, cx| ui.choose_menu_item(Some(item), cx))),
            );
        }
        deferred(
            anchored()
                .position(self.at)
                .snap_to_window_with_margin(px(8.))
                .child(menu),
        )
    }
}

impl Tab {
    pub(super) fn open_menu(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let mut items = vec![Item::Copy];
        if self.accepts_text() {
            items.push(Item::Paste);
        }
        items.push(Item::All);
        if self.frame.as_ref().is_some_and(|f| f.offset > 0) {
            items.push(Item::Bottom);
        }
        self.surface.menu = Some(Menu {
            at,
            items,
            selected: None,
        });
        cx.notify();
    }

    pub(super) fn menu_key(&mut self, key: &str, shortcut: bool, cx: &mut Context<Self>) {
        let Some(menu) = &mut self.surface.menu else {
            return;
        };
        let item = match key {
            "up" | "down" => {
                let count = menu.items.len();
                menu.selected = Some(if key == "up" {
                    (menu.selected.unwrap_or(0) + count - 1) % count
                } else {
                    menu.selected.map_or(0, |i| (i + 1) % count)
                });
                cx.notify();
                return;
            }
            "enter" => menu.selected.map(|i| menu.items[i]),
            "c" if shortcut => Some(Item::Copy),
            "v" if shortcut => Some(Item::Paste),
            "a" if shortcut => Some(Item::All),
            _ => None,
        };
        self.choose_menu_item(item, cx);
    }

    fn choose_menu_item(&mut self, item: Option<Item>, cx: &mut Context<Self>) {
        let Some(menu) = self.surface.menu.take() else {
            return;
        };
        cx.notify();
        match item.filter(|i| menu.items.contains(i)) {
            Some(Item::Copy) => self.copy_selection(cx),
            Some(Item::Paste) => self.paste_clipboard(cx),
            Some(Item::All) => self.view_action(ViewAction::SelectAll, cx),
            Some(Item::Bottom) => self.view_action(ViewAction::Bottom, cx),
            None => {}
        }
    }
}
