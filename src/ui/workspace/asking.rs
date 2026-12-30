use super::{BOTTOM, Tab, View, Workspace};
use crate::agents::background::Start;
use crate::files;
use crate::ui::asker::{About, Asker, Target, To};
use crate::ui::changes::What;
use crate::ui::composer::{Adding, Beside};
use crate::ui::nearby::{self as near, Nearby};
use crate::ui::remarks::{At, Remark};
use crate::ui::saying::Piece;
use crate::ui::session::SessionTab;
use crate::ui::{Open, ago, web};
use beacon_core::prompts::PromptPath;
use gpui_kit::base::TextSelection;
use gpui_kit::*;
use std::path::PathBuf;
use std::time::Duration;

impl View {
    fn about(&self, cx: &App) -> About {
        if let Self::File(view) = self {
            return view.read(cx).about(cx);
        }
        if let Self::History(view) = self {
            return view.read(cx).about();
        }
        if let Some(text) = self.selection(cx) {
            return About::text(&self.title(cx), &text);
        }
        match self {
            Self::Web(view) => {
                let view = view.read(cx);
                About {
                    label: view.title(),
                    text: format!("This is about the page {}.", view.url),
                    ..About::default()
                }
            }
            Self::Changes(view) => {
                let view = view.read(cx);
                About {
                    label: format!("Changes in {}", view.title()),
                    text: match &view.what {
                        What::Session(id) => {
                            format!("This is about the files the agent session {id} changed.")
                        }
                        What::File { file, staged } => format!(
                            "This is about the {} changes in {}.",
                            if *staged { "staged" } else { "uncommitted" },
                            file.path
                        ),
                        What::Proposal(_) => {
                            "This is about a change to a file that an agent proposes.".to_owned()
                        }
                        What::Commit { hash, .. } => format!("This is about commit {hash}."),
                        What::Stash { hash, message } => format!(
                            "This is about the stashed changes \"{message}\", kept by Git as {hash}."
                        ),
                        What::Compare { left: None, right } => format!(
                            "This is about what changed in {} since the last commit.",
                            right.display()
                        ),
                        What::Compare {
                            left: Some(left),
                            right,
                        } => format!(
                            "This is about the differences between {} and {}.",
                            left.display(),
                            right.display()
                        ),
                    },
                    folder: Some(view.root.clone()),
                    ..About::default()
                }
            }
            _ => About::default(),
        }
    }
}

impl View {
    fn adding(&self, window: &mut Window, cx: &mut App) -> Option<Adding> {
        match self {
            Self::Session(view) if view.read(cx).is_read() => {
                let words = TextSelection::selected_text(window, cx);
                (!words.trim().is_empty()).then_some(Adding::Quote(words))
            }
            Self::Session(_) => Some(Adding::Piece(Piece {
                text: self.selection(cx)?,
                label: format!("From {}", self.title(cx)),
                is_own: false,
            })),
            Self::File(view) => Some(view.read(cx).adding(cx)),
            Self::Web(view) => {
                let url = &view.read(cx).url;
                (url != web::START).then(|| Adding::Words(url.clone()))
            }
            Self::Changes(view) => {
                let view = view.read(cx);
                match &view.what {
                    What::File { file, .. } => {
                        Some(Adding::Place(view.root.join(&file.path), None))
                    }
                    What::Compare { right, .. } => Some(Adding::Place(right.clone(), None)),
                    _ => None,
                }
            }
            _ => None,
        }
    }
}

impl Workspace {
    fn panes_by_use(&self) -> impl Iterator<Item = u64> {
        self.visited.iter().rev().copied().chain(self.order())
    }

    fn open_beside(&self, shown: &[u64], cx: &App) -> Option<Beside> {
        self.panes_by_use()
            .flat_map(|pane| self.pane(pane).facing())
            .filter(|tab| shown.contains(tab))
            .find_map(|tab| match self.view(tab)? {
                View::File(view) => Some(view.read(cx).beside(cx)),
                _ => None,
            })
    }

    pub(super) fn tell_beside(&self, cx: &mut Context<Self>) {
        let shown = self.shown_tabs(cx);
        let talks = shown
            .iter()
            .filter_map(|&tab| match self.view(tab)? {
                View::Session(view) => Some(view).filter(|view| view.read(cx).agent.is_some()),
                _ => None,
            })
            .collect::<Vec<_>>();
        if talks.is_empty() {
            return;
        }
        let tells = self.hub.read(cx).settings.tell_open_file;
        let beside = tells.then(|| self.open_beside(&shown, cx)).flatten();
        for view in talks {
            view.update(cx, |view, cx| view.sit_beside(beside.clone(), cx));
        }
    }

    pub(super) fn around(&self, own: &Entity<SessionTab>, cx: &App) -> Vec<Nearby> {
        let hub = self.hub.read(cx);
        let is_here = |tab: &&Tab| self.space_of(tab.id).is_some_and(|at| self.is_here(at));
        let tabs = self.tabs.iter().filter(is_here);
        let open = tabs.filter_map(|tab| {
            let what = match &tab.view {
                View::Session(view) if view != own && view.read(cx).agent.is_none() => {
                    near::What::Terminal(view.read(cx).terminal.as_ref()?.downgrade())
                }
                View::Web(view) if view.read(cx).url != web::START => {
                    near::What::Page(view.read(cx).url.clone())
                }
                _ => return None,
            };
            Some(Nearby {
                what,
                title: tab.view.title(cx),
                detail: tab.view.place(hub, cx),
            })
        });
        let sight = self.desk.read(cx).sight(hub);
        let own = own.read(cx).id.as_ref();
        let mut sessions = hub
            .index
            .sessions
            .iter()
            .filter(|session| {
                Some(&session.id) != own
                    && !hub.is_archived(session)
                    && sight.has(&session.id, session.cwd.as_deref())
            })
            .collect::<Vec<_>>();
        sessions.sort_by_key(|session| std::cmp::Reverse(session.updated_ms));
        let sessions = sessions.into_iter().map(|session| Nearby {
            what: near::What::Session(session.id.clone(), session.agent),
            title: session.title.clone(),
            detail: format!("{}, {}", session.agent.name(), ago(session.updated_ms)),
        });
        open.chain(sessions).collect()
    }

    fn talk_to_add_to(&self, cx: &App) -> Option<u64> {
        let shown = self.shown_tabs(cx);
        let used = |pane| self.pane(pane).used.iter().rev().flatten().copied();
        let last = self.last_talk.filter(|&tab| self.holder(tab).is_some());
        self.pane(self.focused)
            .facing()
            .into_iter()
            .chain(last)
            .chain(self.panes_by_use().flat_map(|pane| self.pane(pane).facing()))
            .chain(shown)
            .chain(self.panes_by_use().chain([BOTTOM]).flat_map(used))
            .find(|&tab| {
                matches!(self.view(tab), Some(View::Session(view)) if view.read(cx).can_add(cx))
            })
    }

    pub(super) fn add_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.active_view().and_then(|view| view.adding(window, cx)) {
            Some(adding) => self.add_to_message(vec![adding], self.about(cx), window, cx),
            None => self.say(
                "Select text or open a file or page to add it to a message".into(),
                false,
                cx,
            ),
        }
    }

    pub(super) fn open_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let words = self
            .active_view()
            .filter(|view| !matches!(view, View::Session(view) if view.read(cx).is_read()))
            .and_then(|view| view.selection(cx))
            .unwrap_or_else(|| TextSelection::selected_text(window, cx));
        match web::sought(&words) {
            Some((_, url)) => self.hub.update(cx, |hub, cx| hub.open(Open::Web(url), cx)),
            None => self.say("Select text to open it in the browser".into(), false, cx),
        }
    }

    pub(super) fn add_files(
        &mut self,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let about = About::files(&paths);
        let adding = paths.into_iter().map(|path| Adding::Place(path, None));
        self.add_to_message(adding.collect(), about, window, cx);
    }

    pub(super) fn add_remark(
        &mut self,
        remark: Entity<Remark>,
        session: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let own = self.tabs_where(|tab| match &tab.view {
            View::Session(view) => {
                let view = view.read(cx);
                session.is_some() && view.id.as_deref() == session && view.can_add(cx)
            }
            _ => false,
        });
        let own = own.collect::<Vec<_>>().first().copied();
        if let Some(tab) = own.or_else(|| self.talk_to_add_to(cx))
            && let Some(View::Session(view)) = self.view(tab)
        {
            let adding = Adding::Remark(remark.clone());
            let added = view.update(cx, |view, cx| view.add(adding, window, cx));
            let title = view.read(cx).title(cx);
            let is_held = view.read(cx).is_read() && view.read(cx).id.is_none();
            if added.is_ok() && !is_held {
                self.hub.update(cx, |hub, cx| hub.forget_note(&remark, cx));
            }
            match added {
                Ok(()) if self.shown_tabs(cx).contains(&tab) => return,
                Ok(()) => {
                    let told = format!("Included with your next message to {title}");
                    return self.say(told.into(), false, cx);
                }
                Err(error) => self.say(error.into(), true, cx),
            }
        }
        self.hub.update(cx, |hub, cx| hub.forget_note(&remark, cx));
        let remark = remark.read(cx);
        let about = About {
            label: remark.label(),
            text: remark.place(None).trim_end().to_owned(),
            file: match &remark.at {
                At::Lines { path, .. } => Some(path.clone()),
                At::Plan | At::Board(..) => None,
            },
            ..About::default()
        };
        let (desk, words) = (self.desk.clone(), remark.words.clone());
        let running = self.running(cx);
        let asker = cx.new(|cx| Asker::new(desk, about, running, window, cx));
        asker.update(cx, |asker, cx| asker.write(&words, window, cx));
        self.raise(asker, false, window, cx);
    }

    fn add_to_message(
        &mut self,
        adding: Vec<Adding>,
        about: About,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.talk_to_add_to(cx) else {
            return self.ask_about(about, window, cx);
        };
        self.activate(Some(tab), window, cx);
        if let Some(View::Session(view)) = self.view(tab) {
            let added = view.update(cx, |view, cx| {
                adding
                    .into_iter()
                    .try_for_each(|adding| view.add(adding, window, cx))
            });
            if let Err(error) = added {
                self.say(error.into(), true, cx);
            }
        }
    }

    pub(super) fn about(&self, cx: &App) -> About {
        self.active_view()
            .map(|view| view.about(cx))
            .unwrap_or_default()
    }

    fn running(&self, cx: &App) -> Vec<Target> {
        let hub = self.hub.read(cx);
        let mut targets = Vec::new();
        let listening = hub.live.sessions.iter().filter_map(|session| {
            let beacon = session.beacon.clone()?;
            let path = beacon
                .path
                .filter(|path| matches!(path, PromptPath::AtTurnEnd | PromptPath::Wake))?;
            Some((session, To::Listening(Box::new(beacon), path)))
        });
        let sight = self.desk.read(cx).sight(hub);
        for (session, to) in listening {
            if let Some(agent) = session.agent
                && sight.has(&session.id, session.cwd.as_deref())
            {
                targets.push((
                    session.id.clone(),
                    session.cwd.clone(),
                    agent,
                    session.title.clone(),
                    to,
                ));
            }
        }
        for tab in &self.tabs {
            if let View::Session(view) = &tab.view
                && let view = view.read(cx)
                && let Some(agent) = view.agent
                && (view.is_running(cx) || view.is_asleep(cx))
                && self.space_of(tab.id).is_some_and(|at| self.is_here(at))
            {
                let id = view.id.clone().unwrap_or_default();
                if !targets.iter().any(|(known, ..)| *known == id) {
                    targets.push((id, view.cwd.clone(), agent, view.title(cx), To::Tab(tab.id)));
                }
            }
        }
        let here = self.desk.read(cx).folder.as_deref();
        targets.sort_by_key(|(_, cwd, ..)| {
            !here
                .zip(cwd.as_deref())
                .is_some_and(|(here, cwd)| cwd.starts_with(here))
        });
        targets
            .into_iter()
            .map(|(_, cwd, agent, name, to)| Target {
                detail: cwd.as_deref().map(|cwd| hub.short(cwd)).unwrap_or_default(),
                cwd,
                to,
                agent,
                name,
            })
            .collect()
    }

    pub(super) fn ask_about(&mut self, about: About, window: &mut Window, cx: &mut Context<Self>) {
        let (desk, running) = (self.desk.clone(), self.running(cx));
        let asker = cx.new(|cx| Asker::new(desk, about, running, window, cx));
        self.raise(asker, false, window, cx);
    }

    pub(super) fn hand_over(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(session) = self.hub.read(cx).session(id).cloned() else {
            return;
        };
        let desk = self.desk.clone();
        let about = About {
            label: session.title.clone(),
            folder: session.cwd.clone(),
            ..About::default()
        };
        let asker = cx.new(|cx| Asker::new(desk, about, Vec::new(), window, cx));
        asker.update(cx, |asker, cx| asker.continues(session, window, cx));
        self.raise(asker, false, window, cx);
    }

    pub(super) fn ask_in_background(
        &mut self,
        start: Start,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let desk = self.desk.clone();
        let about = About {
            label: format!("In {}", files::name(&start.cwd)),
            folder: Some(start.cwd),
            ..About::default()
        };
        let asker = cx.new(|cx| Asker::new(desk, about, Vec::new(), window, cx));
        asker.update(cx, |asker, cx| {
            asker.in_background(start.name, start.account, window, cx)
        });
        self.raise(asker, false, window, cx);
    }

    pub(super) fn insert_code(
        &mut self,
        code: &str,
        folder: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let used = |pane| self.pane(pane).used.iter().rev().flatten().copied();
        let free = self
            .shown_tabs(cx)
            .into_iter()
            .chain(self.panes_by_use().chain([BOTTOM]).flat_map(used))
            .find(|&tab| {
                let view = self.view(tab);
                matches!(view, Some(View::Session(view)) if view.read(cx).waits_for_a_command(cx))
            });
        let Some(id) = free.or_else(|| self.place(Open::Shell(folder), None, window, cx)) else {
            return;
        };
        self.activate(Some(id), window, cx);
        let Some(View::Session(view)) = self.view(id) else {
            return;
        };
        view.update(cx, |view, cx| view.begin(None, window, cx));
        let Some(terminal) = view.read(cx).terminal.clone() else {
            return;
        };
        let was_used = terminal.read(cx).typed;
        let (terminal, code) = (terminal.downgrade(), code.to_owned());
        cx.spawn(async move |this, cx| {
            for _ in 0..80 {
                let is_done = terminal.update(cx, |terminal, cx| {
                    terminal.typed != was_used
                        || terminal.exit_code().is_some()
                        || terminal.insert(&code, cx)
                });
                if is_done.unwrap_or(true) {
                    return;
                }
                if was_used {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
            }
            let problem = "Nothing pasted. Terminal would run the code immediately";
            this.update(cx, |this, cx| this.say(problem.into(), true, cx))
                .ok();
        })
        .detach();
    }

    pub(super) fn type_into(
        &mut self,
        id: u64,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.activate(Some(id), window, cx);
        let Some(View::Session(view)) = self.view(id) else {
            return;
        };
        if view.read(cx).is_read() {
            let request = Adding::Words(text.to_owned());
            let added = view.update(cx, |view, cx| view.add(request, window, cx));
            if let Err(error) = added {
                self.say(error.into(), true, cx);
            }
        } else if let Some(terminal) = view.read(cx).terminal.clone() {
            terminal.update(cx, |terminal, cx| terminal.paste_text(text, cx));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::spaces::tests::{Rig, run, shut};
    use super::*;
    use crate::agents::Agent;
    use crate::settings::State;
    use crate::ui::Open;
    use crate::ui::remarks::At;
    use crate::ui::saying::NOT_READY;
    use gpui_kit::TestAppContext;
    use std::prelude::v1::test;

    #[gpui_kit::test]
    fn a_note_an_agent_can_not_take_yet_stays_in_the_ask_box(cx: &mut TestAppContext) {
        let rig = Rig::new("noted-early", cx);
        let state = State {
            folder: Some(rig.at("one")),
            ..State::default()
        };
        let (workspace, mut window) = rig.open(state, cx);
        let (_, program) = run(&workspace, &rig.at("one"), &mut window);
        program.update(&mut window, |view, _| view.agent = Some(Agent::Claude));
        workspace.update_in(&mut window, |this, window, cx| {
            let at = At::Lines {
                path: PathBuf::from("gate.rs"),
                lines: (4, 4),
                of: None,
            };
            let remark = cx.new(|_| Remark::new(at, "hinge"));
            remark.update(cx, |remark, _| remark.words = "Oil it".to_owned());
            let session = None;
            this.open(Open::Remark { remark, session }, window, cx);
            assert_eq!(this.message, Some((NOT_READY.into(), true)));
            let raised = this.palette.as_ref().map(|(view, _)| view.clone());
            let asker = raised.unwrap().downcast::<Asker>().unwrap();
            assert_eq!(asker.read(cx).written(cx), "Oil it");
        });
        drop(program);
        drop(workspace);
        shut(&mut window);
        rig.remove();
    }

    #[gpui_kit::test]
    fn a_request_for_a_session_joins_the_notes_in_its_message(cx: &mut TestAppContext) {
        let rig = Rig::new("request-and-notes", cx);
        let state = State {
            folder: Some(rig.at("one")),
            ..State::default()
        };
        let (workspace, mut window) = rig.open(state, cx);
        let (tab, program) = run(&workspace, &rig.at("one"), &mut window);
        program.update_in(&mut window, |view, window, cx| {
            (view.agent, view.id) = (Some(Agent::Claude), Some("gate".to_owned()));
            view.turn(window, cx);
        });
        workspace.update_in(&mut window, |this, window, cx| {
            let at = At::Lines {
                path: PathBuf::from("gate.rs"),
                lines: (4, 4),
                of: None,
            };
            let remark = cx.new(|_| Remark::new(at, "hinge"));
            remark.update(cx, |remark, _| remark.words = "Oil it".to_owned());
            let session = None;
            this.open(Open::Remark { remark, session }, window, cx);
            this.type_into(tab, "Review the gate", window, cx);
        });
        assert_eq!(
            program.read_with(&window, |view, cx| view.message(cx).whole()),
            "On gate.rs:4:\n> hinge\n\nOil it\n\nReview the gate"
        );
        drop(program);
        drop(workspace);
        shut(&mut window);
        rig.remove();
    }

    #[gpui_kit::test]
    fn notes_go_back_to_their_lines_when_a_session_without_a_name_closes(cx: &mut TestAppContext) {
        let rig = Rig::new("notes-go-back", cx);
        let state = State {
            folder: Some(rig.at("one")),
            ..State::default()
        };
        let (workspace, mut window) = rig.open(state, cx);
        let hub = workspace.read_with(&window, |this, _| this.hub.clone());
        for (id, comes_back) in [(None, 1), (Some("gate".to_owned()), 0)] {
            let (tab, program) = run(&workspace, &rig.at("one"), &mut window);
            program.update_in(&mut window, |view, window, cx| {
                (view.agent, view.id) = (Some(Agent::Claude), id);
                view.turn(window, cx);
            });
            workspace.update_in(&mut window, |this, window, cx| {
                let at = At::Lines {
                    path: PathBuf::from("gate.rs"),
                    lines: (4, 4),
                    of: None,
                };
                let remark = cx.new(|_| Remark::new(at, "hinge"));
                remark.update(cx, |remark, _| remark.words = "Oil it".to_owned());
                this.hub.update(cx, |hub, cx| hub.keep_note(&remark, cx));
                let session = None;
                this.open(Open::Remark { remark, session }, window, cx);
            });
            window.run_until_parked();
            program.read_with(&window, |view, cx| assert!(!view.loses_notes(cx)));
            hub.read_with(&window, |hub, _| {
                assert_eq!(hub.state.notes.len(), comes_back);
                assert_eq!(hub.notes().count(), 0);
            });
            drop(program);
            workspace.update_in(&mut window, |this, window, cx| {
                this.drop_tab(tab, window, cx);
            });
            window.run_until_parked();
            hub.update(&mut window, |hub, cx| {
                assert_eq!(hub.notes().count(), comes_back);
                hub.forget_all_notes(cx);
            });
            std::fs::remove_file(rig.at("one").join("started")).ok();
        }
        drop(hub);
        drop(workspace);
        shut(&mut window);
        rig.remove();
    }
}
