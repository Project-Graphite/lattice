use super::SessionTab;
use crate::agents::Agent;
use crate::settings::Begun;
use crate::theme::{corner, ink};
use crate::ui::parts::{HubExt, Pressed, tip};
use crate::ui::{Open, agent_icon, icon};
use gpui_kit::assets::IconName;
use gpui_kit::component::h_flex;
use gpui_kit::*;

const STARTER: Pixels = px(220.);

impl SessionTab {
    pub fn begin_for(&mut self, by: &str, number: u64) {
        self.counted_by = Some(by.to_owned());
        self.noted.begun = Some(Begun {
            by: Some(by.to_owned()),
            number: Some(number),
            is_unwritten: true,
            others: 0,
        });
    }

    pub fn is_begun_as(&self, number: u64) -> bool {
        let begun = self.noted.begun.as_ref();
        begun.is_some_and(|begun| begun.number == Some(number))
    }

    pub fn has_come_up(&self, cx: &App) -> Result<bool, String> {
        if let Some(problem) = &self.problem {
            return Err(problem.clone());
        }
        let Some(terminal) = &self.terminal else {
            return Ok(false);
        };
        let terminal = terminal.read(cx);
        if terminal.exit_code().is_some() {
            return Err("The agent ended as soon as it started".to_owned());
        }
        Ok(terminal.pid().is_some())
    }

    pub fn give_back_begun(&mut self, cx: &mut Context<Self>) {
        if let Some(by) = self.counted_by.take() {
            self.hub.update(cx, |hub, cx| hub.give_back_begun(&by, cx));
        }
    }

    pub(super) fn keep_begun(&mut self, cx: &mut Context<Self>) {
        self.counted_by = None;
        if let Some((id, begun)) = self.id.as_ref().zip(self.noted.begun.take()) {
            self.hub.update(cx, |hub, cx| hub.keep_begun(id, begun, cx));
        }
    }

    pub(super) fn person_wrote(&mut self, cx: &mut Context<Self>) {
        if let Some(begun) = &mut self.noted.begun {
            begun.is_unwritten = false;
        }
        if let Some(id) = &self.id {
            self.hub.update(cx, |hub, cx| hub.person_wrote(id, cx));
        }
    }

    fn starter<'a>(&'a self, cx: &'a App) -> Option<(&'a String, &'a str)> {
        let hub = self.hub.read(cx);
        let known = self.id.as_ref().and_then(|id| hub.state.begun.get(id));
        let by = known.or(self.noted.begun.as_ref())?.by.as_ref()?;
        let saved = hub.session(by).map(|session| &session.title);
        let title = saved.or_else(|| Some(&hub.live_session(by)?.title))?;
        Some((by, title))
    }

    pub(super) fn started_by(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let (by, title) = self.starter(cx)?;
        let (by, words) = (by.clone(), format!("Started by {title}"));
        let ink = ink(cx);
        Some(
            h_flex()
                .id("started-by")
                .pressable(words.clone(), ink)
                .tooltip(tip("Open the conversation that started it"))
                .max_w(STARTER)
                .min_w_0()
                .gap_1()
                .cursor_pointer()
                .text_color(ink.muted)
                .hover(|style| style.text_color(ink.text))
                .child(icon(IconName::CornerUpLeft, 13.))
                .child(div().min_w_0().truncate().child(words))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.hub.open(Open::Session(by.clone()), cx);
                })),
        )
    }

    pub(super) fn started_row(
        &self,
        wide: Div,
        index: usize,
        (agent, number): (Agent, u64),
        about: String,
        cx: &mut Context<Self>,
    ) -> Div {
        let ink = ink(cx);
        let words = format!("New conversation with {}", agent.name());
        wide.child(
            h_flex()
                .id(("started", index))
                .pressable(words.clone(), ink)
                .tooltip(tip("Open the conversation"))
                .min_h(px(32.))
                .px_2()
                .ml_3()
                .gap_2()
                .rounded(corner(6.))
                .cursor_pointer()
                .text_size(self.small())
                .text_color(ink.muted)
                .hover(|style| style.text_color(ink.text).bg(ink.surface))
                .child(agent_icon(Some(agent), 14.))
                .child(div().flex_shrink_0().text_color(ink.text).child(words))
                .child(div().flex_1().min_w_0().truncate().child(about))
                .child(icon(IconName::ChevronRight, 13.))
                .on_click(cx.listener(move |this, _, _, cx| this.open_started(number, cx))),
        )
    }

    fn open_started(&self, number: u64, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        if let Some(id) = hub.begun_as(number).cloned() {
            return self.hub.open(Open::Session(id), cx);
        }
        if let Some(screen) = hub.screen_of(&cx.entity(), cx).cloned() {
            cx.defer(move |cx| {
                screen.update(cx, move |workspace, window, cx| {
                    workspace.show_begun(number, window, cx);
                });
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::direct::Event;
    use crate::ui::session::link::tests::Wire;
    use crate::ui::session::tests::Told;
    use gpui_kit::TestAppContext;
    use std::prelude::v1::test;

    #[gpui_kit::test]
    fn only_what_the_person_writes_lets_it_start_others(cx: &mut TestAppContext) {
        let mut told = Told::new("written", cx);
        let wire = Wire::new(&mut told, None);
        let started = || Begun {
            by: Some("gate".to_owned()),
            number: Some(9),
            is_unwritten: true,
            others: 0,
        };
        wire.say(&mut told, [Event::Ready]);
        let hub = told.hub.clone();
        wire.tab.update(told.cx, |tab, cx| {
            tab.noted.begun = Some(started());
            tab.keep_begun(cx);
            assert!(tab.noted.begun.is_none());
            assert_eq!(tab.starter(cx).unwrap().1, "Where is the orchard gate?");
        });
        let is_held =
            |told: &mut Told| hub.read_with(told.cx, |hub, _| hub.may_begin("gate").is_err());
        told.cx.update(|window, cx| {
            wire.tab.update(cx, |tab, cx| {
                assert!(tab.order("compact", window, cx));
            });
        });
        assert!(is_held(&mut told));
        wire.send(&mut told, "Oil the hinge");
        assert!(!is_held(&mut told));
        drop((wire, hub));
        told.end();
    }
}
