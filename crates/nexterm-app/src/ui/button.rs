//! Buttons are presentation only. Keep routing and eligibility with the caller.
use super::*;

#[derive(Clone, Copy, PartialEq)]
enum Variant {
    Secondary,
    Primary,
    Ghost,
    Selected,
    Danger,
}

#[derive(Clone, Copy, PartialEq)]
enum Size {
    Default,
    Compact,
    Icon,
    Queue,
}

pub struct Button {
    id: &'static str,
    index: Option<u64>,
    label: Option<&'static str>,
    glyph: Option<&'static str>,
    variant: Variant,
    size: Size,
    focused: bool,
    tabbable: bool,
    disabled: Option<&'static str>,
}

impl Button {
    pub fn new(id: &'static str, label: &'static str) -> Self {
        Self {
            id,
            index: None,
            label: Some(label),
            glyph: None,
            variant: Variant::Secondary,
            size: Size::Default,
            focused: false,
            tabbable: false,
            disabled: None,
        }
    }

    // Tool panels use GPUI's Tab group and built-in matching key-down/up
    // click handling. Existing terminal and confirmation controls own
    // separate routing and must never become implicit tab stops.
    pub fn action(id: &'static str, label: &'static str) -> Self {
        Self::new(id, label).tabbable()
    }

    pub fn tabbable(mut self) -> Self {
        self.tabbable = true;
        self
    }

    pub fn has_focus(w: &Window, cx: &App) -> bool {
        w.focused(cx).is_some_and(|f| f.tab_index == Self::TOOL_TAB)
    }

    const TOOL_TAB: isize = 10_000;

    pub fn icon(id: &'static str, glyph: &'static str) -> Self {
        Self {
            label: None,
            glyph: Some(glyph),
            variant: Variant::Ghost,
            size: Size::Icon,
            ..Self::new(id, "")
        }
    }

    pub fn glyph(mut self, glyph: &'static str) -> Self {
        self.glyph = Some(glyph);
        self
    }

    pub fn primary(mut self, primary: bool) -> Self {
        if primary {
            self.variant = Variant::Primary;
        }
        self
    }

    pub fn ghost(mut self) -> Self {
        self.variant = Variant::Ghost;
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        if selected {
            self.variant = Variant::Selected;
        }
        self
    }

    pub fn danger(mut self) -> Self {
        self.variant = Variant::Danger;
        self
    }

    pub fn compact(mut self) -> Self {
        self.size = Size::Compact;
        self
    }

    pub fn queue(mut self, index: u64) -> Self {
        self.index = Some(index);
        self.size = Size::Queue;
        self
    }

    pub fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    pub fn disabled_when(mut self, disabled: bool, reason: &'static str) -> Self {
        if disabled {
            self.disabled = Some(reason);
        }
        self
    }

    pub fn on_click(
        self,
        listener: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Stateful<Div> {
        let enabled = self.disabled.is_none();
        self.build().when(enabled, |el| el.on_click(listener))
    }

    pub fn build(self) -> Stateful<Div> {
        use metrics::*;
        let (bg, fg, hover) = match self.variant {
            _ if self.disabled.is_some() => (None, MUTED, HOVER),
            Variant::Primary => (Some(ACCENT), INK, PRIMARY_HOVER),
            Variant::Secondary => (Some(RAISED), TEXT, HOVER),
            Variant::Danger => (Some(RAISED), RED, HOVER),
            Variant::Ghost => (None, SUBTLE, HOVER),
            Variant::Selected => (Some(SELECTED), INFO, HOVER),
        };
        let pressed = if self.variant == Variant::Primary {
            PRIMARY_PRESSED
        } else {
            SELECTED
        };
        let id = self
            .index
            .map_or_else(|| ElementId::from(self.id), |index| (self.id, index).into());
        let mut base = row().id(id).justify_center().when(
            matches!(self.size, Size::Default | Size::Compact),
            smoke_target!(Button(self.id)),
        );
        let radius = match self.size {
            Size::Default => CONTROL_RADIUS,
            Size::Compact | Size::Queue => COMPACT_RADIUS,
            Size::Icon => ICON_RADIUS,
        };
        base = match self.size {
            Size::Default => base
                .gap(px(GAP))
                .h(px(CONTROL))
                .px(px(INSET))
                .text_size(px(BODY))
                .font_weight(FontWeight::MEDIUM),
            Size::Compact | Size::Queue => base
                .gap(px(GAP))
                .h(px(COMPACT))
                .px(px(8.))
                .text_size(px(BODY))
                .font_weight(FontWeight::MEDIUM),
            Size::Icon => base.size(px(COMPACT)),
        };
        let icon_size = if matches!(self.size, Size::Queue | Size::Compact) {
            SMALL_ICON
        } else {
            ICON
        };
        base.when(self.tabbable && self.disabled.is_none(), |el| {
            scroll::anchor(el)
                .tab_index(Self::TOOL_TAB)
                .focus_visible(|s| {
                    s.shadow(vec![
                        BoxShadow::new(px(0.), px(0.), rgb(FOCUS).into()).spread_radius(px(2.)),
                    ])
                })
        })
        .rounded(px(radius))
        .flex_shrink_0()
        .whitespace_nowrap()
        .text_color(rgb(fg))
        .when_some(bg, |s, color| s.bg(rgb(color)))
        .when_else(
            self.disabled.is_none(),
            |s| {
                s.cursor_pointer()
                    .hover(move |s| s.bg(rgb(hover)))
                    .active(move |s| s.bg(rgb(pressed)))
            },
            |s| s.cursor_default().tooltip(hint(self.disabled.unwrap())),
        )
        .when_some(self.glyph, |s, glyph| s.child(icon(glyph, fg, icon_size)))
        .when_some(self.label, |s, label| s.child(label))
        .when(self.focused && self.disabled.is_none(), |s| {
            s.child(decision::ring(radius, self.variant == Variant::Primary))
        })
    }
}
