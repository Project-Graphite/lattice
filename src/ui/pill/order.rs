use crate::agents::Agent;
use crate::alerts::{FINISHED, alerting};
use crate::live::{Activity, Live, LiveSession};
use std::collections::{HashMap, HashSet};

pub const MARKS: usize = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Group {
    NeedsYou,
    Snoozed,
    Working,
    Idle,
    Background,
    Ended,
    Hidden,
}

impl Group {
    pub fn label(self) -> &'static str {
        match self {
            Self::NeedsYou => "Needs you",
            Self::Snoozed => "Snoozed",
            Self::Working => "Working",
            Self::Idle => "Idle",
            Self::Background => "Background",
            Self::Ended => "Ended",
            Self::Hidden => "Hidden",
        }
    }

    pub fn is_folded(self) -> bool {
        self >= Self::Background
    }

    pub fn of(session: &LiveSession) -> Self {
        if waits(session) {
            Self::NeedsYou
        } else if session.headless {
            Self::Background
        } else if is_snoozed(session) {
            Self::Snoozed
        } else if session.activity == Activity::Working {
            Self::Working
        } else {
            Self::Idle
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum State {
    Asks,
    Failed,
    Stalled,
    Done,
    Working,
    Starting,
    Idle,
    Ended,
}

impl State {
    pub fn of(session: &LiveSession) -> Self {
        match session.activity {
            Activity::NeedsYou => Self::Asks,
            Activity::Failed => Self::Failed,
            Activity::Stalled => Self::Stalled,
            Activity::Finished => Self::Done,
            Activity::Working if session.turn() != Activity::Working => Self::Starting,
            Activity::Working => Self::Working,
            Activity::Idle => Self::Idle,
        }
    }

    fn words(self) -> &'static str {
        match self {
            Self::Asks => "needs you",
            Self::Failed => "API error",
            Self::Stalled => "may be stalled",
            Self::Done => "finished",
            Self::Working => "working",
            Self::Starting => "starting",
            Self::Idle => "idle",
            Self::Ended => "ended",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Mark {
    pub state: State,
    pub is_snoozed: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bar {
    pub marks: Vec<(Mark, usize)>,
    pub more: usize,
    pub alerting: usize,
}

fn waits(session: &LiveSession) -> bool {
    let beacon = session.beacon.as_ref();
    alerting(session).is_some() || beacon.is_some_and(|beacon| beacon.now.in_view)
}

pub fn is_snoozed(session: &LiveSession) -> bool {
    let beacon = session.beacon.as_ref();
    session.activity == Activity::NeedsYou
        && !waits(session)
        && beacon.is_some_and(|beacon| beacon.now.attention)
}

pub fn can_acknowledge(session: &LiveSession) -> bool {
    matches!(
        session.activity,
        Activity::Finished | Activity::Failed | Activity::Stalled
    )
}

pub fn can_snooze(session: &LiveSession) -> bool {
    session.activity == Activity::NeedsYou
        && alerting(session).is_some()
        && session.beacon.is_some()
}

pub fn can_hide(session: &LiveSession, live: &Live) -> bool {
    let beacon = session.beacon.as_ref();
    beacon.is_some_and(|beacon| {
        !live
            .requests
            .iter()
            .any(|asks| asks.session_id == beacon.key)
    })
}

fn attended(live: &Live) -> Vec<&LiveSession> {
    let mut sessions = live
        .sessions
        .iter()
        .filter(|session| !session.headless || alerting(session).is_some())
        .collect::<Vec<_>>();
    let place = |session: &LiveSession| {
        if alerting(session).is_some() {
            return 0;
        }
        match State::of(session) {
            _ if is_snoozed(session) => 1,
            State::Working => 2,
            State::Starting => 3,
            _ => 4,
        }
    };
    sessions.sort_by(|a, b| place(a).cmp(&place(b)).then_with(|| a.id.cmp(&b.id)));
    sessions
}

pub fn bar(live: &Live, compact: bool) -> Bar {
    let sessions = attended(live);
    let mark = |session: &LiveSession| Mark {
        state: State::of(session),
        is_snoozed: is_snoozed(session),
    };
    let alerting = sessions.iter().filter(|s| alerting(s).is_some()).count();
    if !compact {
        return Bar {
            marks: sessions.iter().take(MARKS).map(|s| (mark(s), 1)).collect(),
            more: sessions.len().saturating_sub(MARKS),
            alerting,
        };
    }
    let mut counts = HashMap::<Mark, usize>::new();
    for session in sessions {
        *counts.entry(mark(session)).or_default() += 1;
    }
    let mut marks = counts.into_iter().collect::<Vec<_>>();
    if marks.len() > 1 {
        marks.retain(|(mark, _)| mark.state != State::Idle);
    }
    marks.sort_by_key(|(mark, _)| (mark.is_snoozed, mark.state));
    Bar {
        marks,
        more: 0,
        alerting,
    }
}

#[derive(Default)]
pub struct Entries(HashMap<String, (Group, u64)>);

impl Entries {
    pub fn follow(&mut self, live: &Live, now_ms: u64) {
        let here = live.sessions.iter().map(|session| session.id.as_str());
        let here = here.collect::<HashSet<_>>();
        self.0.retain(|id, _| here.contains(id.as_str()));
        for session in &live.sessions {
            let group = Group::of(session);
            let since = match self.0.get(&session.id) {
                Some((known, _)) if *known == group => continue,
                Some(_) => now_ms,
                None => session.since_ms,
            };
            self.0.insert(session.id.clone(), (group, since));
        }
    }

    fn since(&self, session: &LiveSession) -> u64 {
        let known = self.0.get(&session.id);
        known.map_or(session.since_ms, |(_, since)| *since)
    }

    pub fn groups<'a>(
        &self,
        live: &'a Live,
        ended: &'a [LiveSession],
        query: &str,
    ) -> Vec<(Group, Vec<&'a LiveSession>)> {
        let wanted = words(query);
        let matches = |session: &&LiveSession| matches(session, &wanted);
        let mut groups = [
            Group::NeedsYou,
            Group::Snoozed,
            Group::Working,
            Group::Idle,
            Group::Background,
        ]
        .map(|group| {
            let sessions = live.sessions.iter();
            let sessions = sessions.filter(|session| Group::of(session) == group);
            let mut sessions = sessions.filter(matches).collect::<Vec<_>>();
            sessions.sort_by(|a, b| {
                self.since(b)
                    .cmp(&self.since(a))
                    .then_with(|| a.id.cmp(&b.id))
            });
            (group, sessions)
        })
        .to_vec();
        groups.push((Group::Ended, ended.iter().filter(matches).collect()));
        groups.push((Group::Hidden, live.hidden.iter().filter(matches).collect()));
        groups.retain(|(_, sessions)| !sessions.is_empty());
        groups
    }
}

fn words(query: &str) -> Vec<String> {
    let words = query.split_whitespace();
    words.map(str::to_lowercase).collect()
}

pub fn provider(session: &LiveSession) -> String {
    session
        .agent
        .map_or("Agent", |agent| match agent {
            Agent::Claude => "Claude Code",
            agent => agent.name(),
        })
        .to_owned()
}

fn unseen(session: &LiveSession) -> Vec<String> {
    let path = session.cwd.as_ref();
    path.map(|path| path.to_string_lossy().into_owned())
        .into_iter()
        .chain(session.branch.clone())
        .chain(session.account.clone())
        .collect()
}

fn has(text: &str, word: &str) -> bool {
    text.to_lowercase().contains(word)
}

fn matches(session: &LiveSession, wanted: &[String]) -> bool {
    let mut known = unseen(session);
    known.extend([session.title.clone(), provider(session)]);
    wanted
        .iter()
        .all(|word| known.iter().any(|text| has(text, word)))
}

pub fn found_in(session: &LiveSession, query: &str) -> Option<String> {
    let wanted = words(query);
    let holds = |text: &str| wanted.iter().any(|word| has(text, word));
    if wanted.is_empty() || holds(&session.title) || holds(&provider(session)) {
        return None;
    }
    unseen(session).into_iter().find(|text| holds(text))
}

#[derive(Clone, Debug, PartialEq)]
pub enum Line {
    Tasks(String, Option<String>),
    Step(String, Option<String>),
    State(State, String),
}

pub fn line(session: &LiveSession, group: Group) -> Line {
    let state = match group {
        Group::Ended => State::Ended,
        _ => State::of(session),
    };
    let beacon = session.beacon.as_ref();
    if state == State::Working {
        let (done, all) = session.tasks;
        let now = beacon.map(|beacon| &beacon.now);
        if all > 0 {
            let task = now.and_then(|now| now.task.clone());
            return Line::Tasks(format!("{done}/{all}"), task);
        }
        let command = now.and_then(|now| now.command.clone());
        if command.is_some() {
            return Line::Step("Running".to_owned(), command);
        }
        let step = now.and_then(|now| now.step.clone());
        if let Some(step) = step.or_else(|| session.doing.clone()) {
            return Line::Step(step, None);
        }
    }
    let lattice = session.lattice.as_ref().and_then(|here| here.needs);
    let needs = lattice.or_else(|| beacon?.needs);
    let words = match (state, needs, &session.doing) {
        (State::Asks, Some(needs), _) => needs.to_owned(),
        (State::Failed, _, Some(told)) => format!("{}: {told}", state.words()),
        _ => state.words().to_owned(),
    };
    Line::State(state, words)
}

pub fn running_ms(session: &LiveSession, now_ms: u64) -> Option<u64> {
    let is_over = matches!(session.activity, Activity::Finished | Activity::Idle);
    let took = session.beacon.as_ref().and_then(|beacon| beacon.took_ms);
    if is_over {
        return took;
    }
    (session.since_ms > 0).then(|| now_ms.saturating_sub(session.since_ms))
}

pub fn clock(ms: u64) -> String {
    let seconds = ms / 1_000;
    match seconds {
        0..60 => format!("{seconds}s"),
        60..3_600 => format!("{}m{:02}s", seconds / 60, seconds % 60),
        3_600..86_400 => format!("{}h{:02}m", seconds / 3_600, seconds / 60 % 60),
        _ => format!("{}d{:02}h", seconds / 86_400, seconds / 3_600 % 24),
    }
}

pub fn summary(live: &Live, request: Option<(usize, usize)>) -> String {
    let alerting = live.sessions.iter().filter(|s| waits(s)).count();
    let working = live
        .sessions
        .iter()
        .filter(|session| State::of(session) == State::Working)
        .count();
    let mut parts = Vec::new();
    if alerting > 0 {
        let needs = if alerting == 1 { "needs" } else { "need" };
        parts.push(format!("{alerting} {needs} you"));
    }
    if working > 0 {
        parts.push(format!("{working} working"));
    }
    if let Some((at, all)) = request.filter(|(_, all)| *all > 1) {
        parts.push(format!("{at} of {all} requests"));
    }
    if parts.is_empty() {
        return "All quiet".to_owned();
    }
    parts.join(" · ")
}

const TITLE_CHARS: usize = 28;

pub fn peek(live: &Live, news: &HashSet<String>) -> Option<String> {
    let told = live
        .sessions
        .iter()
        .filter(|session| news.contains(&session.id))
        .filter_map(|session| Some((session, alerting(session)?.1)))
        .collect::<Vec<_>>();
    match told[..] {
        [] => None,
        [(session, needs)] => {
            let mut title = session.title.chars().take(TITLE_CHARS).collect::<String>();
            if title.len() < session.title.len() {
                title = format!("{}…", title.trim_end());
            }
            Some(format!("{title} {needs}"))
        }
        _ if told.iter().all(|(_, needs)| *needs == FINISHED) => {
            Some(format!("{} sessions finished", told.len()))
        }
        _ => Some(format!("{} sessions need you", told.len())),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Answer(&'static str),
    NextRequest { back: bool },
    Select { down: bool },
    Open,
    Beside { next: bool },
    Acknowledge,
    Snooze(u64),
    Resume,
    Jump,
    Hide,
    Prompt,
    Filter(String),
    Leave,
}

#[derive(Clone, Copy, Default)]
pub struct Looking<'a> {
    pub opened: bool,
    pub selected: Option<&'a LiveSession>,
    pub asks: bool,
    pub requests: usize,
}

pub struct Key<'a> {
    pub name: &'a str,
    pub typed: Option<&'a str>,
    pub shift: bool,
    pub ctrl: bool,
    pub other: bool,
    pub held: bool,
}

pub fn decide(key: &Key, looking: Looking) -> Option<Act> {
    let Looking {
        opened, selected, ..
    } = looking;
    if key.held && !matches!(key.name, "up" | "down") {
        return None;
    }
    if key.ctrl && !key.shift && !key.other && key.name == "f" && !opened {
        return Some(Act::Filter(String::new()));
    }
    if key.ctrl || key.other {
        return None;
    }
    let known = match key.name {
        "a" if looking.asks => Some(Act::Answer("a")),
        "d" if looking.asks => Some(Act::Answer("d")),
        "m" if looking.asks => Some(Act::Answer("m")),
        "tab" => {
            let back = key.shift;
            return (looking.requests > 1).then_some(Act::NextRequest { back });
        }
        "down" | "up" if opened => return None,
        "down" => Some(Act::Select { down: true }),
        "up" => Some(Act::Select { down: false }),
        "enter" => return selected.filter(|_| !opened).map(|_| Act::Open),
        "left" | "backspace" => return opened.then_some(Act::Leave),
        "escape" => Some(Act::Leave),
        "[" if opened => Some(Act::Beside { next: false }),
        "]" if opened => Some(Act::Beside { next: true }),
        "a" if selected.is_some_and(can_acknowledge) => Some(Act::Acknowledge),
        "s" if selected.is_some_and(is_snoozed) => Some(Act::Resume),
        "s" if selected.is_some_and(can_snooze) => {
            Some(Act::Snooze(if key.shift { 60 } else { 5 }))
        }
        "j" if selected.is_some() => Some(Act::Jump),
        "x" if selected.is_some() => Some(Act::Hide),
        "/" if selected.is_some() => Some(Act::Prompt),
        _ => None,
    };
    let is_taken = selected.is_some() && matches!(key.name, "a" | "s" | "j" | "x" | "/");
    known.or_else(|| {
        let typed = key.typed.filter(|typed| !typed.trim().is_empty())?;
        (!opened && !is_taken).then(|| Act::Filter(typed.to_owned()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alerts::tests::{live, session};

    fn at(id: &str, activity: Activity) -> LiveSession {
        let needs = match activity {
            Activity::NeedsYou => Some("needs permission"),
            Activity::Finished => Some(FINISHED),
            _ => None,
        };
        LiveSession {
            activity,
            ..session(id, needs)
        }
    }

    fn snoozed(id: &str) -> LiveSession {
        let mut session = at(id, Activity::NeedsYou);
        let beacon = session.beacon.as_mut().unwrap();
        beacon.alerting = false;
        beacon.now.attention = true;
        session
    }

    fn headless(id: &str) -> LiveSession {
        LiveSession {
            headless: true,
            ..at(id, Activity::Working)
        }
    }

    fn states(bar: &Bar) -> Vec<State> {
        bar.marks.iter().map(|(mark, _)| mark.state).collect()
    }

    #[test]
    fn marks_stand_in_order_and_what_does_not_fit_is_counted() {
        let some = live(vec![
            at("e", Activity::Idle),
            at("d", Activity::Working),
            snoozed("c"),
            at("b", Activity::NeedsYou),
            at("a", Activity::Finished),
            headless("f"),
        ]);
        let shown = bar(&some, false);
        use State::{Asks, Done, Idle, Working};
        assert_eq!(states(&shown), [Done, Asks, Asks, Working, Idle]);
        let faded = shown.marks.iter().map(|(mark, _)| mark.is_snoozed);
        assert_eq!(
            faded.collect::<Vec<_>>(),
            [false, false, true, false, false]
        );
        assert_eq!((shown.more, shown.alerting), (0, 2));

        let many = (0..14).map(|at_| at(&format!("{at_:02}"), Activity::Working));
        let many = bar(&live(many.collect()), false);
        assert_eq!((many.marks.len(), many.more, many.alerting), (10, 4, 0));
        assert_eq!(bar(&live(vec![]), false), Bar::default());
    }

    #[test]
    fn a_compact_pill_has_one_mark_for_each_state_and_how_many() {
        let sessions = (0..14).map(|at_| {
            let activity = match at_ {
                0..3 => Activity::NeedsYou,
                3..9 => Activity::Working,
                9 => Activity::Finished,
                _ => Activity::Idle,
            };
            at(&format!("{at_:02}"), activity)
        });
        let shown = bar(&live(sessions.collect()), true);
        assert_eq!(states(&shown), [State::Asks, State::Done, State::Working]);
        let counts = shown.marks.iter().map(|(_, count)| *count);
        assert_eq!(counts.collect::<Vec<_>>(), [3, 1, 6]);
        assert_eq!((shown.more, shown.alerting), (0, 4));
        let resting = live(vec![at("a", Activity::Idle), at("b", Activity::Idle)]);
        let resting = bar(&resting, true);
        assert_eq!(
            (states(&resting), resting.marks[0].1),
            (vec![State::Idle], 2)
        );
    }

    #[test]
    fn sessions_stand_in_groups_with_whoever_came_last_first() {
        let mut entries = Entries::default();
        let mut sessions = vec![
            at("a", Activity::Working),
            at("b", Activity::Working),
            at("c", Activity::Idle),
            headless("d"),
        ];
        sessions[0].since_ms = 5;
        sessions[1].since_ms = 9;
        let mut now = live(sessions);
        now.hidden = vec![at("h", Activity::Idle)];
        let ended = [at("z", Activity::Idle)];
        entries.follow(&now, 20);
        let shown = |entries: &Entries, now: &Live, query: &str| {
            entries
                .groups(now, &ended, query)
                .into_iter()
                .map(|(group, sessions)| {
                    let ids = sessions.iter().map(|session| session.id.as_str());
                    (group, ids.collect::<String>())
                })
                .collect::<Vec<_>>()
        };
        let group = |group, ids: &str| (group, ids.to_owned());
        assert_eq!(
            shown(&entries, &now, ""),
            [
                group(Group::Working, "ba"),
                group(Group::Idle, "c"),
                group(Group::Background, "d"),
                group(Group::Ended, "z"),
                group(Group::Hidden, "h"),
            ]
        );
        now.sessions[2] = at("c", Activity::Working);
        now.sessions[0] = at("a", Activity::NeedsYou);
        entries.follow(&now, 30);
        assert_eq!(
            shown(&entries, &now, "")[..2],
            [group(Group::NeedsYou, "a"), group(Group::Working, "cb")]
        );
        assert_eq!(
            shown(&entries, &now, "work/B claude"),
            [] as [(Group, String); 0]
        );
        assert_eq!(
            shown(&entries, &now, "WORK/b"),
            [group(Group::Working, "b")]
        );
    }

    #[test]
    fn a_snoozed_session_comes_back_when_it_alerts_again() {
        let mut session = snoozed("a");
        assert_eq!(Group::of(&session), Group::Snoozed);
        assert!(is_snoozed(&session) && !can_snooze(&session));
        session.beacon.as_mut().unwrap().alerting = true;
        assert_eq!(Group::of(&session), Group::NeedsYou);
        assert!(!is_snoozed(&session) && can_snooze(&session));
        let mut seen = snoozed("b");
        seen.beacon.as_mut().unwrap().now.in_view = true;
        assert_eq!(Group::of(&seen), Group::NeedsYou);
    }

    #[test]
    fn only_what_ended_is_acknowledged_and_what_asks_is_not_hidden() {
        for (activity, can) in [
            (Activity::Finished, true),
            (Activity::Failed, true),
            (Activity::Stalled, true),
            (Activity::NeedsYou, false),
            (Activity::Working, false),
        ] {
            assert_eq!(can_acknowledge(&at("a", activity)), can);
        }
        let mut now = live(vec![at("a", Activity::NeedsYou), at("b", Activity::Idle)]);
        now.requests = vec![
            serde_json::from_value(serde_json::json!({
                "id": 1, "session_id": "a", "agent_id": null, "tool_name": "Bash",
                "tool_input": {}, "permission_suggestions": null, "kind": "tool",
                "created_ms": 0, "tool_use_id": null,
            }))
            .unwrap(),
        ];
        assert!(!can_hide(&now.sessions[0], &now));
        assert!(can_hide(&now.sessions[1], &now));
    }

    #[test]
    fn a_line_says_the_plan_the_command_or_the_state() {
        let mut session = at("a", Activity::Working);
        session.doing = None;
        assert_eq!(
            line(&session, Group::Working),
            Line::State(State::Working, "working".to_owned())
        );
        session.beacon.as_mut().unwrap().now.command = Some("npm test".to_owned());
        assert_eq!(
            line(&session, Group::Working),
            Line::Step("Running".to_owned(), Some("npm test".to_owned()))
        );
        session.tasks = (3, 7);
        assert_eq!(
            line(&session, Group::Working),
            Line::Tasks("3/7".to_owned(), None)
        );
        assert_eq!(
            line(&at("b", Activity::NeedsYou), Group::NeedsYou),
            Line::State(State::Asks, "needs permission".to_owned())
        );
        assert_eq!(
            line(&at("c", Activity::Idle), Group::Ended),
            Line::State(State::Ended, "ended".to_owned())
        );
    }

    #[test]
    fn times_and_sums_read_as_in_beacon() {
        let times = [8_000, 361_000, 7_500_000, 97_200_000].map(clock);
        assert_eq!(times, ["8s", "6m01s", "2h05m", "1d03h"]);
        assert_eq!(summary(&live(vec![]), None), "All quiet");
        let some = live(vec![
            at("a", Activity::NeedsYou),
            at("b", Activity::Working),
            at("c", Activity::Working),
        ]);
        assert_eq!(summary(&some, Some((1, 1))), "1 needs you · 2 working");
        assert_eq!(
            summary(&some, Some((2, 3))),
            "1 needs you · 2 working · 2 of 3 requests"
        );
    }

    #[test]
    fn the_label_names_the_session_or_how_many() {
        let mut named = at("a", Activity::NeedsYou);
        named.title = "Repair the gate of the northern orchard".to_owned();
        let some = live(vec![
            named,
            at("b", Activity::Finished),
            at("c", Activity::Finished),
        ]);
        let news = |ids: &[&str]| peek(&some, &ids.iter().map(|id| (*id).to_owned()).collect());
        assert_eq!(
            news(&["a"]).unwrap(),
            "Repair the gate of the north… needs permission"
        );
        assert_eq!(news(&["b", "c"]).unwrap(), "2 sessions finished");
        assert_eq!(news(&["a", "b"]).unwrap(), "2 sessions need you");
        assert_eq!(news(&["gone"]), None);
    }

    fn press<'a>(name: &'a str) -> Key<'a> {
        Key {
            name,
            typed: (name.chars().count() == 1).then_some(name),
            shift: false,
            ctrl: false,
            other: false,
            held: false,
        }
    }

    #[test]
    fn letters_answer_a_request_first_and_then_act_on_the_session() {
        let done = at("a", Activity::Finished);
        let asking = Looking {
            selected: Some(&done),
            asks: true,
            requests: 1,
            ..Looking::default()
        };
        let resting = Looking {
            asks: false,
            ..asking
        };
        for letter in ["a", "d", "m"] {
            assert_eq!(decide(&press(letter), asking), Some(Act::Answer(letter)));
        }
        assert_eq!(decide(&press("a"), resting), Some(Act::Acknowledge));
        assert_eq!(decide(&press("x"), resting), Some(Act::Hide));
        assert_eq!(decide(&press("j"), resting), Some(Act::Jump));
        assert_eq!(decide(&press("/"), resting), Some(Act::Prompt));
        assert_eq!(decide(&press("s"), resting), None);
        assert_eq!(decide(&press("enter"), resting), Some(Act::Open));
        assert_eq!(decide(&press("tab"), asking), None);
        let several = Looking {
            requests: 2,
            ..asking
        };
        assert_eq!(
            decide(&press("tab"), several),
            Some(Act::NextRequest { back: false })
        );
    }

    #[test]
    fn s_snoozes_for_five_minutes_or_an_hour_and_ends_it() {
        let (asks, quiet) = (at("a", Activity::NeedsYou), snoozed("a"));
        let on = |session| Looking {
            selected: Some(session),
            ..Looking::default()
        };
        let long = Key {
            shift: true,
            ..press("s")
        };
        assert_eq!(decide(&press("s"), on(&asks)), Some(Act::Snooze(5)));
        assert_eq!(decide(&long, on(&asks)), Some(Act::Snooze(60)));
        assert_eq!(decide(&press("s"), on(&quiet)), Some(Act::Resume));
    }

    #[test]
    fn other_letters_filter_and_held_or_modified_keys_do_nothing() {
        let list = Looking::default();
        let typed = |text: &str| Some(Act::Filter(text.to_owned()));
        assert_eq!(decide(&press("g"), list), typed("g"));
        assert_eq!(decide(&press("a"), list), typed("a"));
        assert_eq!(decide(&press(" "), list), None);
        let find = Key {
            ctrl: true,
            ..press("f")
        };
        assert_eq!(decide(&find, list), typed(""));
        let copy = Key {
            ctrl: true,
            ..press("c")
        };
        assert_eq!(decide(&copy, list), None);
        let held = |name| Key {
            held: true,
            ..press(name)
        };
        assert_eq!(decide(&held("a"), list), None);
        assert_eq!(
            decide(&held("down"), list),
            Some(Act::Select { down: true })
        );
        let open = Looking {
            opened: true,
            ..list
        };
        assert_eq!(decide(&press("g"), open), None);
        assert_eq!(decide(&press("]"), open), Some(Act::Beside { next: true }));
        for key in ["escape", "left", "backspace"] {
            assert_eq!(decide(&press(key), open), Some(Act::Leave));
        }
    }
}
