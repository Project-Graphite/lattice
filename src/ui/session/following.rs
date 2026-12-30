use super::SessionTab;
use super::board::BoardView;
use crate::board::Standing;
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

impl BoardView {
    pub(super) fn follow(&mut self, cx: &mut Context<Self>) {
        let followed = self.kept.board.followed();
        if followed.is_empty() {
            self.follows = None;
            return;
        }
        let tab = self.tab.clone();
        self.follows = Some(cx.spawn(async move |this, cx| {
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
                let terminals = cx.update(|cx| terminals_of(&own, cx));
                own.update(cx, |tab, cx| {
                    if !open_tasks_on(tab, cx).is_empty() {
                        tab.look_behind(cx);
                    }
                    tab.keep_followed(&pulls, &terminals, cx);
                });
                drop(own);
                cx.background_executor().timer(EVERY).await;
            }
        }));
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
    fn keep_followed(
        &mut self,
        pulls: &HashMap<u64, Standing>,
        terminals: &HashMap<u64, Standing>,
        cx: &mut Context<Self>,
    ) {
        let (Some(board), Some(session)) = (&self.board, &self.id) else {
            return;
        };
        let tasks = open_tasks_on(self, cx).into_iter();
        let tasks = tasks.filter_map(|task| Some((self.stands_of(&task, cx)?, task)));
        let tasks = tasks
            .map(|(standing, task)| (task, standing))
            .collect::<HashMap<_, _>>();
        let data = self.hub.read(cx).paths.data.clone();
        let kept = board.update(cx, |board, cx| {
            let mut kept = board.kept.clone();
            let has_changed = kept.follow(|follows| {
                let terminal = follows.terminal.and_then(|id| terminals.get(&id));
                let pull = follows.pull.and_then(|number| pulls.get(&number));
                let task = follows.task.and_then(|task| tasks.get(&task));
                terminal.or(pull).or(task).copied()
            });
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
        self.show_tab(id, cx);
        true
    }

    pub(super) fn show_tab(&self, id: u64, cx: &mut Context<Self>) {
        let own = cx.entity();
        if let Some(screen) = self.hub.read(cx).screen_of(&own, cx).cloned() {
            cx.defer(move |cx| {
                screen.update(cx, move |workspace, window, cx| {
                    workspace.show_beside(&own, id, window, cx);
                });
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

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
}
