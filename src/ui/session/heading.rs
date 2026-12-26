use super::SessionTab;
use crate::theme::ink;
use crate::ui::naming::Naming;
use crate::ui::parts::{Pressed, tip};
use gpui_kit::component::StyledExt;
use gpui_kit::*;

impl SessionTab {
    pub fn rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.defer_in(window, |_, window, cx| {
            cx.defer_in(window, |this, window, cx| {
                this.naming = this
                    .id
                    .clone()
                    .and_then(|id| Naming::new(&this.hub.clone(), id, Self::named, window, cx));
                cx.notify();
            });
        });
    }

    fn named(&mut self, goes_back: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.naming = None;
        if goes_back {
            self.focus(window, cx);
        }
        cx.notify();
    }

    pub(super) fn name_here(&self, cx: &Context<Self>) -> Option<AnyElement> {
        if let Some(naming) = &self.naming {
            return Some(naming.field(Self::named, cx).into_any_element());
        }
        let title = self.record(cx)?.title.clone();
        Some(
            div()
                .id("name")
                .pressable(format!("Rename {title}"), ink(cx))
                .min_w(px(60.))
                .max_w(relative(0.5))
                .truncate()
                .cursor_pointer()
                .font_medium()
                .tooltip(tip("Rename"))
                .child(title)
                .on_click(cx.listener(|this, _, window, cx| this.rename(window, cx)))
                .into_any_element(),
        )
    }
}
