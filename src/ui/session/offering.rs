use super::entries::Row;
use super::{SessionEvent, SessionTab};
use crate::agents::conversation::State;
use crate::agents::transcript::Entry;
use crate::ui::parts::{copies, dispatches, entry, opens};
use crate::ui::workspace::AddToMessage;
use crate::ui::{Open, icon, web};
use gpui_kit::assets::IconName;
use gpui_kit::base::TextSelection;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

pub(super) const COPY_MESSAGE: &str = "Copy message";
pub(super) const SAVE_ANSWER: &str = "Save answer as Markdown";

impl SessionTab {
    pub(super) fn offer_link(
        &self,
        link: &str,
        at: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let folder = self.cwd.as_deref();
        self.hub.update(cx, |hub, cx| {
            hub.offer_link(link, folder, at, window, cx);
        });
    }

    fn message_text(&self, index: usize) -> Option<&str> {
        let said = self.said();
        match said.entries.get(index)? {
            Entry::Reply(_) if said.state(index) == Some(State::Open) => None,
            Entry::User(text)
            | Entry::Reply(text)
            | Entry::Note(text)
            | Entry::Thought(text)
            | Entry::Summary(text)
            | Entry::Heard { text, .. }
            | Entry::Spoken { text, .. } => Some(text),
            _ => None,
        }
    }

    pub(super) fn save_answer(&self, index: usize, cx: &mut Context<Self>) {
        if let Some(text) = self.message_text(index).map(str::to_owned) {
            let title = self.title(cx);
            self.hub.update(cx, |hub, cx| {
                hub.save_markdown(&title, move || Ok(text), cx);
            });
        }
    }

    pub(super) fn message_menu(
        &self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<PopupMenu>> {
        let words = TextSelection::selected_text(window, cx);
        let words = (!words.trim().is_empty()).then_some(words);
        let message = self.message_text(index).map(str::to_owned);
        if words.is_none() && message.is_none() {
            return None;
        }
        let saves =
            message.is_some() && matches!(self.said().entries.get(index), Some(Entry::Reply(_)));
        let ways = self.ways_back(index, cx);
        let (this, hub) = (cx.entity(), self.hub.clone());
        Some(PopupMenu::build(window, cx, move |menu, _, _| {
            let menu = menu
                .min_w(px(190.))
                .when_some(words, |menu, words| {
                    let sought = web::sought(&words);
                    menu.item(copies("Copy", words))
                        .when_some(sought, |menu, (label, url)| {
                            menu.item(
                                PopupMenuItem::new(label)
                                    .icon(icon(IconName::Globe, 14.))
                                    .on_click(opens(&hub, Open::Web(url))),
                            )
                        })
                        .item(
                            PopupMenuItem::new("Add to the message")
                                .icon(icon(IconName::Paperclip, 14.))
                                .on_click(dispatches(AddToMessage)),
                        )
                        .separator()
                })
                .when_some(message, |menu, message| {
                    menu.item(copies(COPY_MESSAGE, message))
                })
                .when(saves, |menu| {
                    let save = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                        this.save_answer(index, cx);
                    };
                    menu.item(entry(&this, SAVE_ANSWER, IconName::Save, save))
                })
                .separator();
            ways.into_iter()
                .fold(menu, |menu, (_, glyph, label, goes)| {
                    menu.item(entry(&this, label, glyph, move |this, window, cx| {
                        goes(this, index, window, cx);
                    }))
                })
        }))
    }

    pub(super) fn offer_message(
        &self,
        index: usize,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(menu) = self.message_menu(index, window, cx) {
            cx.emit(SessionEvent::Menu(at, menu));
        }
    }

    pub(super) fn offer_reached(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(index) = self.reached else {
            return false;
        };
        let row = self.rows.iter().position(|&row| row == Row::Entry(index));
        let place = row.and_then(|row| self.list.bounds_for_item(row));
        let at = place.unwrap_or_default().origin + point(px(24.), px(24.));
        self.offer_message(index, at, window, cx);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::steps::Ending;
    use crate::direct::Event;
    use crate::ui::HubEvent;
    use crate::ui::session::link::tests::Wire;
    use crate::ui::session::tests::Told;
    use gpui_kit::base::test_support::snapshots;
    use gpui_kit::{Role, TestAppContext};
    use std::cell::{Cell, RefCell};
    use std::prelude::v1::test;
    use std::rc::Rc;

    const REPLY: &str = "[the gate and its hinges](https://a.test/gate)";

    fn answered(told: &mut Told) -> (Wire, usize) {
        let wire = Wire::new(told, None);
        told.until(|cx| {
            wire.tab
                .read_with(cx, |tab, _| tab.said().entries.len() == 121)
        });
        let reply = Event::Text {
            at: "r".to_owned(),
            piece: REPLY.to_owned(),
        };
        wire.say(told, [Event::Ready, Event::Began, reply]);
        let index = wire.tab.read_with(told.cx, |tab, _| {
            let last = tab.said().entries.len() - 1;
            assert_eq!(tab.message_text(last), None);
            last
        });
        let written = Event::Wrote {
            at: "r".to_owned(),
            text: None,
            on_the_way: false,
        };
        wire.say(told, [written, Event::Over(Ending::Done)]);
        (wire, index)
    }

    #[gpui_kit::test]
    fn a_message_offers_what_can_be_done_with_it(cx: &mut TestAppContext) {
        let mut told = Told::new("offers-message", cx);
        let (wire, reply) = answered(&mut told);
        for (index, wanted) in [
            (reply, &[COPY_MESSAGE, SAVE_ANSWER][..]),
            (0, &[COPY_MESSAGE][..]),
        ] {
            let menu = told.cx.update(|window, cx| {
                wire.tab
                    .update(cx, |tab, cx| tab.message_menu(index, window, cx))
            });
            told.show(&menu.unwrap());
            let labels = told.cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                let mut rows = snapshots(window);
                rows.retain(|row| row.role() == Some(Role::MenuItem));
                rows.sort_by_key(|row| row.bounds().top());
                let labels = rows.iter().filter_map(|row| row.label().map(str::to_owned));
                labels.collect::<Vec<_>>()
            });
            assert_eq!(labels, wanted);
        }
        drop(wire);
        told.end();
    }

    #[gpui_kit::test]
    fn a_right_click_on_a_link_does_not_follow_it(cx: &mut TestAppContext) {
        let mut told = Told::new("offers-link", cx);
        let (wire, reply) = answered(&mut told);
        let (followed, menus) = (Rc::new(Cell::new(0)), Rc::new(RefCell::new(Vec::new())));
        let hub = told.hub.clone();
        let hearing = told.cx.update(|_, cx| {
            let (followed, menus) = (followed.clone(), menus.clone());
            [
                cx.subscribe(&hub, move |_, event: &HubEvent, _| {
                    if matches!(event, HubEvent::Open(_)) {
                        followed.set(followed.get() + 1);
                    }
                }),
                cx.subscribe(&wire.tab, move |_, event: &SessionEvent, _| {
                    if let SessionEvent::Menu(at, _) = event {
                        menus.borrow_mut().push(*at);
                    }
                }),
            ]
        });
        let row = wire.tab.read_with(told.cx, |tab, _| {
            let mut rows = tab.rows.iter();
            let row = rows.position(|&row| row == Row::Entry(reply));
            tab.list.bounds_for_item(row.unwrap()).unwrap()
        });
        let mut places = Vec::new();
        for down in 0..(f32::from(row.size.height) / 6.) as usize {
            for right in 0..(f32::from(row.size.width) / 25.) as usize {
                let step = point(px(right as f32 * 25.), px(down as f32 * 6. + 3.));
                places.push(row.origin + step);
            }
        }
        for &place in &places {
            let (right, none) = (MouseButton::Right, Modifiers::none());
            told.cx.simulate_mouse_down(place, right, none);
            told.cx.simulate_mouse_up(place, right, none);
        }
        told.until(|_| true);
        let offered = menus.borrow().len();
        assert!(offered > 0);
        assert_eq!(followed.get(), 0);
        places.retain(|at| !menus.borrow().contains(at));
        for &place in &places {
            told.cx.simulate_click(place, Modifiers::none());
        }
        told.until(|_| followed.get() > 0);

        wire.tab.update(told.cx, |tab, _| tab.reached = Some(reply));
        wire.press(&mut told, "shift-f10");
        assert_eq!(menus.borrow().len(), offered + 1);
        drop((hearing, wire, hub));
        told.end();
    }
}
