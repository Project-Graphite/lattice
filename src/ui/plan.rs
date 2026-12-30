use super::links::on_link;
use super::parts::{button, confirm, plural, small_button};
use super::remarks::{At, Remark, Remarking, Remarks, card, write};
use super::requests::RequestCard;
use super::session::SessionTab;
use super::unfinished::plan_key;
use super::viewer::media::linked;
use super::{Hub, HubEvent, icon, tool};
use crate::agents::Agent;
use crate::theme::ink;
use crate::ui::scroll::{Scrolled, Scrolls};
use gpui_kit::assets::IconName;
use gpui_kit::base::TextSelection;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::text::TextView;
use gpui_kit::component::{Disableable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;

const WIDE: f32 = 900.;

#[derive(Clone)]
pub enum By {
    Cards(Vec<WeakEntity<RequestCard>>),
    Terminal(WeakEntity<SessionTab>),
}

#[derive(Clone)]
pub struct Plan {
    pub text: String,
    agent: Agent,
    folder: Option<PathBuf>,
    by: By,
    approvals: Vec<(usize, String)>,
    takes_notes: bool,
    notes: Vec<Entity<Remark>>,
}

impl Plan {
    pub fn asked(text: String, agent: Agent, folder: Option<PathBuf>) -> Self {
        Self {
            text,
            agent,
            folder,
            by: By::Cards(Vec::new()),
            approvals: vec![(0, "Approve plan".to_owned())],
            takes_notes: true,
            notes: Vec::new(),
        }
    }

    pub fn in_terminal(text: String, folder: Option<PathBuf>, tab: WeakEntity<SessionTab>) -> Self {
        Self {
            by: By::Terminal(tab),
            approvals: Vec::new(),
            takes_notes: false,
            ..Self::asked(text, Agent::Claude, folder)
        }
    }

    pub fn join(&mut self, card: WeakEntity<RequestCard>) {
        if let By::Cards(cards) = &mut self.by {
            cards.push(card);
        }
    }

    pub fn say(&mut self, text: String, cx: &mut Context<Self>) {
        if self.text != text {
            self.text = text;
            cx.notify();
        }
    }

    pub fn offer(
        &mut self,
        approvals: Vec<(usize, String)>,
        takes_notes: bool,
        cx: &mut Context<Self>,
    ) {
        if self.approvals != approvals || self.takes_notes != takes_notes {
            self.approvals = approvals;
            self.takes_notes = takes_notes;
            cx.notify();
        }
    }

    fn note(&mut self, remark: Entity<Remark>, cx: &mut Context<Self>) {
        cx.observe(&remark, |this, remark, cx| {
            if remark.read(cx).is_dropped {
                this.notes.retain(|known| *known != remark);
            }
            cx.notify();
        })
        .detach();
        self.notes.push(remark);
        cx.notify();
    }

    #[cfg(test)]
    pub fn offered(&self) -> (Vec<usize>, bool) {
        let at = self.approvals.iter().map(|(at, _)| *at);
        (at.collect(), self.takes_notes)
    }

    pub fn title(&self) -> String {
        let mut lines = self.text.lines().map(|line| line.trim_start_matches('#'));
        let first = lines.find(|line| !line.trim().is_empty());
        first.map_or_else(
            || format!("Plan of {}", self.agent.name()),
            |first| format!("Plan: {}", first.trim()),
        )
    }
}

pub struct Judged;

pub struct PlanTab {
    hub: Entity<Hub>,
    pub plan: WeakEntity<Plan>,
    pub title: String,
    remarks: Remarks,
    chosen: Option<(String, Point<Pixels>)>,
    width: f32,
    scroll: ScrollHandle,
    page: Rc<Cell<Bounds<Pixels>>>,
    _kept: Subscription,
    _seen: Option<[Subscription; 2]>,
}

impl EventEmitter<Judged> for PlanTab {}

impl Remarking for PlanTab {
    fn remarks(&mut self) -> &mut Remarks {
        &mut self.remarks
    }

    fn collect(&mut self, remark: Entity<Remark>, cx: &mut Context<Self>) {
        self.plan.update(cx, |plan, cx| plan.note(remark, cx)).ok();
    }

    fn typed(&mut self, remark: &Entity<Remark>, cx: &mut Context<Self>) {
        self.hub.update(cx, |hub, cx| hub.keep_note(remark, cx));
    }
}

impl PlanTab {
    pub fn new(hub: Entity<Hub>, plan: WeakEntity<Plan>, cx: &mut Context<Self>) -> Self {
        let known = plan.upgrade();
        if let Some(plan) = &known {
            let kept = Self::kept_for(&hub, &plan.read(cx).text, cx);
            plan.update(cx, |plan, cx| {
                for remark in kept {
                    if !remark.read(cx).is_unfinished && !plan.notes.contains(&remark) {
                        plan.note(remark, cx);
                    }
                }
            });
        }
        Self {
            title: known
                .as_ref()
                .map(|plan| plan.read(cx).title())
                .unwrap_or_default(),
            _kept: cx.subscribe(&hub, |_, _, event, cx| {
                if matches!(event, HubEvent::NotesKept) {
                    cx.notify();
                }
            }),
            _seen: known.map(|plan| {
                let mut key = plan_key(&plan.read(cx).text);
                [
                    cx.observe(&plan, move |this, plan, cx| {
                        let now = plan_key(&plan.read(cx).text);
                        let before = std::mem::replace(&mut key, now);
                        this.hub
                            .update(cx, |hub, cx| hub.follow_plan(before, now, cx));
                        this.title = plan.read(cx).title();
                        cx.notify();
                    }),
                    cx.observe_release(&plan, |_, _, cx| cx.emit(Judged)),
                ]
            }),
            hub,
            plan,
            remarks: Remarks::default(),
            chosen: None,
            width: WIDE,
            page: Rc::default(),
            scroll: ScrollHandle::new(),
        }
    }

    fn kept_for(hub: &Entity<Hub>, text: &str, cx: &App) -> Vec<Entity<Remark>> {
        let key = Some(plan_key(text));
        let notes = hub.read(cx).notes();
        notes
            .filter(|remark| remark.read(cx).plan == key)
            .cloned()
            .collect()
    }

    fn forget(&self, notes: &[Entity<Remark>], cx: &mut Context<Self>) {
        self.hub.update(cx, |hub, cx| {
            for note in notes {
                hub.forget_note(note, cx);
            }
        });
    }

    fn send_notes(&self, cx: &mut Context<Self>) {
        let Some(plan) = self.plan.upgrade() else {
            return;
        };
        let plan = plan.read(cx);
        let sent = plan.notes.clone();
        let notes = plan.notes.iter();
        let notes = notes.map(|remark| remark.read(cx).told(None));
        let notes = notes.collect::<Vec<_>>().join("\n\n");
        let words = format!("Change the plan. These are my notes on it.\n\n{notes}");
        let is_sent = match plan.by.clone() {
            By::Cards(cards) => {
                let card = cards.iter().find_map(WeakEntity::upgrade);
                card.is_some_and(|card| card.update(cx, |card, cx| card.keep_planning(words, cx)))
            }
            By::Terminal(tab) => tab
                .update(cx, |tab, cx| tab.keep_planning(words, cx))
                .unwrap_or_default(),
        };
        if is_sent {
            self.forget(&sent, cx);
        }
    }

    fn approve(&self, at: usize, cx: &mut Context<Self>) {
        let Some(plan) = self.plan.upgrade() else {
            return;
        };
        match plan.read(cx).by.clone() {
            By::Cards(cards) => {
                if let Some(card) = cards.iter().find_map(WeakEntity::upgrade) {
                    card.update(cx, RequestCard::allow);
                }
            }
            By::Terminal(tab) => {
                tab.update(cx, |tab, cx| tab.choose_in_terminal(at, cx))
                    .ok();
            }
        }
    }

    fn ask_to_approve(
        &mut self,
        at: usize,
        count: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if count == 0 {
            return self.approve(at, cx);
        }
        confirm(
            &cx.entity(),
            "Approve the plan without your notes?",
            "Notes only go to the agent when it keeps planning".to_owned(),
            "Approve",
            move |this, _, cx| this.approve(at, cx),
            window,
            cx,
        );
    }

    fn choose(&self, at: Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        cx.defer_in(window, move |this, window, cx| {
            let words = TextSelection::selected_text(window, cx);
            let page = this.page.get();
            let at = at - page.origin;
            let left = at.x.min(page.size.width - px(120.)).max(px(0.));
            let top = (at.y + px(12.)).min(page.size.height - px(36.));
            this.chosen = (!words.trim().is_empty())
                .then(|| (words, point(left, top - this.scroll.offset().y)));
            cx.notify();
        });
    }

    fn write_on(&mut self, words: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.chosen = None;
        let plan = self.plan.upgrade();
        let plan = plan.map(|plan| plan_key(&plan.read(cx).text));
        let remark = cx.new(|_| Remark {
            plan,
            ..Remark::new(At::Plan, words)
        });
        write(self, remark, window, cx);
    }

    fn page(&self, plan: &Plan, cx: &mut Context<Self>) -> Div {
        let (hub, folder, page) = (self.hub.clone(), plan.folder.clone(), self.page.clone());
        div()
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .child(
                canvas(move |bounds, _, _| page.set(bounds), |_, (), _, _| {})
                    .absolute()
                    .size_full(),
            )
            .child(
                div()
                    .id("page")
                    .size_full()
                    .on_scroll(cx.listener(|this, _, _, cx| {
                        this.chosen = None;
                        cx.notify();
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.chosen = None;
                            cx.notify();
                        }),
                    )
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseUpEvent, window, cx| {
                            this.choose(event.position, window, cx);
                        }),
                    )
                    .scrolls_by(&self.scroll)
                    .child(
                        div()
                            .max_w(px(860.))
                            .mx_auto()
                            .px_6()
                            .py_5()
                            .text_size(px(self.hub.read(cx).settings.conversation_text_size))
                            .child(
                                TextView::markdown("plan", plan.text.clone())
                                    .image_source(|link| linked(link, None))
                                    .selectable(true)
                                    .on_link_click(on_link(hub, folder)),
                            ),
                    ),
            )
            .children(self.chosen.clone().map(|(words, at)| {
                div()
                    .absolute()
                    .left(at.x)
                    .top(at.y + self.scroll.offset().y)
                    .occlude()
                    .child(
                        small_button("note-on-words", "Write a note")
                            .primary()
                            .icon(icon(IconName::MessageSquareText, 12.))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.write_on(&words, window, cx);
                            })),
                    )
            }))
    }

    fn margin(&self, plan: &Plan, cx: &mut Context<Self>) -> Option<Scrolled<Stateful<Div>>> {
        let ink = ink(cx);
        let (view, writing) = (cx.weak_entity(), self.remarks.writing());
        let unfinished = Self::kept_for(&self.hub, &plan.text, cx);
        let unfinished = unfinished
            .iter()
            .filter(|remark| remark.read(cx).is_unfinished);
        let written = plan.notes.iter().chain(unfinished);
        let about =
            |remark: &Entity<Remark>| writing.filter(|writing| writing.read(cx).is_about(remark));
        let new = writing.filter(|_| written.clone().all(|remark| about(remark).is_none()));
        let rows = written
            .map(|remark| {
                let shown = about(remark).map_or_else(
                    || card(remark, &view, cx).into_any_element(),
                    |writing| writing.clone().into_any_element(),
                );
                (remark.read(cx).quote().to_owned(), shown)
            })
            .chain(new.map(|writing| {
                let quote = writing.read(cx).quote(cx).to_owned();
                (quote, writing.clone().into_any_element())
            }))
            .enumerate()
            .map(|(at, (quote, shown))| {
                v_flex()
                    .id(("note", at))
                    .flex_shrink_0()
                    .gap_1p5()
                    .when(!quote.is_empty(), |this| {
                        this.child(
                            div()
                                .pl_2()
                                .border_l_2()
                                .border_color(ink.outline_strong)
                                .text_size(px(12.5))
                                .text_color(ink.muted)
                                .line_clamp(3)
                                .child(quote),
                        )
                    })
                    .child(shown)
            })
            .collect::<Vec<_>>();
        (!rows.is_empty()).then(|| {
            v_flex()
                .id("notes")
                .flex_shrink_0()
                .scrolls()
                .gap_4()
                .p_4()
                .border_color(ink.outline)
                .map(|this| {
                    if self.width >= WIDE {
                        this.w(px(360.)).h_full().border_l_1()
                    } else {
                        this.w_full().max_h(relative(0.45)).border_t_1()
                    }
                })
                .children(rows)
        })
    }

    fn foot(&self, plan: &Plan, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let count = plan.notes.len();
        let quiet = |words: &'static str| div().text_color(ink.muted).child(words);
        let text = plan.text.clone();
        h_flex()
            .flex_shrink_0()
            .flex_wrap()
            .gap_2()
            .px_4()
            .py_3()
            .border_t_1()
            .border_color(ink.outline)
            .text_size(px(12.5))
            .when(count > 0, |this| {
                let notes = plural(count, "note");
                this.child(
                    button("send-notes", format!("Send {notes} and keep planning"))
                        .primary()
                        .disabled(!plan.takes_notes)
                        .on_click(cx.listener(|this, _, _, cx| this.send_notes(cx))),
                )
            })
            .children(plan.approvals.iter().enumerate().map(|(row, (at, words))| {
                let at = *at;
                button(("approve", at), words.clone())
                    .when(count == 0 && row == 0, ButtonVariants::primary)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.ask_to_approve(at, count, window, cx);
                    }))
            }))
            .when(plan.approvals.is_empty(), |this| {
                this.child(quiet("Approve in terminal"))
            })
            .child(
                button("note-on-all", "Write a note")
                    .ghost()
                    .on_click(cx.listener(|this, _, window, cx| this.write_on("", window, cx))),
            )
            .child(div().flex_1())
            .child(
                tool("copy-plan", IconName::Copy, "Copy the plan").on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                }),
            )
    }
}

impl Render for PlanTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (this, known) = (cx.weak_entity(), self.width);
        let measured = canvas(
            move |bounds, window, cx| {
                let width = f32::from(bounds.size.width);
                if width != known {
                    let this = this.clone();
                    window.defer(cx, move |_, cx| {
                        this.update(cx, |this, cx| {
                            this.width = width;
                            cx.notify();
                        })
                        .ok();
                    });
                }
            },
            |_, (), _, _| {},
        );
        let plan = self.plan.upgrade().map(|plan| plan.read(cx).clone());
        v_flex()
            .relative()
            .size_full()
            .child(measured.absolute().inset_0())
            .children(plan.as_ref().map(|plan| {
                let body = if self.width >= WIDE {
                    h_flex().items_stretch()
                } else {
                    v_flex()
                };
                body.flex_1()
                    .min_h_0()
                    .child(self.page(plan, cx))
                    .children(self.margin(plan, cx))
            }))
            .children(plan.map(|plan| self.foot(&plan, cx)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::direct::{Answer, claude};
    use crate::ui::requests::tests::plan_on;
    use crate::ui::session::tests::Told;
    use gpui_kit::TestAppContext;
    use serde_json::json;
    use std::cell::RefCell;
    use std::prelude::v1::test;
    use std::thread;
    use std::time::Duration;

    #[gpui_kit::test]
    fn notes_on_a_plan_go_back_to_the_agent(cx: &mut TestAppContext) {
        let mut told = Told::new("planned", cx);
        let hub = told.hub.clone();
        let answers = Rc::<RefCell<Vec<Answer>>>::default();
        let card = told.cx.update(|window, cx| {
            let mut asked = claude::asked(&json!({"tool": "ExitPlanMode", "input": {}}));
            asked.plan = Some("# Mend the gate\n\nOil the hinge\n".to_owned());
            let heard = answers.clone();
            let answer = Rc::new(move |answer, _: &mut App| heard.borrow_mut().push(answer));
            let about = (Agent::Codex, "gate".to_owned(), None);
            cx.new(|cx| RequestCard::here(hub.clone(), asked, about, answer, window, cx))
        });
        let plan = told.cx.read(|cx| plan_on(&card, cx)).unwrap().downgrade();
        let tab = told
            .cx
            .update(|_, cx| cx.new(|cx| PlanTab::new(hub.clone(), plan.clone(), cx)));
        told.show(&tab);
        assert_eq!(
            told.cx.read(|cx| tab.read(cx).title.clone()),
            "Plan: Mend the gate"
        );
        let write_note = |told: &mut Told, on: &str, words: &str| {
            told.cx
                .update(|window, cx| tab.update(cx, |tab, cx| tab.write_on(on, window, cx)));
            told.cx.run_until_parked();
            told.cx.simulate_input(words);
            told.cx.simulate_keystrokes("enter");
            told.cx.run_until_parked();
        };
        let notes = |told: &mut Told| {
            let plan = plan.upgrade().unwrap();
            plan.read_with(told.cx, |plan, _| plan.notes.clone())
        };
        write_note(&mut told, "Oil the hinge", "Both of them");
        write_note(&mut told, "", "Paint it last");
        write_note(&mut told, "gate", "Which one?");
        assert_eq!(notes(&mut told).len(), 3);
        let last = notes(&mut told).remove(2);
        last.update(told.cx, Remark::drop_it);
        told.cx.run_until_parked();
        assert_eq!(notes(&mut told).len(), 2);
        thread::sleep(Duration::from_millis(450));
        tab.update(told.cx, |tab, cx| tab.send_notes(cx));
        told.cx.run_until_parked();
        let message = "Change the plan. These are my notes on it.\n\n\
                       On this part of the plan:\n> Oil the hinge\n\nBoth of them\n\n\
                       On the whole plan:\nPaint it last";
        assert_eq!(
            answers.borrow_mut().pop(),
            Some(Answer::Deny {
                message: Some(message.to_owned()),
                stop: false,
            })
        );
        let is_judged = Rc::<Cell<bool>>::default();
        let heard = is_judged.clone();
        let _hearing = told
            .cx
            .update(|_, cx| cx.subscribe(&tab, move |_, _: &Judged, _| heard.set(true)));
        drop((card, last));
        told.cx.update(|_, _| {});
        told.cx.run_until_parked();
        assert!(is_judged.get());
        drop((tab, hub));
        told.end();
    }

    #[gpui_kit::test]
    fn notes_wait_for_their_plan_until_they_are_sent(cx: &mut TestAppContext) {
        let mut told = Told::new("noted-plan", cx);
        let hub = told.hub.clone();
        let asked = |text: &str, told: &mut Told| {
            let hub = hub.clone();
            told.cx.update(|_, cx| {
                let plan = cx.new(|_| Plan::asked(text.to_owned(), Agent::Codex, None));
                let tab = cx.new(|cx| PlanTab::new(hub, plan.downgrade(), cx));
                (plan, tab)
            })
        };
        let counted = |plan: &Entity<Plan>, told: &mut Told| {
            told.cx.read(|cx| {
                let plan = plan.read(cx);
                let kept = PlanTab::kept_for(&hub, &plan.text, cx);
                (plan.notes.len(), kept.len())
            })
        };
        let text = "# Mend the gate\n\nOil the hinge\n";
        let (plan, tab) = asked(text, &mut told);
        told.show(&tab);
        for (on, words, key) in [
            ("Oil the hinge", "Both", "escape"),
            ("", "Paint it last", "enter"),
        ] {
            told.cx
                .update(|window, cx| tab.update(cx, |tab, cx| tab.write_on(on, window, cx)));
            told.cx.run_until_parked();
            told.cx.simulate_input(words);
            told.cx.run_until_parked();
            told.cx.simulate_keystrokes(key);
            told.cx.run_until_parked();
        }
        assert_eq!(counted(&plan, &mut told), (1, 2));
        tab.update(told.cx, |tab, cx| tab.send_notes(cx));
        told.cx.run_until_parked();
        assert_eq!(counted(&plan, &mut told), (1, 2));
        drop((plan, tab));
        let (other, empty) = asked("# Mend the fence", &mut told);
        told.show(&empty);
        assert_eq!(counted(&other, &mut told), (0, 0));
        hub.update(told.cx, |hub, cx| {
            hub.notes.clear();
            hub.bring_notes(cx);
        });
        let (plan, tab) = asked(text, &mut told);
        assert_eq!(counted(&plan, &mut told), (1, 2));
        told.show(&tab);
        plan.update(told.cx, |plan, cx| plan.say("# Mend it".to_owned(), cx));
        told.cx.run_until_parked();
        assert_eq!(counted(&plan, &mut told), (1, 2));
        let notes = plan.read_with(told.cx, |plan, _| plan.notes.clone());
        tab.update(told.cx, |tab, cx| tab.forget(&notes, cx));
        assert_eq!(counted(&plan, &mut told), (1, 1));
        drop((plan, tab, other, empty, notes, hub));
        told.end();
    }
}
