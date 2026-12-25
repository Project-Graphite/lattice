use super::Hub;
use crate::live::Activity;
use crate::mods::{self, Gathering, Table};
use crate::scopes::Sight;
use gpui_kit::*;
use std::path::PathBuf;
use std::time::Duration;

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
    }

    pub fn look_at_tables(&mut self, cx: &mut Context<Self>) {
        for (at, one) in self.gathered.iter_mut().enumerate() {
            one._running = gather(at, one.own.clone(), one.table.clone(), true, cx);
        }
    }

    pub fn gatherings<'a>(&'a self, sight: Sight<'a>) -> impl Iterator<Item = &'a Gathering> {
        self.gathered
            .iter()
            .filter_map(|one| one.found.as_ref().ok())
            .flatten()
            .filter(move |gathering| {
                gathering.sitters().next().is_some_and(|first| {
                    let id = first.session.as_deref().unwrap_or_default();
                    sight.has(id, self.cwd_of(id).or(first.folder.as_deref()))
                })
            })
    }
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
                let works =
                    |session: &crate::live::LiveSession| session.activity == Activity::Working;
                cx.active_window().is_some()
                    && (this.live.sessions.iter().any(works)
                        || this.gathered.get(at).is_some_and(|one| {
                            one.found.iter().flatten().any(|gathering| !gathering.over)
                        }))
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
