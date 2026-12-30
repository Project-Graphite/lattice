use super::Hub;
use crate::agents::Origin;
use crate::councils::{self, Councils};
use crate::live::LiveSession;
use crate::mods::{self, Failure, Gathering, Table};
use crate::scopes::Sight;
use gpui_kit::*;
use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Duration;

const COUNCILS_EVERY: Duration = Duration::from_secs(3);
const JOBS_EVERY: Duration = Duration::from_secs(10);

#[derive(Default)]
pub struct Called {
    councils: Councils,
    _following: Option<Task<()>>,
}

pub struct Gathered {
    own: PathBuf,
    pub table: Table,
    pub found: Vec<Gathering>,
    pub failure: Option<Failure>,
    _running: Task<()>,
}

impl Gathered {
    fn takes(&mut self, found: Result<Vec<Gathering>, Failure>) -> bool {
        let (found, failure) = match found {
            Ok(found) => (Some(found), None),
            Err(failure) => (None, Some(failure)),
        };
        let found = found.filter(|found| self.found != *found);
        let changed = found.is_some() || self.failure != failure;
        self.failure = failure;
        if let Some(found) = found {
            self.found = found;
        }
        changed
    }
}

impl Hub {
    pub(super) fn follow_tables(&mut self, cx: &mut Context<Self>) {
        let mut wanted = Vec::new();
        if self.on("table") {
            for (found, manifest) in self.active_mods() {
                let tables = manifest.tables.iter().cloned();
                wanted.extend(tables.map(|table| (found.folder.clone(), table)));
            }
        }
        let known = self.gathered.iter().map(|one| (&one.own, &one.table));
        if !known.eq(wanted.iter().map(|(own, table)| (own, table))) {
            self.gathered = wanted
                .into_iter()
                .enumerate()
                .map(|(at, (own, table))| Gathered {
                    _running: gather(at, own.clone(), table.clone(), false, cx),
                    own,
                    table,
                    found: Vec::new(),
                    failure: None,
                })
                .collect();
        }
        self.follow_called(cx);
    }

    pub(super) fn follow_called(&mut self, cx: &mut Context<Self>) {
        if self.called._following.is_none() {
            self.called._following = Some(follow_councils(false, cx));
        }
    }

    pub fn look_at_tables(&mut self, cx: &mut Context<Self>) {
        self.called._following = Some(follow_councils(true, cx));
        for (at, one) in self.gathered.iter_mut().enumerate() {
            one._running = gather(at, one.own.clone(), one.table.clone(), true, cx);
        }
    }

    pub fn gatherings<'a>(&'a self, sight: Sight<'a>) -> impl Iterator<Item = &'a Gathering> {
        let given = self.gathered.iter().flat_map(|one| &one.found);
        let called = self.called.councils.gatherings();
        let called = called.filter(|_| self.on("table"));
        once_each(given, called).filter(move |gathering| {
            gathering.sitters().next().is_some_and(|first| {
                let id = first.session.as_deref().unwrap_or_default();
                sight.has(id, self.cwd_of(id).or(first.folder.as_deref()))
            })
        })
    }

    fn has_guests(&self, sit: bool) -> bool {
        let works = |session: &LiveSession| session.activity.goes_on();
        sit || self.live.sessions.iter().any(works)
    }

    fn looks_for_guests(&self, sit: bool, cx: &App) -> bool {
        cx.active_window().is_some() && self.has_guests(sit)
    }

    pub(super) fn remember_jobs(&self) {
        let given = self.gathered.iter().flat_map(|one| &one.found);
        let given = given.flat_map(|gathering| {
            let head = gathering.head.as_ref();
            let head = head.and_then(|head| head.session.as_deref());
            let guests = gathering.guests.iter();
            guests.filter_map(move |guest| Some((guest.session.as_deref()?, head?)))
        });
        let started = self
            .called
            .councils
            .started()
            .chain(given)
            .filter(|(job, starter)| {
                job != starter
                    && self.session(job).is_some_and(|job| {
                        job.origin == Origin::Headless && job.tally.started_by.is_none()
                    })
            })
            .map(|(job, starter)| (job.to_owned(), starter.to_owned()))
            .collect::<Vec<_>>();
        if !started.is_empty() {
            self.indexer.remember(started);
        }
    }
}

fn once_each<'a>(
    given: impl Iterator<Item = &'a Gathering> + Clone,
    called: impl Iterator<Item = &'a Gathering>,
) -> impl Iterator<Item = &'a Gathering> {
    let head = |gathering: &'a Gathering| gathering.head.as_ref()?.session.as_ref();
    let seats = given.clone().map(|one| (head(one), one.over));
    let seats = seats.collect::<HashSet<_>>();
    let missing = move |one: &&'a Gathering| {
        !seats.contains(&(head(one), false)) && !(one.over && seats.contains(&(head(one), true)))
    };
    given.chain(called.filter(missing))
}

fn follow_councils(mut asked: bool, cx: &mut Context<Hub>) -> Task<()> {
    cx.spawn(async move |this, cx| {
        loop {
            let Ok((wanted, every, home)) = this.update(cx, |this, cx| {
                let is_shown = this.on("table") && cx.active_window().is_some();
                let every = if is_shown { COUNCILS_EVERY } else { JOBS_EVERY };
                let wanted = this.has_guests(this.called.councils.sit());
                (wanted, every, this.paths.home.clone())
            }) else {
                break;
            };
            if std::mem::take(&mut asked) || wanted {
                let jobs = cx
                    .background_spawn(async move { councils::jobs(&home) })
                    .await;
                let kept = this.update(cx, |this, cx| {
                    let (live, records) = (&this.live.sessions, &this.index.sessions);
                    if this.called.councils.follow(jobs, live, records) {
                        cx.notify();
                    }
                    this.remember_jobs();
                });
                if kept.is_err() {
                    break;
                }
            }
            cx.background_executor().timer(every).await;
        }
    })
}

fn gather(
    at: usize,
    own: PathBuf,
    table: Table,
    mut asked: bool,
    cx: &mut Context<Hub>,
) -> Task<()> {
    cx.spawn(async move |this, cx| {
        loop {
            let Ok(wanted) = this.update(cx, |this, cx| {
                let sit = this
                    .gathered
                    .get(at)
                    .is_some_and(|one| one.found.iter().any(|gathering| !gathering.over));
                this.looks_for_guests(sit, cx)
            }) else {
                break;
            };
            if asked || wanted {
                asked = false;
                let (own, table) = (own.clone(), table.clone());
                let found = cx
                    .background_spawn(async move { mods::seated(&table, &own) })
                    .await;
                let kept = this.update(cx, |this, cx| {
                    if let Some(one) = this.gathered.get_mut(at)
                        && one.takes(found)
                    {
                        this.remember_jobs();
                        cx.notify();
                    }
                });
                if kept.is_err() {
                    break;
                }
            }
            let Some(every) = table.every else {
                break;
            };
            cx.background_executor()
                .timer(Duration::from_secs(every))
                .await;
        }
    })
}

#[cfg(test)]
mod tests {
    use super::{Gathered, once_each};
    use crate::live::Activity;
    use crate::mods::{Failure, Gathering, Run, Sitter, Table};
    use crate::scopes::Scope;
    use crate::settings::Shared;
    use crate::ui::saying::tests::live;
    use crate::ui::session::tests::Told;
    use gpui_kit::{Task, TestAppContext};
    use serde_json::json;
    use std::path::PathBuf;
    use std::prelude::v1::test;

    #[test]
    fn a_run_that_fails_leaves_everyone_seated() {
        let council = Gathering {
            title: "Reviews".to_owned(),
            head: None,
            guests: Vec::new(),
            over: false,
        };
        let mut one = Gathered {
            own: PathBuf::new(),
            table: Table {
                title: "Reviews".to_owned(),
                run: Run::default(),
                every: None,
            },
            found: Vec::new(),
            failure: None,
            _running: Task::ready(()),
        };
        let failure = Failure::from("The gate is stuck".to_owned());
        assert!(one.takes(Ok(vec![council.clone()])));
        assert!(one.takes(Err(failure.clone())));
        assert!(!one.takes(Err(failure.clone())));
        assert_eq!(
            (&one.found[..], &one.failure),
            (&[council.clone()][..], &Some(failure))
        );
        assert!(one.takes(Ok(vec![council])));
        assert_eq!(one.failure, None);
    }

    #[test]
    fn a_council_a_mod_seats_is_not_seated_twice() {
        let council = |title: &str, head: &str, over| Gathering {
            title: title.to_owned(),
            head: Some(Sitter {
                session: Some(head.to_owned()),
                ..Sitter::default()
            }),
            guests: Vec::new(),
            over,
        };
        let given = [
            council("Reviews", "lead", false),
            council("Reviews", "other", true),
        ];
        let called = [
            council("Council", "lead", false),
            council("Council", "lead", true),
            council("Council", "other", false),
            council("Council", "other", true),
        ];
        assert_eq!(
            once_each(given.iter(), called.iter()).collect::<Vec<_>>(),
            [&given[0], &given[1], &called[2]]
        );
    }

    #[gpui_kit::test]
    fn an_agent_reads_of_a_gathering_only_who_its_own_workspace_has(cx: &mut TestAppContext) {
        let told = Told::new("gathering-scope", cx);
        let sitter = |session: Option<&str>, title: &str| Sitter {
            session: session.map(str::to_owned),
            title: Some(title.to_owned()),
            folder: Some(PathBuf::from("C:/far")),
            ..Sitter::default()
        };
        let council = Gathering {
            title: "Reviews".to_owned(),
            head: Some(sitter(Some("ada"), "Lead it")),
            guests: vec![
                sitter(Some("ben"), "Mend the gate"),
                sitter(Some("far"), "Count the money"),
                sitter(None, "Hide the key"),
            ],
            over: false,
        };
        told.hub.clone().update(told.cx, |hub, cx| {
            hub.live.sessions = ["ada", "ben", "far"]
                .map(|id| live(id, Activity::Working, 1))
                .to_vec();
            hub.settings.workspaces.keep_apart = true;
            hub.settings.workspaces.shared.clear();
            hub.scopes = [(1, &["ada", "ben"][..]), (2, &["far"])]
                .into_iter()
                .map(|(space, own)| Scope {
                    space,
                    own: own.iter().map(|id| (*id).to_owned()).collect(),
                    ..Scope::default()
                })
                .collect();
            hub.gathered = vec![Gathered {
                own: PathBuf::new(),
                table: Table {
                    title: "Reviews".to_owned(),
                    run: Run::default(),
                    every: None,
                },
                found: vec![council.clone()],
                failure: None,
                _running: Task::ready(()),
            }];
            let mut reads = |id: &str| {
                let read = json!({"action": "read"});
                let read = hub.draw_on_table(&read, id, cx).unwrap();
                [
                    "Lead it",
                    "Mend the gate",
                    "Count the money",
                    "Hide the key",
                ]
                .map(|title| read.contains(title))
            };
            assert_eq!(reads("ada"), [true, true, false, false]);
            assert_eq!(reads("ben"), [true, true, false, false]);
            let sight = hub.sight(1).of(Shared::Table);
            assert_eq!(hub.gatherings(sight).collect::<Vec<_>>(), [&council]);
        });
        told.end();
    }
}
