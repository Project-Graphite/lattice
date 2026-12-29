use super::marks::{colour, face, marked_face};
use super::order::{self, Group, Mark, State};
use super::panel::progress;
use super::{Pill, View};
use crate::files;
use crate::live::{Activity, Live, LiveSession};
use crate::system::local_time;
use crate::theme::{corner, ink, mono};
use crate::ui::parts::{Pressed, headline, one_line, plural, quiet, small_button, tip};
use crate::ui::scroll::Scrolls;
use crate::ui::session_details::SessionDetails;
use crate::ui::{Hub, heading, icon, tool};
use beacon_core::Request;
use beacon_core::prompts::PromptPath;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::{Disableable, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

const STEPS: usize = 6;

pub struct Opened {
    pub id: String,
    details: Entity<SessionDetails>,
    prompt: Entity<TextareaState>,
    is_whole: bool,
    said: Option<Result<&'static str, String>>,
    _sending: Option<Task<()>>,
    _prompt: Subscription,
}

fn way(path: PromptPath) -> &'static str {
    match path {
        PromptPath::AtTurnEnd => "Sends when the current turn finishes.",
        PromptPath::Wake => "Sends now and starts a turn.",
        PromptPath::Prefill => "Opens the session with the prompt typed in.",
        PromptPath::CopyAndJump => {
            "Copies the text and jumps to the session's window. Paste it there."
        }
    }
}

impl Opened {
    pub fn new(hub: Entity<Hub>, id: String, window: &mut Window, cx: &mut Context<Pill>) -> Self {
        let prompt = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 6)
                .submit_on_enter(true)
                .placeholder("Send a prompt")
        });
        let tab = hub.read(cx).tabs.get(&id).cloned();
        let details = cx.new(|cx| {
            let tab = tab.unwrap_or_else(WeakEntity::new_invalid);
            SessionDetails::new(hub, id.clone(), tab, cx)
        });
        Self {
            _prompt: cx.subscribe_in(&prompt, window, |this, _, event, window, cx| {
                if let InputEvent::PressEnter { shift: false, .. } = event {
                    this.send_prompt(window, cx);
                }
            }),
            id,
            details,
            prompt,
            is_whole: false,
            said: None,
            _sending: None,
        }
    }

    pub fn write(&self, window: &mut Window, cx: &mut Context<Pill>) {
        self.prompt
            .update(cx, |prompt, cx| prompt.focus(window, cx));
    }
}

impl Pill {
    fn send_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let View::Session(opened) = &mut self.view else {
            return;
        };
        let text = opened.prompt.read(cx).value().trim().to_owned();
        if text.is_empty() || opened._sending.is_some() {
            return;
        }
        let hub = self.hub.read(cx);
        if hub.runs_here(&opened.id, cx) {
            let id = opened.id.clone();
            let said = self.hub.update(cx, |hub, cx| hub.say_to(&id, text, cx));
            return self.sent(said.map(|_| None), window, cx);
        }
        let live = hub.live_session(&opened.id);
        let beacon = live.and_then(|live| live.beacon.clone());
        let Some((path, beacon)) = beacon.and_then(|beacon| Some((beacon.path?, beacon))) else {
            return;
        };
        let sending = hub.message(&beacon, path, text, cx);
        opened._sending = Some(cx.spawn_in(window, async move |this, cx| {
            let said = sending.await;
            this.update_in(cx, |this, window, cx| this.sent(said, window, cx))
                .ok();
        }));
        cx.notify();
    }

    fn sent(
        &mut self,
        said: Result<Option<&'static str>, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let View::Session(opened) = &mut self.view {
            opened._sending = None;
            if said.is_ok() {
                let prompt = opened.prompt.clone();
                prompt.update(cx, |prompt, cx| prompt.set_value("", window, cx));
            }
            opened.said = said.transpose();
        }
        cx.notify();
    }

    pub(super) fn opened(
        &self,
        live: &Live,
        cx: &mut Context<Self>,
    ) -> (Div, Vec<AnyElement>, Option<Div>) {
        let View::Session(opened) = &self.view else {
            return (div(), Vec::new(), None);
        };
        let Some(session) = self.known(&opened.id, cx) else {
            return (div(), Vec::new(), None);
        };
        let ink = ink(cx);
        let cards = self.cards_of(&session.id, cx).into_iter().map(|card| {
            div()
                .rounded(corner(10.))
                .border_1()
                .border_color(ink.outline_strong)
                .child(card)
        });
        let beacon = session.beacon.as_ref();
        let asked = beacon.and_then(|beacon| beacon.asks.clone()).map(|asks| {
            v_flex()
                .p_3()
                .rounded(corner(10.))
                .border_1()
                .border_color(ink.outline_strong)
                .child(asks)
                .child(quiet(12., "Answer it in the session's window", cx))
        });
        let command = beacon.and_then(|beacon| beacon.now.command.clone());
        let command = command
            .filter(|_| session.activity == Activity::Working)
            .map(|command| {
                v_flex().gap_1p5().child(heading("Running", cx)).child(
                    div()
                        .p_2()
                        .rounded(corner(8.))
                        .bg(ink.overlay)
                        .font_family(mono(cx))
                        .text_size(px(12.))
                        .line_clamp(6)
                        .child(beacon_core::redact(&command)),
                )
            });
        let is_whole = opened.is_whole;
        let steps = if is_whole { usize::MAX } else { STEPS };
        let (parts, all) = opened.details.update(cx, |details, cx| {
            (details.parts(steps, cx), details.steps())
        });
        let more = (!is_whole && all > STEPS).then(|| {
            small_button("earlier", format!("Show earlier ({})", all - STEPS))
                .ghost()
                .on_click(cx.listener(|this, _, _, cx| {
                    if let View::Session(opened) = &mut this.view {
                        opened.is_whole = true;
                        cx.notify();
                    }
                }))
        });
        let body = v_flex()
            .px_4()
            .py_4()
            .gap_4()
            .child(self.about(&session, cx))
            .children(cards)
            .children(asked)
            .children(command)
            .child(v_flex().gap_4().text_size(px(12.)).children(parts))
            .children(more.map(|more| h_flex().child(more)));
        (
            self.beside(&session, live, cx),
            vec![body.into_any_element()],
            self.prompt(opened, &session, cx),
        )
    }

    fn beside(&self, session: &LiveSession, live: &Live, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let faces = self
            .beside_ids(&session.id, cx)
            .into_iter()
            .filter_map(|id| {
                let other = self.known(&id, cx)?;
                let is_here = id == session.id;
                Some(
                    div()
                        .id(SharedString::from(format!("face-{id}")))
                        .pressable(other.title.clone(), ink)
                        .p(px(3.))
                        .rounded(corner(8.))
                        .border_1()
                        .border_color(if is_here {
                            ink.text
                        } else {
                            transparent_black()
                        })
                        .when(!is_here, |this| {
                            this.opacity(0.7).hover(|style| style.opacity(1.))
                        })
                        .cursor_pointer()
                        .tooltip(tip(other.title.clone()))
                        .child(face(&id, State::of(&other), 20., cx))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.open_session(&id, window, cx);
                        })),
                )
            });
        let id = session.id.clone();
        h_flex()
            .h(px(44.))
            .flex_shrink_0()
            .px_2()
            .gap_1()
            .border_b_1()
            .border_color(ink.outline)
            .child(
                tool("back", IconName::ChevronLeft, "Back").on_click(cx.listener(
                    |this, _, window, cx| {
                        window.focus(&this.focus, cx);
                        this.leave(window, cx);
                    },
                )),
            )
            .child(
                h_flex()
                    .id("faces")
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .scrolls()
                    .along(Axis::Horizontal)
                    .slim()
                    .children(faces.collect::<Vec<_>>()),
            )
            .child(
                tool("in-lattice", IconName::AppWindow, "Open in Lattice").on_click(cx.listener(
                    move |this, _, window, cx| {
                        this.open_in_lattice(Some(id.clone()), window, cx);
                    },
                )),
            )
            .child(self.actions(session, Group::of(session), live, cx))
    }

    fn about(&self, session: &LiveSession, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let state = State::of(session);
        let (done, all) = session.tasks;
        let line = match order::line(session, Group::of(session)) {
            order::Line::State(_, words) => words,
            _ => session.activity.label().to_lowercase(),
        };
        let badge = Mark {
            state,
            is_snoozed: order::is_snoozed(session),
        };
        let told = HighlightStyle::color(match state {
            State::Working => ink.muted,
            state => colour(state, cx),
        });
        let told = [(0..line.len(), told)];
        let took = order::running_ms(session, crate::ui::now_ms()).map(order::clock);
        let facts = [
            Some(line),
            took,
            session.cwd.as_deref().map(files::name),
            session.branch.clone(),
            session.account.clone(),
        ];
        let beacon = session.beacon.as_ref();
        let now = beacon.map(|beacon| beacon.now.clone()).unwrap_or_default();
        let fill = self.hub.read(cx).fill(&session.id);
        let meta = [
            session.model.clone(),
            now.mode,
            (now.helpers > 0).then(|| plural(now.helpers as usize, "subagent")),
            (now.background > 0).then(|| format!("{} in the background", now.background)),
            now.compacting.then(|| "compacting".to_owned()),
            fill.and_then(|fill| fill.percent())
                .map(|percent| format!("context {percent}%")),
        ];
        let joined = |parts: Vec<Option<String>>| {
            let parts = parts.into_iter().flatten().collect::<Vec<_>>();
            parts.join(" · ")
        };
        let meta = Some(joined(meta.to_vec())).filter(|meta| !meta.is_empty());
        let task = beacon.and_then(|beacon| beacon.now.task.clone());
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .gap_3()
                    .child(marked_face(&session.id, badge, 40., cx))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(headline(15., session.title.clone()).line_clamp(2))
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .font_medium()
                                    .child(order::provider(session)),
                            )
                            .child(
                                quiet(
                                    12.,
                                    StyledText::new(joined(facts.to_vec())).with_highlights(told),
                                    cx,
                                )
                                .truncate(),
                            ),
                    )
                    .children(self.phone(&session.id, cx)),
            )
            .when(all > 0, |this| {
                this.child(
                    v_flex()
                        .gap_1()
                        .text_size(px(12.))
                        .child(
                            h_flex()
                                .gap_1p5()
                                .child(quiet(12., format!("{done}/{all}"), cx))
                                .children(task.map(one_line)),
                        )
                        .child(progress(session.tasks, ink.text, cx).h(px(3.))),
                )
            })
            .children(meta.map(|meta| quiet(11.5, meta, cx)))
            .children(self.for_this_one(session, cx))
    }

    fn for_this_one(&self, session: &LiveSession, cx: &mut Context<Self>) -> Option<Div> {
        let row = h_flex().flex_wrap().gap_2().text_size(px(12.));
        if let Some(until) = self.snoozed_until(session, cx) {
            let quiet = session.clone();
            return Some(
                row.child(icon(IconName::BellOff, 13.))
                    .child(format!("Snoozed until {}", local_time(until)))
                    .child(
                        small_button("resume", "End snooze")
                            .on_click(cx.listener(move |this, _, _, cx| this.resume(&quiet, cx))),
                    ),
            );
        }
        let (seen, quiet) = (session.clone(), session.clone());
        let can_acknowledge = order::can_acknowledge(session);
        let can_snooze = order::can_snooze(session);
        (can_acknowledge || can_snooze).then(|| {
            row.when(can_acknowledge, |this| {
                this.child(
                    small_button("acknowledge", "Acknowledge")
                        .on_click(cx.listener(move |this, _, _, cx| this.acknowledge(&seen, cx))),
                )
            })
            .when(can_snooze, |this| {
                this.children([("Snooze 5 min", 5), ("Snooze 15 min", 15)].map(
                    |(label, minutes)| {
                        let quiet = quiet.clone();
                        small_button(label, label).on_click(cx.listener(move |this, _, _, cx| {
                            this.snooze(&quiet, minutes, cx);
                        }))
                    },
                ))
            })
        })
    }

    fn prompt(
        &self,
        opened: &Opened,
        session: &LiveSession,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let ink = ink(cx);
        let is_here = self.hub.read(cx).runs_here(&session.id, cx);
        let beacon = session.beacon.as_ref();
        let path = beacon.and_then(|beacon| beacon.path);
        if !is_here && path.is_none() {
            return None;
        }
        let queued = beacon
            .map(|beacon| beacon.queued.clone())
            .unwrap_or_default();
        let lost = beacon.and_then(|beacon| beacon.undelivered.clone());
        let (words, color) = match (&opened.said, lost, path) {
            (Some(Err(problem)), ..) => (problem.clone(), ink.danger),
            (Some(Ok(told)), ..) => ((*told).to_owned(), ink.muted),
            (_, Some(reason), _) => (format!("Not delivered: {reason}"), ink.danger),
            (_, _, Some(path)) if !is_here => (way(path).to_owned(), ink.muted),
            _ if session.activity == Activity::Working => {
                (way(PromptPath::AtTurnEnd).to_owned(), ink.muted)
            }
            _ => ("Sends now.".to_owned(), ink.muted),
        };
        let is_sending = opened._sending.is_some();
        let is_empty = opened.prompt.read(cx).value().trim().is_empty();
        Some(
            v_flex()
                .flex_shrink_0()
                .px_4()
                .py_3()
                .gap_2()
                .border_t_1()
                .border_color(ink.outline)
                .text_size(px(12.))
                .children(queued.into_iter().map(|(id, preview)| {
                    h_flex()
                        .gap_2()
                        .text_color(ink.muted)
                        .child(icon(IconName::Clock, 12.))
                        .child(one_line(preview))
                        .child(small_button(("cancel", id), "Cancel").ghost().on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.tell(Request::CancelPrompt { id }, cx);
                            }),
                        ))
                }))
                .child(Textarea::new(&opened.prompt).text_size(px(13.)))
                .child(
                    h_flex()
                        .gap_3()
                        .child(div().flex_1().min_w_0().text_color(color).child(words))
                        .child(
                            small_button("send", "Send")
                                .primary()
                                .loading(is_sending)
                                .disabled(is_sending || is_empty)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.send_prompt(window, cx);
                                })),
                        ),
                ),
        )
    }
}
