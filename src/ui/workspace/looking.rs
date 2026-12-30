use super::saved::home_of;
use super::{View, Workspace};
use crate::direct::{PageAsk, Surrounding};
use crate::ui::Open;
use crate::ui::session::SessionTab;
use crate::ui::web::{self, Guest, Told, WebTab};
use crate::wsl;
use gpui_kit::*;
use std::path::Path;

const MOST_COMMANDS: usize = 10;
const MOST_PROBLEMS: usize = 100;
pub(super) const LINES_TOLD: usize = 80;
const SEVERITIES: [&str; 3] = ["error", "warning", "note"];

fn or_else(said: Vec<String>, between: &str, nothing: &str) -> String {
    if said.is_empty() {
        nothing.to_owned()
    } else {
        said.join(between)
    }
}

impl Workspace {
    pub(super) fn tab_of_session(&self, session: &Entity<SessionTab>) -> Option<u64> {
        let is_it = |view: &View| matches!(view, View::Session(view) if view == session);
        Some(self.tabs.iter().find(|tab| is_it(&tab.view))?.id)
    }

    pub fn has(&self, session: &Entity<SessionTab>) -> bool {
        self.tab_of_session(session).is_some()
    }

    pub(super) fn held_beside(&self, own: u64) -> Option<Vec<u64>> {
        let lead = self.lead_of(self.space_of(own)?);
        let family = (0..self.spaces.len()).filter(|&at| self.lead_of(at) == lead);
        Some(family.flat_map(|at| self.tabs_of(at)).collect())
    }

    pub(super) fn pages_beside(&self, own: u64, cx: &App) -> Vec<(u64, Entity<WebTab>)> {
        let held = self.held_beside(own).unwrap_or_default();
        let beside = self.tabs.iter().filter(|tab| held.contains(&tab.id));
        beside
            .filter_map(|tab| match &tab.view {
                View::Web(view) if !view.read(cx).private => Some((tab.id, view.clone())),
                _ => None,
            })
            .collect()
    }

    pub(super) fn visit_page(
        &mut self,
        session: &Entity<SessionTab>,
        asked: PageAsk,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<Told> {
        match self.page_for(session, asked, window, cx) {
            Ok(told) => told,
            Err(problem) => Task::ready(problem.into()),
        }
    }

    fn page_for(
        &mut self,
        session: &Entity<SessionTab>,
        mut asked: PageAsk,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Task<Told>, String> {
        let own = self.tab_of_session(session);
        let own = own.ok_or("The tab of this conversation is closed in Lattice")?;
        let guest = Guest {
            id: session.entity_id(),
            agent: session.read(cx).agent,
            name: session.read(cx).title(cx),
        };
        if asked.act.as_ref().is_some_and(|act| act.what == "close") {
            let closed = self.close_opened(session, "page", asked.page, window, cx)?;
            return Ok(Task::ready(closed.into()));
        }
        if let Some(act) = asked.act.take_if(|act| act.what == "open") {
            let url = web::address(&act.text.unwrap_or_default())?;
            let open = Open::Kept(Box::new(Open::Tab {
                url,
                private: false,
            }));
            let at = self.space_of(own).unwrap_or(self.shown);
            let known = self.tabs.iter().map(|tab| tab.id).collect::<Vec<_>>();
            let id = self.within(at, |this| this.place_for(own, open, window, cx));
            let id = id.ok_or("Web pages are switched off in Lattice")?;
            if let Some(View::Web(page)) = self.view(id).filter(|_| !known.contains(&id)) {
                page.update(cx, |page, _| page.belong_to(session.entity_id()));
            }
            asked.page = Some(id);
            self.remember(cx);
            cx.notify();
        }
        let pages = self.pages_beside(own, cx);
        let shown = self.shown_tabs(cx);
        let mut in_front = pages.iter().filter(|(id, _)| shown.contains(id));
        let found = match asked.page {
            Some(page) => pages.iter().find(|(id, _)| *id == page),
            None if pages.len() == 1 => pages.first(),
            None => in_front.next().filter(|_| in_front.next().is_none()),
        };
        let Some((id, page)) = found else {
            let listed = pages.iter().map(|(id, page)| {
                let page = page.read(cx);
                format!("- page {id}: {} {}", page.title(), page.url)
            });
            let listed = or_else(listed.collect(), "\n", "None. Private tabs are not told");
            return Err(format!("Say which page. Open in this workspace:\n{listed}"));
        };
        Ok(page.update(cx, |page, cx| page.serve(*id, guest, asked, window, cx)))
    }

    pub fn seen_from(
        &self,
        session: &Entity<SessionTab>,
        surrounding: &Surrounding,
        cx: &App,
    ) -> Option<String> {
        let own = self.tab_of_session(session)?;
        let lead = self.lead_of(self.space_of(own)?);
        let held = self.held_beside(own)?;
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
                    Some(format!(
                        "# {}{folder} (terminal {})\n\n{ran}",
                        view.title(cx),
                        tab.id
                    ))
                });
                or_else(
                    told.collect(),
                    "\n\n",
                    "No terminal is open in this workspace",
                )
            }
            Surrounding::Tabs => {
                let is_private =
                    |view: &View| matches!(view, View::Web(view) if view.read(cx).private);
                let told = beside.filter(|tab| !is_private(&tab.view)).map(|tab| {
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
                        View::Web(view) => {
                            let view = view.read(cx);
                            (
                                format!("page {}: {} {}", tab.id, view.title(), view.url),
                                None,
                            )
                        }
                        _ => (tab.view.title(cx), None),
                    };
                    let more = more.into_iter().chain(front).collect::<Vec<_>>();
                    match more.is_empty() {
                        true => format!("- {what}"),
                        false => format!("- {what} ({})", more.join(", ")),
                    }
                });
                let board = session.read(cx).board_title(cx);
                let board = board.map(|title| format!("- your board \"{title}\""));
                or_else(
                    told.chain(board).collect(),
                    "\n",
                    "Nothing else is open in this workspace",
                )
            }
            Surrounding::Page(_)
            | Surrounding::Terminal(_)
            | Surrounding::Start(_)
            | Surrounding::Show { .. } => {
                return None;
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
    use crate::direct::{PageAsk, Surrounding};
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
    fn a_session_is_told_of_the_pages_beside_it_but_not_of_private_ones(cx: &mut TestAppContext) {
        let rig = Rig::new("pages", cx);
        let state = State {
            panes: pane(vec![rig.file("one/a.md")], 0),
            folder: Some(rig.at("one")),
            ..State::default()
        };
        let (workspace, mut window) = rig.open(state, cx);
        let (own, session) = run(&workspace, &rig.at("one"), &mut window);
        let told = workspace.update_in(&mut window, |this, window, cx| {
            for private in [false, true] {
                let url = crate::ui::web::START.to_owned();
                this.place(Open::Tab { url, private }, None, window, cx);
            }
            let pages = this.pages_beside(own, cx);
            assert_eq!(pages.len(), 1);
            let tabs = this.seen_from(&session, &Surrounding::Tabs, cx).unwrap();
            let page = format!("- page {}: New tab about:blank", pages[0].0);
            assert_eq!(
                tabs.lines()
                    .filter(|line| line.starts_with("- page "))
                    .collect::<Vec<_>>(),
                [page]
            );
            let asked = PageAsk {
                page: Some(pages[0].0 + 1),
                ..PageAsk::default()
            };
            [asked, PageAsk::default()].map(|asked| this.visit_page(&session, asked, window, cx))
        });
        let [unknown, blank] = told;
        let unknown = gpui_kit::block_on(unknown).text;
        assert!(unknown.starts_with("Say which page. Open in this workspace:\n- page "));
        let blank = gpui_kit::block_on(blank).text;
        assert_eq!(blank, "This tab is empty. Go to an address first");
        drop((workspace, session));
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
