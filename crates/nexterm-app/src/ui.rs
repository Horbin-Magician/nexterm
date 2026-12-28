use gpui::{prelude::*, *};
use std::borrow::Cow;

// Keep probe data, allocations and test-only types out of normal builds.
// Used in GPUI builder chains, e.g. .map(smoke_target!(Tab(id))).
macro_rules! smoke_target {
    ($($target:tt)+) => {
        |element| {
            #[cfg(feature = "ui-smoke")]
            let element = $crate::smoke::targets::mark(
                element,
                $crate::smoke::targets::Target::$($target)+,
            );
            element
        }
    };
}
pub(crate) use smoke_target;

mod button;
pub mod decision;
pub mod endpoint;
pub mod form;
mod hint;
pub mod metrics;
pub mod scroll;
pub mod shortcut;
pub mod status;
mod theme;

pub use button::Button;
pub use decision::DecisionFocus;
pub use hint::hint;
pub use metrics::MONO;
pub use theme::*;

pub struct Icons;

impl AssetSource for Icons {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let d = match path {
            "settings" => {
                "M3 6h5m4 0h9M3 12h11m4 0h3M3 18h3m4 0h11M12 6a2 2 0 1 1-4 0 2 2 0 1 1 4 0M18 12a2 2 0 1 1-4 0 2 2 0 1 1 4 0M10 18a2 2 0 1 1-4 0 2 2 0 1 1 4 0"
            }
            "window-min" => "M4 12h16",
            "window-max" => "M4 4h16v16H4z",
            "window-restore" => "M4 8h12v12H4zM8 8V4h12v12h-4",
            "plus" => "M5 12h14M12 5v14",
            "save" => "M5 3h11l5 5v11q0 2-2 2H5q-2 0-2-2V5q0-2 2-2zM8 3v6h8V3M7 21v-8h10v8",
            "trash" => "M3 6h18M9 6V3h6v3M5 6l1 14q0 1 2 1h8q2 0 2-1l1-14M10 10v7M14 10v7",
            "search" => "M17 10.5a6.5 6.5 0 1 1-13 0a6.5 6.5 0 1 1 13 0M15 15l6 6",
            "list" => "M9 6h12M9 12h12M9 18h12M3 6h1M3 12h1M3 18h1",
            "queue" => "M6 20V4m-4 4 4-4 4 4M18 4v16m-4-4 4 4 4-4",
            "back" => "M20 12H4M11 5l-7 7 7 7",
            "home" => "M3 10l9-7 9 7v10q0 1-1 1h-5v-7H9v7H4q-1 0-1-1z",
            "edit" => "M4 16L16 4a2 2 0 0 1 4 4L8 20l-5 1ZM14 6l4 4",
            "info" => "M22 12a10 10 0 1 1-20 0a10 10 0 1 1 20 0M12 11v6M12 7h.01",
            "alert" => "M22 12a10 10 0 1 1-20 0a10 10 0 1 1 20 0M12 7v6M12 17h0.1",
            "copy" => "M10 8h9q2 0 2 2v9q0 2-2 2h-9q-2 0-2-2v-9q0-2 2-2zM15 5V3H4q-1 0-1 1v11h2",
            "chevron" => "M9 5l7 7-7 7",
            "down" => "M5 9l7 7 7-7",
            "activity" => "M2 12h5l3-8 4 16 3-8h5",
            "terminal" => "M4 5l7 7-7 7M13 19h7",
            "palette" => "M3 7l5 5-5 5M12 6h9M12 12h9M12 18h6",
            "shield" => "M12 2l8 3v6q0 6-8 11-8-5-8-11V5zM8.5 11.5l2.5 2.5 4.5-5",
            "key" => "M13 14a6 6 0 1 0-3-3l-7 7v3h4v-3h3zM16 8l.1.1",
            "lock" => "M5 10h14v11H5zM8 10V7a4 4 0 0 1 8 0v3M12 14v3",
            "folder" => "M3 6q0-2 2-2h4l3 3h7q2 0 2 2v9q0 2-2 2H5q-2 0-2-2zM4 10h16",
            "file" => "M6 3h8l5 5v13H6zM14 3v6h5M9 13h7M9 17h5",
            "upload" => "M12 16V3M6 9l6-6 6 6M4 15v5h16v-5",
            "download" => "M12 3v13M6 10l6 6 6-6M4 15v5h16v-5",
            "parent" => "M12 20V4M5 11l7-7 7 7",
            "arrow" => "M4 12h16M13 5l7 7-7 7",
            "refresh" => "M20 11a8 8 0 1 0-1 6M20 4v7h-7",
            "close" => "M5 5l14 14M5 19L19 5",
            "disconnect" => "M12 3v9M7 5.5a8.5 8.5 0 1 0 10 0",
            "panel" => "M3 4h18v16H3zM14 4v16",
            "check" => "M4 12l5 5L20 6",
            "server" => "M3 4h18v7H3zM3 14h18v6H3zM6 7.5h1M6 17h1",
            _ => return Ok(None),
        };
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" width="24" height="24"><path d="{d}" stroke="black" fill="none" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"/></svg>"#
        );
        Ok(Some(Cow::Owned(svg.into_bytes())))
    }

    fn list(&self, _: &str) -> Result<Vec<SharedString>> {
        Ok(vec![])
    }
}

pub fn icon(name: &'static str, color: u32, side: f32) -> Svg {
    svg()
        .path(name)
        .text_color(rgb(color))
        .size(px(side))
        .flex_shrink_0()
}

pub fn row() -> Div {
    div().flex().items_center()
}
pub fn col() -> Div {
    div().flex().flex_col()
}

pub fn brand() -> Div {
    row()
        .gap(px(10.))
        .child(
            row()
                .size(px(27.))
                .justify_center()
                .rounded(px(7.))
                .bg(rgb(ACCENT))
                .child(icon("terminal", INK, 20.)),
        )
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(17.))
                .child("Nexterm"),
        )
}

pub fn line(
    window: &Window,
    text: &str,
    font: Font,
    size: f32,
    color: u32,
    cell_width: Option<Pixels>,
) -> ShapedLine {
    let run = TextRun {
        len: text.len(),
        font,
        color: rgb(color).into(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window
        .text_system()
        .shape_line(text.to_owned().into(), px(size), &[run], cell_width)
}

pub fn production_label() -> Div {
    div()
        .flex_shrink_0()
        .px(px(4.))
        .rounded(px(3.))
        .bg(rgb(RED))
        .text_color(rgb(INK))
        .font_weight(FontWeight::BOLD)
        .text_size(px(metrics::META))
        .child(i18n::t("生产"))
}
