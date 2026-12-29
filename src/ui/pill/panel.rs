use super::marks::{colour, face, marked_face};
use super::menu::PAUSES;
use super::order::{self, Group, Line, Mark, State};
use super::{Pill, View};
use crate::live::{Live, LiveSession};
use crate::system::local_time;
use crate::theme::{corner, ink, mono};
use crate::ui::motion::rise;
use crate::ui::parts::{HubExt, Pressed, chevron, chip, one_line, quiet, small_button, tip};
use crate::ui::requests::RequestCard;
use crate::ui::scroll::Scrolls;
use crate::ui::{Open, ago, empty, icon, now_ms, tool};
use beacon_core::Request;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::Input;
use gpui_kit::component::{
    Disableable, ElementExt, Selectable, Sizable, StyledExt, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

const ROW: Pixels = px(56.);
const LOW_ROW: Pixels = px(34.);
const BEFORE_WORDS: Pixels = px(56.);
const BORDERS: Pixels = px(2.);

struct Seen<'a> {
    live: &'a Live,
    query: &'a str,
    compact: bool,
}

pub fn found(text: &str, query: &str) -> StyledText {
    let low = text.to_lowercase();
    let mut places = query
        .split_whitespace()
        .filter(|_| low.len() == text.len())
        .flat_map(|word| {
            let word = word.to_lowercase();
            let places = low.match_indices(&word);
            places
                .map(|(at, found)| at..at + found.len())
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    places.sort_by_key(|place| (place.start, place.end));
    places.dedup_by(|next, known| {
        let joins = next.start <= known.end;
        if joins {
            known.end = known.end.max(next.end);
        }
        joins
    });
    let strong = HighlightStyle {
        font_weight: Some(FontWeight::BOLD),
        underline: Some(UnderlineStyle {
            thickness: px(1.),
            ..UnderlineStyle::default()
        }),
        ..HighlightStyle::default()
    };
    StyledText::new(text.to_owned())
        .with_highlights(places.into_iter().map(|place| (place, strong)))
}

pub fn progress((done, all): (u32, u32), color: Hsla, cx: &App) -> Div {
    div()
        .rounded_full()
        .overflow_hidden()
        .bg(ink(cx).outline)
        .child(
            div()
                .h_full()
                .rounded_full()
                .bg(color)
                .w(relative((done as f32 / all.max(1) as f32).min(1.))),
        )
}

impl Pill {
    pub(super) fn fitted(
        &self,
        content: Stateful<Div>,
        scrolls: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let (this, scroll) = (cx.weak_entity(), self.scroll.clone());
        content.on_prepaint(move |bounds, window, _| {
            window.on_next_frame(move |window, cx| {
                this.update(cx, |this, cx| {
                    let more = if scrolls {
                        scroll.max_offset().y.abs()
                    } else {
                        px(0.)
                    };
                    let wanted = (bounds.size.height + more).ceil() + BORDERS;
                    if this.beside.height != wanted {
                        this.beside.height = wanted;
                        this.arrange(false, window, cx);
                        cx.notify();
                    }
                })
                .ok();
            });
        })
    }

    pub(super) fn panel(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        let live = self.live(cx);
        self.places.clear();
        let (top, body, bottom) = match &self.view {
            View::Session(_) => self.opened(&live, cx),
            View::Alerts => (self.header(&live, cx), self.alerts(cx), None),
            View::List => {
                let rows = self.list(&live, cx);
                (self.header(&live, cx), rows, None)
            }
        };
        let hid = self.hid.clone().filter(|_| matches!(self.view, View::List));
        let panel = v_flex()
            .id("panel")
            .w_full()
            .max_h_full()
            .min_h_0()
            .overflow_hidden()
            .rounded(corner(14.))
            .bg(ink.surface)
            .border_1()
            .border_color(ink.outline_strong)
            .text_size(px(13.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(top)
            .when(self.mutes, |this| this.child(self.pauses(cx)))
            .when(self.is_filtering, |this| {
                this.child(
                    div()
                        .flex_shrink_0()
                        .p_2()
                        .border_b_1()
                        .border_color(ink.outline)
                        .child(Input::new(&self.filter).small().cleanable(true)),
                )
            })
            .child(
                v_flex()
                    .id("rows")
                    .min_h_0()
                    .scrolls_by(&self.scroll)
                    .within(corner(14.))
                    .children(body),
            )
            .children(bottom)
            .children(hid.map(|(key, title)| {
                h_flex()
                    .flex_shrink_0()
                    .px_4()
                    .py_2()
                    .gap_2()
                    .border_t_1()
                    .border_color(ink.outline)
                    .text_size(px(12.))
                    .text_color(ink.muted)
                    .child(one_line(format!("{title} is hidden until its next prompt")))
                    .child(small_button("undo-hide", "Undo").ghost().on_click(
                        cx.listener(move |this, _, _, cx| this.show_again(key.clone(), cx)),
                    ))
            }));
        rise("panel-in", 0, self.fitted(panel, true, cx)).into_any_element()
    }

    fn header(&self, live: &Live, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let hub = self.hub.read(cx);
        let now = now_ms();
        let fullest = hub
            .limits()
            .iter()
            .flat_map(|limits| limits.used_at(now))
            .max_by(|a, b| a.1.total_cmp(&b.1));
        let until = self.quiet_until(cx);
        let is_watched = hub.live.config.is_some();
        let bell = if until.is_some() {
            IconName::BellOff
        } else {
            IconName::Bell
        };
        let shows_alerts = matches!(self.view, View::Alerts);
        h_flex()
            .h(px(44.))
            .flex_shrink_0()
            .pl_4()
            .pr_2()
            .gap_1()
            .border_b_1()
            .border_color(ink.outline)
            .child(one_line(order::summary(live, self.queue_place(cx))).font_medium())
            .child(match fullest {
                Some((name, used)) => small_button("usage", format!("{used:.0}%"))
                    .ghost()
                    .tooltip(format!("{name} limit. Usage and history"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.go(Open::Usage, window, cx);
                    })),
                None => tool("usage", IconName::ChartColumn, "Usage and history")
                    .on_click(cx.listener(|this, _, window, cx| this.go(Open::Usage, window, cx))),
            })
            .when(self.stays(cx) && self.by_itself, |this| {
                this.child(
                    tool("unpin", IconName::Pin, "Hide until the next activity")
                        .on_click(cx.listener(|this, _, window, cx| this.turn(false, window, cx))),
                )
            })
            .when(is_watched, |this| {
                this.child(
                    tool("snooze-all", bell, "Snooze and sounds")
                        .selected(self.mutes)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.mutes = !this.mutes;
                            cx.notify();
                        })),
                )
            })
            .child(
                tool("alerts", IconName::RotateCcwClock, "Recent alerts")
                    .selected(shows_alerts)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.view = if shows_alerts {
                            View::List
                        } else {
                            View::Alerts
                        };
                        this.scroll.set_offset(Point::default());
                        cx.notify();
                    })),
            )
            .child(
                tool("open-lattice", IconName::AppWindow, "Open Lattice").on_click(
                    cx.listener(|this, _, window, cx| this.open_in_lattice(None, window, cx)),
                ),
            )
            .child(tool("settings", IconName::Settings, "Settings").on_click(
                cx.listener(|this, _, window, cx| this.go(Open::Preferences, window, cx)),
            ))
    }

    fn pauses(&self, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let until = self.quiet_until(cx);
        let sounds = self.hub.read(cx).settings.sounds;
        h_flex()
            .flex_shrink_0()
            .flex_wrap()
            .px_4()
            .py_2()
            .gap_1()
            .border_b_1()
            .border_color(ink.outline)
            .text_size(px(12.))
            .map(|this| match until {
                Some(until) => this
                    .child(one_line(format!("Snoozed until {}", local_time(until))))
                    .child(
                        small_button("end-snooze", "End snooze").on_click(cx.listener(
                            |this, _, _, cx| {
                                let session_id = None;
                                this.tell(Request::Unsnooze { session_id }, cx);
                            },
                        )),
                    ),
                None => this
                    .child(one_line("Snooze"))
                    .children(PAUSES.map(|(label, minutes)| {
                        small_button(label, label).ghost().on_click(cx.listener(
                            move |this, _, _, cx| {
                                this.mutes = false;
                                this.snooze_all(minutes, cx);
                                cx.notify();
                            },
                        ))
                    })),
            })
            .child(
                small_button("sounds", "Sounds")
                    .ghost()
                    .selected(sounds)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.hub
                            .change_settings(|settings| settings.sounds = !settings.sounds, cx);
                    })),
            )
    }

    fn alerts(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let ink = ink(cx);
        let entries = self.hub.read(cx).log.entries.clone();
        if entries.is_empty() {
            return vec![
                div()
                    .py_8()
                    .child(empty(IconName::Bell, "No alerts yet", "", None, cx))
                    .into_any_element(),
            ];
        }
        entries
            .into_iter()
            .enumerate()
            .map(|(at, entry)| {
                let session = entry
                    .session
                    .clone()
                    .filter(|id| self.known(id, cx).is_some());
                let title = format!("{} {}", entry.title, entry.what);
                h_flex()
                    .id(("alert", at))
                    .px_4()
                    .py_2()
                    .gap_3()
                    .items_start()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(div().truncate().child(title.trim_end().to_owned()))
                            .when(!entry.detail.is_empty(), |this| {
                                this.child(quiet(12., entry.detail.clone(), cx).truncate())
                            }),
                    )
                    .child(quiet(12., ago(entry.at_ms), cx).flex_shrink_0())
                    .when_some(session, |this, id| {
                        this.pressable(title, ink)
                            .cursor_pointer()
                            .hover(|style| style.bg(ink.raised))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_session(&id, window, cx);
                            }))
                    })
                    .into_any_element()
            })
            .collect()
    }

    fn list(&mut self, live: &Live, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let query = self.query(cx);
        let ended = std::mem::take(&mut self.ended);
        let groups = self.entries.groups(live, &ended, &query);
        let seen = Seen {
            live,
            query: &query,
            compact: self.hub.read(cx).settings.pill_compact,
        };
        let listed = groups
            .iter()
            .filter(|(group, _)| self.unfolds(*group, &query))
            .flat_map(|(_, sessions)| sessions)
            .map(|session| session.id.clone())
            .collect::<Vec<_>>();
        let mut rows = Vec::new();
        if query.is_empty() {
            for card in self.cards.clone() {
                let asker = self.asker(&card, &self.hub.read(cx).live, cx);
                if !listed.contains(&asker) {
                    self.places.push(Some(asker));
                    let ink = ink(cx);
                    rows.push(
                        div()
                            .border_b_1()
                            .border_color(ink.outline)
                            .child(card)
                            .into_any_element(),
                    );
                }
            }
        }
        let mut has_ended = false;
        let several = groups
            .iter()
            .filter(|(group, _)| !group.is_folded())
            .count()
            > 1;
        for (group, sessions) in &groups {
            has_ended |= *group == Group::Ended;
            let bulk = self.bulk(*group, sessions, live, cx);
            if group.is_folded() || several || bulk.is_some() {
                let count = match group {
                    Group::Ended if query.is_empty() => live.ended.max(sessions.len()),
                    _ => sessions.len(),
                };
                self.places.push(None);
                rows.push(
                    self.heading(*group, count, &query, cx)
                        .children(bulk)
                        .into_any_element(),
                );
            }
            if self.unfolds(*group, &query) {
                for session in sessions {
                    self.places.push(Some(session.id.clone()));
                    rows.push(self.row(session, *group, &seen, cx).into_any_element());
                }
            }
        }
        if !has_ended && live.ended > 0 && query.is_empty() {
            self.places.push(None);
            let heading = self.heading(Group::Ended, live.ended, &query, cx);
            rows.push(heading.into_any_element());
        }
        if rows.is_empty() {
            self.places.push(None);
            rows.push(self.nothing(&query, cx));
        }
        self.rows = listed;
        self.ended = ended;
        rows
    }

    fn unfolds(&self, group: Group, query: &str) -> bool {
        !group.is_folded() || !query.is_empty() || self.unfolded.contains(&group)
    }

    fn nothing(&self, query: &str, cx: &mut Context<Self>) -> AnyElement {
        v_flex()
            .py_8()
            .gap_2()
            .items_center()
            .text_color(ink(cx).muted)
            .map(|this| {
                if query.is_empty() {
                    this.child("No sessions yet")
                } else {
                    this.child("No matching sessions").child(
                        small_button("clear-filter", "Clear filter").on_click(cx.listener(
                            |this, _, window, cx| {
                                this.stop_filtering(window, cx);
                                cx.notify();
                            },
                        )),
                    )
                }
            })
            .into_any_element()
    }

    fn heading(
        &self,
        group: Group,
        count: usize,
        query: &str,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let ink = ink(cx);
        let row = h_flex()
            .id(group.label())
            .px_4()
            .pt_2()
            .pb_1()
            .gap_1()
            .text_size(px(11.5))
            .font_medium()
            .text_color(ink.muted);
        if !group.is_folded() {
            return row.child(one_line(group.label()));
        }
        let label = format!("{} ({count})", group.label());
        row.pressable(label.clone(), ink)
            .cursor_pointer()
            .hover(|style| style.text_color(ink.text))
            .child(chevron("fold", self.unfolds(group, query), 12.))
            .child(one_line(label))
            .on_click(cx.listener(move |this, _, _, cx| this.fold(group, cx)))
    }

    fn bulk(
        &self,
        group: Group,
        sessions: &[&LiveSession],
        live: &Live,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let picked = |wanted: &dyn Fn(&LiveSession) -> bool| {
            let sessions = sessions.iter().filter(|session| wanted(session));
            let sessions = sessions.map(|session| (*session).clone());
            Some(sessions.collect::<Vec<_>>()).filter(|sessions| sessions.len() > 1)
        };
        let seen = picked(&|session| group == Group::NeedsYou && order::can_acknowledge(session));
        let hidden = picked(&|session| group == Group::Idle && order::can_hide(session, live));
        if seen.is_none() && hidden.is_none() {
            return None;
        }
        Some(
            h_flex()
                .gap_1()
                .children(seen.map(|sessions| {
                    small_button("acknowledge-all", "Acknowledge all")
                        .ghost()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            for session in &sessions {
                                this.acknowledge(session, cx);
                            }
                        }))
                }))
                .children(hidden.map(|sessions| {
                    small_button("hide-finished", "Hide finished")
                        .ghost()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            for session in &sessions {
                                this.hide(session, cx);
                            }
                            this.hid = None;
                        }))
                })),
        )
    }

    pub(super) fn cards_of(&self, id: &str, cx: &App) -> Vec<Entity<RequestCard>> {
        let live = &self.hub.read(cx).live;
        let cards = self.cards.iter();
        let mut cards = cards
            .filter(|card| self.asker(card, live, cx) == id)
            .cloned()
            .collect::<Vec<_>>();
        cards.sort_by_key(|card| card.read(cx).id());
        cards
    }

    fn row(
        &self,
        session: &LiveSession,
        group: Group,
        seen: &Seen,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let ink = ink(cx);
        let state = match group {
            Group::Ended => State::Ended,
            _ => State::of(session),
        };
        let is_selected = self.selected.as_ref() == Some(&session.id);
        let is_quiet = order::is_snoozed(session);
        let asks = state == State::Asks && !is_quiet;
        let is_away = matches!(group, Group::Ended | Group::Hidden);
        let cards = self.cards_of(&session.id, cx);
        let first = self.cards.first().filter(|_| self.cards.len() > 1).cloned();
        let id = SharedString::from(session.id.clone());
        let lines = cards.iter().map(|card| {
            let id = id.clone();
            let open = cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.open_session(&id, window, cx);
            });
            let is_marked = first.as_ref() == Some(card);
            let line = card.update(cx, |card, cx| card.line(is_marked, open, cx));
            h_flex()
                .id(("request", card.read(cx).id()))
                .min_w_0()
                .flex_1()
                .child(line)
        });
        let mut lines = lines.collect::<Vec<_>>();
        let inline = (seen.compact && !lines.is_empty()).then(|| lines.remove(0));
        let small = if seen.compact { 20. } else { 28. };
        let badge = Mark {
            state,
            is_snoozed: is_quiet,
        };
        let picture = if seen.compact {
            div()
                .flex_shrink_0()
                .child(face(&session.id, state, small, cx))
        } else {
            marked_face(&session.id, badge, small, cx)
        };
        let title = found(&session.title, seen.query);
        let is_timed = matches!(order::line(session, group), Line::State(..));
        let time = order::running_ms(session, now_ms()).filter(|_| !is_timed);
        let time = time.map(|ms| quiet(11.5, order::clock(ms), cx).flex_shrink_0());
        let words = if seen.compact {
            h_flex()
                .flex_1()
                .min_w_0()
                .gap_2()
                .child(
                    div()
                        .min_w(px(60.))
                        .when(inline.is_some(), |this| this.max_w(relative(0.36)))
                        .when(inline.is_none(), |this| this.max_w(relative(0.58)))
                        .truncate()
                        .font_medium()
                        .child(title),
                )
                .map(|this| match inline {
                    Some(line) => this.child(line),
                    None => this
                        .child(self.told(session, group, seen, cx))
                        .children(self.phone(&session.id, cx))
                        .children(self.queued(session, cx))
                        .children(time),
                })
        } else {
            v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    h_flex()
                        .gap_2()
                        .child(one_line(title).font_medium())
                        .children(self.phone(&session.id, cx))
                        .children(self.bell(session, cx))
                        .children(self.queued(session, cx))
                        .children(time),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .text_size(px(12.))
                        .text_color(ink.muted)
                        .child(
                            div()
                                .flex_shrink_0()
                                .font_medium()
                                .child(found(&order::provider(session), seen.query)),
                        )
                        .children(
                            session
                                .account
                                .clone()
                                .map(|account| chip(account, cx).max_w(relative(0.3)).truncate()),
                        )
                        .child(
                            div()
                                .w(px(1.))
                                .h(px(10.))
                                .flex_shrink_0()
                                .bg(ink.outline_strong),
                        )
                        .child(self.told(session, group, seen, cx)),
                )
        };
        let (tinted, raised) = (ink.warning.opacity(0.07), ink.warning.opacity(0.11));
        let open = id.clone();
        v_flex()
            .id(id.clone())
            .relative()
            .pressable(session.title.clone(), ink)
            .aria_selected(is_selected)
            .cursor_pointer()
            .when(group == Group::Hidden, |this| this.opacity(0.6))
            .map(|this| match (asks, is_selected) {
                (true, false) => this.bg(tinted).hover(|style| style.bg(raised)),
                (true, true) => this.bg(raised),
                (false, true) => this.bg(ink.raised),
                (false, false) => this.hover(|style| style.bg(ink.raised)),
            })
            .when(is_selected, |this| {
                this.child(
                    div()
                        .absolute()
                        .left_0()
                        .top(px(8.))
                        .bottom(px(8.))
                        .w(px(3.))
                        .rounded_r(px(3.))
                        .bg(ink.text),
                )
            })
            .child(
                h_flex()
                    .h(if seen.compact { LOW_ROW } else { ROW })
                    .pl_4()
                    .pr_3()
                    .gap(px(if seen.compact { 8. } else { 12. }))
                    .child(picture)
                    .child(words)
                    .when(!seen.compact, |this| {
                        this.child(self.actions(session, group, seen.live, cx))
                    }),
            )
            .children(lines.into_iter().map(|line| {
                h_flex()
                    .pl(if seen.compact { px(44.) } else { BEFORE_WORDS })
                    .pr(px(10.))
                    .pb_2()
                    .child(line)
            }))
            .when(session.tasks.1 > 0 && !is_away && !seen.compact, |this| {
                let color = if asks { ink.warning } else { ink.muted };
                this.child(
                    progress(session.tasks, color, cx)
                        .absolute()
                        .left(BEFORE_WORDS)
                        .right(px(10.))
                        .bottom(px(3.))
                        .h(px(2.)),
                )
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_session(&open, window, cx);
            }))
    }

    fn told(&self, session: &LiveSession, group: Group, seen: &Seen, cx: &App) -> Div {
        let ink = ink(cx);
        let words = div().flex_1().min_w_0().truncate().text_size(px(12.));
        if let Some(text) = order::found_in(session, seen.query) {
            return words.text_color(ink.muted).child(found(&text, seen.query));
        }
        match order::line(session, group) {
            Line::Tasks(count, task) => words.text_color(ink.muted).child(
                format!("{count} {}", task.unwrap_or_default())
                    .trim_end()
                    .to_owned(),
            ),
            Line::Step(label, None) => words.text_color(ink.muted).child(label),
            Line::Step(label, Some(command)) => h_flex()
                .flex_1()
                .min_w_0()
                .gap_1p5()
                .text_size(px(12.))
                .text_color(ink.muted)
                .child(label)
                .child(one_line(command).font_family(mono(cx)).text_size(px(11.5))),
            Line::State(state, text) => {
                let until = self.snoozed_until(session, cx);
                let quiet = until.map(|until| format!("Snoozed until {}", local_time(until)));
                let is_plain = matches!(state, State::Ended | State::Failed);
                words
                    .text_color(match state {
                        State::Working | State::Starting => ink.muted,
                        state => colour(state, cx),
                    })
                    .map(|this| match quiet {
                        None if !is_plain => this.child(self.hub.read(cx).words_of(session, cx)),
                        quiet => this.child(quiet.unwrap_or(text)),
                    })
            }
        }
    }

    pub(super) fn snoozed_until(&self, session: &LiveSession, cx: &App) -> Option<u64> {
        let own = session.beacon.as_ref()?.snoozed_until_ms;
        own.filter(|until| *until > now_ms())
            .or_else(|| self.quiet_until(cx).filter(|_| order::is_snoozed(session)))
    }

    pub(super) fn phone(&self, id: &str, cx: &App) -> Option<Stateful<Div>> {
        let tab = self.hub.read(cx).on_call(None, cx)?;
        (tab.read(cx).id.as_deref() == Some(id)).then(|| {
            div()
                .id("on-call")
                .flex_shrink_0()
                .text_color(ink(cx).positive)
                .tooltip(tip("On a call"))
                .child(icon(IconName::Phone, 13.))
        })
    }

    fn bell(&self, session: &LiveSession, cx: &App) -> Option<Stateful<Div>> {
        let until = self.snoozed_until(session, cx)?;
        Some(
            div()
                .id("snoozed")
                .flex_shrink_0()
                .text_color(ink(cx).warning)
                .tooltip(tip(format!("Snoozed until {}", local_time(until))))
                .child(icon(IconName::BellOff, 13.)),
        )
    }

    fn queued(&self, session: &LiveSession, cx: &App) -> Option<Div> {
        let ink = ink(cx);
        let count = session.beacon.as_ref()?.queued.len();
        (count > 0).then(|| {
            h_flex()
                .flex_shrink_0()
                .gap_1()
                .text_size(px(11.))
                .text_color(ink.muted)
                .child(div().size(px(6.)).rounded_full().bg(ink.warning))
                .when(count > 1, |this| this.child(count.to_string()))
        })
    }

    pub(super) fn actions(
        &self,
        session: &LiveSession,
        group: Group,
        live: &Live,
        cx: &mut Context<Self>,
    ) -> Div {
        let row = h_flex().flex_shrink_0();
        let key = session.beacon.as_ref().map(|beacon| beacon.key.clone());
        if group == Group::Hidden {
            return row.children(key.map(|key| {
                small_button("show-again", "Show")
                    .ghost()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.show_again(key.clone(), cx);
                    }))
            }));
        }
        let [quiet, jump, hide] = [0; 3].map(|_| session.clone());
        let is_quiet = self.snoozed_until(session, cx).is_some();
        let can_hide = order::can_hide(session, live);
        row.when(is_quiet || order::can_snooze(session), |this| {
            let (glyph, words) = if is_quiet {
                (IconName::Bell, "End snooze")
            } else {
                (IconName::BellOff, "Snooze for 5 minutes")
            };
            this.child(
                tool("snooze", glyph, words).on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    if is_quiet {
                        this.resume(&quiet, cx);
                    } else {
                        this.snooze(&quiet, 5, cx);
                    }
                })),
            )
        })
        .when(group != Group::Ended, |this| {
            this.child(
                tool("jump", IconName::ExternalLink, "Jump to session").on_click(cx.listener(
                    move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.jump(&jump, window, cx);
                    },
                )),
            )
        })
        .when(key.is_some(), |this| {
            this.child(
                tool(
                    "hide",
                    IconName::Close,
                    if can_hide {
                        "Hide until its next prompt"
                    } else {
                        "Answer the request first"
                    },
                )
                .disabled(!can_hide)
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.hide(&hide, cx);
                })),
            )
        })
    }
}
