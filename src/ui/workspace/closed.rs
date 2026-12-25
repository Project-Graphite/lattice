use super::{View, Workspace};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Sizable, WindowExt, h_flex};
use gpui_kit::*;

impl Workspace {
    pub(super) fn session_in(&self, tab: u64, cx: &App) -> Option<String> {
        match &self.entry(tab).view {
            View::Session(view) => view.read(cx).id.clone(),
            _ => None,
        }
    }

    pub(super) fn close_and_keep(
        &mut self,
        tab: u64,
        session: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(View::Session(view)) = self.view(tab) else {
            return;
        };
        self.hub
            .update(cx, |hub, _| hub.without_tab.insert(session, view));
        self.drop_tab(tab, window, cx);
        self.say(
            "It keeps running. The list of sessions opens it again".into(),
            false,
            cx,
        );
    }

    pub(super) fn ask_to_keep(
        &mut self,
        tab: u64,
        session: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this = cx.entity();
        window.open_dialog(cx, move |dialog, _, _| {
            let (keep, stop, session) = (this.clone(), this.clone(), session.clone());
            dialog
                .title("Close this tab?")
                .child(
                    "The agent is still working. It can go on without a tab until you close \
                     Lattice, or stop now and continue later.",
                )
                .footer(
                    h_flex()
                        .w_full()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("stay")
                                .small()
                                .label("Cancel")
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("stop-agent")
                                .danger()
                                .small()
                                .label("Stop it")
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    stop.update(cx, |this, cx| this.drop_tab(tab, window, cx));
                                }),
                        )
                        .child(
                            Button::new("keep-agent")
                                .primary()
                                .small()
                                .label("Keep it running")
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    keep.update(cx, |this, cx| {
                                        this.close_and_keep(tab, session.clone(), window, cx);
                                    });
                                }),
                        ),
                )
        });
        cx.notify();
    }
}
