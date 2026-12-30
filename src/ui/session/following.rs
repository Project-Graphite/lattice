use super::SessionTab;
use super::board::BoardView;
use crate::board::{Follows, Kept, Standing};
use crate::gh::{self, Outcome};
use crate::ui::now_ms;
use crate::ui::parts::HubExt;
use gpui_kit::*;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::Duration;

const EVERY: Duration = Duration::from_secs(2);
const PULLS_EVERY: u32 = 30;

fn of_checks(outcomes: &[Outcome]) -> Option<Standing> {
    if outcomes.is_empty() {
        None
    } else if outcomes.contains(&Outcome::Failed) {
        Some(Standing::Stuck)
    } else if outcomes.contains(&Outcome::Running) {
        Some(Standing::Doing)
    } else {
        Some(Standing::Done)
    }
}

pub(super) struct Stands {
    pulls: HashMap<u64, Standing>,
    terminals: HashMap<u64, Standing>,
}

fn keep_following<V: 'static>(
    tab: WeakEntity<SessionTab>,
    followed: HashSet<Follows>,
    keeps: fn(&mut SessionTab, &Stands, &mut Context<SessionTab>),
    cx: &Context<V>,
) -> Option<Task<()>> {
    if followed.is_empty() {
        return None;
    }
    Some(cx.spawn(async move |this, cx| {
        let mut pulls = HashMap::<u64, Standing>::new();
        for turn in 0_u32.. {
            if turn.is_multiple_of(PULLS_EVERY) {
                let folder = tab.read_with(cx, |tab, _| tab.cwd.clone());
                let Ok(folder) = folder else { return };
                let numbers = followed.iter().filter_map(|follows| follows.pull);
                let numbers = numbers.collect::<Vec<_>>();
                let read = cx.background_spawn(async move { stands(folder, &numbers) });
                pulls.extend(read.await);
            }
            let Some(own) = tab.upgrade().filter(|_| this.upgrade().is_some()) else {
                return;
            };
            let stands = Stands {
                pulls: pulls.clone(),
                terminals: cx.update(|cx| terminals_of(&own, cx)),
            };
            own.update(cx, |tab, cx| keeps(tab, &stands, cx));
            drop(own);
            cx.background_executor().timer(EVERY).await;
        }
    }))
}

impl BoardView {
    pub(super) fn follow(&mut self, cx: &mut Context<Self>) {
        let followed = self.kept.board.followed();
        self.follows = keep_following(self.tab.clone(), followed, SessionTab::keep_followed, cx);
    }
}

fn stands(folder: Option<PathBuf>, numbers: &[u64]) -> HashMap<u64, Standing> {
    let Some(folder) = folder.filter(|_| !numbers.is_empty()) else {
        return HashMap::new();
    };
    let standing = |&number: &u64| {
        let checks = gh::checks(&gh::program(), &folder, number)?;
        let outcomes = checks.iter().map(|check| check.outcome);
        Some((number, of_checks(&outcomes.collect::<Vec<_>>())?))
    };
    numbers.iter().filter_map(standing).collect()
}

fn terminals_of(session: &Entity<SessionTab>, cx: &App) -> HashMap<u64, Standing> {
    let hub = session.read(cx).hub.read(cx);
    let screens = hub.screens.all().iter();
    let mut workspaces = screens.filter_map(|screen| screen.workspace.upgrade());
    let opened = workspaces.find_map(|workspace| {
        let opened = workspace.read(cx).terminals_opened_by(session, cx);
        (!opened.is_empty()).then_some(opened)
    });
    opened.unwrap_or_default()
}

fn open_tasks_on(tab: &SessionTab, cx: &App) -> HashSet<String> {
    let board = tab.board.as_ref();
    board.map_or_else(HashSet::new, |board| board.read(cx).kept.open_tasks())
}

impl SessionTab {
    pub(super) fn followed_on_table(&self, cx: &App) -> HashSet<Follows> {
        let id = self.id.as_ref();
        let work = id.and_then(|id| self.hub.read(cx).on_table.get(id));
        work.map(|work| work.board.followed()).unwrap_or_default()
    }

    pub(super) fn follow_on_table(&mut self, cx: &mut Context<Self>) {
        let followed = self.followed_on_table(cx);
        self.follows_on_table =
            keep_following(cx.weak_entity(), followed, Self::keep_followed_on_table, cx);
    }

    fn standings(
        &mut self,
        open: HashSet<String>,
        stands: &Stands,
        cx: &mut Context<Self>,
    ) -> impl Fn(Follows) -> Option<Standing> + use<> {
        if !open.is_empty() {
            self.look_behind(cx);
        }
        let tasks = open.into_iter();
        let tasks = tasks.filter_map(|task| Some((self.stands_of(&task, cx)?, task)));
        let tasks = tasks
            .map(|(standing, task)| (task, standing))
            .collect::<HashMap<_, _>>();
        let Stands { pulls, terminals } = stands;
        let (pulls, terminals) = (pulls.clone(), terminals.clone());
        move |follows| {
            let terminal = follows.terminal.and_then(|id| terminals.get(&id));
            let pull = follows.pull.and_then(|number| pulls.get(&number));
            let task = follows.task.and_then(|task| tasks.get(&task));
            terminal.or(pull).or(task).copied()
        }
    }

    fn keep_followed_on_table(&mut self, stands: &Stands, cx: &mut Context<Self>) {
        let Some(id) = self.id.clone() else { return };
        let work = self.hub.read(cx).on_table.get(&id);
        let open = work.map(Kept::open_tasks).unwrap_or_default();
        let stands = self.standings(open, stands, cx);
        self.hub.update(cx, |hub, cx| {
            hub.change_on_table(
                &id,
                |kept| {
                    if kept.follow(stands) {
                        kept.changed_ms = now_ms();
                    }
                },
                cx,
            );
        });
    }

    fn keep_followed(&mut self, stands: &Stands, cx: &mut Context<Self>) {
        let open = open_tasks_on(self, cx);
        let stands = self.standings(open, stands, cx);
        let (Some(board), Some(session)) = (&self.board, &self.id) else {
            return;
        };
        let data = self.hub.read(cx).paths.data.clone();
        let kept = board.update(cx, |board, cx| {
            let mut kept = board.kept.clone();
            let has_changed = kept.follow(stands);
            if !has_changed {
                return Ok(());
            }
            kept.changed_ms = now_ms();
            kept.has_news = kept.is_closed;
            let saved = kept.keep(&data, session);
            board.change(kept, cx);
            saved
        });
        if let Err(problem) = kept {
            self.hub.fail(format!("Couldn't save board: {problem}"), cx);
        }
        cx.notify();
    }

    pub fn board_title(&self, cx: &App) -> Option<String> {
        let board = self.board.as_ref()?.read(cx);
        let closed = if board.kept.is_closed {
            " (closed)"
        } else {
            ""
        };
        Some(format!("{}{closed}", board.kept.board.title))
    }

    pub(super) fn open_from_board(&self, link: &str, cx: &mut Context<Self>) -> bool {
        let Some(id) = link.strip_prefix("tab:").and_then(|id| id.parse().ok()) else {
            return false;
        };
        let own = cx.entity();
        if let Some(screen) = self.hub.read(cx).screen_of(&own, cx).cloned() {
            cx.defer(move |cx| {
                screen.update(cx, move |workspace, window, cx| {
                    workspace.show_beside(&own, id, window, cx);
                });
            });
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::table;
    use crate::ui::session::link::tests::Wire;
    use crate::ui::session::tests::Told;
    use serde_json::{Value, json};
    use std::prelude::v1::test;

    #[gpui_kit::test]
    fn work_on_the_round_table_follows_like_a_card(cx: &mut TestAppContext) {
        let mut told = Told::new("table-follows", cx);
        let wire = Wire::new(&mut told, None);
        let hub = told.hub.clone();
        let puts = json!({"action": "change", "changes": [
            {"text": "Land", "state": "doing", "follows": {"pull": 4}},
            {"text": "Test", "state": "waiting", "follows": {"terminal": 9}},
        ]});
        hub.update(told.cx, |hub, cx| {
            hub.draw_on_table(&puts, "gate", cx).unwrap()
        });
        wire.tab.update(told.cx, |tab, cx| {
            tab.follow_on_table(cx);
            assert!(tab.follows_on_table.is_some());
            let stands = Stands {
                pulls: HashMap::from([(4, Standing::Done)]),
                terminals: HashMap::new(),
            };
            tab.keep_followed_on_table(&stands, cx);
        });
        let states = hub.read_with(told.cx, |hub, _| {
            let saved = &table::all(&hub.paths.data)["gate"];
            assert_eq!(saved, &hub.on_table["gate"]);
            table::cards(saved)
                .map(|card| card.state)
                .collect::<Vec<_>>()
        });
        assert_eq!(states, [Some(Standing::Done), Some(Standing::Waiting)]);
        drop((hub, wire));
        told.end();
    }

    #[test]
    fn a_card_stands_as_its_checks_do() {
        use Outcome::{Failed, Passed, Running, Skipped};
        for (outcomes, standing) in [
            (&[][..], None),
            (&[Passed, Skipped], Some(Standing::Done)),
            (&[Passed, Running], Some(Standing::Doing)),
            (&[Running, Failed], Some(Standing::Stuck)),
        ] {
            assert_eq!(of_checks(outcomes), standing);
        }
    }

    #[gpui_kit::test]
    fn only_a_change_in_what_is_followed_starts_to_look_again(cx: &mut TestAppContext) {
        let mut told = Told::new("table-looks", cx);
        let wire = Wire::new(&mut told, None);
        let looks_again = |told: &mut Told, action: &str, changes: Value| {
            let said =
                json!({"action": action, "table": true, "session": "gate", "changes": changes});
            wire.tab.update(told.cx, |tab, cx| {
                tab.follows_on_table = None;
                tab.draw_board("b".to_owned(), &said, cx);
                tab.follows_on_table.take().is_some()
            })
        };
        let land = |more: Value| {
            let mut land = json!({"text": "Land", "follows": {"pull": 4}});
            land["note"] = more;
            json!([land])
        };
        assert!(looks_again(&mut told, "change", land(json!("Soon"))));
        assert!(!looks_again(&mut told, "read", json!([])));
        assert!(!looks_again(&mut told, "change", land(json!("Now"))));
        let next = json!([{"card": "Land", "follows": {"pull": 5}}]);
        assert!(looks_again(&mut told, "change", next));
        drop(wire);
        told.end();
    }
}
