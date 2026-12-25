use super::{Load, View, Workspace, bring_forward};
use crate::groups::{Member, summary};
use crate::live::Activity;
use crate::scopes::{holding, homes, lead};
use crate::ui::windows::Screen;
use crate::ui::{Hub, Open};
use gpui_kit::*;
use std::path::{Path, PathBuf};

actions!(
    lattice,
    [
        MoveTabOut,
        MoveWorkspaceOut,
        NewWindow,
        NewScratch,
        ShowEverything,
        QuitLattice
    ]
);

#[derive(Clone, PartialEq, Action)]
#[action(namespace = lattice, no_json)]
pub struct ShowWorkspace(pub u64);

#[derive(Clone, PartialEq, Action)]
#[action(namespace = lattice, no_json)]
pub struct MoveTabInto(pub AnyWindowHandle);

pub struct Neighbour {
    pub space: u64,
    pub activity: Activity,
    pub said: String,
}

impl Hub {
    pub fn neighbours(&self, space: u64) -> Vec<Neighbour> {
        let here = lead(&self.scopes, space);
        self.scopes
            .iter()
            .filter(|scope| scope.space != here && lead(&self.scopes, scope.space) == scope.space)
            .filter_map(|scope| {
                let states = self
                    .live
                    .sessions
                    .iter()
                    .filter(|session| !session.headless)
                    .filter(|session| {
                        let homes = homes(&self.scopes, &session.id, session.cwd.as_deref());
                        homes.contains(&scope.space) && !homes.contains(&here)
                    })
                    .map(|session| session.activity)
                    .collect::<Vec<_>>();
                let (activity, said) = summary(&states)?;
                Some(Neighbour {
                    space: scope.space,
                    activity,
                    said,
                })
            })
            .collect()
    }
}

impl Workspace {
    fn holds(&self, id: &str, cx: &App) -> bool {
        self.tabs.iter().any(
            |tab| matches!(&tab.view, View::Session(view) if view.read(cx).id.as_deref() == Some(id)),
        )
    }

    pub(super) fn window_where(&self, wanted: impl Fn(&Self) -> bool, cx: &App) -> Option<Screen> {
        self.hub
            .read(cx)
            .screens
            .beside(self.window)
            .find(|screen| {
                screen
                    .workspace
                    .upgrade()
                    .is_some_and(|other| wanted(other.read(cx)))
            })
            .cloned()
    }

    pub(super) fn other_windows(&self, cx: &App) -> Vec<(String, Screen)> {
        self.hub
            .read(cx)
            .screens
            .beside(self.window)
            .filter_map(|screen| {
                let other = screen.workspace.upgrade()?;
                Some((other.read(cx).shown_name(), screen.clone()))
            })
            .collect()
    }

    pub(super) fn window_of(&self, homes: &[u64], cx: &App) -> Option<Screen> {
        let has = |this: &Self| homes.iter().any(|&home| this.space_at(home).is_some());
        (!self.is_home(homes, cx) && !has(self))
            .then(|| self.window_where(has, cx))
            .flatten()
    }

    pub(super) fn tab_of(&self, open: &Open, cx: &App) -> Option<u64> {
        let hub = self.hub.read(cx);
        let within = |this: &Self| {
            let found = this.tabs.iter().find(|tab| match (open, &tab.view) {
                (
                    Open::Session(id) | Open::Member(Member::Session { id, .. }),
                    View::Session(view),
                ) => view.read(cx).id.as_ref() == Some(id),
                (Open::Member(member), View::Session(_)) => hub
                    .grouping
                    .opened
                    .iter()
                    .any(|opened| opened.tab == tab.id && opened.member.same(member)),
                _ => false,
            });
            found.map(|tab| tab.id)
        };
        within(self).or_else(|| {
            let other = self.window_where(|other| within(other).is_some(), cx)?;
            within(other.workspace.upgrade()?.read(cx))
        })
    }

    pub(super) fn file_tab(&self, path: &Path, cx: &App) -> Option<u64> {
        self.tabs
            .iter()
            .find(|tab| matches!(&tab.view, View::File(view) if view.read(cx).path == path))
            .map(|tab| tab.id)
    }

    pub(super) fn carried_tab(&self, load: &Load, cx: &App) -> Option<u64> {
        match load {
            Load::Tab(id) => Some(*id),
            Load::Open(Open::File(path) | Open::Member(Member::File { path })) => {
                self.file_tab(path, cx)
            }
            Load::Open(open) => self.tab_of(open, cx),
        }
    }

    pub(super) fn elsewhere(&self, open: &Open, cx: &App) -> Option<Screen> {
        match open {
            Open::Kept(open) => self.elsewhere(open, cx),
            Open::Session(id)
            | Open::Resume(id)
            | Open::Message { session: id, .. }
            | Open::Member(Member::Session { id, .. }) => {
                if self.holds(id, cx) {
                    return None;
                }
                let open_there = self.window_where(|other| other.holds(id, cx), cx);
                if open_there.is_some() || matches!(open, Open::Member(_)) {
                    return open_there;
                }
                let hub = self.hub.read(cx);
                self.window_of(&homes(&hub.scopes, id, hub.cwd_of(id)), cx)
            }
            Open::NewSession { cwd, .. } | Open::Ask { cwd, .. } => {
                self.window_of(&holding(&self.hub.read(cx).scopes, cwd), cx)
            }
            Open::Workspace(folder) if self.space_for(folder).is_none() => {
                self.window_where(|other| other.space_for(folder).is_some(), cx)
            }
            Open::Handed(handed) => {
                self.window_of(&holding(&self.hub.read(cx).scopes, &handed.path), cx)
            }
            Open::Group(id) => {
                let has = |this: &Self| this.spaces.iter().any(|space| space.group == Some(*id));
                (!has(self)).then(|| self.window_where(has, cx)).flatten()
            }
            _ => None,
        }
    }

    pub(super) fn show_workspace(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(at) = self.space_at(id) {
            let shown = if self.is_here(at) {
                at
            } else {
                self.last_shown(at)
            };
            self.show_space(shown, window, cx);
        } else if let Some(screen) = self.window_where(|other| other.space_at(id).is_some(), cx) {
            screen.update(cx, move |other, window, cx| {
                bring_forward(window, cx);
                other.show_workspace(id, window, cx);
            });
        } else {
            self.reopen_space(id, window, cx);
        }
    }

    pub(super) fn show_everything(&mut self, at: usize, everything: bool, cx: &mut Context<Self>) {
        let lead = self.lead_of(at);
        self.spaces[lead].everything = Some(everything);
        self.remember(cx);
        cx.notify();
    }

    fn new_scratch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        let base = hub.paths.home.join("Scratch");
        let open = hub
            .scopes
            .iter()
            .filter(|scope| !scope.closed)
            .flat_map(|scope| scope.folders.clone())
            .collect::<Vec<PathBuf>>();
        let unused = |folder: &PathBuf| {
            !open.contains(folder)
                && std::fs::read_dir(folder).map_or(true, |mut inside| inside.next().is_none())
        };
        let folder = (1..)
            .map(|number| base.join(format!("scratch-{number}")))
            .find(unused)
            .unwrap_or(base);
        match std::fs::create_dir_all(&folder) {
            Ok(()) => self.open(Open::Workspace(folder), window, cx),
            Err(error) => {
                let problem = format!("{}: {error}", folder.display());
                self.hub.update(cx, |hub, cx| hub.fail(problem, cx));
            }
        }
    }

    pub(super) fn beside_actions(element: Div, cx: &mut Context<Self>) -> Div {
        element
            .on_action(cx.listener(|this, _: &MoveWorkspaceOut, window, cx| {
                this.move_out(this.spaces[this.shown].id, window, cx);
            }))
            .on_action(
                cx.listener(|this, _: &MoveTabOut, window, cx| match this.active() {
                    Some(id) => this.tear_off(Load::Tab(id), None, window, cx),
                    None => this.say("No tab is open here".into(), false, cx),
                }),
            )
            .on_action(cx.listener(|this, into: &MoveTabInto, window, cx| {
                let target = this.hub.read(cx).screens.of(into.0).cloned();
                if let Some((id, target)) = this.active().zip(target) {
                    this.hand_tab(id, target, None, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &NewWindow, window, cx| {
                this.show_palette(super::Mode::Open, window, cx);
                this.apart = this.palette.is_some();
            }))
            .on_action(cx.listener(|this, _: &NewScratch, window, cx| {
                this.new_scratch(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ShowEverything, _, cx| {
                let hub = this.hub.read(cx);
                let everything = this.desk.read(cx).sight(hub).everything();
                this.show_everything(this.shown, !everything, cx);
            }))
            .on_action(cx.listener(|this, _: &QuitLattice, window, cx| {
                this.quit(window, cx);
            }))
            .on_action(cx.listener(|this, show: &ShowWorkspace, window, cx| {
                this.show_workspace(show.0, window, cx);
            }))
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::spaces::tests::{Rig, files, names, pane, run, shut};
    use super::*;
    use crate::agents::{Agent, Origin, SessionRecord};
    use crate::handed;
    use crate::settings::State;
    use crate::ui::HubEvent;
    use crate::ui::windows::Screen;
    use crate::ui::workspace::saved::Spaces;
    use gpui_kit::component::WindowExt;
    use gpui_kit::{TestAppContext, VisualTestContext};
    use std::prelude::v1::test;
    use std::time::{Duration, Instant};

    pub fn screens(workspace: &Entity<Workspace>, cx: &TestAppContext) -> Vec<Screen> {
        workspace.read_with(cx, |this, cx| this.hub.read(cx).screens.all().to_vec())
    }

    pub fn enter(screen: &Screen, cx: &TestAppContext) -> (Entity<Workspace>, VisualTestContext) {
        (
            screen.workspace.upgrade().unwrap(),
            VisualTestContext::from_window(screen.window, cx),
        )
    }

    pub fn started(rig: &Rig) -> State {
        State {
            panes: pane(vec![rig.file("one/a.md")], 1),
            folder: Some(rig.at("one")),
            ..State::default()
        }
    }

    #[gpui_kit::test]
    fn a_workspace_moves_to_its_own_window_and_back_while_its_terminal_runs(
        cx: &mut TestAppContext,
    ) {
        let rig = Rig::new("beside-moves", cx);
        let (workspace, mut window) = rig.open(started(&rig), cx);
        workspace.update_in(&mut window, |this, window, cx| {
            this.move_out(this.spaces[0].id, window, cx);
            assert_eq!(this.spaces.len(), 1);
            this.open(Open::Workspace(rig.at("two")), window, cx);
            this.open(Open::File(rig.at("two/b.md")), window, cx);
        });
        let (_, terminal) = run(&workspace, &rig.at("two"), &mut window);
        window.simulate_keystrokes("ctrl-alt-m");
        window.run_until_parked();
        let open = screens(&workspace, cx);
        assert_eq!(open.len(), 2);
        workspace.read_with(cx, |this, cx| {
            assert_eq!(names(this), ["one"]);
            assert_eq!(files(this, 0, cx), ["a.md"]);
            assert_eq!(this.tabs.len(), 1);
            assert_eq!(this.desk.read(cx).folder, Some(rig.at("one")));
        });
        let (other, mut beside) = enter(&open[1], cx);
        other.update_in(&mut beside, |this, window, cx| {
            assert!(!this.may_leave(window, cx));
            assert!(window.has_active_dialog(cx));
        });
        beside.run_until_parked();
        beside.update(|window, cx| window.close_dialog(cx));
        let moved = other.read_with(cx, |this, cx| {
            assert_eq!(names(this), ["two"]);
            assert_eq!(files(this, 0, cx), ["b.md", "Program"]);
            assert_eq!(this.desk.read(cx).folder, Some(rig.at("two")));
            let active = this.active().and_then(|id| this.view(id));
            assert!(matches!(active, Some(View::Session(view)) if view == terminal));
            assert!(terminal.read(cx).is_running(cx));
            this.spaces[0].id
        });
        workspace.update_in(&mut window, |this, window, cx| {
            this.open(Open::Workspace(rig.at("two")), window, cx);
        });
        window.run_until_parked();
        assert_eq!(screens(&workspace, cx).len(), 2);
        workspace.read_with(cx, |this, _| assert_eq!(names(this), ["one"]));
        other.update_in(&mut beside, |this, window, cx| {
            this.move_into(moved, open[0].clone(), window, cx);
        });
        drop(other);
        window.run_until_parked();
        assert_eq!(screens(&workspace, cx).len(), 1);
        workspace.read_with(cx, |this, cx| {
            assert_eq!(names(this), ["one", "two"]);
            assert_eq!(this.shown, 1);
            assert_eq!(files(this, 1, cx), ["b.md", "Program"]);
            assert!(terminal.read(cx).is_running(cx));
            assert!(this.hub.read(cx).screens.recent.is_empty());
        });
        drop((workspace, terminal));
        shut(&mut window);
        rig.remove();
    }

    #[gpui_kit::test]
    fn a_file_named_on_the_command_line_opens_in_the_window_with_its_folder(
        cx: &mut TestAppContext,
    ) {
        let rig = Rig::new("beside-handed", cx);
        let (workspace, mut window) = rig.open(started(&rig), cx);
        workspace.update_in(&mut window, |this, window, cx| {
            this.open(Open::Workspace(rig.at("two")), window, cx);
            this.open(Open::Workspace(rig.at("three")), window, cx);
            this.move_out(this.spaces[1].id, window, cx);
        });
        window.run_until_parked();
        let open = screens(&workspace, cx);
        let (other, mut beside) = enter(&open[1], cx);
        workspace.update_in(&mut window, |this, _, cx| {
            assert_eq!(names(this), ["one", "three"]);
            let data = this.hub.read(cx).paths.data.clone();
            let args = ["two/b.md:1", "three/c.md"].map(std::ffi::OsString::from);
            handed::leave(&handed::named(&args, &rig.at("")), &data).unwrap();
            this.hub.update(cx, |hub, cx| hub.follow_handed(cx));
        });
        window.run_until_parked();
        beside.run_until_parked();
        other.read_with(cx, |this, cx| assert_eq!(files(this, 0, cx), ["b.md"]));
        workspace.read_with(cx, |this, cx| {
            assert_eq!(files(this, 0, cx), ["a.md"]);
            assert_eq!(files(this, 1, cx), ["c.md"]);
            assert_eq!(this.shown, 1);
        });
        window.executor().advance_clock(Duration::from_secs(2));
        drop((workspace, other));
        shut(&mut beside);
        shut(&mut window);
        rig.remove();
    }

    #[gpui_kit::test]
    fn a_renamed_or_deleted_file_is_followed_in_every_window(cx: &mut TestAppContext) {
        let rig = Rig::new("beside-renamed", cx);
        let (workspace, mut window) = rig.open(started(&rig), cx);
        workspace.update_in(&mut window, |this, window, cx| {
            this.open(Open::Workspace(rig.at("two")), window, cx);
            this.open(Open::File(rig.at("two/b.md")), window, cx);
            this.move_out(this.spaces[1].id, window, cx);
        });
        window.run_until_parked();
        let (other, mut beside) = enter(&screens(&workspace, cx)[1], cx);
        let (from, to) = (rig.at("two/b.md"), rig.at("two/new.md"));
        std::fs::rename(&from, &to).unwrap();
        let tell = |event: HubEvent, cx: &mut VisualTestContext| {
            workspace.update(cx, |this, cx| {
                this.hub.update(cx, |_, cx| cx.emit(event));
            });
            cx.run_until_parked();
        };
        tell(HubEvent::FilesMoved(vec![(from, to.clone())]), &mut window);
        other.read_with(cx, |this, cx| assert_eq!(files(this, 0, cx), ["new.md"]));
        tell(HubEvent::FilesRemoved(vec![to]), &mut window);
        other.read_with(cx, |this, _| assert!(this.tabs.is_empty()));
        workspace.read_with(cx, |this, cx| assert_eq!(files(this, 0, cx), ["a.md"]));
        drop((workspace, other));
        shut(&mut beside);
        shut(&mut window);
        rig.remove();
    }

    #[gpui_kit::test]
    fn every_window_comes_back_and_one_that_was_closed_waits_in_recent(cx: &mut TestAppContext) {
        let rig = Rig::new("beside-back", cx);
        let (workspace, mut window) = rig.open(started(&rig), cx);
        workspace.update_in(&mut window, |this, window, cx| {
            for (folder, file) in [("two", "two/b.md"), ("three", "three/c.md")] {
                this.open(Open::Workspace(rig.at(folder)), window, cx);
                this.open(Open::File(rig.at(file)), window, cx);
                this.move_out(this.spaces[1].id, window, cx);
            }
        });
        window.run_until_parked();
        assert_eq!(screens(&workspace, cx).len(), 3);
        let state = workspace.update_in(&mut window, |this, window, cx| {
            this.remember(cx);
            let state = this.hub.read(cx).state.clone();
            this.quit(window, cx);
            state
        });
        drop(workspace);
        window.run_until_parked();
        assert!(cx.windows().is_empty());

        let (workspace, mut window) = rig.open(state, cx);
        let open = screens(&workspace, cx);
        assert_eq!(open.len(), 3);
        let held = open
            .iter()
            .map(|screen| {
                let (this, _) = enter(screen, cx);
                this.read_with(cx, |this, cx| (names(this), files(this, 0, cx)))
            })
            .collect::<Vec<_>>();
        let expected = [("one", "a.md"), ("two", "b.md"), ("three", "c.md")]
            .map(|(name, file)| (vec![name.to_owned()], vec![file.to_owned()]));
        assert_eq!(held, expected);

        let (second, mut beside) = enter(&open[1], cx);
        let closes = second.update_in(&mut beside, |this, window, cx| this.may_leave(window, cx));
        assert!(closes);
        drop(second);
        shut(&mut beside);
        window.run_until_parked();
        let path = workspace.update_in(&mut window, |this, window, cx| {
            let hub = this.hub.read(cx);
            let waiting = &hub.screens.recent;
            assert_eq!(waiting.len(), 1);
            assert_eq!(waiting[0].folders, [rig.at("two")]);
            let path = hub.spaces_file();
            this.open(Open::Workspace(rig.at("two")), window, cx);
            assert_eq!(names(this), ["one", "two"]);
            assert_eq!(files(this, 1, cx), ["b.md"]);
            path
        });
        let kept = crate::settings::load::<Spaces>(&path).unwrap();
        assert_eq!(kept.open.len(), 2);
        assert_eq!(kept.beside.len(), 1);
        assert!(kept.recent.is_empty());

        let (third, mut beside) = enter(&open[2], cx);
        window.update(|window, _| window.remove_window());
        drop(workspace);
        window.run_until_parked();
        third.update(&mut beside, |this, cx| {
            let state = &this.hub.read(cx).state;
            assert_eq!(state.folder, Some(rig.at("three")));
            assert_eq!(state.workspace, Some(this.spaces[0].id));
        });
        drop(third);
        shut(&mut beside);
        rig.remove();
    }

    #[gpui_kit::test]
    fn a_session_shows_and_opens_only_in_the_workspace_it_belongs_to(cx: &mut TestAppContext) {
        let rig = Rig::new("beside-own", cx);
        let (workspace, mut window) = rig.open(started(&rig), cx);
        let began = Instant::now();
        while workspace.read_with(&window, |this, cx| this.hub.read(cx).index.today == 0) {
            assert!(began.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(10));
            window.run_until_parked();
        }
        workspace.update_in(&mut window, |this, window, cx| {
            this.hub.update(cx, |hub, _| {
                hub.index.sessions = ["one", "two", "three"]
                    .map(|name| SessionRecord {
                        id: name.to_owned(),
                        agent: Agent::Codex,
                        title: name.to_owned(),
                        cwd: Some(rig.at(name)),
                        branch: None,
                        model: None,
                        updated_ms: 0,
                        origin: Origin::Terminal,
                        archived: false,
                        transcript: PathBuf::new(),
                        tally: Default::default(),
                    })
                    .to_vec();
            });
            this.open(Open::Workspace(rig.at("two")), window, cx);
            this.move_out(this.spaces[1].id, window, cx);
        });
        window.run_until_parked();
        let open = screens(&workspace, cx);
        let (other, mut beside) = enter(&open[1], cx);
        let seen = |this: &Workspace, cx: &App| {
            let hub = this.hub.read(cx);
            let sight = this.desk.read(cx).sight(hub);
            let sessions = hub.index.sessions.iter();
            sessions
                .filter(|session| sight.has(&session.id, session.cwd.as_deref()))
                .map(|session| session.id.clone())
                .collect::<Vec<_>>()
        };
        workspace.read_with(cx, |this, cx| assert_eq!(seen(this, cx), ["one"]));
        other.read_with(cx, |this, cx| assert_eq!(seen(this, cx), ["two"]));
        workspace.update_in(&mut window, |this, window, cx| {
            this.open(Open::Session("two".to_owned()), window, cx);
            let kept = Box::new(Open::Session("three".to_owned()));
            this.open(Open::Kept(kept), window, cx);
        });
        window.run_until_parked();
        workspace.read_with(cx, |this, cx| {
            assert!(!this.holds("two", cx));
            assert!(this.holds("three", cx));
            assert_eq!(seen(this, cx), ["one", "three"]);
        });
        other.read_with(cx, |this, cx| assert!(this.holds("two", cx)));
        workspace.update(&mut window, |this, cx| {
            this.show_everything(0, true, cx);
            assert_eq!(seen(this, cx), ["one", "two", "three"]);
        });
        other.read_with(cx, |this, cx| assert_eq!(seen(this, cx), ["two"]));
        drop((workspace, other));
        shut(&mut beside);
        shut(&mut window);
        rig.remove();
    }
}
