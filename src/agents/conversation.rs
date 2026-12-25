use super::steps::{Ending, Outcome, Step};
use super::transcript::{Entry, Transcript, end_steps};
use crate::direct::Event;
use std::collections::HashSet;

const CUT: &str = "The answer was cut off here";
const IMAGE: &str = "[Image #";
const NOT_SAVED: u64 = u64::MAX;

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
    live: Vec<Live>,
    gone: HashSet<String>,
}

fn words(text: &str) -> String {
    let mut text = text.to_owned();
    while let Some(at) = text.find(IMAGE)
        && let Some(end) = text[at..].find(']')
    {
        text.replace_range(at..=at + end, " ");
    }
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_same(live: &Live, piece: &Entry, saved: &Entry) -> bool {
    match (piece, saved) {
        (Entry::Step(piece), Entry::Step(saved)) => !piece.id.is_empty() && piece.id == saved.id,
        (Entry::Thought(piece), Entry::Thought(saved)) => {
            !live.key.is_empty() || words(piece) == words(saved)
        }
        (Entry::User(piece), Entry::User(saved)) => words(piece) == words(saved),
        (Entry::Reply(piece) | Entry::Note(piece), Entry::Reply(saved) | Entry::Note(saved)) => {
            let (piece, saved) = (words(piece), words(saved));
            piece == saved
                || live.state == State::Open && !piece.is_empty() && saved.starts_with(&piece)
        }
        _ => false,
    }
}

impl Conversation {
    fn saved(&self) -> usize {
        self.places.len()
    }

    pub fn place(&self, index: usize) -> Option<u64> {
        self.places.get(index).copied()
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
            outcomes,
            from_the_start,
            truncated,
            ..
        } = transcript;
        if from_the_start {
            self.truncated = truncated;
            self.start_over();
        }
        let first = if from_the_start {
            entries
                .iter()
                .rposition(|entry| matches!(entry, Entry::User(_)))
                .unwrap_or(entries.len())
        } else {
            0
        };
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
    }

    fn keep(&mut self, entry: Entry, place: u64) {
        self.entries.push(entry);
        self.places.push(place);
    }

    fn settle(&mut self, entry: Entry, place: u64, pieces: &mut Vec<Entry>) {
        let over = Live {
            key: String::new(),
            state: State::Over,
        };
        let late = (self.turn()..self.saved())
            .find(|&at| self.places[at] == NOT_SAVED && is_same(&over, &self.entries[at], &entry));
        if let Some(at) = late {
            self.entries[at] = entry;
            self.places[at] = place;
            if self.entries.get(at + 1) == Some(&Entry::Mark(CUT.to_owned())) {
                self.entries.remove(at + 1);
                self.places.remove(at + 1);
            }
            return;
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
        let mut entry = entry;
        if found.is_some() {
            self.gone.insert(self.live.remove(left).key);
            if let (Entry::Step(saved), Entry::Step(mut piece)) = (&mut entry, pieces.remove(left))
            {
                piece.learn(std::mem::take(saved));
                **saved = *piece;
            }
        }
        self.keep(entry, place);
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

    fn step(&mut self, id: &str) -> Option<&mut Step> {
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
            Event::Taken(key) => {
                if let Some((_, live)) = self.piece(&key) {
                    live.state = State::Over;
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
    fn a_cut_off_answer_stays_and_a_late_one_is_not_doubled() {
        let mut talk = Conversation::default();
        talk.take(read(vec![user("Go")], true));
        talk.hear(text("a", "Half an"));
        talk.hear(Event::Step(step("s1")));
        talk.hear(Event::Over(Ending::Stopped));
        talk.finish();
        assert_eq!(talk.entries[1], reply("Half an"));
        assert_eq!(talk.entries[2], Entry::Mark(CUT.to_owned()));
        assert!(matches!(&talk.entries[3], Entry::Step(step) if step.failed()));
        assert!(!talk.is_live());
        let mut talk = Conversation::default();
        talk.take(read(vec![user("Go")], true));
        talk.hear(text("a", "All of it"));
        talk.hear(wrote("a", false));
        talk.finish();
        assert_eq!(talk.place(1), Some(NOT_SAVED));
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
        assert!(matches!(&talk.entries[1], Entry::Step(step) if step.failed()));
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
