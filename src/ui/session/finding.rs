use super::SessionTab;
use super::entries::Row;
use crate::agents::transcript::{self, Entry};
use crate::agents::{said, saved};
use crate::terminal::Find;
use crate::theme::ink;
use crate::ui::parts::after;
use crate::ui::{icon, tool};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Escape, IndentInline, Input, InputEvent, InputState, SelectAll};
use gpui_kit::component::{Disableable, Sizable, h_flex};
use gpui_kit::*;
use regex::{Regex, RegexBuilder};

pub type Spot = (u64, Option<usize>);

pub struct Search {
    query: Entity<InputState>,
    wanted: Option<Regex>,
    pub places: Vec<Spot>,
    at: usize,
    is_landed: bool,
    _typed: Subscription,
    finding: Option<Task<()>>,
}

impl Search {
    pub fn spot(&self) -> Option<Spot> {
        self.places.get(self.at).copied()
    }
}

fn holds(entry: &Entry, wanted: &Regex) -> bool {
    match entry {
        Entry::User(text)
        | Entry::Reply(text)
        | Entry::Note(text)
        | Entry::Thought(text)
        | Entry::Heard { text, .. }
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
                .placeholder("Find in this conversation")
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
            places: Vec::new(),
            at: 0,
            is_landed: false,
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

    fn reach(&mut self, item_ix: usize) {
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
        if self.search.is_none() {
            self.search(String::new(), window, cx);
        }
        if let Some(search) = &self.search {
            search.query.update(cx, |query, cx| query.focus(window, cx));
            window.dispatch_action(Box::new(SelectAll), cx);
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
                None => !self.said().entries[index].is_hidden(),
            }
    }

    pub(super) fn line_found(&self, index: usize, text: &str) -> Option<usize> {
        let search = self.search.as_ref()?;
        let is_here = self.is_at(index, search.spot()?);
        let found = search.wanted.as_ref().filter(|_| is_here)?.find(text)?;
        Some(text[..found.start()].matches('\n').count())
    }

    fn holding(&self, wanted: &Regex) -> Vec<Spot> {
        let entries = self.said().entries.iter().enumerate();
        entries
            .filter(|(_, entry)| holds(entry, wanted))
            .filter_map(|(at, entry)| {
                let nth = entry.is_hidden().then(|| self.nth_there(at));
                Some((self.said().place(at)?, nth))
            })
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
        let known = search.wanted.clone();
        let known = known.map_or_else(Vec::new, |words| self.holding(&words));
        let saved = self.transcript(cx).filter(|_| self.helper_said().is_none());
        let database = self.hub.read(cx).paths.index();
        let finding = cx.background_spawn(async move {
            let parts = saved.and_then(|(agent, path, _)| saved::parts(agent, &path).ok());
            let parts = parts.unwrap_or_default();
            let own = parts.last().map_or(0, |part| part.from);
            let mut places = known;
            for part in parts {
                let found = said::places(&database, &query, &part.path).unwrap_or_default();
                let within = found.into_iter().map(|place| part.from + place);
                let within = within.filter(|place| *place < part.until);
                places.extend(within.map(|place| (place, None)));
            }
            places.sort_unstable();
            places.dedup();
            (places, wanted.map(|place| (own + place, None)))
        });
        if let Some(search) = &mut self.search {
            search.finding = Some(after(finding, cx, |this, (places, wanted), cx| {
                this.found(places, wanted, cx);
            }));
        }
    }

    fn found(&mut self, places: Vec<Spot>, wanted: Option<Spot>, cx: &mut Context<Self>) {
        let Some(search) = &mut self.search else {
            return;
        };
        let last = places.len().saturating_sub(1);
        (search.places, search.at) = match wanted.map(|place| places.binary_search(&place)) {
            Some(Ok(at)) => (places, at),
            Some(Err(_)) => (wanted.into_iter().collect(), 0),
            None => (places, last),
        };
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
        let folded = self.rows.iter().find_map(|row| match *row {
            Row::Steps(from, to) => (from..to).contains(&index).then_some(from),
            Row::Entry(_) => None,
        });
        if let Some(from) = folded {
            self.opened.insert(from);
            self.arrange();
        }
        if let Some(item_ix) = self.rows.iter().position(|&row| row == Row::Entry(index)) {
            self.list.remeasure_items(item_ix..item_ix + 1);
            self.scroll_to_row(item_ix);
        }
        true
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

    pub(super) fn search_bar(&self, cx: &mut Context<Self>) -> Option<Div> {
        let ink = ink(cx);
        let search = self.search.as_ref()?;
        let count = search.places.len();
        let is_blank = search.query.read(cx).value().trim().is_empty();
        let step = |id, glyph, tip, by| {
            tool(id, glyph, tip)
                .small()
                .disabled(count < 2)
                .on_click(cx.listener(move |this, _, _, cx| this.step(by, cx)))
        };
        Some(
            h_flex()
                .flex_shrink_0()
                .px_3()
                .py_1()
                .gap_2()
                .border_b_1()
                .border_color(ink.outline)
                .bg(ink.surface)
                .text_size(px(13.))
                .on_action(cx.listener(|this, _: &Escape, window, cx| this.close_find(window, cx)))
                .child(icon(IconName::Search, 14.).text_color(ink.muted))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Input::new(&search.query).appearance(false).small()),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_color(ink.muted)
                        .child(match count {
                            _ if is_blank => String::new(),
                            0 if search.finding.is_some() => String::new(),
                            0 => "Nothing found".to_owned(),
                            _ => format!("{} of {count}", search.at + 1),
                        }),
                )
                .child(step(
                    "earlier",
                    IconName::ArrowUp,
                    "The one before. Enter",
                    -1,
                ))
                .child(step(
                    "later",
                    IconName::ArrowDown,
                    "The next one. Shift+Enter",
                    1,
                ))
                .child(
                    tool("end-search", IconName::Close, "Stop looking. Esc")
                        .small()
                        .on_click(cx.listener(|this, _, window, cx| this.close_find(window, cx))),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::steps::{Ending, Outcome, Step};
    use crate::ui::session::tests::Told;
    use gpui_kit::TestAppContext;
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
}
