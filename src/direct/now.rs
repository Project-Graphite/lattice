use super::{Awaited, Event, Wait};
use crate::agents::steps::{Ending, Step};
use crate::live::Activity;
use crate::standing::{Doing, Standing};
use crate::ui::now_ms;

#[derive(Default)]
pub struct Now {
    steps: Vec<Step>,
    helpers: Vec<(String, String)>,
    latest: Option<Doing>,
    tells: Option<Doing>,
    waits: Vec<Wait>,
    is_told: bool,
    since_ms: u64,
}

impl Now {
    pub fn hear(&mut self, event: &Event) {
        let before = self.in_front();
        self.learn(event);
        if before != self.in_front() {
            self.since_ms = now_ms();
        }
    }

    fn learn(&mut self, event: &Event) {
        match event {
            Event::Began => *self = Self::default(),
            Event::Text { .. } => self.goes_on(Doing::Writing),
            Event::Thought { .. } => self.goes_on(Doing::Thinking),
            Event::Wrote { .. } => self.latest = None,
            Event::Step(step) => {
                self.latest = None;
                match self.steps.iter_mut().find(|known| known.id == step.id) {
                    Some(known) => known.learn(step.clone()),
                    None => self.steps.push(step.clone()),
                }
                self.steps.retain(|step| step.outcome.is_none());
            }
            Event::Helper { id, name } => self.helpers.push((id.clone(), name.clone())),
            Event::Through(id) => self.steps.retain(|step| step.id != *id),
            Event::Tells(doing) => self.tells.clone_from(doing),
            Event::Waits(waits) => {
                self.waits.clone_from(waits);
                self.is_told = true;
            }
            Event::Waited(id) | Event::Ended(id) => self.waits.retain(|wait| wait.id != *id),
            Event::Rests => {
                self.waits
                    .retain(|wait| !matches!(wait.what, Awaited::Agent(_)));
            }
            Event::Over(ending) => {
                self.steps.clear();
                self.latest = None;
                self.tells = self.trouble().cloned();
                if *ending != Ending::Done {
                    self.waits.clear();
                }
            }
            _ => {}
        }
    }

    fn goes_on(&mut self, doing: Doing) {
        self.steps.clear();
        self.latest = Some(doing);
    }

    pub fn left(&self) -> Option<u64> {
        self.is_told.then_some(self.waits.len() as u64)
    }

    pub fn trouble(&self) -> Option<&Doing> {
        let is_trouble = |doing: &&Doing| doing.activity() != Activity::Working;
        self.tells.as_ref().filter(is_trouble)
    }

    pub fn in_front(&self) -> Doing {
        if let Some(doing) = self.tells.as_ref().filter(|_| self.trouble().is_none()) {
            return doing.clone();
        }
        let mut works = self.steps.iter().rev().filter(|step| !step.is_helper());
        if let Some(step) = works.next() {
            return Doing::of_tool(step);
        }
        if self.steps.is_empty() {
            return self.latest.clone().unwrap_or(Doing::Working);
        }
        if self.steps.iter().any(|step| step.name != "Agent") {
            return Doing::Waiting;
        }
        let name = |step: &Step| {
            let known = self.helpers.iter().find(|(id, _)| *id == step.id);
            known.map(|(_, name)| name.clone()).unwrap_or_default()
        };
        Doing::ForAgents(self.steps.iter().map(name).collect())
    }

    pub fn at_work(&self, began: u64) -> Standing {
        let doing = self.in_front();
        let since_ms = match doing {
            Doing::Working => began,
            _ => self.since_ms,
        };
        Standing::new(doing, since_ms)
    }

    pub fn awaited(&self) -> Option<Doing> {
        let of = |name: fn(&Awaited) -> Option<&String>| {
            let names = self.waits.iter().filter_map(|wait| name(&wait.what));
            names.cloned().collect::<Vec<_>>()
        };
        let agents = of(|what| match what {
            Awaited::Agent(name) => Some(name),
            _ => None,
        });
        let commands = of(|what| match what {
            Awaited::Command(name) => Some(name),
            _ => None,
        });
        let wakes = self.waits.iter().filter_map(|wait| match wait.what {
            Awaited::WakeUp(at) => at,
            _ => None,
        });
        if !agents.is_empty() {
            Some(Doing::ForAgents(agents))
        } else if !commands.is_empty() {
            Some(Doing::ForCommands(commands))
        } else {
            let until = wakes.min().map(Doing::Until);
            until.or((!self.waits.is_empty()).then_some(Doing::Waiting))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::steps::Outcome;
    use serde_json::json;

    fn after(events: impl IntoIterator<Item = Event>) -> Now {
        let mut now = Now::default();
        for event in events {
            now.hear(&event);
        }
        now
    }

    fn runs(id: &str, name: &str, input: serde_json::Value) -> Event {
        Event::Step(Step::new(id, name, &input))
    }

    fn at() -> (String, String) {
        ("a".to_owned(), "x".to_owned())
    }

    fn waits(whats: impl IntoIterator<Item = Awaited>) -> Event {
        let waits = whats.into_iter().enumerate();
        let waits = waits.map(|(at, what)| Wait {
            id: at.to_string(),
            what,
        });
        Event::Waits(waits.collect())
    }

    #[test]
    fn what_runs_in_front_is_told_until_it_ends() {
        let (at, piece) = at();
        let thinks = || Event::Thought {
            at: at.clone(),
            piece: piece.clone(),
        };
        let writes = || Event::Text {
            at: at.clone(),
            piece: piece.clone(),
        };
        let tests = || runs("1", "Bash", json!({"command": "npm test"}));
        let testing = Doing::Running("npm test".to_owned());
        assert_eq!(after([Event::Began]).in_front(), Doing::Working);
        assert_eq!(after([Event::Began, thinks()]).in_front(), Doing::Thinking);
        assert_eq!(after([thinks(), writes()]).in_front(), Doing::Writing);
        assert_eq!(after([writes(), tests()]).in_front(), testing);
        let ended = Event::Through("1".to_owned());
        assert_eq!(after([tests(), ended]).in_front(), Doing::Working);
        assert_eq!(after([tests(), thinks()]).in_front(), Doing::Thinking);
        assert_eq!(after([tests(), Event::Began]).in_front(), Doing::Working);
        let told = Event::Step(Step {
            id: "1".to_owned(),
            outcome: Some(Outcome::default()),
            ..Step::default()
        });
        assert_eq!(after([tests(), told]).in_front(), Doing::Working);
    }

    #[test]
    fn helpers_in_front_are_waited_for_by_name() {
        let helper = |id: &str| runs(id, "Agent", json!({"description": "Look"}));
        let named = |id: &str, name: &str| Event::Helper {
            id: id.to_owned(),
            name: name.to_owned(),
        };
        let both = after([helper("1"), helper("2"), named("1", "Explore")]);
        let names =
            |names: &[&str]| Doing::ForAgents(names.iter().map(|&name| name.to_owned()).collect());
        assert_eq!(both.in_front(), names(&["Explore", ""]));
        let killed = Event::Through("2".to_owned());
        let one = after([helper("1"), helper("2"), named("1", "Explore"), killed]);
        assert_eq!(one.in_front(), names(&["Explore"]));
        let other = after([runs("1", "Subagent", json!({"prompt": "Look"}))]);
        assert_eq!(other.in_front(), Doing::Waiting);
        let works = after([helper("1"), runs("2", "Read", json!({"file_path": "a.rs"}))]);
        assert_eq!(works.in_front(), Doing::Reading("a.rs".to_owned()));
    }

    #[test]
    fn what_a_turn_leaves_is_waited_for_until_it_ends() {
        let agent = || Awaited::Agent("Explore".to_owned());
        let command = || Awaited::Command("npm test".to_owned());
        let left = || {
            waits([
                agent(),
                command(),
                Awaited::WakeUp(Some(9)),
                Awaited::WakeUp(Some(5)),
                Awaited::Other,
            ])
        };
        let over = || Event::Over(Ending::Done);
        let gone = |id: &str| Event::Waited(id.to_owned());
        let agents = Doing::ForAgents(vec!["Explore".to_owned()]);
        assert_eq!(after([left(), over()]).awaited(), Some(agents));
        let commands = Doing::ForCommands(vec!["npm test".to_owned()]);
        let rests = after([left(), over(), Event::Rests]);
        assert_eq!(rests.awaited(), Some(commands));
        let until = after([left(), over(), Event::Rests, gone("1")]);
        assert_eq!(until.awaited(), Some(Doing::Until(5)));
        let other = after([left(), gone("0"), gone("1"), gone("2"), gone("3")]);
        assert_eq!(other.awaited(), Some(Doing::Waiting));
        assert_eq!(after([waits([]), over()]).awaited(), None);
        let repeats = after([waits([Awaited::WakeUp(None)])]);
        assert_eq!(repeats.awaited(), Some(Doing::Waiting));
        for ends in [
            Event::Over(Ending::Stopped),
            Event::Over(Ending::Failed),
            Event::Began,
        ] {
            assert_eq!(after([left(), ends]).awaited(), None);
        }
        let stopped = after([waits([command()]), Event::Ended("0".to_owned())]);
        assert_eq!(stopped.awaited(), None);
    }

    #[test]
    fn a_retry_and_a_summary_pass_but_the_reason_of_a_failure_stays() {
        let tells = |doing| Event::Tells(Some(doing));
        let retries = Doing::Retrying(Some((1, 5)));
        assert_eq!(after([tells(retries.clone())]).in_front(), retries);
        let goes_on = after([tells(Doing::Summarising), Event::Tells(None)]);
        assert_eq!(goes_on.in_front(), Doing::Working);
        let over = after([tells(retries), Event::Over(Ending::Failed)]);
        assert_eq!(over.trouble(), None);
        let limit = Doing::LimitReached(None);
        let failed = after([tells(limit.clone()), Event::Over(Ending::Failed)]);
        assert_eq!(failed.trouble(), Some(&limit));
        assert_eq!(after([tells(limit), Event::Began]).trouble(), None);
    }
}
