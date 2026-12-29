use super::looking::LINES_TOLD;
use super::{View, Workspace};
use crate::board::Standing;
use crate::direct::{Surrounding, TerminalAsk};
use crate::git;
use crate::terminal::Terminal;
use crate::ui::Open;
use crate::ui::session::SessionTab;
use crate::ui::web::Told;
use crate::wsl;
use gpui_kit::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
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

fn changed(path: &Path) -> Result<Open, String> {
    let folder = path.parent().unwrap_or(path);
    let root = git::root(folder).ok_or("This file is in no Git repository")?;
    let status = git::status(&root)?;
    let sides = [(status.unstaged, false), (status.staged, true)];
    let found = sides.into_iter().find_map(|(files, staged)| {
        let mut files = files.into_iter();
        let file = files.find(|file| file.on_disk(&status.root) == path)?;
        Some((file, staged))
    });
    let (file, staged) = found.ok_or_else(|| format!("Nothing changed in {}", wsl::shown(path)))?;
    Ok(Open::Diff {
        root: status.root,
        file,
        staged,
    })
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
            Surrounding::Show {
                file,
                line,
                changes,
            } => self.show_file(session, (file, line, changes), window, cx),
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

    pub fn terminals_opened_by(
        &self,
        session: &Entity<SessionTab>,
        cx: &App,
    ) -> HashMap<u64, Standing> {
        let opened = self.tabs.iter().filter_map(|tab| match &tab.view {
            View::Session(view) if view.read(cx).was_opened_by(session, cx) => {
                let terminal = view.read(cx).terminal.as_ref()?;
                Some((tab.id, terminal.read(cx).stands()?))
            }
            _ => None,
        });
        opened.collect()
    }

    pub fn show_beside(
        &mut self,
        session: &Entity<SessionTab>,
        id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let own = self.tab_of_session(session);
        let held = own.and_then(|own| self.held_beside(own));
        if held.is_some_and(|held| held.contains(&id)) {
            self.activate(Some(id), window, cx);
        } else {
            self.say("That tab is closed".into(), false, cx);
        }
    }

    fn show_file(
        &mut self,
        session: &Entity<SessionTab>,
        (file, line, changes): (String, Option<u32>, bool),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<Told> {
        let home = session.read(cx).folder(cx).unwrap_or_default();
        let session = session.clone();
        cx.spawn_in(window, async move |this, cx| {
            let found = cx.background_spawn(async move {
                let path = wsl::joined(&home, &file);
                match (changes, line) {
                    (true, _) => changed(&path),
                    _ if !path.is_file() => Err(format!("There is no file {}", wsl::shown(&path))),
                    (_, Some(line)) => Ok(Open::FileAt {
                        path,
                        line,
                        column: 1,
                    }),
                    _ => Ok(Open::File(path)),
                }
            });
            let open = match found.await {
                Ok(open) => open,
                Err(problem) => return problem.into(),
            };
            let shown = this.update_in(cx, |this, window, cx| {
                this.place_beside(&session, open, window, cx)
            });
            let shown = shown.unwrap_or_else(|_| Err("Lattice is closing".to_owned()));
            shown.map_or_else(Told::from, |told| told.to_owned().into())
        })
    }

    fn place_beside(
        &mut self,
        session: &Entity<SessionTab>,
        open: Open,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<&'static str, String> {
        const BEHIND: &str = "It is open in a tab behind the others";
        let own = self.tab_of_session(session);
        let own = own.ok_or("The tab of this conversation is closed in Lattice")?;
        let at = self.space_of(own).unwrap_or(self.shown);
        let front = self.active();
        let open = Open::Kept(Box::new(open));
        let id = self.within(at, |this| this.place_for(own, open, window, cx));
        let id = id.ok_or("Files are switched off in Lattice")?;
        self.remember(cx);
        cx.notify();
        if at != self.shown || !self.shown_tabs(cx).contains(&own) {
            return Ok(BEHIND);
        }
        if self.shown_tabs(cx).contains(&id) {
            return Ok("It is shown beside the conversation");
        }
        let (Some(home), Some(mut pane)) = (self.holder(own), self.holder(id)) else {
            return Ok(BEHIND);
        };
        if pane == home {
            let side = self.next_side(cx);
            let other = self.order().into_iter().find(|&other| other != home);
            pane = match other {
                Some(other) => other,
                None if self.room(home, side, cx) => self.add_pane(home, side),
                None => return Ok(BEHIND),
            };
        }
        if front.is_some_and(|front| front != own && self.holder(front) == Some(pane)) {
            return Ok(BEHIND);
        }
        if self.holder(id) != Some(pane) {
            self.move_tab_to(id, pane, None);
        }
        self.pane_mut(home).active = Some(own);
        self.pane_mut(pane).active = Some(id);
        self.activate(front.or(Some(own)), window, cx);
        Ok("It is shown beside the conversation")
    }

    pub(super) fn close_opened(
        &mut self,
        session: &Entity<SessionTab>,
        kind: &str,
        id: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<String, String> {
        let id = id.ok_or_else(|| format!("Say the number of the {kind} to close"))?;
        let caller = session.entity_id();
        let mut tabs = self.tabs.iter().filter(|tab| tab.id == id && !tab.pinned);
        let is_left = tabs.any(|tab| match &tab.view {
            View::Web(page) if kind == "page" => page.read(cx).is_left_to(caller),
            View::Session(view) if kind == "terminal" => {
                let view = view.read(cx);
                let terminal = view.terminal.as_ref();
                view.was_opened_by(session, cx)
                    && !terminal.is_some_and(|terminal| terminal.read(cx).by_hand)
            }
            _ => false,
        });
        if !is_left {
            return Err(format!(
                "Nothing was closed. You can only close a {kind} that you opened yourself and that the person has not used since, and {id} is none"
            ));
        }
        self.drop_tab(id, window, cx);
        Ok(format!("The {kind} {id} is closed"))
    }

    fn use_terminal(
        &mut self,
        session: &Entity<SessionTab>,
        asked: TerminalAsk,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<String> {
        if asked.what == "close" {
            let closed = self.close_opened(session, "terminal", asked.terminal, window, cx);
            return Task::ready(closed.unwrap_or_else(|problem| problem));
        }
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
                            let by_hand = terminal.by_hand;
                            let is_in = terminal.insert(&asked.text, cx);
                            terminal.by_hand = by_hand;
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
            view.was_opened_by(session, cx) && view.folder(cx) == folder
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
            view.open_for(session, cx);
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
    use super::super::spaces::tests::{Rig, files, pane, run, shut};
    use super::*;
    use crate::settings::State;
    use gpui_kit::TestAppContext;
    use std::prelude::v1::test;

    #[gpui_kit::test]
    fn a_shown_file_stands_beside_the_conversation_and_takes_nothing_away(cx: &mut TestAppContext) {
        let rig = Rig::new("showing", cx);
        let state = State {
            folder: Some(rig.at("one")),
            ..State::default()
        };
        let (workspace, mut window) = rig.open(state, cx);
        let (own, session) = run(&workspace, &rig.at("one"), &mut window);
        workspace.update_in(&mut window, |this, window, cx| {
            let mut show = |this: &mut Workspace, file: &str| {
                let open = Open::File(rig.at(file));
                let told = this.place_beside(&session, open, window, cx).unwrap();
                told.contains("beside")
            };
            let panes = this.order().len();
            assert!(show(this, "one/a.md"));
            assert_eq!(this.active(), Some(own));
            assert_eq!(this.order().len(), panes + 1);
            assert!(show(this, "one/b.md"));
            assert_eq!(this.order().len(), panes + 1);
            let home = this.holder(own).unwrap();
            let beside = this.order().into_iter().find(|&pane| pane != home).unwrap();
            let held = this.pane_mut(beside).tabs.clone();
            assert_eq!(held.len(), 2);
            assert!(show(this, "one/a.md"));
            assert_eq!(this.pane_mut(beside).active, Some(held[0]));
            this.activate(Some(held[1]), window, cx);
            let open = Open::File(rig.at("one/c.md"));
            let told = this.place_beside(&session, open, window, cx).unwrap();
            assert!(told.contains("behind"));
            assert_eq!(this.active(), Some(held[1]));
            this.open(Open::Workspace(rig.at("two")), window, cx);
            let open = Open::File(rig.at("two/a.md"));
            let told = this.place_beside(&session, open, window, cx).unwrap();
            assert!(told.contains("behind"));
            let count = files(this, 0, cx).len();
            assert_eq!((this.shown, count), (1, 5));
        });
        drop((workspace, session));
        shut(&mut window);
        rig.remove();
    }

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

    #[gpui_kit::test]
    fn an_agent_only_closes_what_it_opened_and_nobody_else_used(cx: &mut TestAppContext) {
        let rig = Rig::new("closing", cx);
        let state = State {
            panes: pane(vec![rig.file("one/a.md")], 0),
            folder: Some(rig.at("one")),
            ..State::default()
        };
        let (workspace, mut window) = rig.open(state, cx);
        let (own, session) = run(&workspace, &rig.at("one"), &mut window);
        let shells = [0; 4].map(|_| run(&workspace, &rig.at("one"), &mut window));
        workspace.update_in(&mut window, |this, window, cx| {
            let caller = session.entity_id();
            let another = shells[3].1.entity_id();
            let openers = [Some(caller), Some(caller), Some(another), None];
            for ((_, view), opened_by) in shells.iter().zip(openers) {
                view.update(cx, |view, _| view.opened_by = opened_by);
            }
            let used = shells[1].1.read(cx).terminal.clone().unwrap();
            used.update(cx, |terminal, cx| terminal.paste_text("mine", cx));
            let pages = [Some(caller), Some(caller), None].map(|opened_by| {
                let open = Open::Kept(Box::new(Open::Tab {
                    url: crate::ui::web::START.to_owned(),
                    private: false,
                }));
                let id = this.place(open, None, window, cx).unwrap();
                let Some(View::Web(page)) = this.view(id) else {
                    panic!("an address opens in a web tab");
                };
                if let Some(session) = opened_by {
                    page.update(cx, |page, _| page.belong_to(session));
                }
                (id, page)
            });
            pages[1].1.update(cx, |page, _| page.take_over());
            let mut closes = |this: &mut Workspace, kind: &str, id: Option<u64>| {
                let count = this.tabs.len();
                let closed = this.close_opened(&session, kind, id, window, cx).is_ok();
                assert_eq!(this.tabs.len(), count - usize::from(closed));
                closed
            };
            let [first, second, third] = pages.each_ref().map(|(id, _)| Some(*id));
            let [one, two, three, four] = shells.each_ref().map(|(id, _)| Some(*id));
            for (kind, id) in [
                ("page", None),
                ("page", second),
                ("page", third),
                ("page", one),
                ("terminal", first),
                ("terminal", two),
                ("terminal", three),
                ("terminal", four),
                ("terminal", Some(own)),
            ] {
                assert!(!closes(this, kind, id), "{kind} {id:?}");
            }
            this.entry_mut(one.unwrap()).pinned = true;
            assert!(!closes(this, "terminal", one));
            this.entry_mut(one.unwrap()).pinned = false;
            assert!(closes(this, "terminal", one) && !closes(this, "terminal", one));
            assert!(closes(this, "page", first));
        });
        drop((workspace, session, shells));
        shut(&mut window);
        rig.remove();
    }
}
