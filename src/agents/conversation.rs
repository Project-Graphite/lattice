use super::steps::{Ending, Outcome, Step};
use super::transcript::{Entry, STOPPED, Transcript, end_steps};
use crate::direct::Event;
use std::collections::{HashMap, HashSet};

const CUT: &str = "The answer was cut off here";
const IMAGE: &str = "[Image #";
const NOT_SAVED: u64 = u64::MAX;
const SHORTENED: &str = "<truncated ";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    Sending,
    Open,
    Over,
}

#[derive(Clone, Debug)]
struct Live {
    key: String,
    state: State,
}

#[derive(Default)]
pub struct Conversation {
    pub entries: Vec<Entry>,
    pub truncated: bool,
    places: Vec<u64>,
    times: HashMap<u64, u64>,
    live: Vec<Live>,
    gone: HashSet<String>,
    numbers: HashMap<String, String>,
    since: usize,
}

pub fn without_images(text: &str) -> String {
    let mut text = text.to_owned();
    while let Some(at) = text.find(IMAGE)
        && let Some(end) = text[at..].find(']')
    {
        text.replace_range(at..=at + end, " ");
    }
    text.trim().to_owned()
}

fn words(text: &str) -> String {
    let text = without_images(text);
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_text(piece: &str, saved: &str) -> bool {
    piece == saved
        || saved
            .split_once(SHORTENED)
            .is_some_and(|(start, _)| !start.is_empty() && piece.starts_with(start.trim_end()))
}

fn is_numbered(piece: &Step, saved: &Step) -> bool {
    saved.id.parse::<u64>().is_ok()
        && piece.id.parse::<u64>().is_err()
        && piece.name == saved.name
        && (piece.detail == saved.detail || saved.detail.contains(SHORTENED))
}

fn is_same(live: &Live, piece: &Entry, saved: &Entry) -> bool {
    match (piece, saved) {
        (Entry::Step(piece), Entry::Step(saved)) => {
            !piece.id.is_empty() && piece.id == saved.id || is_numbered(piece, saved)
        }
        (Entry::Thought(piece), Entry::Thought(saved)) => {
            !live.key.is_empty() || words(piece) == words(saved)
        }
        (Entry::User(piece), Entry::User(saved)) => is_text(&words(piece), &words(saved)),
        (Entry::Reply(piece) | Entry::Note(piece), Entry::Reply(saved) | Entry::Note(saved)) => {
            let (piece, saved) = (words(piece), words(saved));
            is_text(&piece, &saved)
                || live.state == State::Open && !piece.is_empty() && saved.starts_with(&piece)
        }
        _ => false,
    }
}

fn join(piece: Entry, saved: &mut Entry, numbers: &mut HashMap<String, String>) {
    match (saved, piece) {
        (Entry::Step(saved), Entry::Step(mut piece))
            if piece.id == saved.id && saved.outcome.is_some() =>
        {
            piece.learn(std::mem::take(saved));
            **saved = *piece;
        }
        (Entry::Step(saved), Entry::Step(piece)) if piece.id == saved.id => saved.learn(*piece),
        (Entry::Step(saved), Entry::Step(piece)) => {
            let outcome = saved.outcome.take();
            numbers.insert(piece.id.clone(), saved.id.clone());
            saved.learn(*piece);
            if let Some(outcome) = outcome {
                saved.end(outcome);
            }
        }
        (
            Entry::User(saved) | Entry::Reply(saved) | Entry::Thought(saved),
            Entry::User(piece) | Entry::Reply(piece) | Entry::Thought(piece),
        ) if saved.contains(SHORTENED) => *saved = piece,
        _ => {}
    }
}

impl Conversation {
    fn saved(&self) -> usize {
        self.places.len()
    }

    pub fn place(&self, index: usize) -> Option<u64> {
        let place = self.places.get(index).copied();
        place.filter(|&place| place != NOT_SAVED)
    }

    pub fn at_ms(&self, index: usize) -> Option<u64> {
        self.times.get(&self.place(index)?).copied()
    }

    pub fn state(&self, index: usize) -> Option<State> {
        let live = self.live.get(index.checked_sub(self.saved())?)?;
        Some(live.state)
    }

    pub fn is_live(&self) -> bool {
        !self.live.is_empty()
    }

    pub fn take(&mut self, transcript: Transcript) {
        let Transcript {
            entries,
            places,
            times,
            outcomes,
            from_the_start,
            truncated,
            ..
        } = transcript;
        if from_the_start {
            self.truncated = truncated;
            self.start_over();
        }
        self.times.extend(times);
        let first = if from_the_start {
            entries
                .iter()
                .rposition(|entry| matches!(entry, Entry::User(_)))
                .unwrap_or(entries.len())
        } else {
            0
        };
        if from_the_start {
            self.since = first;
        }
        let mut pieces = self.entries.split_off(self.saved());
        for (at, (entry, place)) in entries.into_iter().zip(places).enumerate() {
            if at < first {
                self.keep(entry, place);
            } else {
                self.settle(entry, place, &mut pieces);
            }
        }
        self.entries.append(&mut pieces);
        end_steps(&mut self.entries, outcomes);
    }

    pub fn said(&self) -> Vec<String> {
        let said = self.entries.iter().filter_map(|entry| match entry {
            Entry::User(text) => Some(text.clone()),
            _ => None,
        });
        said.collect()
    }

    pub fn answer(&self) -> Option<&str> {
        let since = self.entries.iter().rev();
        let mut since = since.take_while(|entry| !matches!(entry, Entry::User(_)));
        since.find_map(|entry| match entry {
            Entry::Reply(text) => Some(text.as_str()),
            _ => None,
        })
    }

    pub fn last_reply(&self) -> Option<&str> {
        self.entries.iter().rev().find_map(|entry| match entry {
            Entry::Reply(text) => Some(text.as_str()),
            _ => None,
        })
    }

    pub fn turn(&self) -> usize {
        self.entries[..self.saved()]
            .iter()
            .rposition(|entry| matches!(entry, Entry::User(_)))
            .unwrap_or(0)
    }

    fn start_over(&mut self) {
        let (turn, saved) = (self.turn(), self.saved());
        let unsaved = (turn..saved)
            .filter(|&at| self.places[at] == NOT_SAVED)
            .map(|at| self.entries[at].clone())
            .collect::<Vec<_>>();
        let over = |_: &Entry| Live {
            key: String::new(),
            state: State::Over,
        };
        self.live.splice(..0, unsaved.iter().map(over));
        self.entries.splice(..saved, unsaved);
        self.places.clear();
        self.times.clear();
    }

    fn keep(&mut self, entry: Entry, place: u64) {
        self.entries.push(entry);
        self.places.push(place);
    }

    fn settle(&mut self, mut entry: Entry, place: u64, pieces: &mut Vec<Entry>) {
        let since = (0..self.saved())
            .rev()
            .find(|&at| self.places[at] != NOT_SAVED && matches!(self.entries[at], Entry::User(_)))
            .unwrap_or(0);
        let over = Live {
            key: String::new(),
            state: State::Over,
        };
        let late = (since..self.saved())
            .find(|&at| self.places[at] == NOT_SAVED && is_same(&over, &self.entries[at], &entry));
        if let Some(at) = late {
            let piece = std::mem::replace(&mut self.entries[at], entry);
            join(piece, &mut self.entries[at], &mut self.numbers);
            self.places[at] = place;
            if self.entries.get(at + 1) == Some(&Entry::Mark(CUT.to_owned())) {
                self.entries.remove(at + 1);
                self.places.remove(at + 1);
            }
            return;
        }
        if let Entry::Step(step) = &mut entry
            && step.outcome.is_some()
            && !step.id.is_empty()
            && let Some(known) = self.step(&step.id)
        {
            known.learn(std::mem::take(step));
            return;
        }
        if entry == Entry::Mark(STOPPED.to_owned()) {
            self.keep_the_stopped(pieces);
        }
        let found = (0..pieces.len()).find(|&at| is_same(&self.live[at], &pieces[at], &entry));
        let mut left = 0;
        for _ in 0..found.unwrap_or(0) {
            let is_over = self.live[left].state == State::Over;
            if is_over && !matches!(pieces[left], Entry::User(_) | Entry::Step(_)) {
                self.gone.insert(self.live.remove(left).key);
                self.keep(pieces.remove(left), NOT_SAVED);
            } else {
                left += 1;
            }
        }
        if found.is_some() {
            self.gone.insert(self.live.remove(left).key);
            join(pieces.remove(left), &mut entry, &mut self.numbers);
        }
        self.keep(entry, place);
    }

    fn keep_the_stopped(&mut self, pieces: &mut Vec<Entry>) {
        let is_said = |piece: &Entry| matches!(piece, Entry::User(_));
        let of_the_turn = pieces.iter().position(is_said).unwrap_or(pieces.len());
        for piece in pieces.drain(..of_the_turn) {
            self.gone.insert(self.live.remove(0).key);
            self.keep(piece, NOT_SAVED);
        }
        if self.entries.last() == Some(&Entry::Mark(CUT.to_owned())) {
            self.entries.pop();
            self.places.pop();
        }
    }

    pub fn finish(&mut self) {
        let pieces = self.entries.split_off(self.saved());
        let (mut unsent, mut waiting) = (Vec::new(), Vec::new());
        for (piece, live) in pieces.into_iter().zip(std::mem::take(&mut self.live)) {
            if live.state == State::Sending {
                unsent.push(piece);
                waiting.push(live);
                continue;
            }
            let is_cut = live.state == State::Open && matches!(piece, Entry::Reply(_));
            self.keep(piece, NOT_SAVED);
            if is_cut {
                self.keep(Entry::Mark(CUT.to_owned()), NOT_SAVED);
            }
            self.gone.insert(live.key);
        }
        self.entries.append(&mut unsent);
        self.live = waiting;
    }

    pub fn forget(&mut self) {
        let pieces = self.entries.split_off(self.saved());
        self.gone.clear();
        for (piece, live) in pieces.into_iter().zip(std::mem::take(&mut self.live)) {
            if live.state == State::Sending {
                self.entries.push(piece);
                self.live.push(live);
            } else {
                self.gone.insert(live.key);
            }
        }
    }

    pub fn say(&mut self, key: String, text: String) {
        self.push(key, Entry::User(text), State::Sending);
    }

    pub fn unsent(&mut self) -> Vec<String> {
        let mut texts = Vec::new();
        for at in (0..self.live.len()).rev() {
            if self.live[at].state == State::Sending
                && let Entry::User(text) = &self.entries[self.saved() + at]
            {
                texts.insert(0, text.clone());
                self.entries.remove(self.saved() + at);
                self.live.remove(at);
            }
        }
        texts
    }

    fn push(&mut self, key: String, entry: Entry, state: State) {
        self.entries.push(entry);
        self.live.push(Live { key, state });
    }

    fn piece(&mut self, key: &str) -> Option<(&mut Entry, &mut Live)> {
        let at = self.live.iter().position(|live| live.key == key)?;
        let entry = self.places.len() + at;
        Some((&mut self.entries[entry], &mut self.live[at]))
    }

    fn number(&mut self, step: &Step) {
        let since = self.since.min(self.saved());
        let number = self.entries[since..self.saved()]
            .iter()
            .find_map(|entry| match entry {
                Entry::Step(saved)
                    if is_numbered(step, saved)
                        && !self.numbers.values().any(|number| *number == saved.id) =>
                {
                    Some(saved.id.clone())
                }
                _ => None,
            });
        self.numbers
            .extend(number.map(|number| (step.id.clone(), number)));
    }

    fn step(&mut self, id: &str) -> Option<&mut Step> {
        let id = self.numbers.get(id).map_or(id, String::as_str);
        self.entries.iter_mut().rev().find_map(|entry| match entry {
            Entry::Step(step) if step.id == id => Some(&mut **step),
            _ => None,
        })
    }

    fn write(&mut self, at: String, piece: &str, new: fn(String) -> Entry) {
        if self.gone.contains(&at) {
            return;
        }
        match self.piece(&at) {
            Some((Entry::Reply(text) | Entry::Note(text) | Entry::Thought(text), _)) => {
                text.push_str(piece);
            }
            Some(_) => {}
            None => self.push(at, new(piece.to_owned()), State::Open),
        }
    }

    pub fn hear(&mut self, event: Event) {
        match event {
            Event::Ready => {
                self.gone.clear();
                self.numbers.clear();
            }
            Event::Began => self.since = self.saved(),
            Event::Taken(key) => {
                if let Some((_, live)) = self.piece(&key) {
                    live.state = State::Over;
                }
            }
            Event::Refused(key) => {
                if let Some(at) = self.live.iter().position(|live| live.key == key) {
                    self.live.remove(at);
                    self.entries.remove(self.saved() + at);
                }
            }
            Event::Text { at, piece } => self.write(at, &piece, Entry::Reply),
            Event::Thought { at, piece } => self.write(at, &piece, Entry::Thought),
            Event::Wrote {
                at,
                text,
                on_the_way,
            } => self.wrote(at, text, on_the_way),
            Event::Step(step) => {
                let is_gone = self.gone.contains(&step.id);
                if !is_gone && self.step(&step.id).is_none() {
                    self.number(&step);
                }
                match self.step(&step.id) {
                    Some(known) => known.learn(step),
                    None if is_gone => {}
                    None => self.push(step.id.clone(), Entry::Step(Box::new(step)), State::Over),
                }
            }
            Event::Printed { id, piece } => {
                if let Some(step) = self.step(&id).filter(|step| step.outcome.is_none()) {
                    step.print(&piece);
                }
            }
            Event::Over(ending) => self.over(ending),
            _ => {}
        }
    }

    fn wrote(&mut self, at: String, text: Option<String>, on_the_way: bool) {
        if self.gone.contains(&at) {
            return;
        }
        if self.piece(&at).is_none()
            && let Some(text) = text.clone()
        {
            self.push(at.clone(), Entry::Reply(text), State::Open);
        }
        let Some((entry, live)) = self.piece(&at) else {
            return;
        };
        live.state = State::Over;
        if let Some(text) = text {
            match entry {
                Entry::Reply(known) | Entry::Note(known) | Entry::Thought(known) => *known = text,
                _ => {}
            }
        }
        if on_the_way && let Entry::Reply(text) = entry {
            *entry = Entry::Note(std::mem::take(text));
        }
    }

    fn over(&mut self, ending: Ending) {
        let turn = self.turn();
        for entry in &mut self.entries[turn..] {
            if let Entry::Step(step) = entry
                && step.outcome.is_none()
                && ending != Ending::Done
            {
                step.end(Outcome {
                    ending: Ending::Stopped,
                    ..Outcome::default()
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn reply(text: &str) -> Entry {
        Entry::Reply(text.to_owned())
    }

    fn user(text: &str) -> Entry {
        Entry::User(text.to_owned())
    }

    fn step(id: &str) -> Step {
        Step::new(id, "Bash", &json!({"command":"ls"}))
    }

    fn text(at: &str, piece: &str) -> Event {
        Event::Text {
            at: at.to_owned(),
            piece: piece.to_owned(),
        }
    }

    fn wrote(at: &str, on_the_way: bool) -> Event {
        Event::Wrote {
            at: at.to_owned(),
            text: None,
            on_the_way,
        }
    }

    fn read(entries: Vec<Entry>, from_the_start: bool) -> Transcript {
        Transcript {
            places: (1..=entries.len() as u64).collect(),
            entries,
            from_the_start,
            ..Transcript::default()
        }
    }

    fn command(id: &str, line: &str) -> Step {
        Step::new(id, "run_command", &json!({ "CommandLine": line }))
    }

    fn ended(mut step: Step, output: &str) -> Step {
        step.end(Outcome {
            output: output.to_owned(),
            ..Outcome::default()
        });
        step
    }

    fn outputs(talk: &Conversation) -> Vec<(&str, &str)> {
        let steps = talk.entries.iter().filter_map(|entry| match entry {
            Entry::Step(step) => Some(step),
            _ => None,
        });
        steps
            .map(|step| {
                let outcome = step.outcome.as_ref();
                let output = outcome.map_or("running", |outcome| &outcome.output);
                (step.id.as_str(), output)
            })
            .collect()
    }

    #[test]
    fn what_is_written_live_gives_way_to_what_was_saved() {
        let mut talk = Conversation::default();
        talk.take(read(vec![user("Hi"), reply("Done")], true));
        talk.say("m1".to_owned(), "Again".to_owned());
        assert_eq!(talk.state(2), Some(State::Sending));
        talk.hear(Event::Taken("m1".to_owned()));
        for event in [
            text("a", "Loo"),
            text("a", "king"),
            wrote("a", true),
            Event::Step(step("s1")),
            Event::Printed {
                id: "s1".to_owned(),
                piece: "half".to_owned(),
            },
        ] {
            talk.hear(event);
        }
        assert_eq!(talk.entries.len(), 5);
        assert_eq!(talk.entries[3], Entry::Note("Looking".to_owned()));
        talk.take(read(
            vec![
                user("Again"),
                Entry::Note("Looking".to_owned()),
                Entry::Step(Box::new(step("s1"))),
            ],
            false,
        ));
        assert_eq!(talk.entries.len(), 5);
        assert!(!talk.is_live());
        talk.hear(Event::Printed {
            id: "s1".to_owned(),
            piece: " and half".to_owned(),
        });
        assert!(matches!(&talk.entries[4], Entry::Step(step) if step.printed == "half and half"));
        talk.hear(text("a", "late"));
        talk.hear(text("b", "Done"));
        talk.hear(wrote("b", false));
        assert_eq!(talk.entries.len(), 6);
        talk.take(read(vec![reply("Done")], false));
        assert_eq!((talk.entries.len(), talk.is_live()), (6, false));
    }

    #[test]
    fn the_same_answer_twice_stays_twice() {
        let mut talk = Conversation::default();
        talk.hear(text("a", "Done"));
        talk.hear(wrote("a", false));
        talk.take(read(vec![user("One"), reply("Done"), user("Two")], true));
        assert_eq!(
            talk.entries,
            [user("One"), reply("Done"), user("Two"), reply("Done")]
        );
        talk.take(read(vec![reply("Done")], false));
        assert_eq!((talk.entries.len(), talk.is_live()), (4, false));
    }

    #[test]
    fn what_a_stopped_turn_wrote_stays_above_the_mark() {
        let mark = Entry::Mark(STOPPED.to_owned());
        for is_finished in [false, true] {
            let mut talk = Conversation::default();
            talk.take(read(vec![user("Go")], true));
            talk.hear(text("a", "Half an"));
            talk.hear(Event::Over(Ending::Stopped));
            if is_finished {
                talk.finish();
            }
            talk.say("m2".to_owned(), "Next".to_owned());
            talk.take(read(vec![mark.clone()], false));
            let kept = [user("Go"), reply("Half an"), mark.clone(), user("Next")];
            assert_eq!(talk.entries, kept);
            assert_eq!(talk.state(3), Some(State::Sending));
            talk.take(read(vec![user("Go"), mark.clone()], true));
            assert_eq!(talk.entries, kept);
        }
    }

    #[test]
    fn a_cut_off_answer_stays_and_a_late_one_is_not_doubled() {
        let mut talk = Conversation::default();
        talk.take(read(vec![user("Go")], true));
        talk.hear(text("a", "Half an"));
        talk.hear(Event::Step(step("s1")));
        talk.hear(Event::Over(Ending::Stopped));
        talk.finish();
        assert_eq!(talk.entries[1], reply("Half an"));
        assert_eq!(talk.entries[2], Entry::Mark(CUT.to_owned()));
        assert!(
            matches!(&talk.entries[3], Entry::Step(step) if step.ending() == Some(Ending::Stopped))
        );
        assert!(!talk.is_live());
        let mut talk = Conversation::default();
        talk.take(read(vec![user("Go")], true));
        talk.hear(text("a", "All of it"));
        talk.hear(wrote("a", false));
        talk.finish();
        assert_eq!((talk.places.len(), talk.place(1)), (2, None));
        talk.take(read(vec![reply("All of it")], false));
        assert_eq!((talk.entries.len(), talk.place(1)), (2, Some(1)));
        let mut talk = Conversation::default();
        talk.take(read(vec![user("Go")], true));
        talk.hear(text("a", "Half an"));
        talk.finish();
        assert_eq!(talk.entries.len(), 3);
        talk.take(read(vec![user("Go")], true));
        talk.finish();
        assert_eq!(talk.entries[1], reply("Half an"));
        talk.take(read(vec![reply("Half an")], false));
        assert_eq!(talk.entries, [user("Go"), reply("Half an")]);
    }

    #[test]
    fn an_answer_stays_below_its_question_when_nothing_was_saved_yet() {
        let mut talk = Conversation::default();
        talk.say("m1".to_owned(), "Go".to_owned());
        talk.hear(Event::Taken("m1".to_owned()));
        talk.hear(text("a", "Gone"));
        talk.hear(wrote("a", false));
        talk.finish();
        assert_eq!(talk.entries, [user("Go"), reply("Gone")]);
        talk.take(read(vec![user("Go"), reply("Gone")], false));
        assert_eq!(talk.entries, [user("Go"), reply("Gone")]);
    }

    #[test]
    fn a_stopped_turn_leaves_no_step_running() {
        let mut talk = Conversation::default();
        talk.take(read(
            vec![user("Go"), Entry::Step(Box::new(step("s1")))],
            true,
        ));
        talk.hear(Event::Over(Ending::Stopped));
        assert!(
            matches!(&talk.entries[1], Entry::Step(step) if step.ending() == Some(Ending::Stopped))
        );
    }

    #[test]
    fn the_same_command_twice_in_a_row_finds_its_two_saved_numbers() {
        let mut talk = Conversation::default();
        talk.take(read(vec![user("Go")], true));
        talk.hear(Event::Step(command("call_a", "dir")));
        talk.hear(Event::Step(ended(command("call_a", "dir"), "first")));
        talk.hear(Event::Step(command("call_b", "dir")));
        talk.take(read(
            vec![
                Entry::Step(Box::new(command("2", "dir"))),
                Entry::Step(Box::new(command("4", "dir"))),
            ],
            false,
        ));
        assert_eq!(outputs(&talk), [("2", "first"), ("4", "running")]);
        assert!(!talk.is_live());
        talk.hear(Event::Step(ended(command("call_b", "dir"), "second")));
        assert_eq!(outputs(&talk), [("2", "first"), ("4", "second")]);
        let took = Outcome {
            took_ms: Some(900),
            output: "second".to_owned(),
            ..Outcome::default()
        };
        talk.take(Transcript {
            outcomes: vec![("4".to_owned(), took.clone())],
            ..Transcript::default()
        });
        talk.hear(Event::Step(ended(command("call_b", "dir"), "second")));
        assert_eq!(talk.step("4").unwrap().outcome, Some(took));
        assert_eq!(outputs(&talk).len(), 2);
    }

    #[test]
    fn calls_side_by_side_are_not_doubled_when_they_were_saved_before_they_ran() {
        let mut talk = Conversation::default();
        let old = Entry::Step(Box::new(command("1", "dir")));
        talk.take(read(vec![user("Go"), old], true));
        talk.say("m".to_owned(), "Again".to_owned());
        talk.hear(Event::Began);
        talk.hear(Event::Step(command("call_a", "dir")));
        talk.take(read(
            vec![
                user("Again"),
                Entry::Step(Box::new(command("4", "dir"))),
                Entry::Step(Box::new(command("5", "echo"))),
                Entry::Step(Box::new(command("6", "dir"))),
            ],
            false,
        ));
        for (id, line, output) in [
            ("call_a", "dir", "one"),
            ("call_b", "echo", "two"),
            ("call_c", "dir", "three"),
        ] {
            talk.hear(Event::Step(command(id, line)));
            talk.hear(Event::Step(ended(command(id, line), output)));
        }
        assert_eq!(
            outputs(&talk),
            [("1", "running"), ("4", "one"), ("5", "two"), ("6", "three")]
        );
        talk.hear(Event::Step(command("call_d", "dir")));
        assert_eq!(outputs(&talk)[4], ("call_d", "running"));
    }

    #[test]
    fn a_long_answer_is_not_doubled_by_its_shortened_copy() {
        let long = format!("{} middle {}", "start ".repeat(40), "end ".repeat(40));
        let short = format!("{}\n<truncated 87 bytes>\nend end", "start ".repeat(30));
        let mut talk = Conversation::default();
        talk.take(read(Vec::new(), true));
        talk.say("m".to_owned(), long.clone());
        talk.hear(Event::Taken("m".to_owned()));
        talk.hear(text("a", &long));
        talk.hear(wrote("a", false));
        talk.take(read(vec![user(&short), reply(&short)], false));
        assert_eq!(talk.entries, [user(&long), reply(&long)]);
        assert!(!talk.is_live());
    }

    #[test]
    fn a_message_that_is_never_saved_stays_above_its_answer() {
        let mut talk = Conversation::default();
        talk.take(read(vec![user("Go")], true));
        for (key, line, answer) in [("m1", "/usage", "Half left"), ("m2", "Next", "Done")] {
            talk.say(key.to_owned(), line.to_owned());
            talk.hear(Event::Taken(key.to_owned()));
            talk.hear(text(answer, answer));
            talk.hear(wrote(answer, false));
            talk.finish();
        }
        talk.take(read(vec![user("Next"), reply("Done")], false));
        assert_eq!(
            talk.entries,
            [
                user("Go"),
                user("/usage"),
                reply("Half left"),
                user("Next"),
                reply("Done")
            ]
        );
    }

    #[test]
    fn a_turn_nobody_watched_is_read_from_the_file_alone() {
        let mut talk = Conversation::default();
        for (at, words) in [("a", "One"), ("b", "Two")] {
            talk.forget();
            talk.hear(Event::Began);
            talk.hear(text(at, words));
            talk.hear(wrote(at, false));
            talk.hear(Event::Over(Ending::Done));
        }
        talk.hear(wrote("a", false));
        assert_eq!(talk.entries, [reply("Two")]);
        let saved = vec![user("1"), reply("One"), user("2"), reply("Two")];
        talk.take(read(saved.clone(), true));
        assert_eq!(talk.entries, saved);
        talk.say("m".to_owned(), "3".to_owned());
        talk.forget();
        assert_eq!(talk.entries.last(), Some(&user("3")));
    }

    #[test]
    fn a_new_connection_may_use_the_names_of_the_last_one_again() {
        let mut talk = Conversation::default();
        for answer in ["One", "Two"] {
            talk.hear(Event::Ready);
            talk.hear(text("step-1", answer));
            talk.hear(wrote("step-1", false));
            assert!(talk.is_live());
            talk.take(read(vec![reply(answer)], false));
        }
        assert_eq!(talk.entries, [reply("One"), reply("Two")]);
    }

    #[test]
    fn a_message_that_was_not_taken_comes_back() {
        let mut talk = Conversation::default();
        talk.say("m1".to_owned(), "One".to_owned());
        talk.say("m2".to_owned(), "Two".to_owned());
        talk.hear(Event::Taken("m1".to_owned()));
        talk.take(read(vec![user("Hello Two")], false));
        talk.finish();
        assert_eq!(talk.unsent(), ["Two"]);
        assert_eq!(talk.entries, [user("Hello Two"), user("One")]);
    }
}
