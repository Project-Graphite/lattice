use super::{SessionEvent, SessionTab, foot};
use crate::agents::Agent;
use crate::direct::call::Called;
use crate::theme::ink;
use crate::ui::parts::{HubExt, after, entry};
use crate::ui::saying::{HAS_DRAFT, Message, type_into};
use crate::ui::{Hub, icon, motion, now_ms, tool};
use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::time::Duration;

const SECOND: Duration = Duration::from_secs(1);
const ANSWERS_WITHIN: Duration = Duration::from_secs(2);
const MUTE_KEYS: &[u8] = b"\x18m";
const HANG_UP_KEYS: &[u8] = b"\x18h";

pub struct Call {
    since_ms: Option<u64>,
    is_muted: bool,
    is_shown_muted: bool,
    ending: Option<Task<()>>,
    _ticking: Task<()>,
}

fn clock(took_ms: u64) -> String {
    let seconds = took_ms / 1_000;
    let (hours, minutes, seconds) = (seconds / 3_600, seconds / 60 % 60, seconds % 60);
    match hours {
        0 => format!("{minutes}:{seconds:02}"),
        _ => format!("{hours}:{minutes:02}:{seconds:02}"),
    }
}

impl Hub {
    pub fn on_call(&self, besides: Option<EntityId>, cx: &App) -> Option<Entity<SessionTab>> {
        let tab = self.call.as_ref()?.upgrade()?;
        (besides != Some(tab.entity_id()) && tab.read(cx).is_on_call()).then_some(tab)
    }
}

pub fn call_item(tab: &Entity<SessionTab>, cx: &App) -> Option<PopupMenuItem> {
    let (label, glyph) = tab.read(cx).offers_call(cx)?;
    Some(entry(tab, label, glyph, SessionTab::call_or_hang_up))
}

impl SessionTab {
    pub fn is_on_call(&self) -> bool {
        self.direct.call.is_some()
    }

    pub(super) fn can_call(&self, cx: &App) -> bool {
        let mut commands = self.direct.offers.commands.iter().flatten();
        !self.is_on_call()
            && !self.is_coming_up()
            && self.agent == Some(Agent::Claude)
            && self.is_linked()
            && self.is_running(cx)
            && commands.any(|known| known.key == "voice" && known.about.contains("call Claude"))
    }

    pub fn offers_call(&self, cx: &App) -> Option<(&'static str, IconName)> {
        if self.is_on_call() {
            return Some(("Hang up", IconName::PhoneOff));
        }
        self.can_call(cx).then_some(("Call", IconName::Phone))
    }

    pub fn call_or_hang_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_on_call() {
            self.hang_up(cx);
        } else if self.can_call(cx) {
            self.call(window, cx);
        }
    }

    fn call(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(other) = self.hub.read(cx).on_call(Some(cx.entity_id()), cx) {
            let title = other.read(cx).title(cx);
            let problem = format!("You are already on a call in “{title}”");
            return self.hub.fail(problem, cx);
        }
        if self.is_asking(cx) {
            return self.hub.fail("Answer Claude's question first", cx);
        }
        let Some(terminal) = self.terminal.clone() else {
            return;
        };
        if self.reading {
            if !self.look_before(false, window, cx) {
                return;
            }
        } else if terminal.read(cx).unsent().is_some() {
            return self.hub.fail(HAS_DRAFT, cx);
        }
        let message = Message::new("/voice call".to_owned(), Vec::new());
        match type_into(&terminal, &message, cx) {
            Ok(()) => self.begin_call(cx),
            Err(problem) => self.hub.fail(problem, cx),
        }
    }

    fn is_asking(&self, cx: &App) -> bool {
        let terminal = self.terminal.as_ref();
        self.direct.asks_in_terminal
            || !self.asking().is_empty()
            || terminal
                .is_some_and(|terminal| terminal.read(cx).question(Agent::Claude, false).is_some())
    }

    fn begin_call(&mut self, cx: &mut Context<Self>) {
        self.direct.call_over = None;
        if self.is_on_call() {
            return;
        }
        let this = cx.weak_entity();
        self.hub.update(cx, |hub, cx| {
            if let Some(earlier) = hub.call.replace(this).and_then(|tab| tab.upgrade()) {
                cx.defer(move |cx| earlier.update(cx, |tab, cx| tab.hang_up_elsewhere(cx)));
            }
            cx.notify();
        });
        self.direct.call = Some(Call {
            since_ms: None,
            is_muted: false,
            is_shown_muted: false,
            ending: None,
            _ticking: cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(SECOND).await;
                    let ticked = this.update(cx, |this, cx| {
                        if this.shown {
                            this.look_at_saved(cx);
                            cx.notify();
                        }
                    });
                    if ticked.is_err() {
                        break;
                    }
                }
            }),
        });
        cx.emit(SessionEvent::Changed);
        cx.notify();
    }

    fn hang_up_elsewhere(&mut self, cx: &mut Context<Self>) {
        let is_latest = self.hub.read(cx).call.as_ref() == Some(&cx.weak_entity());
        if !is_latest && self.is_on_call() {
            self.hang_up(cx);
        }
    }

    pub fn called(&mut self, called: &Called, cx: &mut Context<Self>) {
        if *called == Called::Calling {
            return self.begin_call(cx);
        }
        let Some(call) = &mut self.direct.call else {
            return;
        };
        match called {
            Called::Calling => {}
            Called::On => {
                call.since_ms.get_or_insert_with(now_ms);
            }
            Called::Muted(is_muted) => call.is_muted = *is_muted,
            Called::ShowsMuted(is_muted) => {
                (call.is_muted, call.is_shown_muted) = (*is_muted, *is_muted);
            }
            Called::Over(why) => {
                self.direct.call_over = why.clone().filter(|_| call.ending.is_none());
                self.direct.call = None;
                self.hub.update(cx, |_, cx| cx.notify());
            }
        }
        cx.emit(SessionEvent::Changed);
        cx.notify();
    }

    pub(super) fn doubt_the_mute(&mut self, cx: &mut Context<Self>) {
        let call = self.direct.call.as_mut();
        if let Some(call) = call.filter(|call| call.is_muted && !call.is_shown_muted) {
            call.is_muted = false;
            cx.notify();
        }
    }

    fn tell_call(&self, word: &str, cx: &mut Context<Self>) -> bool {
        let Some(terminal) = self.terminal.clone() else {
            return false;
        };
        let message = Message::new(format!("/voice {word}"), Vec::new());
        !self.is_asking(cx)
            && terminal.read(cx).unsent().is_none()
            && type_into(&terminal, &message, cx).is_ok()
    }

    fn press_keys(&self, keys: &'static [u8], cx: &App) {
        if let Some(terminal) = &self.terminal {
            terminal.read(cx).write(keys);
        }
    }

    fn turn_mute(&self, cx: &mut Context<Self>) {
        let is_muted = self.direct.call.as_ref().is_some_and(|call| call.is_muted);
        if !self.tell_call(if is_muted { "unmute" } else { "mute" }, cx) {
            self.press_keys(MUTE_KEYS, cx);
        }
    }

    pub fn hang_up(&mut self, cx: &mut Context<Self>) {
        let is_told = self.tell_call("hangup", cx);
        if !is_told {
            self.press_keys(HANG_UP_KEYS, cx);
        }
        self.see_it_end(is_told, cx);
        cx.notify();
    }

    fn see_it_end(&mut self, is_told: bool, cx: &mut Context<Self>) {
        let waits = cx.background_executor().timer(ANSWERS_WITHIN);
        let waits = after(waits, cx, move |this, (), cx| {
            if is_told {
                this.press_keys(HANG_UP_KEYS, cx);
            } else {
                let is_told = this.tell_call("hangup", cx);
                this.see_it_end(is_told, cx);
            }
        });
        if let Some(call) = &mut self.direct.call {
            call.ending = Some(waits);
        }
    }

    pub(super) fn call_strip(&self, cx: &mut Context<Self>) -> Option<Div> {
        let ink = ink(cx);
        let row = |glyph: AnyElement, words: String| {
            foot(cx)
                .text_size(self.small())
                .child(glyph)
                .child(div().id("call").flex_1().min_w_0().child(words))
        };
        let Some(call) = &self.direct.call else {
            let why = self.direct.call_over.clone()?;
            let glyph = icon(IconName::PhoneOff, 14.).text_color(ink.warning);
            return Some(
                row(glyph.into_any_element(), why)
                    .h_auto()
                    .min_h(px(40.))
                    .py_1()
                    .child(
                        tool("call-seen", IconName::Close, "Dismiss").on_click(cx.listener(
                            |this, _, _, cx| {
                                this.direct.call_over = None;
                                cx.notify();
                            },
                        )),
                    ),
            );
        };
        let time = call
            .since_ms
            .map(|since| clock(now_ms().saturating_sub(since)));
        let (glyph, words) = match time {
            _ if call.ending.is_some() => (None, "Hanging up".to_owned()),
            None => (None, "Calling".to_owned()),
            Some(time) if call.is_muted => (
                Some((IconName::MicOff, ink.warning)),
                format!("Muted · {time}"),
            ),
            Some(time) => (
                Some((IconName::Phone, ink.positive)),
                format!("On a call · {time}"),
            ),
        };
        let glyph = glyph.map_or_else(
            || motion::working(ink.muted).into_any_element(),
            |(glyph, color)| icon(glyph, 14.).text_color(color).into_any_element(),
        );
        let (mute, mute_glyph) = match call.is_muted {
            true => ("Unmute", IconName::Mic),
            false => ("Mute", IconName::MicOff),
        };
        Some(
            row(glyph, words)
                .when(call.since_ms.is_some() && call.ending.is_none(), |this| {
                    this.child(
                        Button::new("mute")
                            .small()
                            .icon(icon(mute_glyph, 13.))
                            .label(mute)
                            .on_click(cx.listener(|this, _, _, cx| this.turn_mute(cx))),
                    )
                })
                .child(
                    Button::new("hang-up")
                        .small()
                        .danger()
                        .icon(icon(IconName::PhoneOff, 13.))
                        .label("Hang up")
                        .on_click(cx.listener(|this, _, _, cx| this.hang_up(cx))),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::transcript::Entry;
    use crate::direct::{Event, Offer, Offers};
    use crate::ui::saying::tests::echoing;
    use crate::ui::session::link::tests::Wire;
    use crate::ui::session::sleep::tests::show_a_prompt;
    use crate::ui::session::tests::Told;
    use gpui_kit::TestAppContext;
    use serde_json::json;
    use std::fs::OpenOptions;
    use std::io::Write as _;
    use std::prelude::v1::test;

    fn voice(about: &str) -> Event {
        Event::Offers(Offers {
            commands: Some(vec![Offer {
                key: "voice".to_owned(),
                about: about.to_owned(),
                ..Offer::default()
            }]),
            ..Offers::default()
        })
    }

    fn claude(told: &mut Told) -> Wire {
        let hub = told.hub.clone();
        let terminal = told.cx.update(|_, cx| {
            let settings = hub.read(cx).settings.clone();
            crate::terminal::Terminal::open(echoing(), &settings, cx).unwrap()
        });
        let wire = Wire::new(told, Some(terminal.clone()));
        told.until(|cx| terminal.read_with(cx, |terminal, _| terminal.takes_a_paste()));
        let offers = voice("Toggle voice mode, or call Claude");
        wire.say(told, [Event::Ready, offers]);
        wire
    }

    fn press(told: &mut Told, wire: &Wire) {
        told.cx.update(|window, cx| {
            wire.tab
                .update(cx, |tab, cx| tab.call_or_hang_up(window, cx));
        });
    }

    fn hears(told: &mut Told, wire: &Wire, words: &str) {
        let terminal = wire.tab.read_with(told.cx, |tab, _| tab.terminal.clone());
        let terminal = terminal.unwrap();
        told.until(|cx| {
            let shown = terminal.read_with(cx, |known, _| known.last_lines(20));
            if cfg!(windows) {
                shown.contains(words)
            } else {
                shown.matches(words.trim_start_matches("heard ")).count() > 1
            }
        });
    }

    fn state(told: &mut Told, wire: &Wire) -> (bool, bool, bool) {
        wire.tab.read_with(told.cx, |tab, _| {
            let call = tab.direct.call.as_ref();
            let is = |of: fn(&Call) -> bool| call.is_some_and(of);
            (
                call.is_some(),
                is(|call| call.since_ms.is_some()),
                is(|call| call.is_muted),
            )
        })
    }

    fn end(told: Told, wires: Vec<Wire>) {
        for wire in &wires {
            wire.tab.update(told.cx, |tab, cx| tab.stop(cx));
        }
        drop(wires);
        told.end();
    }

    #[test]
    fn a_call_is_timed_like_a_clock() {
        let clocks = [900, 61_000, 3_725_000].map(clock);
        assert_eq!(clocks, ["0:00", "1:01", "1:02:05"]);
    }

    #[gpui_kit::test]
    fn a_call_is_started_muted_and_ended_by_a_press(cx: &mut TestAppContext) {
        let mut told = Told::new("call", cx);
        let wire = claude(&mut told);
        assert_eq!(state(&mut told, &wire), (false, false, false));
        press(&mut told, &wire);
        assert_eq!(state(&mut told, &wire), (true, false, false));
        hears(&mut told, &wire, "heard /voice call");
        let say = |told: &mut Told, called| wire.say(told, [Event::Called(called)]);
        say(&mut told, Called::On);
        assert_eq!(state(&mut told, &wire), (true, true, false));
        assert!(!wire.tab.read_with(told.cx, |tab, cx| tab.can_sleep(cx)));

        let mute = |told: &mut Told| wire.tab.update(told.cx, |tab, cx| tab.turn_mute(cx));
        mute(&mut told);
        hears(&mut told, &wire, "heard /voice mute");
        assert_eq!(state(&mut told, &wire), (true, true, false));
        say(&mut told, Called::Muted(true));
        assert_eq!(state(&mut told, &wire), (true, true, true));
        mute(&mut told);
        hears(&mut told, &wire, "heard /voice unmute");
        let doubt = |told: &mut Told| wire.tab.update(told.cx, |tab, cx| tab.doubt_the_mute(cx));
        doubt(&mut told);
        assert_eq!(state(&mut told, &wire), (true, true, false));
        say(&mut told, Called::ShowsMuted(true));
        doubt(&mut told);
        assert_eq!(state(&mut told, &wire), (true, true, true));

        press(&mut told, &wire);
        assert_eq!(state(&mut told, &wire), (true, true, true));
        hears(&mut told, &wire, "heard /voice hangup");
        say(&mut told, Called::Over(Some("Bye".to_owned())));
        assert_eq!(state(&mut told, &wire), (false, false, false));
        let over = |tab: &SessionTab, _: &App| tab.direct.call_over.clone();
        assert_eq!(wire.tab.read_with(told.cx, over), None);
        say(&mut told, Called::On);
        assert_eq!(state(&mut told, &wire), (false, false, false));
        end(told, vec![wire]);
    }

    #[gpui_kit::test]
    fn hanging_up_never_answers_an_open_question(cx: &mut TestAppContext) {
        let mut told = Told::new("call-asks", cx);
        let wire = claude(&mut told);
        press(&mut told, &wire);
        hears(&mut told, &wire, "heard /voice call");
        wire.say(
            &mut told,
            [Event::Called(Called::On), Event::AsksInTerminal(true)],
        );
        press(&mut told, &wire);
        told.cx.executor().advance_clock(ANSWERS_WITHIN * 2);
        told.cx.run_until_parked();
        let terminal = wire.tab.read_with(told.cx, |tab, _| tab.terminal.clone());
        let shown = terminal
            .unwrap()
            .read_with(told.cx, |terminal, _| terminal.last_lines(20));
        assert!(!shown.contains("hangup"), "{shown}");
        wire.say(&mut told, [Event::AsksInTerminal(false)]);
        hears(&mut told, &wire, "/voice hangup");
        end(told, vec![wire]);
    }

    #[gpui_kit::test]
    fn a_call_that_cannot_be_says_why(cx: &mut TestAppContext) {
        let mut told = Told::new("call-refused", cx);
        let wire = claude(&mut told);
        press(&mut told, &wire);
        let why = "Voice calls need a Claude.ai account. Run /login.".to_owned();
        wire.say(&mut told, [Event::Called(Called::Over(Some(why.clone())))]);
        assert_eq!(state(&mut told, &wire), (false, false, false));
        let over = |tab: &SessionTab, _: &App| tab.direct.call_over.clone();
        assert_eq!(wire.tab.read_with(told.cx, over), Some(why));
        let can_call = |tab: &SessionTab, cx: &App| tab.can_call(cx);
        assert!(wire.tab.read_with(told.cx, can_call));
        wire.say(&mut told, [voice("Toggle voice mode")]);
        assert!(!wire.tab.read_with(told.cx, can_call));
        press(&mut told, &wire);
        assert_eq!(state(&mut told, &wire), (false, false, false));
        end(told, vec![wire]);
    }

    #[gpui_kit::test]
    fn a_call_is_offered_once_the_session_has_started(cx: &mut TestAppContext) {
        let mut told = Told::new("call-early", cx);
        let wire = claude(&mut told);
        let can_call = |tab: &SessionTab, cx: &App| tab.can_call(cx);
        assert!(wire.tab.read_with(told.cx, can_call));
        wire.tab.update(told.cx, |tab, cx| tab.come_up(cx));
        assert!(!wire.tab.read_with(told.cx, can_call));
        press(&mut told, &wire);
        assert_eq!(state(&mut told, &wire), (false, false, false));
        let terminal = wire.tab.read_with(told.cx, |tab, _| tab.terminal.clone());
        show_a_prompt(told.cx, &terminal.unwrap(), "");
        told.until(|cx| wire.tab.read_with(cx, can_call));
        end(told, vec![wire]);
    }

    #[gpui_kit::test]
    fn there_is_one_call_at_a_time(cx: &mut TestAppContext) {
        let mut told = Told::new("one-call", cx);
        let [first, second] = [claude(&mut told), claude(&mut told)];
        press(&mut told, &first);
        press(&mut told, &second);
        assert_eq!(state(&mut told, &first), (true, false, false));
        assert_eq!(state(&mut told, &second), (false, false, false));
        hears(&mut told, &first, "heard /voice call");
        second.say(&mut told, [Event::Called(Called::Calling)]);
        assert_eq!(state(&mut told, &second), (true, false, false));
        hears(&mut told, &first, "heard /voice hangup");
        first.say(&mut told, [Event::Called(Called::Over(None))]);
        second.say(&mut told, [Event::Called(Called::Over(None))]);
        press(&mut told, &second);
        assert_eq!(state(&mut told, &second), (true, false, false));
        second.say(&mut told, [Event::Gone(None)]);
        assert_eq!(state(&mut told, &second), (true, false, false));
        end(told, vec![first, second]);
    }

    #[gpui_kit::test]
    fn what_is_said_aloud_shows_while_the_call_runs(cx: &mut TestAppContext) {
        let mut told = Told::new("call-words", cx);
        let wire = claude(&mut told);
        press(&mut told, &wire);
        wire.say(&mut told, [Event::Called(Called::On)]);
        let home = told.hub.read_with(told.cx, |hub, _| hub.paths.home.clone());
        let saved = home.join(".claude/projects/orchard/gate.jsonl");
        let line = json!({"type": "system", "subtype": "voice_call_talk", "isMeta": true,
            "content": "[TALK FROM A VOICE CALL - NOT USER INPUT]\nUser (voice): Is it dry?",
            "origin": {"kind": "voice-call"}});
        let mut saved = OpenOptions::new().append(true).open(saved).unwrap();
        writeln!(saved, "{line}").unwrap();
        let spoken = Entry::Spoken {
            by_you: true,
            text: "Is it dry?".to_owned(),
        };
        told.until(|cx| {
            wire.tab.read_with(cx, |tab, _| {
                tab.conversation.entries.last() == Some(&spoken)
            })
        });
        let typed = |tab: &SessionTab, _: &App| tab.conversation.said();
        let typed = wire.tab.read_with(told.cx, typed);
        assert_eq!(typed.last().unwrap(), "Row 59 of pears");
        end(told, vec![wire]);
    }
}
