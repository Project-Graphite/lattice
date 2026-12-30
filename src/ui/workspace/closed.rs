use super::{View, Workspace};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Sizable, WindowExt, h_flex};
use gpui_kit::*;
use std::rc::Rc;

pub(super) type Answer = Rc<dyn Fn(&mut Workspace, &mut Window, &mut Context<Workspace>)>;

impl Workspace {
    pub(super) fn session_in(&self, tab: u64, cx: &App) -> Option<String> {
        self.entry(tab).view.session_id(cx).map(str::to_owned)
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
        self.say("Still running. Reopen it from Sessions".into(), false, cx);
    }

    pub(super) fn ask_to_keep(
        &mut self,
        tab: u64,
        session: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(View::Session(view)) = self.view(tab) else {
            return;
        };
        let stops = view.read(cx).closing_stops(cx).unwrap_or_default();
        self.ask(
            "Close tab?",
            format!(
                "{stops} Keep the session running without a tab until you close Lattice, \
                 or stop it now and resume later."
            )
            .into(),
            [
                (
                    "Stop".into(),
                    Rc::new(move |this, window, cx| this.drop_tab(tab, window, cx)),
                ),
                (
                    "Keep it running".into(),
                    Rc::new(move |this, window, cx| {
                        this.close_and_keep(tab, session.clone(), window, cx);
                    }),
                ),
            ],
            window,
            cx,
        );
    }

    pub(super) fn ask_to_close(
        &mut self,
        tabs: &[u64],
        (title, does): (&'static str, &'static str),
        said: String,
        then: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let files = tabs.iter().filter_map(|&tab| match self.view(tab)? {
            View::File(file) if file.read(cx).loses_text(cx) => Some(file),
            _ => None,
        });
        let files = files.collect::<Vec<_>>();
        if files.is_empty() {
            return self.confirm((title, does), said, then, window, cx);
        }
        let then: Answer = Rc::new(then);
        let leaves = then.clone();
        let saves: Answer = Rc::new(move |this, window, cx| {
            let mut files = files.iter();
            if files.all(|file| file.update(cx, |file, cx| file.save_to_close(cx))) {
                then(this, window, cx);
            }
        });
        let save = self.ask(
            title,
            said.into(),
            [
                ("Close without saving".into(), leaves),
                ("Save".into(), saves),
            ],
            window,
            cx,
        );
        window.focus(&save, cx);
    }

    pub(super) fn ask(
        &mut self,
        title: &'static str,
        said: SharedString,
        answers: [(SharedString, Answer); 2],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> FocusHandle {
        let (this, main) = (cx.entity(), cx.focus_handle());
        let focus = main.clone();
        window.open_dialog(cx, move |dialog, _, _| {
            let [stop, keep] = answers.clone().map(|(label, answer)| {
                let this = this.clone();
                Button::new(label.clone())
                    .small()
                    .label(label)
                    .on_click(move |_, window, cx| {
                        window.close_dialog(cx);
                        this.update(cx, |this, cx| answer(this, window, cx));
                    })
            });
            dialog.title(title).child(said.clone()).footer(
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
                    .child(stop.danger())
                    .child(keep.primary().track_focus(&focus)),
            )
        });
        cx.notify();
        main
    }
}
