use super::saved::home_of;
use super::{View, Workspace};
use crate::direct::Surrounding;
use crate::ui::session::SessionTab;
use crate::wsl;
use gpui_kit::*;
use std::path::Path;

const MOST_COMMANDS: usize = 10;
const MOST_PROBLEMS: usize = 100;
const LINES_TOLD: usize = 80;
const SEVERITIES: [&str; 3] = ["error", "warning", "note"];

fn or_else(said: Vec<String>, between: &str, nothing: &str) -> String {
    if said.is_empty() {
        nothing.to_owned()
    } else {
        said.join(between)
    }
}

impl Workspace {
    pub fn seen_from(
        &self,
        session: &Entity<SessionTab>,
        surrounding: &Surrounding,
        cx: &App,
    ) -> Option<String> {
        let is_it = |view: &View| matches!(view, View::Session(view) if view == session);
        let own = self.tabs.iter().find(|tab| is_it(&tab.view))?.id;
        let lead = self.lead_of(self.space_of(own)?);
        let family = (0..self.spaces.len()).filter(|&at| self.lead_of(at) == lead);
        let held = family.flat_map(|at| self.tabs_of(at)).collect::<Vec<_>>();
        let shown = self.shown_tabs(cx);
        let beside = self
            .tabs
            .iter()
            .filter(|tab| tab.id != own && held.contains(&tab.id));
        Some(match surrounding {
            Surrounding::Terminals(commands) => {
                let most = (*commands).clamp(1, MOST_COMMANDS);
                let told = beside.filter_map(|tab| {
                    let View::Session(view) = &tab.view else {
                        return None;
                    };
                    let view = view.read(cx);
                    let terminal = view.terminal.as_ref().filter(|_| view.agent.is_none())?;
                    let terminal = terminal.read(cx);
                    let ran = match terminal.what_ran(most, LINES_TOLD) {
                        Some(ran) => ran,
                        None if view.runs_a_program() => terminal.printed(LINES_TOLD),
                        None => "This terminal has no recorded command".to_owned(),
                    };
                    let folder = view.folder(cx).map(|folder| wsl::shown(&folder));
                    let folder = folder.map(|folder| format!(" in {folder}"));
                    let folder = folder.unwrap_or_default();
                    Some(format!("# {}{folder}\n\n{ran}", view.title(cx)))
                });
                or_else(
                    told.collect(),
                    "\n\n",
                    "No terminal is open in this workspace",
                )
            }
            Surrounding::Tabs => {
                let told = beside.map(|tab| {
                    let front = shown.contains(&tab.id).then_some("in front");
                    let (what, more) = match &tab.view {
                        View::File(view) => {
                            let view = view.read(cx);
                            let unsaved = view.unsaved.then_some("not saved");
                            (wsl::shown(&view.path), unsaved)
                        }
                        View::Session(view) => {
                            let is_agent = view.read(cx).agent.is_some();
                            let kind = if is_agent { "conversation" } else { "terminal" };
                            (tab.view.title(cx), Some(kind))
                        }
                        View::Web(_) => (tab.view.title(cx), Some("page")),
                        _ => (tab.view.title(cx), None),
                    };
                    let more = more.into_iter().chain(front).collect::<Vec<_>>();
                    match more.is_empty() {
                        true => format!("- {what}"),
                        false => format!("- {what} ({})", more.join(", ")),
                    }
                });
                or_else(
                    told.collect(),
                    "\n",
                    "Nothing else is open in this workspace",
                )
            }
            Surrounding::Problems(file) => {
                let mut own = self.spaces[lead].folders.clone();
                if own.is_empty() {
                    own.extend(session.read(cx).folder(cx));
                }
                let hub = self.hub.read(cx);
                let screens = hub.screens.all().iter();
                let windows = screens.filter_map(|screen| screen.workspace.upgrade());
                let windows = windows.collect::<Vec<_>>();
                let spaces = windows.iter().flat_map(|window| &window.read(cx).spaces);
                let others =
                    spaces.filter(|space| !space.arranged && space.id != self.spaces[lead].id);
                let others = others.map(|space| space.folders.as_slice());
                let folders = [own.as_slice()].into_iter().chain(others);
                let folders = folders.collect::<Vec<_>>();
                let pool = hub.language.as_ref();
                let pool = pool.map(|pool| pool.read(cx));
                let is_asked = |path: &Path| {
                    let file = file.as_deref().map(Path::new);
                    file.is_none_or(|file| {
                        path.ends_with(file) || wsl::shown(path) == file.to_string_lossy()
                    })
                };
                let found = pool.iter().flat_map(|pool| pool.problems_in(&own));
                let mut found = found
                    .filter(|problem| home_of(&folders, 0, &problem.path) == Some(0))
                    .filter(|problem| is_asked(&problem.path))
                    .filter_map(|problem| {
                        let severity = problem.severity();
                        let name = SEVERITIES.get(severity.checked_sub(1)? as usize)?;
                        let (path, start) = (wsl::shown(&problem.path), problem.range().start);
                        let message = problem.message();
                        let (line, column) = (start.line + 1, start.character + 1);
                        let told = format!("{name} {path}:{line}:{column} {message}");
                        Some(((severity, path, line, column), told))
                    })
                    .collect::<Vec<_>>();
                found.sort();
                let left = found.len().saturating_sub(MOST_PROBLEMS);
                let told = found.into_iter().take(MOST_PROBLEMS).map(|(_, told)| told);
                let left = (left > 0).then(|| format!("{left} more are not listed"));
                or_else(
                    told.chain(left).collect(),
                    "\n",
                    "Lattice knows of no problems. Its language servers only look at projects whose files were opened in it",
                )
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::spaces::tests::{Rig, pane, run, shut};
    use super::super::*;
    use crate::direct::Surrounding;
    use crate::settings::State;
    use gpui_kit::TestAppContext;
    use std::prelude::v1::test;

    #[gpui_kit::test]
    fn a_session_sees_what_is_open_in_its_own_workspace_only(cx: &mut TestAppContext) {
        let rig = Rig::new("looking", cx);
        let state = State {
            panes: pane(vec![rig.file("one/a.md")], 0),
            folder: Some(rig.at("one")),
            ..State::default()
        };
        let (workspace, mut window) = rig.open(state, cx);
        let (_, session) = run(&workspace, &rig.at("one"), &mut window);
        let (_, beside) = run(&workspace, &rig.at("one"), &mut window);
        workspace.update_in(&mut window, |this, window, cx| {
            this.open(Open::Workspace(rig.at("two")), window, cx);
            this.open(Open::File(rig.at("two/b.md")), window, cx);
        });
        let (elsewhere, other) = run(&workspace, &rig.at("two"), &mut window);
        for (view, printed) in [(&session, "oak"), (&beside, "ash"), (&other, "elm")] {
            let terminal = view.read_with(&window, |view, _| view.terminal.clone());
            terminal.unwrap().update(&mut window, |terminal, cx| {
                terminal.feed(printed.as_bytes(), cx);
            });
        }
        workspace.read_with(&window, |this, cx| {
            let seen = |what, session| this.seen_from(session, &what, cx).unwrap();
            let terminals = seen(Surrounding::Terminals(3), &session);
            assert!(terminals.starts_with("# Program in "));
            assert!(terminals.contains("ash"));
            assert!(!terminals.contains("oak") && !terminals.contains("elm"));
            let tabs = seen(Surrounding::Tabs, &session);
            let first = crate::wsl::shown(&rig.at("one/a.md"));
            assert_eq!(tabs, format!("- {first}\n- Program (terminal)"));
            assert!(seen(Surrounding::Terminals(3), &other).starts_with("No terminal"));
            let tabs = seen(Surrounding::Tabs, &other);
            assert_eq!(
                tabs,
                format!("- {}", crate::wsl::shown(&rig.at("two/b.md")))
            );
            let problems = seen(Surrounding::Problems(None), &other);
            assert!(problems.starts_with("Lattice knows of no problems"));
        });
        workspace.update_in(&mut window, |this, window, cx| {
            this.drop_tab(elsewhere, window, cx)
        });
        workspace.read_with(&window, |this, cx| {
            assert_eq!(this.seen_from(&other, &Surrounding::Tabs, cx), None);
        });
        drop((workspace, session, beside, other));
        shut(&mut window);
        rig.remove();
    }

    #[gpui_kit::test]
    fn what_is_typed_into_a_shell_that_records_nothing_is_not_told(cx: &mut TestAppContext) {
        let rig = Rig::new("unrecorded", cx);
        let state = State {
            panes: pane(vec![rig.file("one/a.md")], 0),
            folder: Some(rig.at("one")),
            ..State::default()
        };
        let (workspace, mut window) = rig.open(state, cx);
        let (_, session) = run(&workspace, &rig.at("one"), &mut window);
        workspace.update_in(&mut window, |this, window, cx| {
            this.hub.update(cx, |hub, _| {
                let shell = if cfg!(windows) { "cmd.exe" } else { "sh" };
                hub.settings.shell = Some(shell.to_owned());
            });
            this.open(Open::Shell(Some(rig.at("one"))), window, cx);
            let Some(View::Session(shell)) = this.view(this.active().unwrap()) else {
                panic!("a shell opens in a terminal");
            };
            let terminal = shell.read(cx).terminal.clone().unwrap();
            terminal.update(cx, |terminal, cx| terminal.feed(b"> water the oak", cx));
            let told = this
                .seen_from(&session, &Surrounding::Terminals(3), cx)
                .unwrap();
            assert!(told.ends_with("\n\nThis terminal has no recorded command"));
            assert!(!told.contains("oak"));
        });
        drop((workspace, session));
        shut(&mut window);
        rig.remove();
    }
}
