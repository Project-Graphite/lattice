use super::{BoardView, copying, placing};
use crate::board::{Holds, Kind, Spot};
use crate::gh;
use crate::ui::Open;
use crate::ui::parts::{HubExt, afterwards, copies, entry, spawn_then};
use crate::ui::session::{SessionEvent, SessionTab};
use gpui_kit::assets::IconName;
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::*;

pub(super) fn turns_all(is_folded: bool) -> (IconName, &'static str) {
    if is_folded {
        (IconName::ListChevronsUpDown, "Expand all")
    } else {
        (IconName::ListChevronsDownUp, "Collapse all")
    }
}

impl BoardView {
    pub(super) fn offer(
        &self,
        spot: Option<&Spot>,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this = cx.entity();
        let board = &self.kept.board;
        let card = spot.and_then(|spot| board.card(spot));
        let follows = card.and_then(|card| card.follows.as_ref());
        let sections = board.sections();
        let folds = |spot: &&Spot| {
            let mut sections = sections.iter();
            sections.any(|section| section.spot == **spot && section.can_fold())
        };
        let mut items = Vec::new();
        if let Some(commented) = spot.filter(|_| !self.is_earlier).cloned() {
            let write = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                this.comment_on(&commented, window, cx);
            };
            let glyph = IconName::MessageSquareText;
            items.push(afterwards(&this, "Comment", glyph, write));
        }
        items.extend(card.map(|card| copies("Copy card", copying::card(card))));
        let own = spot.map(Spot::section);
        let own = sections.iter().find(|one| Some(&one.spot) == own.as_ref());
        items.extend(own.and_then(|section| match section.holds {
            Holds::Question(_) => {
                let answer = self.kept.answer_to(&section.spot);
                Some(copies("Copy question", copying::section(section, answer)))
            }
            Holds::Picture(picture) => Some(match &picture.before {
                Some(before) => copies("Copy picture paths", format!("{before}\n{}", picture.file)),
                None => copies("Copy picture path", picture.file.clone()),
            }),
            _ => None,
        }));
        if let Some(opens) = spot.and_then(|spot| board.opens(spot)).cloned() {
            let (glyph, label) = (placing::glyph(&opens), placing::label(&opens));
            let open = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                this.open(&opens, cx);
            };
            items.push(entry(&this, label, glyph, open));
        }
        if let Some(id) = follows.and_then(|follows| follows.terminal) {
            let show = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                this.tab
                    .update(cx, |tab, cx| tab.open_from_board(&format!("tab:{id}"), cx))
                    .ok();
            };
            let glyph = IconName::SquareTerminal;
            items.push(entry(&this, "Show the terminal", glyph, show));
        }
        if let Some(number) = follows.and_then(|follows| follows.pull) {
            let label = format!("Open pull request #{number}");
            let open = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                this.open_pull(number, cx);
            };
            items.push(entry(&this, label, IconName::GitPullRequest, open));
        }
        if let Some(spot) = spot.filter(folds).cloned() {
            let (glyph, label) = match self.kept.fold_of(&spot) {
                Some(_) => (IconName::ChevronDown, "Expand"),
                None => (IconName::ChevronRight, "Collapse"),
            };
            let turn = move |this: &mut Self, _: &mut Window, cx: &mut Context<Self>| {
                this.turn(&spot, cx);
            };
            items.push(entry(&this, label, glyph, turn));
        }
        let all = self.can_fold().then(|| {
            let (glyph, label) = turns_all(self.kept.is_folded());
            entry(&this, label, glyph, |this, _, cx| this.turn_all(cx))
        });
        let whole = copies(
            "Copy board",
            copying::board(board, |spot| self.kept.answer_to(spot)),
        );
        let menu = PopupMenu::build(window, cx, move |menu, _, _| {
            let menu = match items.is_empty() {
                true => menu,
                false => items.into_iter().fold(menu, PopupMenu::item).separator(),
            };
            all.into_iter().chain([whole]).fold(menu, PopupMenu::item)
        });
        self.tab
            .update(cx, |_, cx| cx.emit(SessionEvent::Menu(at, menu)))
            .ok();
    }

    fn open_pull(&self, number: u64, cx: &mut Context<Self>) {
        let Some(tab) = self.tab.upgrade() else {
            return;
        };
        let tab = tab.read(cx);
        let (hub, folder) = (tab.hub.clone(), tab.cwd.clone());
        let looking = async move { gh::address(&gh::program(), &folder?, number) };
        spawn_then(cx, looking, move |_, address, cx| match address {
            Some(address) => hub.open(Open::Web(address), cx),
            None => hub.fail(format!("Couldn't find pull request #{number}"), cx),
        })
        .detach();
    }

    pub(super) fn spots(&self) -> Vec<Spot> {
        let sections = self.kept.board.sections();
        let spots = sections.iter().flat_map(|section| {
            let is_folded = self.kept.fold_of(&section.spot).is_some();
            let cards = if is_folded {
                Vec::new()
            } else {
                section.stops()
            };
            [section.spot.clone()].into_iter().chain(cards)
        });
        spots.collect()
    }

    pub(super) fn choose(&mut self, spot: Spot, cx: &mut Context<Self>) {
        if let Some(place) = self.places.borrow().get(&spot) {
            let (area, offset) = (self.scroll.bounds(), self.scroll.offset());
            let above = area.top() - (place.top() + offset.y);
            let below = place.bottom() + offset.y - area.bottom();
            let by = if above > px(0.) {
                above + px(8.)
            } else {
                -(below + px(8.)).max(px(0.))
            };
            if above > px(0.) || below > px(0.) {
                self.scroll.set_offset(point(offset.x, offset.y + by));
            }
        }
        self.chosen = Some(spot);
        cx.notify();
    }

    fn reach(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        let spots = self.spots();
        let known = self.chosen.take().filter(|chosen| spots.contains(chosen));
        if let Some(spot) = known.or_else(|| spots.into_iter().next()) {
            self.choose(spot, cx);
        }
    }

    pub(super) fn comment_here(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.focus.is_focused(window)
            && let Some(chosen) = self.chosen.clone()
        {
            self.comment_on(&chosen, window, cx);
        }
    }

    pub(super) fn pressed(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.focus.is_focused(window) {
            return;
        }
        let Keystroke { key, modifiers, .. } = &event.keystroke;
        let asks = key == "menu" || key == "f10" && modifiers.shift;
        if key == "enter" && modifiers.secondary(cx) && modifiers.number_of_modifiers() == 1 {
            if !self.is_earlier {
                self.send_answers(window, cx);
            }
            return cx.stop_propagation();
        }
        if modifiers.modified() && !asks {
            return;
        }
        if matches!(key.as_str(), "[" | "]") {
            self.step(key == "]", window, cx);
            return cx.stop_propagation();
        }
        if key == "escape" && self.is_earlier {
            self.leave_past(window, cx);
            return cx.stop_propagation();
        }
        let spots = self.spots();
        let chosen = self.chosen.clone();
        let at = chosen.as_ref();
        let at = at.and_then(|chosen| spots.iter().position(|spot| spot == chosen));
        let last = spots.len().saturating_sub(1);
        let to = match key.as_str() {
            "down" => at.map_or(0, |at| (at + 1).min(last)),
            "up" => at.map_or(0, |at| at.saturating_sub(1)),
            "home" => 0,
            "end" => last,
            _ => {
                let Some(chosen) = chosen else { return };
                let opens = self.kept.board.opens(&chosen).cloned();
                match key.as_str() {
                    "left" | "right" if chosen.kind == Kind::Picture && chosen.card.is_some() => {
                        self.nudge(&chosen, key == "right", cx);
                    }
                    "enter" | "space" if chosen.kind == Kind::Picture && chosen.card.is_some() => {
                        self.enlarge(&chosen, window, cx);
                    }
                    "left" if chosen.card.is_some() => self.choose(chosen.section(), cx),
                    "left" if self.kept.fold_of(&chosen).is_none() => self.turn(&chosen, cx),
                    "right" if self.kept.fold_of(&chosen).is_some() => self.turn(&chosen, cx),
                    "left" | "right" => {}
                    "enter" | "space" if chosen.kind == Kind::Question && chosen.card.is_some() => {
                        if !self.is_earlier {
                            self.answer_with(chosen, window, cx);
                        }
                    }
                    "enter" | "space"
                        if opens.is_some() && (key == "enter" || chosen.kind == Kind::Progress) =>
                    {
                        opens.iter().for_each(|opens| self.open(opens, cx));
                    }
                    "enter" | "space" if chosen.card.is_some() => self.turn_note(&chosen, cx),
                    "enter" | "space" => self.turn(&chosen, cx),
                    "escape" => {
                        self.chosen = None;
                        self.tab.update(cx, |tab, cx| tab.focus(window, cx)).ok();
                    }
                    _ if asks => {
                        let place = self.places.borrow().get(&chosen).copied();
                        let below = place.unwrap_or_default().bottom_left();
                        let at = below + self.scroll.offset();
                        self.offer(Some(&chosen), at, window, cx);
                    }
                    _ => return,
                }
                return cx.stop_propagation();
            }
        };
        if let Some(spot) = spots.into_iter().nth(to) {
            self.choose(spot, cx);
        }
        cx.stop_propagation();
    }
}

impl SessionTab {
    pub fn has_board(&self) -> bool {
        self.board.is_some() || !self.earlier.is_empty()
    }

    pub fn go_to_board(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.board.is_none() && self.past.is_none() {
            self.turn_board(cx);
        }
        let Some(board) = self.past.clone().or_else(|| self.board.clone()) else {
            return self.hub.say("This session has no board", cx);
        };
        let shown = board.read(cx);
        let is_in_use = shown.chosen.is_some() || self.remarks.writing().is_some();
        if is_in_use && shown.focus.contains_focused(window, cx) {
            return self.focus(window, cx);
        }
        if shown.kept.is_closed {
            self.turn_board(cx);
        }
        board.update(cx, |board, cx| board.reach(window, cx));
    }
}
