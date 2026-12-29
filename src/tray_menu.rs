use crate::live::{Activity, Live};
use crate::settings::Settings;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Chosen {
    Open,
    Acknowledge,
    Snooze(u64),
    EndSnooze,
    NeedsYou,
    Finished,
    Sounds,
    Settings,
    Quit,
    StopAndClose,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Told {
    pub waiting: usize,
    pub working: usize,
    pub rests: usize,
    pub finished: usize,
    pub has_beacon: bool,
    pub snoozed_until: Option<String>,
    pub needs_you: bool,
    pub finishes: bool,
    pub sounds: bool,
    pub closes: Option<String>,
}

pub struct Choice {
    pub label: String,
    pub is_on: Option<bool>,
    pub chosen: Chosen,
}

impl Told {
    pub fn of(live: &Live, settings: &Settings, snoozed_until: Option<String>) -> Self {
        let sessions = || live.sessions.iter().filter(|session| !session.headless);
        let count = |activity| sessions().filter(|s| s.shown() == activity).count();
        let finished = count(Activity::Finished);
        let alerting = live.sessions.iter().filter_map(crate::alerts::alerting);
        Self {
            waiting: alerting
                .filter(|(_, needs)| *needs != crate::alerts::FINISHED)
                .count(),
            working: count(Activity::Working),
            rests: count(Activity::Waiting),
            finished,
            has_beacon: live.config.is_some(),
            snoozed_until,
            needs_you: settings.notify_needs_you,
            finishes: settings.notify_finished,
            sounds: settings.sounds,
            closes: None,
        }
    }

    #[cfg_attr(target_os = "linux", allow(dead_code))]
    pub fn tip(&self) -> String {
        if let Some(closes) = &self.closes {
            return closes.clone();
        }
        let needs = if self.waiting == 1 { "needs" } else { "need" };
        let parts = [
            (self.waiting, format!("{} {needs} you", self.waiting)),
            (self.working, format!("{} working", self.working)),
            (self.rests, format!("{} waiting", self.rests)),
            (self.finished, format!("{} finished", self.finished)),
        ];
        let parts = parts.into_iter().filter(|(count, _)| *count > 0);
        let parts = parts.map(|(_, words)| words).collect::<Vec<_>>();
        if parts.is_empty() {
            "Lattice: all quiet".to_owned()
        } else {
            format!("Lattice: {}", parts.join(", "))
        }
    }

    pub fn choices(&self) -> Vec<Vec<Choice>> {
        let choice = |label: &str, chosen| Choice {
            label: label.to_owned(),
            is_on: None,
            chosen,
        };
        let tick = |label, is_on, chosen| Choice {
            is_on: Some(is_on),
            ..choice(label, chosen)
        };
        let mut first = vec![choice("Open Lattice", Chosen::Open)];
        if self.finished > 0 {
            let label = format!("Acknowledge finished ({})", self.finished);
            first.push(choice(&label, Chosen::Acknowledge));
        }
        let mut snooze = Vec::new();
        if self.has_beacon {
            snooze.extend([
                choice("Snooze for 5 minutes", Chosen::Snooze(5)),
                choice("Snooze for 15 minutes", Chosen::Snooze(15)),
                choice("Snooze for 1 hour", Chosen::Snooze(60)),
            ]);
        }
        if let Some(until) = &self.snoozed_until {
            snooze.push(choice(&format!("End snooze ({until})"), Chosen::EndSnooze));
        }
        let mut groups = vec![
            first,
            snooze,
            vec![
                tick(
                    "Notify when an agent needs me",
                    self.needs_you,
                    Chosen::NeedsYou,
                ),
                tick(
                    "Notify when an agent finishes",
                    self.finishes,
                    Chosen::Finished,
                ),
                tick("Play a sound", self.sounds, Chosen::Sounds),
            ],
            vec![
                choice("Settings", Chosen::Settings),
                match self.closes {
                    Some(_) => choice("Stop and close", Chosen::StopAndClose),
                    None => choice("Quit", Chosen::Quit),
                },
            ],
        ];
        groups.retain(|group| !group.is_empty());
        groups
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::alerts::tests::{live, session};

    fn labels(told: &Told) -> Vec<String> {
        let groups = told.choices();
        let choices = groups.into_iter().flatten();
        choices.map(|choice| choice.label).collect()
    }

    #[test]
    fn the_tray_offers_only_what_there_is_to_do() {
        let quiet = Told::default();
        assert_eq!(quiet.tip(), "Lattice: all quiet");
        assert_eq!(labels(&quiet).first().unwrap(), "Open Lattice");
        assert!(!labels(&quiet).iter().any(|label| label.contains("nooze")));
        let mut done = session("b", Some(crate::alerts::FINISHED));
        done.activity = Activity::Finished;
        let some = live(vec![session("a", Some("needs permission")), done]);
        let until = Some("14:30".to_owned());
        let told = Told::of(&some, &Settings::default(), until);
        assert_eq!((told.waiting, told.finished), (1, 1));
        assert!(told.tip().starts_with("Lattice: 1 needs you"));
        let labels = labels(&told);
        assert!(labels.contains(&"Acknowledge finished (1)".to_owned()));
        assert!(labels.contains(&"End snooze (14:30)".to_owned()));
    }

    #[test]
    fn a_tray_that_waits_to_close_says_so_and_offers_to_stop() {
        let quiet = Told::default();
        assert!(labels(&quiet).contains(&"Quit".to_owned()));
        let says = "Closes when idle · 2 agents working, 1 command running";
        let waits = Told {
            closes: Some(says.to_owned()),
            working: 2,
            ..Told::default()
        };
        assert_eq!(waits.tip(), says);
        let labels = labels(&waits);
        assert_eq!(labels.first().unwrap(), "Open Lattice");
        assert_eq!(labels.last().unwrap(), "Stop and close");
        assert!(!labels.contains(&"Quit".to_owned()));
    }
}
