use super::looking::LINES_TOLD;
use super::{View, Workspace};
use crate::direct::{Surrounding, TerminalAsk};
use crate::terminal::Terminal;
use crate::ui::Open;
use crate::ui::session::SessionTab;
use crate::ui::web::Told;
use crate::wsl;
use gpui_kit::*;
use std::path::PathBuf;
use std::time::Duration;

const LOOKS_AGAIN: Duration = Duration::from_millis(100);
const READY_WITHIN: usize = 50;
const STOPS_WITHIN: u64 = 5;
const WAITS: u64 = 5;
const LONGEST_WAIT: u64 = 50;
const CLOSED: &str = "The person closed this terminal";

struct Served {
    id: u64,
    view: Entity<SessionTab>,
    is_new: bool,
}

fn place_of(asked: Option<&str>, home: Option<PathBuf>) -> Result<Option<PathBuf>, String> {
    let Some(asked) = asked else {
        return Ok(home);
    };
    let folder = wsl::joined(&home.unwrap_or_default(), asked);
    if !folder.is_dir() {
        return Err(format!("There is no folder {}", wsl::shown(&folder)));
    }
    Ok(Some(folder))
}

async fn ends(
    terminal: &WeakEntity<Terminal>,
    before: Option<u32>,
    seconds: u64,
    cx: &mut AsyncApp,
) -> bool {
    for _ in 0..seconds * 10 {
        cx.background_executor().timer(LOOKS_AGAIN).await;
        let is_over = terminal.read_with(cx, |terminal, _| {
            terminal.exit_code().is_some() || terminal.last_ended() != before
        });
        if is_over.unwrap_or(true) {
            return true;
        }
    }
    false
}

impl Workspace {
    pub fn serve(
        &mut self,
        session: &Entity<SessionTab>,
        asked: Surrounding,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<Told> {
        match asked {
            Surrounding::Page(asked) => self.visit_page(session, asked, window, cx),
            Surrounding::Terminal(asked) => {
                let used = self.use_terminal(session, asked, window, cx);
                cx.background_spawn(async move { used.await.into() })
            }
            asked => {
                let seen = self.seen_from(session, &asked, cx);
                Task::ready(seen.unwrap_or_default().into())
            }
        }
    }

    fn use_terminal(
        &mut self,
        session: &Entity<SessionTab>,
        asked: TerminalAsk,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<String> {
        let served = self
            .terminal_for(session, &asked, window, cx)
            .and_then(|served| {
                let terminal = served.view.read(cx).terminal.clone();
                Ok((terminal.ok_or("The terminal did not start")?, served))
            });
        let (terminal, served) = match served {
            Ok(served) => served,
            Err(problem) => return Task::ready(problem),
        };
        let terminal = terminal.downgrade();
        cx.spawn(async move |_, cx| {
            let done = async {
                let at = |_| CLOSED.to_owned();
                if served.is_new {
                    for _ in 0..READY_WITHIN {
                        if terminal
                            .read_with(cx, |known, _| known.can_run())
                            .map_err(at)?
                        {
                            break;
                        }
                        cx.background_executor().timer(LOOKS_AGAIN).await;
                    }
                }
                let before = terminal
                    .read_with(cx, |known, _| known.last_ended())
                    .map_err(at)?;
                let given = terminal
                    .update(cx, |terminal, cx| match asked.what.as_str() {
                        "stop" => {
                            terminal.write(b"\x03");
                            true
                        }
                        _ => {
                            let is_in = terminal.insert(&asked.text, cx);
                            if is_in {
                                terminal.send();
                            }
                            is_in
                        }
                    })
                    .map_err(at)?;
                if !given {
                    return Err("This terminal only takes one line at a time".to_owned());
                }
                let wait = match asked.what.as_str() {
                    "stop" => STOPS_WITHIN,
                    _ => asked.wait.unwrap_or(WAITS).min(LONGEST_WAIT),
                };
                let is_over = ends(&terminal, before, wait, cx).await;
                let ran = terminal.read_with(cx, |terminal, _| {
                    let ran = terminal.what_ran(usize::from(is_over), LINES_TOLD);
                    ran.unwrap_or_else(|| terminal.printed(LINES_TOLD))
                });
                Ok(format!("Terminal {}\n\n{}", served.id, ran.map_err(at)?))
            };
            done.await.unwrap_or_else(|problem: String| problem)
        })
    }

    fn terminal_for(
        &mut self,
        session: &Entity<SessionTab>,
        asked: &TerminalAsk,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Served, String> {
        let own = self.tab_of_session(session);
        let own = own.ok_or("The tab of this conversation is closed in Lattice")?;
        if asked.what != "stop" && asked.text.trim().is_empty() {
            return Err("Say in text what to run or type".to_owned());
        }
        let held = self.held_beside(own).unwrap_or_default();
        let beside = self.tabs.iter().filter(|tab| held.contains(&tab.id));
        let shells = beside.filter_map(|tab| match &tab.view {
            View::Session(view) if view.read(cx).agent.is_none() => Some((tab.id, view.clone())),
            _ => None,
        });
        let shells = shells.collect::<Vec<_>>();
        let is_free = |view: &Entity<SessionTab>| {
            let terminal = view.read(cx).terminal.as_ref();
            terminal.is_some_and(|known| known.read(cx).can_run())
        };
        if let Some(wanted) = asked.terminal {
            let known = shells.into_iter().find(|(id, _)| *id == wanted);
            let (id, view) = known.ok_or_else(|| format!("No terminal {wanted} is open here"))?;
            match (asked.what.as_str(), is_free(&view)) {
                ("run", false) => {
                    return Err(format!(
                        "Terminal {id} is busy. Leave out its number for another"
                    ));
                }
                ("type" | "stop", true) => {
                    return Err(format!("Nothing is running in terminal {id}"));
                }
                _ => {}
            }
            return Ok(Served {
                id,
                view,
                is_new: false,
            });
        }
        if asked.what != "run" {
            return Err("Say which terminal".to_owned());
        }
        let folder = place_of(asked.folder.as_deref(), session.read(cx).folder(cx))?;
        let is_there = |view: &Entity<SessionTab>| {
            let view = view.read(cx);
            view.opened_by == Some(session.entity_id()) && view.folder(cx) == folder
        };
        let free = shells
            .into_iter()
            .find(|(_, view)| is_there(view) && is_free(view));
        if let Some((id, view)) = free {
            return Ok(Served {
                id,
                view,
                is_new: false,
            });
        }
        let at = self.space_of(own).unwrap_or(self.shown);
        let open = Open::Kept(Box::new(Open::Shell(folder)));
        let id = self.within(at, |this| this.place(open, None, window, cx));
        let id = id.ok_or("Terminals are switched off in Lattice")?;
        let Some(View::Session(view)) = self.view(id) else {
            return Err("The terminal did not open".to_owned());
        };
        view.update(cx, |view, cx| {
            view.opened_by = Some(session.entity_id());
            view.begin(None, window, cx);
        });
        self.remember(cx);
        cx.notify();
        Ok(Served {
            id,
            view,
            is_new: true,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::spaces::tests::{Rig, pane, run, shut};
    use super::*;
    use crate::settings::State;
    use gpui_kit::TestAppContext;
    use std::prelude::v1::test;

    #[gpui_kit::test]
    fn only_a_terminal_of_the_same_workspace_can_be_used(cx: &mut TestAppContext) {
        let rig = Rig::new("serving", cx);
        let state = State {
            panes: pane(vec![rig.file("one/a.md")], 0),
            folder: Some(rig.at("one")),
            ..State::default()
        };
        let (workspace, mut window) = rig.open(state, cx);
        let (_, session) = run(&workspace, &rig.at("one"), &mut window);
        let (beside, _) = run(&workspace, &rig.at("one"), &mut window);
        workspace.update_in(&mut window, |this, window, cx| {
            this.open(Open::Workspace(rig.at("two")), window, cx);
        });
        let (elsewhere, _) = run(&workspace, &rig.at("two"), &mut window);
        workspace.update_in(&mut window, |this, window, cx| {
            let count = this.tabs.len();
            let mut refused = |what: &str, text: &str, terminal, folder: Option<&str>| {
                let asked = TerminalAsk {
                    what: what.to_owned(),
                    text: text.to_owned(),
                    terminal,
                    folder: folder.map(str::to_owned),
                    wait: None,
                };
                this.terminal_for(&session, &asked, window, cx).err()
            };
            let busy = format!("Terminal {beside} is busy. Leave out its number for another");
            assert_eq!(refused("run", "ls", Some(beside), None), Some(busy));
            assert_eq!(refused("stop", "", Some(beside), None), None);
            let unknown = format!("No terminal {elsewhere} is open here");
            assert_eq!(refused("stop", "", Some(elsewhere), None), Some(unknown));
            assert!(refused("stop", "", None, None).is_some());
            assert!(refused("run", " ", None, None).is_some());
            let missing = refused("run", "ls", None, Some("nowhere")).unwrap();
            assert!(missing.starts_with("There is no folder ") && missing.ends_with("nowhere"));
            assert_eq!(this.tabs.len(), count);
        });
        drop((workspace, session));
        shut(&mut window);
        rig.remove();
    }
}
