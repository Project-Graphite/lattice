use super::SessionTab;
use super::entries::Row;
use crate::agents::transcript::{self, Entry};
use crate::agents::{said, saved};
use crate::terminal::Find;
use crate::ui::find_box::{CLEAR, FindBox, Placed, does, tally};
use crate::ui::parts::after;
use gpui_kit::assets::IconName;
use gpui_kit::base::TextSelection;
use gpui_kit::component::input::{IndentInline, InputEvent, InputState, SelectAll};
use gpui_kit::*;
use regex::{Regex, RegexBuilder};
use std::collections::HashSet;

pub type Spot = (u64, Option<usize>);

pub struct Search {
    query: Entity<InputState>,
    wanted: Option<Regex>,
    in_steps: bool,
    near: Option<Spot>,
    pub places: Vec<Spot>,
    at: usize,
    is_landed: bool,
    placed: Placed,
    found: Option<Row>,
    is_unseen: bool,
    room: Pixels,
    rested: (usize, Pixels),
    _typed: Subscription,
    finding: Option<Task<()>>,
}

impl Search {
    pub fn spot(&self) -> Option<Spot> {
        self.places.get(self.at).copied()
    }

    fn finds(&self, entry: &Entry) -> bool {
        let wanted = self.wanted.as_ref();
        (self.in_steps || entry.is_said()) && wanted.is_some_and(|wanted| holds(entry, wanted))
    }
}

fn holds(entry: &Entry, wanted: &Regex) -> bool {
    match entry {
        Entry::User(text)
        | Entry::Reply(text)
        | Entry::Note(text)
        | Entry::Thought(text)
        | Entry::Heard { text, .. }
        | Entry::Spoken { text, .. }
        | Entry::Summary(text) => wanted.is_match(text),
        Entry::Step(step) => {
            let printed = step.outcome.as_ref().map(|outcome| &outcome.output);
            let words = [&step.name, &step.detail, printed.unwrap_or(&step.printed)];
            let changes = step.changes.iter();
            words.into_iter().any(|text| wanted.is_match(text))
                || changes.clone().any(|change| wanted.is_match(&change.path))
                || changes
                    .flat_map(|change| &change.parts)
                    .flat_map(|part| &part.lines)
                    .any(|line| wanted.is_match(&line.text))
        }
        Entry::Mark(_) | Entry::Picture(_) => false,
    }
}

impl SessionTab {
    fn search(&mut self, query: String, window: &mut Window, cx: &mut Context<Self>) {
        let query = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Find in conversation")
                .default_value(query)
        });
        let typed = cx.subscribe_in(&query, window, |this, _, event, _, cx| match event {
            InputEvent::Change => this.find_again(None, cx),
            InputEvent::PressEnter { shift, .. } => this.step(if *shift { 1 } else { -1 }, cx),
            _ => {}
        });
        self.search = Some(Search {
            query,
            wanted: None,
            in_steps: self.hub.read(cx).state.finds_in_steps,
            near: None,
            places: Vec::new(),
            at: 0,
            is_landed: false,
            placed: Placed::default(),
            found: None,
            is_unseen: false,
            room: px(0.),
            rested: (0, px(0.)),
            _typed: typed,
            finding: None,
        });
    }

    pub fn look_for(
        &mut self,
        query: String,
        place: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.leave_helper();
        self.search(query, window, cx);
        self.find_again(Some(place), cx);
        self.reading = true;
        self.follow(window, cx);
    }

    fn is_yours(&self, row: Row) -> bool {
        let Row::Entry(index) = row else {
            return false;
        };
        matches!(self.said().entries.get(index), Some(Entry::User(_)))
    }

    pub(super) fn go_up(&mut self, cx: &mut Context<Self>) {
        let top = self.list.logical_scroll_top();
        let top = top.item_ix + usize::from(top.offset_in_item > px(0.));
        let reached = self.reached_row();
        let until = reached.unwrap_or(top).min(self.rows.len());
        let is_yours = |&at: &usize| self.is_yours(self.rows[at]);
        let mut above = (0..until).rev();
        let mut below = (until..self.rows.len()).filter(|_| reached.is_none());
        if let Some(item_ix) = above.find(is_yours).or_else(|| below.find(is_yours)) {
            self.reach(item_ix);
            cx.notify();
        }
    }

    pub(super) fn go_down(&mut self, cx: &mut Context<Self>) {
        let top = self.list.logical_scroll_top().item_ix;
        let from = self.reached_row().unwrap_or(top) + 1;
        let below = (from..self.rows.len()).find(|&at| self.is_yours(self.rows[at]));
        match below {
            Some(item_ix) => self.reach(item_ix),
            None => {
                self.reached = None;
                self.list.set_follow_mode(FollowMode::Tail);
            }
        }
        cx.notify();
    }

    pub(super) fn reach(&mut self, item_ix: usize) {
        self.scroll_to_row(item_ix);
        self.reached = match self.rows[item_ix] {
            Row::Entry(index) => Some(index),
            Row::Steps(..) => None,
        };
    }

    fn reached_row(&self) -> Option<usize> {
        let reached = Row::Entry(self.reached?);
        self.rows.iter().position(|&row| row == reached)
    }

    pub(super) fn go_to_tools(
        &mut self,
        _: &IndentInline,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.tools.contains_focused(window, cx) {
            window.focus(&self.tools, cx);
        }
        window.focus_next(cx);
        if !self.tools.contains_focused(window, cx) {
            self.reached = None;
        }
        cx.notify();
        cx.stop_propagation();
    }

    fn scroll_to_row(&self, item_ix: usize) {
        self.list.scroll_to(ListOffset {
            item_ix,
            offset_in_item: px(0.),
        });
    }

    pub(super) fn open_find(&mut self, _: &Find, window: &mut Window, cx: &mut Context<Self>) {
        let selected = Some(TextSelection::selected_text(window, cx))
            .filter(|text| !text.trim().is_empty() && !text.contains('\n'));
        if self.search.is_none() {
            self.search(String::new(), window, cx);
        }
        if let Some(search) = &self.search {
            search.query.update(cx, |query, cx| {
                if let Some(selected) = &selected {
                    query.set_value(selected.clone(), window, cx);
                }
                query.focus(window, cx);
            });
            window.dispatch_action(Box::new(SelectAll), cx);
        }
        if selected.is_some() {
            self.find_again(None, cx);
        }
        cx.notify();
    }

    fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search = None;
        self.focus(window, cx);
        cx.notify();
    }

    fn nth_there(&self, index: usize) -> usize {
        let said = self.said();
        let before = (0..index).rev();
        before
            .take_while(|&at| said.place(at) == said.place(index))
            .count()
    }

    pub(super) fn is_at(&self, index: usize, (place, nth): Spot) -> bool {
        self.said().place(index) == Some(place)
            && match nth {
                Some(nth) => self.nth_there(index) == nth,
                None => self.shown_there(index) == Some(index),
            }
    }

    fn shown_there(&self, index: usize) -> Option<usize> {
        let said = self.said();
        let first = index - self.nth_there(index);
        let there =
            (first..said.entries.len()).take_while(|&at| said.place(at) == said.place(index));
        let mut shown = there.filter(|&at| !said.entries[at].is_hidden());
        let search = self.search.as_ref();
        shown
            .clone()
            .find(|&at| search.is_some_and(|search| search.finds(&said.entries[at])))
            .or_else(|| shown.next())
    }

    pub(super) fn line_found(&self, index: usize, text: &str) -> Option<usize> {
        let search = self.search.as_ref()?;
        let is_here = self.is_at(index, search.spot()?);
        let found = search.wanted.as_ref().filter(|_| is_here)?.find(text)?;
        Some(text[..found.start()].matches('\n').count())
    }

    fn holding(&self, search: &Search) -> Vec<Spot> {
        let entries = self.said().entries.iter().enumerate();
        entries
            .filter(|(_, entry)| search.finds(entry))
            .filter_map(|(at, _)| Some((self.said().place(at)?, Some(self.nth_there(at)))))
            .collect()
    }

    fn find_again(&mut self, wanted: Option<u64>, cx: &mut Context<Self>) {
        let Some(search) = &mut self.search else {
            return;
        };
        let query = search.query.read(cx).value().trim().to_owned();
        search.wanted = Some(regex::escape(&query))
            .filter(|query| !query.is_empty())
            .and_then(|query| {
                RegexBuilder::new(&query)
                    .case_insensitive(true)
                    .build()
                    .ok()
            });
        let in_steps = search.in_steps;
        let search = self.search.as_ref();
        let known = search.map_or_else(Vec::new, |search| self.holding(search));
        let saved = self.transcript(cx).filter(|_| self.helper_said().is_none());
        let database = self.hub.read(cx).paths.index();
        let finding = cx.background_spawn(async move {
            let agent = saved.as_ref().map(|(agent, ..)| *agent);
            let parts = saved.and_then(|(agent, path, _)| saved::parts(agent, &path).ok());
            let parts = parts.unwrap_or_default();
            let own = parts.last().map_or(0, |part| part.from);
            let held = known.iter().map(|&(place, _)| place);
            let held = held.collect::<HashSet<_>>();
            let mut places = known;
            for part in parts {
                let mut found = said::places(&database, &query, &part.path).unwrap_or_default();
                if let Some(agent) = agent.filter(|_| !in_steps) {
                    found = said::outside_steps(agent, &part.path, &found).unwrap_or_default();
                }
                let within = found.into_iter().map(|place| part.from + place);
                let within = within.filter(|place| *place < part.until && !held.contains(place));
                places.extend(within.map(|place| (place, None)));
            }
            places.sort_unstable();
            places.dedup();
            (places, wanted.map(|place| own + place))
        });
        if let Some(search) = &mut self.search {
            search.finding = Some(after(finding, cx, |this, (places, wanted), cx| {
                this.found(places, wanted, cx);
            }));
        }
    }

    fn found(&mut self, mut places: Vec<Spot>, wanted: Option<u64>, cx: &mut Context<Self>) {
        let wanted = wanted.map(|place| {
            let shown = (0..self.said().entries.len()).find(|&at| self.is_at(at, (place, None)));
            let spot = (place, shown.map(|at| self.nth_there(at)));
            if places.contains(&spot) {
                spot
            } else {
                (place, None)
            }
        });
        let Some(search) = &mut self.search else {
            return;
        };
        let near = search.near.take();
        search.at = match wanted {
            Some(spot) => places.binary_search(&spot).unwrap_or_else(|at| {
                places.insert(at, spot);
                at
            }),
            None => {
                let next = near.map(|near| places.partition_point(|spot| *spot < near));
                let last = places.len().saturating_sub(1);
                next.map_or(last, |next| next.min(last))
            }
        };
        search.places = places;
        (search.finding, search.is_landed) = (None, false);
        self.land(cx);
        cx.notify();
    }

    pub(super) fn land(&mut self, cx: &mut Context<Self>) {
        if self.read_to.is_none() {
            return;
        }
        let Some(search) = self.search.as_mut().filter(|search| !search.is_landed) else {
            return;
        };
        search.is_landed = true;
        let Some(spot) = search.spot() else {
            return;
        };
        if self.reveal(spot) {
            return cx.notify();
        }
        let Some((agent, path, _)) = self.transcript(cx) else {
            return;
        };
        let reading =
            cx.background_spawn(async move { (transcript::around(agent, &path, spot.0), path) });
        self._reading = Some(after(reading, cx, move |this, (read, path), cx| {
            this._reading = None;
            this.take_part(read, path);
            this.reveal(spot);
            cx.notify();
        }));
    }

    fn reveal(&mut self, spot: Spot) -> bool {
        let Some(index) = (0..self.said().entries.len()).find(|&index| self.is_at(index, spot))
        else {
            return false;
        };
        self.unfold(index);
        if self.said().entries[index].is_work() {
            self.opened.insert(self.keys[index].clone());
            self.arrange();
        }
        let row = Row::Entry(index);
        if let Some(item_ix) = self.rows.iter().position(|&known| known == row) {
            self.list.remeasure_items(item_ix..item_ix + 1);
            self.scroll_to_row(item_ix);
        }
        if let Some(search) = &mut self.search {
            search.found = Some(row);
            (search.is_unseen, search.room) = (true, px(0.));
        }
        true
    }

    fn come_clear(&mut self, has_moved: bool, cx: &mut Context<Self>) {
        let at = self.list.logical_scroll_top();
        let Some(search) = &mut self.search else {
            return;
        };
        let over = search.placed.get();
        let item_ix = self.rows.iter().position(|&row| Some(row) == search.found);
        let found = item_ix.and_then(|item_ix| self.list.bounds_for_item(item_ix));
        let is_covered = search.room > px(0.) || found.is_some_and(|it| it.intersects(&over));
        if std::mem::take(&mut search.is_unseen) {
            let clear = over.bottom() + CLEAR;
            let hidden = item_ix.filter(|_| found.is_some_and(|found| found.top() < clear));
            if let Some(item_ix) = hidden {
                search.room = clear - self.list.viewport_bounds().top();
                self.scroll_to_row(item_ix);
            }
        } else if let Some(item_ix) = item_ix.filter(|_| has_moved && is_covered) {
            (search.is_unseen, search.room) = (true, px(0.));
            self.scroll_to_row(item_ix);
            return cx.notify();
        } else if (at.item_ix, at.offset_in_item) != search.rested {
            let scrolled = search
                .room
                .min(-self.list.scroll_px_offset_for_scrollbar().y);
            self.list.scroll_by(-scrolled);
            search.room -= scrolled;
        } else {
            return;
        }
        let at = self.list.logical_scroll_top();
        if let Some(search) = &mut self.search {
            search.rested = (at.item_ix, at.offset_in_item);
        }
        cx.notify();
    }

    pub(super) fn room(&self) -> Pixels {
        self.search.as_ref().map_or(px(0.), |search| search.room)
    }

    pub(super) fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        if let Some(search) = self
            .search
            .as_mut()
            .filter(|search| !search.places.is_empty())
        {
            search.at = (search.at as isize + by).rem_euclid(search.places.len() as isize) as usize;
            search.is_landed = false;
        }
        self.land(cx);
        cx.notify();
    }

    fn include_steps(&mut self, cx: &mut Context<Self>) {
        let Some(search) = &mut self.search else {
            return;
        };
        search.in_steps = !search.in_steps;
        search.near = search.spot();
        let in_steps = search.in_steps;
        self.hub.update(cx, |hub, cx| {
            hub.state.finds_in_steps = in_steps;
            hub.save_state(cx);
        });
        self.find_again(None, cx);
        cx.notify();
    }

    pub(super) fn search_bar(&self, cx: &mut Context<Self>) -> Option<FindBox> {
        let search = self.search.as_ref()?;
        let count = search.places.len();
        let is_blank = search.query.read(cx).value().trim().is_empty();
        let told = match count {
            _ if is_blank => String::new(),
            0 if search.finding.is_some() => String::new(),
            _ => tally(search.at, count, usize::MAX),
        };
        let (this, placed) = (cx.weak_entity(), search.placed.clone());
        let is_moving = search.is_unseen || search.room > px(0.);
        Some(
            FindBox::new(&search.query, does(cx, Self::close_find))
                .told(told, false)
                .steps(
                    ["Previous match. Enter", "Next match. Shift+Enter"],
                    count > 1,
                    does(cx, |this, _, cx| this.step(-1, cx)),
                    does(cx, |this, _, cx| this.step(1, cx)),
                )
                .within(
                    IconName::Wrench,
                    match search.in_steps {
                        true => "Leave out tool calls",
                        false => "Search tool calls too",
                    },
                    search.in_steps,
                    does(cx, |this, _, cx| this.include_steps(cx)),
                )
                .placed(move |bounds, cx| {
                    let has_moved = placed.replace(bounds) != bounds;
                    if is_moving || has_moved {
                        let this = this.clone();
                        cx.defer(move |cx| {
                            this.update(cx, |this, cx| this.come_clear(has_moved, cx))
                                .ok();
                        });
                    }
                }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::steps::{Ending, Outcome, Step};
    use crate::ui::session::tests::Told;
    use gpui_kit::component::input::Enter;
    use gpui_kit::{TestAppContext, VisualTestContext, size};
    use serde_json::json;
    use std::fs;
    use std::io::Write as _;
    use std::prelude::v1::test;

    #[test]
    fn a_step_holds_what_it_ran_and_what_it_printed() {
        let mut step = Step::new("1", "Bash", &json!({ "command": "oil hinge" }));
        step.outcome = Some(Outcome {
            ending: Ending::Done,
            output: "The latch creaks".to_owned(),
            ..Outcome::default()
        });
        let step = Entry::Step(Box::new(step));
        let holds = |word: &str| holds(&step, &Regex::new(word).unwrap());
        assert!(holds("oil hinge") && holds("latch") && !holds("gate"));
    }

    #[gpui_kit::test]
    fn a_word_that_only_a_step_printed_is_found_and_unfolded(cx: &mut TestAppContext) {
        let mut told = Told::new("found-step", cx);
        let hub = told.hub.clone();
        hub.update(told.cx, |hub, _| hub.state.finds_in_steps = true);
        let path = hub.read_with(told.cx, |hub, _| hub.paths.home.clone());
        let path = path.join(".claude/projects/orchard/gate.jsonl");
        let spoken = |stopped: &str, content: serde_json::Value| json!({ "type": "assistant", "message": { "stop_reason": stopped, "content": content } });
        let mut file = fs::File::options().append(true).open(path).unwrap();
        for (id, printed) in [("1", "The hinge\nThe latch"), ("2", "The post")] {
            let ran = json!([{ "type": "tool_use", "id": id, "name": "Bash", "input": {} }]);
            let printed = json!([{ "type": "tool_result", "tool_use_id": id, "content": printed }]);
            let printed = json!({ "type": "user", "message": { "content": printed } });
            writeln!(file, "{}\n{printed}", spoken("tool_use", ran)).unwrap();
        }
        let reply = json!([{ "type": "text", "text": "It creaks" }]);
        writeln!(file, "{}", spoken("end_turn", reply)).unwrap();
        drop(file);
        let tab = told.cx.update(|window, cx| {
            cx.new(|cx| SessionTab::past(hub.clone(), "gate".to_owned(), window, cx))
        });
        told.show(&tab);
        told.cx
            .update(|window, cx| tab.update(cx, |tab, cx| tab.show(true, window, cx)));
        told.until(|cx| tab.read_with(cx, |tab, _| tab.said().entries.len() == 124));
        tab.read_with(told.cx, |tab, _| {
            assert!(!tab.rows.contains(&Row::Entry(121)));
        });
        told.cx.update(|window, cx| {
            tab.update(cx, |tab, cx| {
                tab.search("LATCH".to_owned(), window, cx);
                tab.find_again(None, cx);
            });
        });
        told.until(|cx| tab.read_with(cx, |tab, _| tab.rows.contains(&Row::Entry(121))));
        tab.read_with(told.cx, |tab, _| {
            assert_eq!(tab.search.as_ref().unwrap().places.len(), 1);
            assert_eq!(tab.line_found(121, "The hinge\nThe latch"), Some(1));
        });
        drop((tab, hub));
        told.end();
    }

    #[gpui_kit::test]
    fn tool_calls_are_searched_only_when_the_person_wants_it(cx: &mut TestAppContext) {
        let mut told = Told::new("found-without-steps", cx);
        let hub = told.hub.clone();
        let state = hub.read_with(told.cx, |hub, _| hub.paths.state.clone());
        let path = hub.read_with(told.cx, |hub, _| hub.paths.home.clone());
        let path = path.join(".claude/projects/orchard/gate.jsonl");
        let mut file = fs::File::options().append(true).open(path).unwrap();
        let ran =
            json!({ "type": "tool_use", "id": "1", "name": "Bash", "input": { "command": "oil" } });
        let text = |text: &str| json!({ "type": "text", "text": text });
        for (stopped, content) in [
            ("tool_use", json!([text("I look at the latch"), ran])),
            ("end_turn", json!([text("The latch is oiled")])),
        ] {
            let message = json!({ "stop_reason": stopped, "content": content });
            writeln!(
                file,
                "{}",
                json!({ "type": "assistant", "message": message })
            )
            .unwrap();
            let printed = json!([{ "type": "tool_result", "tool_use_id": "1", "content": "The latch creaks" }]);
            let printed = json!({ "type": "user", "message": { "content": printed } });
            if stopped == "tool_use" {
                writeln!(file, "{printed}").unwrap();
            }
        }
        drop(file);
        let tab = told.cx.update(|window, cx| {
            cx.new(|cx| SessionTab::past(hub.clone(), "gate".to_owned(), window, cx))
        });
        told.show(&tab);
        told.cx
            .update(|window, cx| tab.update(cx, |tab, cx| tab.show(true, window, cx)));
        told.until(|cx| tab.read_with(cx, |tab, _| tab.said().entries.len() == 124));
        let rows = tab.read_with(told.cx, |tab, _| tab.rows.clone());
        let finds = |told: &mut Told, count: usize| {
            told.until(|cx| {
                tab.read_with(cx, |tab, _| {
                    let search = tab.search.as_ref().unwrap();
                    search.finding.is_none() && search.places.len() == count
                })
            });
            tab.read_with(told.cx, |tab, _| {
                let search = tab.search.as_ref().unwrap();
                assert_eq!(search.found, Some(Row::Entry(123)));
            });
        };
        told.cx.update(|window, cx| {
            tab.update(cx, |tab, cx| {
                tab.search("latch".to_owned(), window, cx);
                tab.find_again(None, cx);
            });
        });
        finds(&mut told, 1);
        tab.read_with(told.cx, |tab, _| assert!(tab.rows == rows));
        for (count, in_steps) in [(3, true), (1, false), (3, true)] {
            tab.update(told.cx, |tab, cx| tab.include_steps(cx));
            finds(&mut told, count);
            let kept = crate::settings::load::<crate::settings::State>(&state).unwrap();
            assert_eq!(kept.finds_in_steps, in_steps);
        }
        tab.update(told.cx, |tab, cx| {
            tab.step(-1, cx);
            assert!(tab.search.as_ref().unwrap().found != Some(Row::Entry(123)));
            tab.include_steps(cx);
        });
        finds(&mut told, 1);
        drop((tab, hub));
        told.end();
    }

    #[gpui_kit::test]
    fn every_match_in_one_line_of_the_history_is_reached(cx: &mut TestAppContext) {
        let mut told = Told::new("found-beside", cx);
        let hub = told.hub.clone();
        let path = hub.read_with(told.cx, |hub, _| hub.paths.home.clone());
        let path = path.join(".claude/projects/orchard/gate.jsonl");
        let words = ["The post", "The hinge creaks", "The hinge is oiled"];
        let words = words.map(|text| json!({ "type": "text", "text": text }));
        let line = json!({ "type": "assistant", "message": { "stop_reason": "end_turn", "content": words } });
        let mut file = fs::File::options().append(true).open(path).unwrap();
        writeln!(file, "{line}").unwrap();
        drop(file);
        let tab = told.cx.update(|window, cx| {
            cx.new(|cx| SessionTab::past(hub.clone(), "gate".to_owned(), window, cx))
        });
        told.show(&tab);
        told.cx
            .update(|window, cx| tab.update(cx, |tab, cx| tab.show(true, window, cx)));
        told.until(|cx| tab.read_with(cx, |tab, _| tab.said().entries.len() == 124));
        let found = |tab: &SessionTab| tab.search.as_ref().unwrap().found;
        told.cx.update(|window, cx| {
            tab.update(cx, |tab, cx| {
                tab.search("hinge".to_owned(), window, cx);
                tab.find_again(None, cx);
            });
        });
        told.until(|cx| tab.read_with(cx, |tab, _| found(tab).is_some()));
        tab.update(told.cx, |tab, cx| {
            assert_eq!(tab.search.as_ref().unwrap().places.len(), 2);
            assert_eq!(found(tab), Some(Row::Entry(123)));
            tab.step(-1, cx);
            assert_eq!(found(tab), Some(Row::Entry(122)));
            assert_eq!(tab.line_found(121, "The post"), None);
            let place = tab.said().place(122).unwrap();
            assert!(tab.is_at(122, (place, None)) && !tab.is_at(121, (place, None)));
            tab.find_again(Some(place), cx);
        });
        told.cx.run_until_parked();
        tab.read_with(told.cx, |tab, _| {
            assert_eq!(tab.search.as_ref().unwrap().places.len(), 2);
            assert_eq!(found(tab), Some(Row::Entry(122)));
        });
        drop((tab, hub));
        told.end();
    }

    #[gpui_kit::test]
    fn a_found_message_is_shown_below_the_find_box(cx: &mut TestAppContext) {
        let mut told = Told::new("found-below", cx);
        let hub = told.hub.clone();
        let tab = told.cx.update(|window, cx| {
            cx.new(|cx| SessionTab::past(hub.clone(), "gate".to_owned(), window, cx))
        });
        told.show(&tab);
        told.cx
            .update(|window, cx| tab.update(cx, |tab, cx| tab.show(true, window, cx)));
        told.until(|cx| tab.read_with(cx, |tab, _| tab.said().entries.len() == 121));
        let top = |cx: &VisualTestContext| {
            tab.read_with(cx, |tab, _| {
                let at = tab.list.logical_scroll_top();
                (at.item_ix, at.offset_in_item, tab.list.viewport_bounds())
            })
        };
        let before = top(told.cx);
        told.cx.update(|window, cx| {
            tab.update(cx, |tab, cx| tab.open_find(&Find, window, cx));
        });
        told.cx.run_until_parked();
        assert_eq!(top(told.cx), before);
        told.cx.simulate_input("pears");
        told.until(|cx| {
            tab.read_with(cx, |tab, _| tab.search.as_ref().unwrap().places.len() == 60)
        });
        let press = |told: &mut Told, shift| {
            let secondary = false;
            told.cx.dispatch_action(Enter { secondary, shift });
            told.cx.run_until_parked();
        };
        let is_clear = |cx: &VisualTestContext| {
            tab.read_with(cx, |tab, _| {
                let search = tab.search.as_ref().unwrap();
                let row = tab.rows.iter().position(|&row| Some(row) == search.found);
                let found = tab.list.bounds_for_item(row.unwrap()).unwrap();
                let view = tab.list.viewport_bounds();
                assert!(found.top() >= search.placed.get().bottom(), "{found:?}");
                assert!(found.top() < view.bottom(), "{found:?}");
            });
        };
        for at in (0..60).rev() {
            press(&mut told, false);
            tab.read_with(told.cx, |tab, _| {
                let search = tab.search.as_ref().unwrap();
                assert_eq!(search.at, (at + 59) % 60);
                assert!(tab.is_at(
                    tab.said().entries.len() - 60 + search.at,
                    search.spot().unwrap()
                ));
            });
            is_clear(told.cx);
        }
        press(&mut told, true);
        tab.read_with(told.cx, |tab, _| assert!(tab.room() > px(0.)));
        for width in [700., 420., 1_200.] {
            told.cx.simulate_resize(size(px(width), px(600.)));
            told.cx.run_until_parked();
            is_clear(told.cx);
        }
        tab.update(told.cx, |tab, cx| {
            tab.list.scroll_by(px(200.));
            cx.notify();
        });
        told.cx.run_until_parked();
        tab.read_with(told.cx, |tab, _| assert_eq!(tab.room(), px(0.)));
        told.cx.simulate_keystrokes("escape");
        told.cx.run_until_parked();
        tab.read_with(told.cx, |tab, _| assert!(tab.search.is_none()));
        drop((tab, hub));
        told.end();
    }
}
