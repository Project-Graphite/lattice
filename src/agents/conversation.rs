use super::steps::{Ending, Outcome, Step};
use super::text::OnCard;
use super::transcript::{Entry, STOPPED, Transcript, end_steps};
use super::work::{Background, Progress, Settled, Todo};
use crate::direct::Event;
use std::collections::{HashMap, HashSet};

const CUT: &str = "Answer cut off here";
const IMAGE: &str = "[Image #";
pub const NOT_SAVED: u64 = u64::MAX;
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
    pub todos: Vec<Todo>,
    places: Vec<u64>,
    times: HashMap<u64, u64>,
    on_cards: HashMap<u64, Vec<OnCard>>,
    live: Vec<Live>,
    gone: HashSet<String>,
    numbers: HashMap<String, String>,
    since: usize,
    noted: Vec<usize>,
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

    pub fn on_cards(&self, index: usize) -> &[OnCard] {
        let place = self.place(index);
        let known = place.and_then(|place| self.on_cards.get(&place));
        known.map(Vec::as_slice).unwrap_or_default()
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
            on_cards,
            outcomes,
            settled,
            from_the_start,
            truncated,
            ..
        } = transcript;
        if from_the_start {
            self.truncated = truncated;
            self.start_over();
        }
        self.times.extend(times);
        let mut first = if from_the_start {
            entries
                .iter()
                .rposition(|entry| matches!(entry, Entry::User(_)))
                .or_else(|| {
                    let mut entries = entries.iter();
                    entries.position(|entry| matches!(entry, Entry::Spoken { .. }))
                })
                .unwrap_or(entries.len())
        } else {
            0
        };
        if from_the_start {
            let is_said = |entry: &Entry| matches!(entry, Entry::User(_));
            let live = self.live.iter().zip(&self.entries[self.saved()..]);
            let live = live.filter(|(_, piece)| is_said(piece)).collect::<Vec<_>>();
            if let Some((known, piece)) = live.first() {
                let said = entries.iter().enumerate().rev();
                let said = said.filter(|(_, entry)| is_said(entry)).take(live.len());
                let same = said.filter(|(_, entry)| is_same(known, piece, entry));
                first = same.last().map_or(first, |(at, _)| at);
            }
            self.since = first;
        }
        let mut pieces = self.entries.split_off(self.saved());
        for (at, (entry, place)) in entries.into_iter().zip(places).enumerate() {
            match &entry {
                Entry::User(_) => self.clear_todos(),
                Entry::Step(step) if !step.todos.is_empty() => self.todos = step.todos.clone(),
                _ => {}
            }
            if at < first {
                self.keep(entry, place);
            } else {
                self.settle(entry, place, &mut pieces);
            }
        }
        self.entries.append(&mut pieces);
        for (place, card) in on_cards {
            let said = (0..self.saved())
                .rev()
                .find(|&at| self.places[at] <= place && matches!(self.entries[at], Entry::User(_)));
            if let Some(at) = said {
                let known = self.on_cards.entry(self.places[at]).or_default();
                known.push(card);
            }
        }
        end_steps(&mut self.entries, outcomes);
        for (place, settled) in settled {
            self.settled(&settled, place);
        }
        self.note_steps();
    }

    pub fn settled(&mut self, settled: &Settled, place: u64) {
        let before = self.places.iter().rposition(|&at| at < place);
        for (at, entry) in self.entries.iter_mut().enumerate() {
            if let Entry::Step(step) = entry
                && let Some(task) = step.background()
                && match &settled.id {
                    Some(id) => *id == task.id,
                    None => Some(at) <= before,
                }
            {
                step.settle(settled);
            }
        }
    }

    fn clear_todos(&mut self) {
        let (done, all) = self.tasks();
        if done == all {
            self.todos.clear();
        }
    }

    pub fn tasks(&self) -> (u32, u32) {
        let done = self.todos.iter();
        let done = done.filter(|todo| todo.progress == Progress::Done);
        (done.count() as u32, self.todos.len() as u32)
    }

    pub fn renamed(&self) -> impl Iterator<Item = (&String, &String)> {
        self.numbers.iter()
    }

    pub fn steps(&self) -> impl Iterator<Item = &Step> {
        self.entries.iter().filter_map(|entry| match entry {
            Entry::Step(step) => Some(&**step),
            _ => None,
        })
    }

    pub fn noted(&self) -> impl Iterator<Item = (usize, &Step)> {
        self.noted.iter().filter_map(|&at| match &self.entries[at] {
            Entry::Step(step) => Some((at, &**step)),
            _ => None,
        })
    }

    fn note_steps(&mut self) {
        let entries = self.entries.iter().enumerate();
        let noted = entries.filter(|(_, entry)| {
            matches!(entry, Entry::Step(step) if step.is_helper()
                || step.background().is_some()
                || step.ending() != Some(Ending::Done))
        });
        self.noted = noted.map(|(at, _)| at).collect();
    }

    pub fn print(&mut self, id: &str, printed: String) -> Option<usize> {
        self.entries.iter_mut().rposition(|entry| match entry {
            Entry::Step(step) if step.id == id => {
                step.printed.clone_from(&printed);
                true
            }
            _ => false,
        })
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
        let mut since = since.take_while(|entry| !entry.begins_an_answer());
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
        self.on_cards.clear();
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
            let is_past = match pieces[left] {
                Entry::User(_) | Entry::Step(_) => false,
                Entry::Thought(_) => true,
                _ => self.live[left].state == State::Over,
            };
            if is_past {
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
            let piece = match piece {
                Entry::Note(text) if live.state == State::Open => Entry::Reply(text),
                piece => piece,
            };
            let is_cut = live.state == State::Open && matches!(piece, Entry::Reply(_));
            self.keep(piece, NOT_SAVED);
            if is_cut {
                self.keep(Entry::Mark(CUT.to_owned()), NOT_SAVED);
            }
            self.gone.insert(live.key);
        }
        self.entries.append(&mut unsent);
        self.live = waiting;
        self.note_steps();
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
        self.note_steps();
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
        self.note_steps();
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
            None if piece.trim().is_empty() => {}
            None => self.push(at, new(piece.to_owned()), State::Open),
        }
    }

    pub fn hear(&mut self, event: Event) {
        match event {
            Event::Ready => {
                self.gone.clear();
                self.numbers.clear();
            }
            Event::Began => {
                self.since = self.saved();
                self.clear_todos();
            }
            Event::Todos(todos) => self.todos = todos,
            Event::Background(running) => self.background(&running),
            Event::Taken(key) => {
                if let Some((_, live)) = self.piece(&key) {
                    live.state = State::Over;
                }
            }
            Event::Refused(key) => {
                if let Some(at) = self.live.iter().position(|live| live.key == key) {
                    self.live.remove(at);
                    self.entries.remove(self.saved() + at);
                    self.note_steps();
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
                if !step.todos.is_empty() {
                    self.todos = step.todos.clone();
                }
                let is_gone = self.gone.contains(&step.id);
                if !is_gone && self.step(&step.id).is_none() {
                    self.number(&step);
                }
                match self.step(&step.id) {
                    Some(known) => known.learn(step),
                    None if is_gone => {}
                    None => {
                        self.go_on_to_work();
                        self.push(step.id.clone(), Entry::Step(Box::new(step)), State::Over);
                    }
                }
                self.note_steps();
            }
            Event::Printed { id, piece } => {
                let is_open = |step: &&mut Step| step.outcome.is_none() || step.is_in_background();
                if let Some(step) = self.step(&id).filter(is_open) {
                    step.print(&piece);
                }
            }
            Event::Over(ending) => self.over(ending),
            _ => {}
        }
    }

    fn go_on_to_work(&mut self) {
        let is_open = self
            .live
            .last()
            .is_some_and(|live| live.state == State::Open);
        if let Some(entry) = self.entries.last_mut().filter(|_| is_open)
            && let Entry::Reply(text) = entry
        {
            *entry = Entry::Note(std::mem::take(text));
        }
    }

    fn background(&mut self, running: &[(String, String)]) {
        for entry in &mut self.entries {
            let Entry::Step(step) = entry else {
                continue;
            };
            match running.iter().find(|(step_id, _)| *step_id == step.id) {
                Some(_) if step.is_in_background() => {}
                Some((_, task)) => {
                    step.outcome = None;
                    step.end(Outcome {
                        background: Some(Background::new(task, None)),
                        raw: true,
                        ..Outcome::default()
                    });
                }
                None => step.settle(&Settled {
                    id: None,
                    ending: Ending::Stopped,
                    at_ms: None,
                }),
            }
        }
        self.note_steps();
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
        let was_open = std::mem::replace(&mut live.state, State::Over) == State::Open;
        if let Some(text) = text {
            match entry {
                Entry::Reply(known) | Entry::Note(known) | Entry::Thought(known) => *known = text,
                _ => {}
            }
        }
        match entry {
            Entry::Reply(text) if on_the_way => *entry = Entry::Note(std::mem::take(text)),
            Entry::Note(text) if was_open && !on_the_way => {
                *entry = Entry::Reply(std::mem::take(text));
            }
            _ => {}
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
    fn text_that_a_step_follows_is_a_note_before_its_message_ends() {
        let mut talk = Conversation::default();
        talk.hear(text("a", "Looking"));
        assert_eq!(talk.entries, [reply("Looking")]);
        talk.hear(Event::Step(step("s1")));
        assert_eq!(talk.entries[0], Entry::Note("Looking".to_owned()));
        talk.hear(text("b", "Done"));
        talk.hear(wrote("b", false));
        talk.hear(Event::Step(step("s2")));
        assert_eq!(talk.entries[2], reply("Done"));
        talk.hear(text("c", "Cut short"));
        talk.hear(Event::Step(step("s3")));
        talk.hear(wrote("c", false));
        assert_eq!(talk.entries[4], reply("Cut short"));
    }

    #[test]
    fn a_list_that_is_done_leaves_with_the_next_message() {
        let plan = |status: &str| {
            let steps = json!({"steps": [{"title": "Oil the hinge", "status": "done"},
                {"title": "Paint the gate", "status": status}]});
            Entry::Step(Box::new(Step::new("p", "update_steps", &steps)))
        };
        let mut talk = Conversation::default();
        talk.take(read(vec![user("Go"), plan("in_progress")], true));
        assert!(matches!(&talk.entries[1], Entry::Step(step) if step.detail == "Paint the gate"));
        assert_eq!(talk.tasks(), (1, 2));
        talk.take(read(vec![user("Go on")], false));
        assert_eq!(talk.tasks(), (1, 2));
        talk.take(read(vec![plan("done")], false));
        assert_eq!(talk.tasks(), (2, 2));
        talk.hear(Event::Began);
        assert_eq!(talk.tasks(), (0, 0));
    }

    #[test]
    fn the_few_steps_to_note_keep_their_places() {
        let mut talk = Conversation::default();
        let open = |id: &str| Event::Step(step(id));
        let noted = |talk: &Conversation| {
            let noted = talk.noted().map(|(at, step)| format!("{at}{}", step.id));
            noted.collect::<Vec<_>>()
        };
        let done = |id: &str| Entry::Step(Box::new(ended(step(id), "ok")));
        let helper = ended(Step::new("h", "Agent", &json!({})), "ok");
        let saved = vec![
            user("Go"),
            done("a"),
            Entry::Step(Box::new(step("b"))),
            Entry::Step(Box::new(helper)),
            done("c"),
        ];
        talk.take(read(saved, true));
        assert_eq!(noted(&talk), ["2b", "3h"]);
        talk.hear(Event::Background(vec![("c".to_owned(), "p1".to_owned())]));
        assert_eq!(noted(&talk), ["2b", "3h", "4c"]);
        talk.say("said-1".to_owned(), "One".to_owned());
        talk.hear(open("d"));
        assert_eq!(noted(&talk), ["2b", "3h", "4c", "6d"]);
        talk.hear(Event::Refused("said-1".to_owned()));
        assert_eq!(noted(&talk), ["2b", "3h", "4c", "5d"]);
        talk.say("said-2".to_owned(), "Two".to_owned());
        talk.hear(open("e"));
        assert_eq!(talk.unsent(), ["Two"]);
        assert_eq!(noted(&talk), ["2b", "3h", "4c", "5d", "6e"]);
        talk.hear(text("half", "Half an"));
        talk.hear(open("f"));
        talk.finish();
        assert_eq!(noted(&talk), ["2b", "3h", "4c", "5d", "6e", "9f"]);
        talk.hear(open("g"));
        talk.forget();
        assert_eq!(noted(&talk), ["2b", "3h", "4c", "5d", "6e", "9f"]);
    }

    #[test]
    fn a_command_in_the_background_runs_until_its_note_comes() {
        let line = |line: serde_json::Value| line.to_string() + "\n";
        let path = std::env::temp_dir().join(format!("lattice-behind-{}", std::process::id()));
        let mut saved = line(
            json!({"type":"assistant","timestamp":"1970-01-01T00:00:01Z",
            "message":{"content":[{"type":"tool_use","id":"a","name":"Bash",
            "input":{"command":"npm run dev"}}]}}),
        ) + &line(json!({"type":"user","timestamp":"1970-01-01T00:00:02Z",
            "message":{"content":[{"type":"tool_result","tool_use_id":"a","content":"Running"}]},
            "toolUseResult":{"backgroundTaskId":"b1","backgroundOutputPath":"/logs/b1",
            "stdout":"","stderr":""}}));
        let mut talk = Conversation::default();
        let mut from = 0;
        let mut look = |talk: &mut Conversation, saved: &str| {
            std::fs::write(&path, saved).unwrap();
            let read = super::super::transcript::read(crate::agents::Agent::Claude, &path, from);
            let read = read.unwrap();
            from = read.read_to;
            talk.take(read);
        };
        look(&mut talk, &saved);
        let step = talk.steps().next().unwrap();
        assert!(step.is_in_background());
        assert_eq!(
            step.background().unwrap().log.as_deref(),
            Some(std::path::Path::new("/logs/b1"))
        );
        assert_eq!(talk.print("a", "ready".to_owned()), Some(0));
        saved += &line(json!({"type":"user","timestamp":"1970-01-01T00:00:09Z",
            "origin":{"kind":"task-notification"},"message":{"content":
            "<task-notification>\n<task-id>b1</task-id>\n<status>failed</status>\n</task-notification>"}}));
        look(&mut talk, &saved);
        let step = talk.steps().next().unwrap();
        assert!(!step.is_in_background() && step.printed == "ready");
        let outcome = step.outcome.as_ref().unwrap();
        assert_eq!(
            (outcome.ending, outcome.took_ms),
            (Ending::Failed, Some(8_000))
        );
        assert_eq!(talk.entries.len(), 1);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_command_that_outlives_a_stopped_turn_is_in_the_background() {
        let mut talk = Conversation::default();
        let command = Step {
            id: "a".to_owned(),
            ..Step::default()
        };
        talk.hear(Event::Began);
        talk.hear(Event::Step(command));
        talk.hear(Event::Over(Ending::Stopped));
        assert!(!talk.steps().any(Step::is_in_background));
        talk.hear(Event::Background(vec![("a".to_owned(), "p1".to_owned())]));
        assert!(talk.steps().all(Step::is_in_background));
        talk.hear(Event::Background(Vec::new()));
        assert!(!talk.steps().any(Step::is_in_background));
    }

    #[test]
    fn a_confirmed_stop_stays_whatever_is_saved_about_it() {
        let ended = |ending: Ending, is_final: bool| Step {
            outcome: Some(Outcome {
                ending,
                is_final,
                ..Outcome::default()
            }),
            ..step("s1")
        };
        for (is_final, ending) in [(true, Ending::Stopped), (false, Ending::Failed)] {
            let mut talk = Conversation::default();
            talk.hear(Event::Step(ended(Ending::Stopped, is_final)));
            for _ in 0..2 {
                let saved = Entry::Step(Box::new(ended(Ending::Failed, false)));
                talk.take(read(vec![saved], false));
                let endings = talk.steps().map(Step::ending).collect::<Vec<_>>();
                assert_eq!(endings, [Some(ending)]);
            }
        }
    }

    #[test]
    fn a_notice_without_a_name_ends_only_what_ran_before_it() {
        let command = |at: u64| {
            [
                json!({"type":"PLANNER_RESPONSE","step_index":at,"tool_calls":[
                    {"name":"run_command","args":{"CommandLine":"\"npm run dev\""}}]}),
                json!({"type":"GENERIC","step_index":at + 1,"status":"DONE","content":format!(
                    "Tool is running as a background task with task id: c1/task-{at}\n")}),
            ]
        };
        let notice = json!({"type":"SYSTEM_MESSAGE","content":
            "[Notice] All your subagents and background tasks have been stopped due to server restart"});
        let lines = [&command(1)[..], &[notice], &command(5)[..]].concat();
        let lines = lines.iter().map(|line| format!("{line}\n"));
        let path = std::env::temp_dir().join(format!("lattice-all-stopped-{}", std::process::id()));
        std::fs::write(&path, lines.collect::<String>()).unwrap();
        let mut talk = Conversation::default();
        talk.take(
            super::super::transcript::read(crate::agents::Agent::Antigravity, &path, 0).unwrap(),
        );
        std::fs::remove_file(path).unwrap();
        let running = talk.steps().map(Step::is_in_background);
        assert_eq!(running.collect::<Vec<_>>(), [false, true]);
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
    fn a_thought_that_is_not_saved_never_ends_up_below_the_answer() {
        let thought = |at: &str, piece: &str| Event::Thought {
            at: at.to_owned(),
            piece: piece.to_owned(),
        };
        let mut talk = Conversation::default();
        talk.take(read(vec![user("Go")], true));
        for event in [
            thought("a", ""),
            Event::Step(step("s1")),
            thought("b", "The hinge"),
            thought("b", " squeaks"),
            text("c", "Done"),
            wrote("c", false),
            Event::Over(Ending::Done),
        ] {
            talk.hear(event);
        }
        let saved = || Entry::Step(Box::new(ended(step("s1"), "ok")));
        talk.take(read(vec![saved(), reply("Done")], false));
        let kept = [
            user("Go"),
            saved(),
            Entry::Thought("The hinge squeaks".to_owned()),
            reply("Done"),
        ];
        assert_eq!(talk.entries, kept);
        assert!(!talk.is_live());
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
    fn a_first_turn_cut_by_a_message_is_not_doubled_by_its_saved_copy() {
        let mut talk = Conversation::default();
        talk.say("said-1".to_owned(), "go on".to_owned());
        talk.hear(text("a", "Oiling the hi"));
        talk.say("said-2".to_owned(), "go on".to_owned());
        talk.hear(Event::Over(Ending::Stopped));
        talk.hear(text("b", "Painting"));
        let saved = [user("go on"), reply("Oiling the hinge"), user("go on")];
        talk.take(read(saved.to_vec(), true));
        let shown = [saved.as_slice(), &[reply("Painting")]].concat();
        assert_eq!(talk.entries, shown);
        assert_eq!(talk.live.len(), 1);

        let mut later = Conversation::default();
        later.say("said-1".to_owned(), "go on".to_owned());
        let saved = [
            user("go on"),
            reply("Done"),
            user("paint it"),
            reply("Done"),
        ];
        later.take(read(saved.to_vec(), true));
        assert_eq!(later.entries, [saved.as_slice(), &[user("go on")]].concat());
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
