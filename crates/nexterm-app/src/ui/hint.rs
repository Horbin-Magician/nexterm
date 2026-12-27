use super::*;

struct Hint(String);

impl Render for Hint {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(10.))
            .py(px(6.))
            .max_w(px(metrics::HINT_WIDTH))
            .rounded(px(metrics::COMPACT_RADIUS))
            .bg(rgb(RAISED))
            .border_1()
            .border_color(rgb(RULE))
            .text_color(rgb(TEXT))
            .text_size(px(metrics::META))
            .child(self.0.clone())
    }
}

pub fn hint(text: impl Into<String>) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text = text.into();
    move |_, cx| cx.new(|_| Hint(text.clone())).into()
}
