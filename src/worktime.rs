use crate::agents::Agent;
use beacon_core::history::HistoryEntry;
use std::collections::HashMap;
use std::path::Path;
use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};

const FILETIME_AT_1970_MS: u64 = 11_644_473_600_000;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Spent {
    pub working_ms: u64,
    pub waiting_ms: u64,
    pub sessions: u64,
    pub cost: f64,
    pub tokens: u64,
}

impl Spent {
    pub fn total_ms(&self) -> u64 {
        self.working_ms + self.waiting_ms
    }

    fn add(&mut self, entry: &HistoryEntry) {
        self.working_ms += entry.working_ms;
        self.waiting_ms += entry.waiting_ms;
        self.sessions += 1;
        self.cost += entry.cost_usd.unwrap_or_default();
        self.tokens += entry.tokens;
    }
}

pub struct Worktime {
    pub days: Vec<(i64, Spent)>,
    pub projects: Vec<(String, Spent)>,
    pub total: Spent,
}

pub fn sum(entries: &[HistoryEntry], today: i64, days: i64, only: Option<Agent>) -> Worktime {
    let first = today - days + 1;
    let mut shown = Worktime {
        days: (first..=today).map(|day| (day, Spent::default())).collect(),
        projects: Vec::new(),
        total: Spent::default(),
    };
    let mut projects = HashMap::<String, Spent>::new();
    for entry in entries {
        let day = local_day(entry.ended_ms);
        if !(first..=today).contains(&day)
            || only.is_some_and(|only| Agent::from_provider(entry.provider) != Some(only))
        {
            continue;
        }
        shown.days[(day - first) as usize].1.add(entry);
        shown.total.add(entry);
        let project = entry
            .project
            .clone()
            .or_else(|| {
                entry
                    .cwd
                    .as_deref()
                    .map(|cwd| crate::files::name(Path::new(cwd)))
            })
            .unwrap_or_else(|| "No folder".to_owned());
        projects.entry(project).or_default().add(entry);
    }
    shown.projects = projects.into_iter().collect();
    shown
        .projects
        .sort_by(|(a, one), (b, two)| two.total_ms().cmp(&one.total_ms()).then_with(|| a.cmp(b)));
    shown
}

pub fn of_session(entries: &[HistoryEntry], id: &str) -> Option<Spent> {
    let mut spent = Spent::default();
    for entry in entries
        .iter()
        .filter(|entry| entry.session_id == id || entry.session_id.rsplit(':').next() == Some(id))
    {
        spent.add(entry);
    }
    (spent.sessions > 0).then_some(spent)
}

pub fn length(ms: u64) -> String {
    let minutes = ms / 60_000;
    match minutes {
        0 => format!("{}s", ms / 1_000),
        1..60 => format!("{minutes}m"),
        _ => format!("{}h {}m", minutes / 60, minutes % 60),
    }
}

pub fn dollars(usd: f64) -> String {
    if usd > 0. && usd < 0.01 {
        "<$0.01".to_owned()
    } else {
        format!("${usd:.2}")
    }
}

fn local_day(ms: u64) -> i64 {
    let ticks = (ms + FILETIME_AT_1970_MS) * 10_000;
    let at = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let (mut utc, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    unsafe {
        FileTimeToSystemTime(&at, &mut utc);
        SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local);
    }
    day_of(
        i64::from(local.wYear),
        i64::from(local.wMonth),
        i64::from(local.wDay),
    )
}

fn day_of(year: i64, month: i64, day: i64) -> i64 {
    let year = year - i64::from(month <= 2);
    let era = year.div_euclid(400);
    let of_era = year.rem_euclid(400);
    let of_year = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
    era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;
    use beacon_core::Provider;

    fn entry(id: &str, project: &str, provider: Provider, ended_ms: u64) -> HistoryEntry {
        HistoryEntry {
            session_id: id.to_owned(),
            provider,
            title: String::new(),
            account: None,
            project: Some(project.to_owned()),
            cwd: None,
            branch: None,
            started_ms: 0,
            ended_ms,
            working_ms: 60_000,
            waiting_ms: 30_000,
            tokens: 10,
            cost_usd: Some(0.5),
            last_message: None,
            transcript_path: None,
        }
    }

    #[test]
    fn days_are_counted_from_1970() {
        assert_eq!(day_of(1970, 1, 1), 0);
        assert_eq!(day_of(2000, 2, 29), 11_016);
        assert_eq!(day_of(2026, 12, 22), 20_809);
    }

    #[test]
    fn time_is_added_up_by_day_and_by_project() {
        let noon = 20_809 * 86_400_000 + 43_200_000;
        let today = local_day(noon);
        let entries = [
            entry("a", "shop", Provider::Claude, noon),
            entry("codex:b", "shop", Provider::Codex, noon - 86_400_000),
            entry("c", "site", Provider::Claude, noon),
            entry("d", "old", Provider::Claude, noon - 40 * 86_400_000),
        ];
        let week = sum(&entries, today, 7, None);
        assert_eq!(week.total.sessions, 3);
        assert_eq!(week.days.last().unwrap().1.working_ms, 120_000);
        assert_eq!(week.projects[0].0, "shop");
        assert_eq!(week.projects[0].1.cost, 1.);
        let codex = sum(&entries, today, 7, Some(Agent::Codex));
        assert_eq!((codex.total.sessions, codex.projects.len()), (1, 1));
        assert_eq!(of_session(&entries, "b").unwrap().waiting_ms, 30_000);
        assert_eq!(of_session(&entries, "missing"), None);
    }

    #[test]
    fn lengths_and_costs_read_naturally() {
        assert_eq!(length(42_000), "42s");
        assert_eq!(length(5 * 60_000), "5m");
        assert_eq!(length(125 * 60_000), "2h 5m");
        assert_eq!(dollars(0.), "$0.00");
        assert_eq!(dollars(0.004), "<$0.01");
        assert_eq!(dollars(12.345), "$12.35");
    }
}
