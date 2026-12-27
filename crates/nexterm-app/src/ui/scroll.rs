//! A Tab move sends a local action to the new focus owner. Only a
//! containing tool body reacts, so unrelated lists keep their positions.
use super::*;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

#[derive(Clone, Debug, Default, PartialEq, Action)]
#[action(no_json)]
struct Reveal(Cell<Option<Bounds<Pixels>>>);

pub fn reveal(w: &mut Window, cx: &mut App) {
    w.dispatch_action(Box::<Reveal>::default(), cx)
}

pub fn anchor<E: ParentElement + InteractiveElement>(el: E) -> E {
    let bounds = Rc::new(Cell::new(None));
    let paint = bounds.clone();
    el.on_action(move |action: &Reveal, _, cx| {
        action.0.set(bounds.get());
        cx.propagate();
    })
    .child(
        canvas(move |area, _, _| paint.set(Some(area)), |_, _, _, _| {})
            .absolute()
            .inset_0(),
    )
}

#[derive(Default)]
pub struct ToolScroll {
    active: RefCell<Option<(&'static str, ScrollHandle)>>,
}

impl ToolScroll {
    pub fn body(&self, id: &'static str) -> Stateful<Div> {
        self.track(id, decision::body(id))
    }

    pub fn track(&self, id: &'static str, body: Stateful<Div>) -> Stateful<Div> {
        let mut active = self.active.borrow_mut();
        if active.as_ref().is_some_and(|(current, _)| *current != id) {
            *active = None;
        }
        let scroll = active
            .get_or_insert_with(|| (id, ScrollHandle::new()))
            .1
            .clone();
        body.track_scroll(&scroll)
            .on_action(move |event: &Reveal, w, _| {
                let Some(item) = event.0.get() else { return };
                let viewport = scroll.bounds();
                let start = viewport.top() + px(8.);
                let end = viewport.bottom() - px(8.);
                let adjustment = if item.top() < start || item.size.height > end - start {
                    start - item.top()
                } else if item.bottom() > end {
                    end - item.bottom()
                } else {
                    return;
                };
                let mut offset = scroll.offset();
                offset.y = (offset.y + adjustment).clamp(-scroll.max_offset().y, px(0.));
                scroll.set_offset(offset);
                w.refresh();
            })
    }

    pub fn page(&self, key: &str, w: &mut Window) -> bool {
        if !matches!(key, "pageup" | "pagedown") {
            return false;
        }
        if let Some((_, handle)) = &*self.active.borrow()
            && handle.max_offset().y > px(0.)
            && decision::scroll(handle, key)
        {
            w.refresh();
            true
        } else {
            false
        }
    }
}
