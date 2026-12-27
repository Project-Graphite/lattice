use super::Hub;
use crate::councils::{self, Councils};
use crate::live::{Activity, LiveSession};
use crate::mods::{self, Gathering, Table};
use crate::scopes::Sight;
use gpui_kit::*;
use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Duration;

const COUNCILS_EVERY: Duration = Duration::from_secs(3);

#[derive(Default)]
pub struct Called {
    councils: Councils,
    _following: Option<Task<()>>,
}

pub struct Gathered {
    own: PathBuf,
    pub table: Table,
    pub found: Result<Vec<Gathering>, String>,
    _running: Task<()>,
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
                    found: Ok(Vec::new()),
                })
                .collect();
        }
        self.follow_called(cx);
    }

    pub(super) fn follow_called(&mut self, cx: &mut Context<Self>) {
        if !self.on("table") {
            self.called = Called::default();
        } else if self.called._following.is_none() {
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
        let given = self
            .gathered
            .iter()
            .filter_map(|one| one.found.as_ref().ok());
        once_each(given.flatten(), self.called.councils.gatherings()).filter(move |gathering| {
            gathering.sitters().next().is_some_and(|first| {
                let id = first.session.as_deref().unwrap_or_default();
                sight.has(id, self.cwd_of(id).or(first.folder.as_deref()))
            })
        })
    }

    fn looks_for_guests(&self, sit: bool, cx: &App) -> bool {
        let works = |session: &LiveSession| session.activity == Activity::Working;
        cx.active_window().is_some() && (sit || self.live.sessions.iter().any(works))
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
            let Ok((wanted, home)) = this.update(cx, |this, cx| {
                let wanted = this.looks_for_guests(this.called.councils.sit(), cx);
                (wanted, this.paths.home.clone())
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
                });
                if kept.is_err() {
                    break;
                }
            }
            cx.background_executor().timer(COUNCILS_EVERY).await;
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
                    .is_some_and(|one| one.found.iter().flatten().any(|gathering| !gathering.over));
                this.looks_for_guests(sit, cx)
            }) else {
                break;
            };
            if asked || wanted {
                asked = false;
                let (run, own, table) = (table.run.clone(), own.clone(), table.clone());
                let found = cx
                    .background_spawn(async move {
                        mods::run_quietly(&run, &own)
                            .and_then(|output| mods::gatherings(&output, &table))
                    })
                    .await;
                let kept = this.update(cx, |this, cx| {
                    if let Some(one) = this.gathered.get_mut(at)
                        && one.found != found
                    {
                        one.found = found;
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
    use super::once_each;
    use crate::mods::{Gathering, Sitter};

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
}
