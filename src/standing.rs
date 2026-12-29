use crate::agents::steps::{Step, named};
use crate::live::Activity;
use crate::system::{local_date, local_time};
use beacon_core::input_preview;
use beacon_core::progress::StepKind;
use serde_json::Value;
use std::mem::discriminant;
use std::path::Path;
use std::time::Duration;

const UNTIMED: u64 = 5_000;
const SETTLES: u64 = 1_000;
const MINUTE: u64 = 60_000;
const WITHIN_MINUTES: u64 = 24 * 60;
const LONGEST_TOOL: usize = 14;
const LONGEST_THING: usize = 60;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Doing {
    Starting,
    Waking,
    Thinking,
    Writing,
    Running(String),
    Reading(String),
    Editing(String),
    SearchingFiles,
    SearchingWeb,
    Using(String),
    Summarising,
    Retrying(Option<(u64, u64)>),
    OpeningTerminal,
    MovingHere(&'static str),
    Working,
    ForAgents(Vec<String>),
    ForCommands(Vec<String>),
    Until(u64),
    Waiting,
    Permission(String),
    Question,
    Plan,
    SignIn,
    Trust(String),
    InTerminal,
    NeedsYou,
    Finished,
    Stopped,
    Ready,
    Failed(Option<&'static str>),
    NoResponse,
    LimitReached(Option<u64>),
    Full,
    Disconnected,
    Unavailable(&'static str),
    Asleep,
    Ended,
    NotSignedIn,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mark {
    Busy,
    Waits,
    NeedsYou,
    Done,
    Stopped,
    Trouble,
    Off,
    Asleep,
    None,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Standing {
    pub doing: Doing,
    pub since_ms: u64,
    pub took_ms: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Line {
    pub before: String,
    pub thing: String,
    pub after: String,
}

impl Line {
    fn of(before: impl Into<String>) -> Self {
        Self {
            before: before.into(),
            ..Self::default()
        }
    }

    fn with(before: &str, thing: &str, after: &str) -> Self {
        Self {
            before: before.to_owned(),
            thing: thing.split_whitespace().collect::<Vec<_>>().join(" "),
            after: after.to_owned(),
        }
    }

    pub fn text(&self) -> String {
        let thing = shortened(&self.thing, LONGEST_THING);
        let gap = if thing.is_empty() { "" } else { " " };
        format!("{}{gap}{thing}{}", self.before, self.after)
    }
}

pub fn shortened(text: &str, longest: usize) -> String {
    let count = text.chars().count();
    if count <= longest {
        return text.to_owned();
    }
    let kept = longest - 1;
    let start = text.chars().take(kept.div_ceil(2)).collect::<String>();
    let end = text.chars().skip(count - kept / 2).collect::<String>();
    format!("{}…{}", start.trim_end(), end.trim_start())
}

pub fn passed(ms: u64) -> String {
    let seconds = ms / 1_000;
    match seconds {
        0..60 => format!("{seconds}s"),
        60..3_600 => format!("{}m", seconds / 60),
        3_600..86_400 => format!("{}h {}m", seconds / 3_600, seconds / 60 % 60),
        _ => format!("{}d {}h", seconds / 86_400, seconds / 3_600 % 24),
    }
}

fn left(ms: u64) -> String {
    passed(match ms {
        0..60_000 => ms,
        _ => ms.next_multiple_of(60_000),
    })
}

pub fn next_fire(schedule: &str, now_ms: u64) -> Option<u64> {
    let mut fields = schedule.split_whitespace();
    let mut number = || fields.next()?.parse::<i64>().ok();
    let (minute, hour) = (number()?, number()?);
    let (day, month) = (number(), number());
    let time = format!("{hour:02}:{minute:02}");
    let start = now_ms - now_ms % MINUTE;
    (0..=WITHIN_MINUTES)
        .map(|minutes| start + minutes * MINUTE)
        .find(|&at| {
            local_time(at) == time && {
                let (_, in_month, on_day) = local_date(at);
                day.is_none_or(|day| day == on_day) && month.is_none_or(|month| month == in_month)
            }
        })
}

impl From<Activity> for Doing {
    fn from(activity: Activity) -> Self {
        match activity {
            Activity::NeedsYou => Self::NeedsYou,
            Activity::Failed => Self::Failed(None),
            Activity::Stalled => Self::NoResponse,
            Activity::Working => Self::Working,
            Activity::Waiting => Self::Waiting,
            Activity::Finished => Self::Finished,
            Activity::Idle => Self::Ready,
        }
    }
}

impl Doing {
    pub fn activity(&self) -> Activity {
        match self {
            Self::Starting
            | Self::Waking
            | Self::Thinking
            | Self::Writing
            | Self::Running(_)
            | Self::Reading(_)
            | Self::Editing(_)
            | Self::SearchingFiles
            | Self::SearchingWeb
            | Self::Using(_)
            | Self::Summarising
            | Self::Retrying(_)
            | Self::OpeningTerminal
            | Self::MovingHere(_)
            | Self::Working => Activity::Working,
            Self::ForAgents(_) | Self::ForCommands(_) | Self::Until(_) | Self::Waiting => {
                Activity::Waiting
            }
            Self::Permission(_)
            | Self::Question
            | Self::Plan
            | Self::SignIn
            | Self::Trust(_)
            | Self::InTerminal
            | Self::NeedsYou => Activity::NeedsYou,
            Self::Finished => Activity::Finished,
            Self::NoResponse => Activity::Stalled,
            Self::Failed(_)
            | Self::LimitReached(_)
            | Self::Full
            | Self::Disconnected
            | Self::Unavailable(_)
            | Self::NotSignedIn => Activity::Failed,
            Self::Stopped | Self::Ready | Self::Asleep | Self::Ended => Activity::Idle,
        }
    }

    pub fn mark(&self) -> Mark {
        match self {
            Self::Stopped => Mark::Stopped,
            Self::Ready => Mark::None,
            Self::Asleep => Mark::Asleep,
            Self::Ended | Self::NotSignedIn => Mark::Off,
            doing => doing.activity().mark(),
        }
    }

    pub fn of_step(kind: StepKind, label: &str, command: Option<&str>, helpers: u32) -> Self {
        let file = |verb: &str| {
            let path = label.strip_prefix(verb)?.trim();
            Some(crate::files::name(Path::new(path)))
        };
        let known = match kind {
            StepKind::Run => command.map(|command| Self::Running(command.to_owned())),
            StepKind::Read => file("Reading ").map(Self::Reading),
            StepKind::Edit => file("Editing ").map(Self::Editing),
            StepKind::Search => Some(Self::SearchingFiles),
            StepKind::Web => (label == "Searching").then_some(Self::SearchingWeb),
            StepKind::Agent => Some(Self::ForAgents(vec![
                String::new();
                helpers.max(1) as usize
            ])),
            StepKind::Mcp => named(label)
                .split_once(": ")
                .map(|(server, _)| Self::Using(server.to_owned())),
            _ => None,
        };
        known.unwrap_or(Self::Working)
    }

    pub fn of_tool(step: &Step) -> Self {
        let detail = step.detail.lines().next().unwrap_or_default().trim();
        let file = || match step.changes.first() {
            Some(change) => crate::files::name(Path::new(&change.path)),
            None => crate::files::name(Path::new(detail)),
        };
        let name = step.name.to_lowercase();
        let has = |parts: &[&str]| parts.iter().any(|part| name.contains(part));
        if let Some((server, _)) = step.name.split_once(": ") {
            return Self::Using(server.to_owned());
        }
        if has(&["web search", "websearch", "search_web"]) {
            return Self::SearchingWeb;
        }
        if detail.is_empty() || detail.starts_with('{') {
            return Self::Working;
        }
        match () {
            () if !step.changes.is_empty() || has(&["edit", "write_file"]) || name == "write" => {
                Self::Editing(file())
            }
            () if has(&["bash", "shell", "run_command"]) => Self::Running(detail.to_owned()),
            () if has(&["grep", "glob", "find"]) || name == "search" => Self::SearchingFiles,
            () if ["read", "read_file", "view_file"].contains(&name.as_str()) => {
                Self::Reading(file())
            }
            () => Self::Working,
        }
    }

    pub fn permission(tool: &str, input: &Value) -> Self {
        let preview = input_preview(if tool.starts_with("mcp__") { "" } else { tool }, input);
        let file = ["file_path", "notebook_path"]
            .iter()
            .find_map(|key| input[key].as_str());
        let wanted = file.map_or(preview, |path| crate::files::name(Path::new(path)));
        Self::Permission(match tool {
            "Bash" | "PowerShell" | "Shell" => wanted,
            tool => format!("{} {wanted}", named(tool)).trim().to_owned(),
        })
    }

    pub fn trusts(question: &str) -> Option<Self> {
        let mut blocks = question.split("\n\n");
        let asks = blocks.next()?.trim();
        let folder = blocks.next()?.trim();
        (asks == "Trust this folder?").then(|| Self::Trust(crate::files::name(Path::new(folder))))
    }

    pub fn is_of(&self, activity: Activity) -> bool {
        let own = self.activity();
        own == activity
            || match activity {
                Activity::Working => own == Activity::Waiting,
                Activity::Failed => *self == Self::SignIn,
                Activity::Idle => own == Activity::Finished,
                _ => false,
            }
    }

    fn has_time(&self) -> bool {
        !matches!(
            self,
            Self::Until(_)
                | Self::Retrying(_)
                | Self::LimitReached(_)
                | Self::NoResponse
                | Self::Ready
                | Self::Full
                | Self::Disconnected
                | Self::Unavailable(_)
                | Self::Asleep
                | Self::Ended
                | Self::NotSignedIn
        )
    }

    pub fn short(&self) -> String {
        let word = match self {
            Self::Starting => "Starting",
            Self::Waking => "Waking",
            Self::Thinking => "Thinking",
            Self::Writing => "Writing",
            Self::Running(_) => "Running",
            Self::Reading(_) => "Reading",
            Self::Editing(_) => "Editing",
            Self::SearchingFiles | Self::SearchingWeb => "Searching",
            Self::Using(tool) if tool.chars().count() <= LONGEST_TOOL => tool,
            Self::Using(_) => "Using tool",
            Self::Summarising => "Summarising",
            Self::Retrying(_) => "Retrying",
            Self::OpeningTerminal | Self::MovingHere(_) => "Moving",
            Self::Working => "Working",
            Self::Until(at) => return format!("Until {}", local_time(*at)),
            Self::ForAgents(_) | Self::ForCommands(_) | Self::Waiting => "Waiting",
            Self::Permission(_) => "Permission",
            Self::Question => "Question",
            Self::Plan => "Approve plan",
            Self::SignIn => "Sign in",
            Self::Trust(_) => "Trust folder",
            Self::InTerminal => "Needs input",
            Self::NeedsYou => "Needs you",
            Self::Finished => "Finished",
            Self::Stopped => "Stopped",
            Self::Ready => "Ready",
            Self::Failed(_) => "Failed",
            Self::NoResponse => "No response",
            Self::LimitReached(_) => "Limit reached",
            Self::Full => "Full",
            Self::Disconnected => "Disconnected",
            Self::Unavailable(_) => "Unavailable",
            Self::Asleep => "Asleep",
            Self::Ended => "Ended",
            Self::NotSignedIn => "Not signed in",
        };
        word.to_owned()
    }

    pub fn words(&self) -> Line {
        let several = |names: &[String], what: &str| match names {
            [only] if !only.is_empty() => Line::with("Waiting for", only, ""),
            [_] => Line::of(format!("Waiting for 1 {what}")),
            names => Line::of(format!("Waiting for {} {what}s", names.len())),
        };
        match self {
            Self::Running(command) => Line::with("Running", command, ""),
            Self::Reading(file) => Line::with("Reading", file, ""),
            Self::Editing(file) => Line::with("Editing", file, ""),
            Self::SearchingFiles => Line::of("Searching files"),
            Self::SearchingWeb => Line::of("Searching the web"),
            Self::Using(tool) => Line::with("Using", tool, ""),
            Self::Summarising => Line::of("Summarising the conversation"),
            Self::Retrying(Some((at, of))) => Line::of(format!("Retrying, {at} of {of}")),
            Self::OpeningTerminal => Line::of("Opening the terminal"),
            Self::MovingHere(agent) => Line::of(format!("Moving {agent} here")),
            Self::ForAgents(names) => several(names, "agent"),
            Self::ForCommands(names) => several(names, "command"),
            Self::Until(at) => Line::of(format!("Waiting until {}", local_time(*at))),
            Self::Permission(what) if what.is_empty() => Line::of("Waiting for your permission"),
            Self::Permission(what) => Line::with("Allow", what, "?"),
            Self::Question => Line::of("Waiting for your answer"),
            Self::Plan => Line::of("Plan ready to approve"),
            Self::SignIn => Line::of("Sign-in required"),
            Self::Trust(folder) => Line::with("Trust", folder, "?"),
            Self::InTerminal => Line::of("Input needed in the terminal"),
            Self::NeedsYou => Line::of("Waiting for you"),
            Self::Stopped => Line::of("Stopped by you"),
            Self::LimitReached(_) => Line::of("Plan limit reached"),
            Self::Full => Line::of("Conversation full"),
            Self::Disconnected => Line::of("Connection lost"),
            Self::Unavailable(agent) => Line::of(format!("{agent} unavailable")),
            doing => Line::of(doing.short()),
        }
    }
}

impl Mark {
    pub fn key(self) -> &'static str {
        match self {
            Self::Busy => "busy",
            Self::Waits => "waiting",
            Self::NeedsYou => "needs_you",
            Self::Done => "done",
            Self::Stopped => "stopped",
            Self::Trouble => "trouble",
            Self::Off => "ended",
            Self::Asleep => "asleep",
            Self::None => "ready",
        }
    }
}

impl Activity {
    pub fn mark(self) -> Mark {
        match self {
            Self::NeedsYou => Mark::NeedsYou,
            Self::Failed | Self::Stalled => Mark::Trouble,
            Self::Working => Mark::Busy,
            Self::Waiting => Mark::Waits,
            Self::Finished => Mark::Done,
            Self::Idle => Mark::None,
        }
    }
}

impl Standing {
    pub fn new(doing: impl Into<Doing>, since_ms: u64) -> Self {
        Self {
            doing: doing.into(),
            since_ms,
            took_ms: None,
        }
    }

    fn time(&self, now_ms: u64) -> Option<String> {
        let since = now_ms.saturating_sub(self.since_ms);
        match &self.doing {
            Doing::Until(at) => {
                (*at > now_ms).then(|| format!("{} left", left(at.saturating_sub(now_ms))))
            }
            Doing::LimitReached(resets) => {
                resets.map(|resets| format!("resets at {}", local_time(resets)))
            }
            Doing::Finished | Doing::Stopped | Doing::Failed(_) => self
                .took_ms
                .filter(|took| *took >= 1_000)
                .map(|took| crate::ui::scripts::lasted(Duration::from_millis(took))),
            doing => {
                (doing.has_time() && self.since_ms > 0 && since >= UNTIMED).then(|| passed(since))
            }
        }
    }

    pub fn line(&self, now_ms: u64) -> Line {
        let mut line = self.doing.words();
        if self.doing == Doing::NoResponse && self.since_ms > 0 {
            let silent = passed(now_ms.saturating_sub(self.since_ms));
            line.after = format!(" for {silent}");
        }
        if let Some(time) = self.time(now_ms) {
            line.after = format!("{} · {time}", line.after);
        }
        if let Doing::Failed(Some(why)) = self.doing {
            line.after = format!("{} · {why}", line.after);
        }
        line
    }

    pub fn sentence(&self, now_ms: u64) -> String {
        let line = self.line(now_ms).text();
        match &self.doing {
            Doing::ForAgents(names) | Doing::ForCommands(names) if names.len() > 1 => {
                let known = names.iter().filter(|name| !name.is_empty());
                let known = known.map(|name| shortened(name, LONGEST_THING));
                std::iter::once(line)
                    .chain(known)
                    .collect::<Vec<_>>()
                    .join("\n")
            }
            _ => line,
        }
    }

    pub fn next_word_ms(&self, now_ms: u64) -> Option<u64> {
        let since = now_ms.saturating_sub(self.since_ms);
        match &self.doing {
            Doing::Until(at) => match at.checked_sub(now_ms)? {
                0 => None,
                left @ 1..=60_000 => Some((left - 1) % 1_000 + 1),
                left => Some((left - 1) % 60_000 + 1),
            },
            Doing::Finished | Doing::Stopped | Doing::Failed(_) => None,
            doing if doing.has_time() || *doing == Doing::NoResponse => {
                (self.since_ms > 0).then(|| match since {
                    0..UNTIMED => UNTIMED - since,
                    UNTIMED..60_000 => 1_000 - since % 1_000,
                    _ => 60_000 - since % 60_000,
                })
            }
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    pub standing: Standing,
    next: Option<(Doing, u64)>,
}

impl Shown {
    pub fn new(standing: Standing) -> Self {
        Self {
            standing,
            next: None,
        }
    }

    pub fn follow(&mut self, told: &Standing, now_ms: u64) -> Option<u64> {
        let shown = &mut self.standing;
        shown.took_ms = told.took_ms;
        if shown.doing == told.doing {
            self.next = None;
            return None;
        }
        let stays_busy = [&shown.doing, &told.doing]
            .iter()
            .all(|doing| doing.activity() == Activity::Working);
        let first_ms = match &self.next {
            Some((next, first_ms)) if *next == told.doing => *first_ms,
            _ => now_ms,
        };
        let lasted = now_ms.saturating_sub(first_ms);
        let gives_way = matches!(
            shown.doing,
            Doing::Working
                | Doing::Starting
                | Doing::Waking
                | Doing::OpeningTerminal
                | Doing::MovingHere(_)
        );
        if stays_busy && !gives_way && lasted < SETTLES {
            self.next = Some((told.doing.clone(), first_ms));
            return Some(SETTLES - lasted);
        }
        let is_same_wait = told.doing.activity() == Activity::Waiting
            && discriminant(&shown.doing) == discriminant(&told.doing);
        *self = Self::new(Standing {
            since_ms: match told.doing {
                Doing::NoResponse => told.since_ms,
                _ if is_same_wait => shown.since_ms,
                _ => first_ms,
            },
            ..told.clone()
        });
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn line(doing: Doing, passed_ms: u64) -> String {
        Standing::new(doing, 1_000).line(1_000 + passed_ms).text()
    }

    #[test]
    fn every_state_has_its_words() {
        let thing = |name: &str| name.to_owned();
        for (doing, long, short) in [
            (Doing::Starting, "Starting", "Starting"),
            (Doing::Waking, "Waking", "Waking"),
            (Doing::Thinking, "Thinking", "Thinking"),
            (Doing::Writing, "Writing", "Writing"),
            (
                Doing::Running(thing("cargo test")),
                "Running cargo test",
                "Running",
            ),
            (Doing::Reading(thing("a.rs")), "Reading a.rs", "Reading"),
            (Doing::Editing(thing("a.rs")), "Editing a.rs", "Editing"),
            (Doing::SearchingFiles, "Searching files", "Searching"),
            (Doing::SearchingWeb, "Searching the web", "Searching"),
            (
                Doing::Using(thing("Playwright")),
                "Using Playwright",
                "Playwright",
            ),
            (
                Doing::Using(thing("Google Calendar")),
                "Using Google Calendar",
                "Using tool",
            ),
            (
                Doing::Summarising,
                "Summarising the conversation",
                "Summarising",
            ),
            (
                Doing::Retrying(Some((2, 3))),
                "Retrying, 2 of 3",
                "Retrying",
            ),
            (Doing::Retrying(None), "Retrying", "Retrying"),
            (Doing::OpeningTerminal, "Opening the terminal", "Moving"),
            (Doing::MovingHere("Codex"), "Moving Codex here", "Moving"),
            (Doing::Working, "Working", "Working"),
            (
                Doing::ForAgents(vec![thing("Explore")]),
                "Waiting for Explore",
                "Waiting",
            ),
            (
                Doing::ForAgents(vec![thing("Explore"), thing("Plan"), String::new()]),
                "Waiting for 3 agents",
                "Waiting",
            ),
            (
                Doing::ForCommands(vec![thing("npm test")]),
                "Waiting for npm test",
                "Waiting",
            ),
            (
                Doing::ForCommands(vec![String::new()]),
                "Waiting for 1 command",
                "Waiting",
            ),
            (Doing::Waiting, "Waiting", "Waiting"),
            (
                Doing::Permission(thing("git push")),
                "Allow git push?",
                "Permission",
            ),
            (Doing::Question, "Waiting for your answer", "Question"),
            (Doing::Plan, "Plan ready to approve", "Approve plan"),
            (Doing::SignIn, "Sign-in required", "Sign in"),
            (
                Doing::Trust(thing("orchard")),
                "Trust orchard?",
                "Trust folder",
            ),
            (
                Doing::InTerminal,
                "Input needed in the terminal",
                "Needs input",
            ),
            (Doing::NeedsYou, "Waiting for you", "Needs you"),
            (Doing::Finished, "Finished", "Finished"),
            (Doing::Stopped, "Stopped by you", "Stopped"),
            (Doing::Ready, "Ready", "Ready"),
            (Doing::Failed(None), "Failed", "Failed"),
            (
                Doing::LimitReached(None),
                "Plan limit reached",
                "Limit reached",
            ),
            (Doing::Full, "Conversation full", "Full"),
            (Doing::Disconnected, "Connection lost", "Disconnected"),
            (
                Doing::Unavailable("Codex"),
                "Codex unavailable",
                "Unavailable",
            ),
            (Doing::Asleep, "Asleep", "Asleep"),
            (Doing::Ended, "Ended", "Ended"),
            (Doing::NotSignedIn, "Not signed in", "Not signed in"),
        ] {
            assert_eq!(
                (line(doing.clone(), 0), doing.short()),
                (long.into(), short.into())
            );
        }
    }

    #[test]
    fn a_time_says_how_long_what_is_left_or_what_it_took() {
        assert_eq!(line(Doing::Thinking, 4_999), "Thinking");
        assert_eq!(line(Doing::Thinking, 12_400), "Thinking · 12s");
        let agents = Doing::ForAgents(vec!["Explore".to_owned()]);
        assert_eq!(line(agents, 190_000), "Waiting for Explore · 3m");
        assert_eq!(line(Doing::NoResponse, 360_000), "No response for 6m");
        let allows = Doing::Permission("git push".to_owned());
        assert_eq!(line(allows, 12_000), "Allow git push? · 12s");

        let until = 1_000 + 4 * 60_000;
        let waits = line(Doing::Until(until), 5_000);
        assert_eq!(
            waits,
            format!("Waiting until {} · 4m left", local_time(until))
        );
        let limit = line(Doing::LimitReached(Some(until)), 0);
        let resets = local_time(until);
        assert_eq!(limit, format!("Plan limit reached · resets at {resets}"));

        let ended = |doing| Standing {
            took_ms: Some(141_000),
            ..Standing::new(doing, 1_000)
        };
        let told = |doing| ended(doing).line(900_000).text();
        assert_eq!(told(Doing::Finished), "Finished · 2m 21s");
        assert_eq!(told(Doing::Stopped), "Stopped by you · 2m 21s");
        assert_eq!(
            told(Doing::Failed(Some("Billing problem"))),
            "Failed · 2m 21s · Billing problem"
        );
    }

    #[test]
    fn a_long_thing_is_cut_in_the_middle_and_the_time_stays() {
        let command = format!("cargo test {} --locked", "a".repeat(80));
        let told = line(Doing::Running(command), 24_000);
        assert!(told.starts_with("Running cargo test aaa"), "{told}");
        assert!(told.ends_with("--locked · 24s"), "{told}");
        assert!(told.contains('…'));
    }

    #[test]
    fn several_are_named_in_the_whole_sentence() {
        let names = ["Explore", "Plan"].map(str::to_owned).to_vec();
        let standing = Standing::new(Doing::ForAgents(names), 0);
        assert_eq!(standing.sentence(0), "Waiting for 2 agents\nExplore\nPlan");
    }

    #[test]
    fn the_clock_only_wakes_for_a_new_word() {
        let next = |doing, passed: u64| Standing::new(doing, 1_000).next_word_ms(1_000 + passed);
        assert_eq!(next(Doing::Thinking, 0), Some(5_000));
        assert_eq!(next(Doing::Thinking, 7_300), Some(700));
        assert_eq!(next(Doing::Thinking, 90_000), Some(30_000));
        assert_eq!(next(Doing::Finished, 90_000), None);
        assert_eq!(next(Doing::Ready, 0), None);
        assert_eq!(next(Doing::Until(1_000), 0), None);
    }

    #[test]
    fn a_short_step_does_not_flicker_but_a_new_turn_of_events_shows_at_once() {
        let told = |doing, since_ms| Standing::new(doing, since_ms);
        let mut shown = Shown::new(told(Doing::Thinking, 100));
        let reads = told(Doing::Reading("a.rs".to_owned()), 100);
        assert_eq!(shown.follow(&reads, 1_000), Some(1_000));
        assert_eq!(shown.standing.doing, Doing::Thinking);
        assert_eq!(shown.follow(&told(Doing::Thinking, 100), 1_300), None);
        assert_eq!(shown.standing, told(Doing::Thinking, 100));

        assert_eq!(shown.follow(&reads, 2_000), Some(1_000));
        assert_eq!(shown.follow(&reads, 2_400), Some(600));
        assert_eq!(shown.follow(&reads, 3_000), None);
        assert_eq!(shown.standing, told(reads.doing.clone(), 2_000));

        assert_eq!(shown.follow(&told(Doing::Question, 3_100), 3_100), None);
        assert_eq!(shown.standing, told(Doing::Question, 3_100));
        let moving = told(Doing::MovingHere("Codex"), 3_150);
        assert_eq!(shown.follow(&moving, 3_150), None);
        assert_eq!(shown.follow(&reads, 3_200), None);
        assert_eq!(shown.standing.doing, reads.doing);
        let waits = |count| told(Doing::ForAgents(vec![String::new(); count]), 3_300);
        assert_eq!(shown.follow(&waits(3), 3_300), None);
        assert_eq!(shown.follow(&waits(2), 9_000), None);
        assert_eq!(shown.standing, waits(2));
        assert_eq!(shown.follow(&told(Doing::Finished, 9_400), 9_400), None);
        assert_eq!(shown.standing.doing, Doing::Finished);
    }

    #[test]
    fn a_tool_is_told_by_what_it_does() {
        let of = |name: &str, detail: &str| {
            Doing::of_tool(&Step {
                name: named(name),
                detail: detail.to_owned(),
                ..Step::default()
            })
        };
        let thing = |name: &str| name.to_owned();
        for shell in ["Bash", "PowerShell", "Shell", "run_command"] {
            assert_eq!(of(shell, "npm test"), Doing::Running(thing("npm test")));
        }
        for reads in ["Read", "view_file"] {
            let told = of(reads, "src/ui/forecast.rs");
            assert_eq!(told, Doing::Reading(thing("forecast.rs")));
        }
        for edits in ["Edit", "Write", "write_file", "edit_file"] {
            let told = of(edits, "src/forecast.rs");
            assert_eq!(told, Doing::Editing(thing("forecast.rs")));
        }
        for searches in ["Grep", "Glob", "grep_search", "Search"] {
            assert_eq!(of(searches, "gate"), Doing::SearchingFiles);
        }
        for searches in ["WebSearch", "Web search", "search_web"] {
            assert_eq!(of(searches, "gate"), Doing::SearchingWeb);
        }
        let browses = of("mcp__playwright__browser_click", "");
        assert_eq!(browses, Doing::Using(thing("playwright")));
        for unknown in [
            ("Bash", ""),
            ("TaskCreate", "Oil it"),
            ("Read", "{\"a\":1}"),
        ] {
            assert_eq!(of(unknown.0, unknown.1), Doing::Working);
        }
    }

    #[test]
    fn a_step_from_beacon_is_told_by_its_kind() {
        let of = |kind, label, command| Doing::of_step(kind, label, command, 2);
        let runs = of(StepKind::Run, "Running cargo test", Some("cargo test"));
        assert_eq!(runs, Doing::Running("cargo test".to_owned()));
        let reads = of(StepKind::Read, "Reading src/forecast.rs", None);
        assert_eq!(reads, Doing::Reading("forecast.rs".to_owned()));
        assert_eq!(of(StepKind::Read, "Read", None), Doing::Working);
        let uses = of(StepKind::Mcp, "mcp__github__get_issue", None);
        assert_eq!(uses, Doing::Using("github".to_owned()));
        let waits = of(StepKind::Agent, "Agent", None);
        assert_eq!(waits, Doing::ForAgents(vec![String::new(); 2]));
        assert_eq!(of(StepKind::Prompt, "Prompt", None), Doing::Working);
    }

    #[test]
    fn a_request_names_what_it_wants_to_do() {
        let of = |tool, input| Standing::new(Doing::permission(tool, &input), 0);
        let pushes = of("Bash", json!({"command": "git push"}));
        assert_eq!(pushes.line(0).text(), "Allow git push?");
        let writes = of("Write", json!({"file_path": "/work/orchard/gate.txt"}));
        assert_eq!(writes.line(0).text(), "Allow Write gate.txt?");
        let trusts = Doing::trusts("Trust this folder?\n\n/work/orchard\n\nFiles here can run");
        assert_eq!(trusts, Some(Doing::Trust("orchard".to_owned())));
        assert_eq!(Doing::trusts("Which gate?\n\nThe wide one"), None);
    }

    #[test]
    fn a_single_wake_up_is_told_by_its_time() {
        let now = 1_797_943_620_000;
        let (_, month, day) = local_date(now + 5 * MINUTE);
        let at = local_time(now + 5 * MINUTE);
        let (hour, minute) = at.split_once(':').unwrap();
        let schedule = format!("{minute} {hour} {day} {month} *");
        assert_eq!(next_fire(&schedule, now), Some(now + 5 * MINUTE));
        assert_eq!(next_fire("*/5 * * * *", now), None);
        assert_eq!(next_fire("", now), None);
    }

    #[test]
    fn each_group_has_its_mark() {
        for (doing, mark) in [
            (Doing::Thinking, Mark::Busy),
            (Doing::Until(9), Mark::Waits),
            (Doing::Plan, Mark::NeedsYou),
            (Doing::Finished, Mark::Done),
            (Doing::Stopped, Mark::Stopped),
            (Doing::Ready, Mark::None),
            (Doing::NoResponse, Mark::Trouble),
            (Doing::Full, Mark::Trouble),
            (Doing::Asleep, Mark::Asleep),
            (Doing::Ended, Mark::Off),
            (Doing::NotSignedIn, Mark::Off),
        ] {
            assert_eq!(doing.mark(), mark, "{doing:?}");
        }
    }
}
