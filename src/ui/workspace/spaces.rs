use super::saved::{self, SavedSpace, Spaces};
use super::{Pane, Panel, View, Workspace};
use crate::groups::{Member, summary};
use crate::live::Activity;
use crate::panes::Tree;
use crate::settings::{self, SavedPane, State};
use crate::theme::ink;
use crate::ui::Open;
use crate::ui::palette::Mode;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{Sizable, WindowExt, h_flex, v_flex};
use gpui_kit::*;
use std::mem::swap;
use std::path::{Path, PathBuf};

const RECENT_KEPT: usize = 10;

actions!(
    lattice,
    [
        NewWorkspace,
        NextWorkspace,
        PreviousWorkspace,
        CloseWorkspace,
        RenameWorkspace,
        AddWorkspaceFolder,
        ChooseWorkspaceFolder,
    ]
);

#[derive(Clone, PartialEq, Action)]
#[action(namespace = lattice, no_json)]
pub struct GoToWorkspace(pub usize);

#[derive(Clone, PartialEq, Action)]
#[action(namespace = lattice, no_json)]
pub struct ReopenWorkspace(pub u64);

pub(super) struct Layout {
    panes: Tree<Pane>,
    focused: u64,
    visited: Vec<u64>,
    closed: Vec<crate::settings::SavedTab>,
}

impl Layout {
    fn empty(pane: u64) -> Self {
        Self {
            panes: Tree::Pane(Pane::new(pane)),
            focused: pane,
            visited: Vec::new(),
            closed: Vec::new(),
        }
    }
}

pub(super) struct Space {
    pub id: u64,
    pub name: Option<String>,
    pub folders: Vec<PathBuf>,
    folder: Option<PathBuf>,
    layout: Layout,
    panel: Option<Panel>,
    last_panel: Panel,
    notes_open: bool,
    mod_panel: Option<SharedString>,
}

impl Space {
    pub fn name(&self) -> String {
        saved::name(self.name.as_deref(), &self.folders)
    }
}

impl Workspace {
    fn spaces_file(&self, cx: &App) -> PathBuf {
        self.hub
            .read(cx)
            .paths
            .state
            .with_file_name("workspaces.json")
    }

    pub(super) fn restore_spaces(
        &mut self,
        state: &State,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = self.spaces_file(cx);
        let mut file = settings::load::<Spaces>(&path).unwrap_or_else(|error| {
            let kept = settings::set_aside(&path);
            self.hub.update(cx, |hub, cx| {
                hub.fail(
                    match kept {
                        Ok(kept) => format!(
                            "Could not read the workspaces, so they were set aside in {}",
                            kept.display()
                        ),
                        Err(_) => format!("Could not read the workspaces: {error}"),
                    },
                    cx,
                );
            });
            Spaces::default()
        });
        self.written = file.clone();
        if file.open.is_empty() {
            file.open.push(SavedSpace {
                id: 1,
                folders: state.folder.clone().into_iter().collect(),
                ..SavedSpace::default()
            });
        }
        let current = [state.workspace, Some(file.current)]
            .into_iter()
            .flatten()
            .find(|id| file.open.iter().any(|space| space.id == *id))
            .unwrap_or(file.open[0].id);
        self.recent = file.recent;
        let mut shown = 0;
        for mut saved in file.open {
            if saved.id == current {
                shown = self.spaces.len();
                saved = SavedSpace {
                    folder: state.folder.clone(),
                    panes: Some(state.panes.clone().unwrap_or_else(|| {
                        Tree::Pane(SavedPane {
                            tabs: state.tabs.clone(),
                            active: state.active_tab,
                            preview: Vec::new(),
                        })
                    })),
                    focused_pane: state.focused_pane,
                    panel: state.panel.clone(),
                    notes_open: state.notes_open,
                    mod_panel: state.mod_panel.clone(),
                    ..saved
                };
            }
            let space = self.build_space(saved, window, cx);
            self.spaces.push(space);
        }
        self.enter_space(shown, window, cx);
    }

    fn build_space(
        &mut self,
        saved: SavedSpace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Space {
        self.next_id += 1;
        let mut layout = Layout::empty(self.next_id);
        self.trade(&mut layout);
        if let Some(panes) = saved.panes {
            self.load(panes, saved.focused_pane, window, cx);
        }
        self.trade(&mut layout);
        let panel = saved.panel.as_deref().and_then(Panel::from_key);
        Space {
            id: saved.id,
            name: saved.name,
            folders: saved.folders,
            folder: saved.folder,
            layout,
            panel,
            last_panel: panel.unwrap_or(Panel::Sessions),
            notes_open: saved.notes_open,
            mod_panel: saved.mod_panel.map(SharedString::from),
        }
    }

    fn trade(&mut self, layout: &mut Layout) {
        swap(&mut self.panes, &mut layout.panes);
        swap(&mut self.focused, &mut layout.focused);
        swap(&mut self.visited, &mut layout.visited);
        swap(&mut self.closed, &mut layout.closed);
    }

    fn trade_with(&mut self, at: usize) {
        let mut layout = std::mem::replace(&mut self.spaces[at].layout, Layout::empty(0));
        self.trade(&mut layout);
        self.spaces[at].layout = layout;
    }

    pub(super) fn within<T>(&mut self, at: usize, act: impl FnOnce(&mut Self) -> T) -> T {
        if at == self.shown {
            return act(self);
        }
        self.trade_with(self.shown);
        self.trade_with(at);
        let done = act(self);
        self.trade_with(at);
        self.trade_with(self.shown);
        done
    }

    fn panes_of(&self, at: usize) -> &Tree<Pane> {
        if at == self.shown {
            &self.panes
        } else {
            &self.spaces[at].layout.panes
        }
    }

    pub(super) fn tabs_of(&self, at: usize) -> Vec<u64> {
        self.panes_of(at)
            .leaves()
            .into_iter()
            .flat_map(|pane| pane.tabs.iter().copied())
            .collect()
    }

    pub(super) fn space_of(&self, tab: u64) -> Option<usize> {
        (0..self.spaces.len()).find(|&at| self.tabs_of(at).contains(&tab))
    }

    pub(super) fn parked_session(&self, id: &str, cx: &App) -> Option<usize> {
        let held = self
            .tabs
            .iter()
            .filter(|tab| {
                matches!(&tab.view, View::Session(view) if view.read(cx).id.as_deref() == Some(id))
            })
            .filter_map(|tab| self.space_of(tab.id))
            .collect::<Vec<_>>();
        (!held.contains(&self.shown))
            .then(|| held.first().copied())
            .flatten()
    }

    fn saved_space(&self, at: usize, cx: &App) -> SavedSpace {
        let space = &self.spaces[at];
        let shown = at == self.shown;
        let focused = if shown {
            self.focused
        } else {
            space.layout.focused
        };
        let (panes, focused_pane) = self.saved_panes(self.panes_of(at), focused, cx);
        SavedSpace {
            id: space.id,
            name: space.name.clone(),
            folders: space.folders.clone(),
            folder: if shown {
                self.hub.read(cx).state.folder.clone()
            } else {
                space.folder.clone()
            },
            panes,
            focused_pane,
            panel: if shown { self.panel } else { space.panel }.map(|panel| panel.key().to_owned()),
            notes_open: if shown {
                self.notes_open
            } else {
                space.notes_open
            },
            mod_panel: if shown {
                self.mod_panel.read(cx).key.clone()
            } else {
                space.mod_panel.clone()
            }
            .map(|key| key.to_string()),
        }
    }

    pub(super) fn remember_spaces(&mut self, cx: &mut Context<Self>) -> SavedSpace {
        let open = (0..self.spaces.len())
            .map(|at| self.saved_space(at, cx))
            .collect::<Vec<_>>();
        let shown = open[self.shown].clone();
        let file = Spaces {
            current: shown.id,
            open,
            recent: self.recent.clone(),
        };
        if file != self.written {
            if let Err(error) = settings::save(&self.spaces_file(cx), &file) {
                self.hub.update(cx, |hub, cx| {
                    hub.fail(format!("Could not save the workspaces: {error}"), cx);
                });
            }
            self.written = file;
        }
        shown
    }

    fn park(&mut self, cx: &App) {
        let folder = self.hub.read(cx).state.folder.clone();
        let mod_panel = self.mod_panel.read(cx).key.clone();
        let space = &mut self.spaces[self.shown];
        space.folder = folder;
        space.panel = self.panel;
        space.last_panel = self.last_panel;
        space.notes_open = self.notes_open;
        space.mod_panel = mod_panel;
        self.trade_with(self.shown);
    }

    fn enter_space(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.shown = at;
        self.trade_with(at);
        for pane in self.panes.leaves_mut() {
            pane.enters_from = 0.;
        }
        self.aim = None;
        self.held = None;
        let space = &self.spaces[at];
        let (roots, folder) = (space.folders.clone(), space.folder.clone());
        let (panel, mod_panel) = (space.panel, space.mod_panel.clone());
        self.last_panel = space.last_panel;
        self.notes_open = space.notes_open;
        self.panel = None;
        self.hub.update(cx, |hub, cx| hub.enter(roots, folder, cx));
        if let Some(key) = mod_panel {
            self.mod_panel.update(cx, |panel, cx| panel.show(key, cx));
        }
        if panel.is_some() {
            self.show_panel(panel, window, cx);
        }
    }

    pub(super) fn show_space(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        if at == self.shown || at >= self.spaces.len() {
            return;
        }
        self.latch(cx);
        self.release_pages(cx);
        self.park(cx);
        self.enter_space(at, window, cx);
        self.settle(window, cx);
        self.focus_active(window, cx);
        self.remember(cx);
        cx.notify();
    }

    pub(super) fn step_space(&mut self, by: isize, window: &mut Window, cx: &mut Context<Self>) {
        let next = (self.shown as isize + by).rem_euclid(self.spaces.len() as isize);
        self.show_space(next as usize, window, cx);
    }

    fn space_at(&self, id: u64) -> Option<usize> {
        self.spaces.iter().position(|space| space.id == id)
    }

    fn free_id(&self) -> u64 {
        self.spaces
            .iter()
            .map(|space| space.id)
            .chain(self.recent.iter().map(|space| space.id))
            .max()
            .unwrap_or_default()
            + 1
    }

    fn add_space(&mut self, saved: SavedSpace, window: &mut Window, cx: &mut Context<Self>) {
        let space = self.build_space(saved, window, cx);
        self.spaces.push(space);
        self.show_space(self.spaces.len() - 1, window, cx);
    }

    pub(super) fn open_space(
        &mut self,
        folder: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(at) = self
            .spaces
            .iter()
            .position(|space| space.folders.contains(&folder))
        {
            self.show_space(at, window, cx);
        } else if let Some(id) = self
            .recent
            .iter()
            .find(|space| space.folders.first() == Some(&folder))
            .map(|space| space.id)
        {
            self.reopen_space(id, window, cx);
        } else {
            let saved = SavedSpace {
                id: self.free_id(),
                folders: vec![folder.clone()],
                folder: Some(folder),
                panel: self.panel.map(|panel| panel.key().to_owned()),
                notes_open: self.notes_open,
                ..SavedSpace::default()
            };
            self.add_space(saved, window, cx);
        }
    }

    pub(super) fn reopen_space(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(at) = self.recent.iter().position(|space| space.id == id) {
            let saved = self.recent.remove(at);
            self.add_space(saved, window, cx);
        }
    }

    pub(super) fn close_space(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.space_at(id) else {
            return;
        };
        if self.spaces.len() == 1 {
            self.say("This is the only workspace".into(), false, cx);
            return;
        }
        let risky = self
            .tabs_of(at)
            .into_iter()
            .filter_map(|tab| self.at_risk(tab, cx))
            .collect::<Vec<_>>();
        let reason = match risky[..] {
            [] => return self.drop_space(id, window, cx),
            [reason] => reason.to_owned(),
            _ => format!(
                "{} of its tabs still run or have unsaved changes. Closing stops and loses them.",
                risky.len()
            ),
        };
        self.confirm(
            "Close this workspace?",
            reason,
            move |this, window, cx| this.drop_space(id, window, cx),
            window,
            cx,
        );
    }

    fn drop_space(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.space_at(id) else {
            return;
        };
        if at == self.shown {
            self.show_space(if at == 0 { 1 } else { at - 1 }, window, cx);
        }
        let Some(at) = self.space_at(id) else {
            return;
        };
        let saved = self.saved_space(at, cx);
        let gone = self.tabs_of(at);
        for tab in &self.tabs {
            if gone.contains(&tab.id) {
                if let View::File(view) = &tab.view {
                    view.update(cx, |view, cx| view.discard(cx));
                }
                tab.view.show(false, window, cx);
            }
        }
        self.tabs.retain(|tab| !gone.contains(&tab.id));
        self.spaces.remove(at);
        if at < self.shown {
            self.shown -= 1;
        }
        self.recent
            .retain(|known| known.folders.first() != saved.folders.first());
        self.recent.insert(0, saved);
        self.recent.truncate(RECENT_KEPT);
        self.remember(cx);
        cx.notify();
    }

    pub(super) fn move_space(&mut self, id: u64, onto: u64, cx: &mut Context<Self>) {
        let (Some(from), Some(to)) = (self.space_at(id), self.space_at(onto)) else {
            return;
        };
        let shown = self.spaces[self.shown].id;
        let space = self.spaces.remove(from);
        self.spaces.insert(to, space);
        self.shown = self.space_at(shown).unwrap_or_default();
        self.remember(cx);
        cx.notify();
    }

    pub(super) fn move_to_space(
        &mut self,
        tab: u64,
        id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(to), Some(from)) = (self.space_at(id), self.holder(tab)) else {
            return;
        };
        if to == self.shown {
            return;
        }
        self.detach(tab);
        self.tidy(from);
        self.entry_mut(tab).preview = false;
        self.entry(tab).view.clone().show(false, window, cx);
        self.within(to, |this| {
            let pane = this.pane_mut(this.focused);
            pane.tabs.push(tab);
            pane.active = Some(tab);
        });
        self.activate(self.active(), window, cx);
        self.say(
            format!("Moved to {}", self.spaces[to].name()).into(),
            false,
            cx,
        );
    }

    pub(super) fn space_activity(&self, at: usize, cx: &App) -> Option<(Activity, String)> {
        let held = self.tabs_of(at);
        let mut open = Vec::new();
        let mut states = Vec::new();
        for tab in &self.tabs {
            let View::Session(view) = &tab.view else {
                continue;
            };
            let view = view.read(cx);
            open.extend(view.id.clone());
            if held.contains(&tab.id) {
                states.extend(view.activity(cx));
            }
        }
        states.extend(
            self.hub
                .read(cx)
                .live
                .sessions
                .iter()
                .filter(|session| !session.headless && !open.contains(&session.id))
                .filter(|session| {
                    session
                        .cwd
                        .as_deref()
                        .and_then(|cwd| self.space_holding(cwd))
                        == Some(at)
                })
                .map(|session| session.activity),
        );
        summary(&states)
    }

    pub(super) fn route(&mut self, open: &Open, window: &mut Window, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        let cwd = match open {
            Open::Kept(open) => return self.route(open, window, cx),
            Open::Session(id) | Open::Resume(id) => {
                let cwd = hub
                    .session(id)
                    .and_then(|session| session.cwd.clone())
                    .or_else(|| hub.live_session(id)?.cwd.clone());
                if let Some(at) = self.parked_session(id, cx) {
                    return self.show_space(at, window, cx);
                }
                if self.tabs.iter().any(|tab| {
                    matches!(&tab.view, View::Session(view) if view.read(cx).id.as_ref() == Some(id))
                }) {
                    return;
                }
                cwd
            }
            Open::NewSession { cwd, .. } => Some(cwd.clone()),
            Open::Member(Member::Session { id, .. }) => {
                if let Some(at) = self.parked_session(id, cx) {
                    self.show_space(at, window, cx);
                }
                return;
            }
            _ => return,
        };
        if let Some(at) = cwd.and_then(|cwd| self.space_holding(&cwd)) {
            self.show_space(at, window, cx);
        }
    }

    fn space_holding(&self, cwd: &Path) -> Option<usize> {
        let folders = self
            .spaces
            .iter()
            .map(|space| space.folders.as_slice())
            .collect::<Vec<_>>();
        saved::home_of(&folders, self.shown, cwd)
    }

    fn show_folders(&mut self, folder: Option<PathBuf>, cx: &mut Context<Self>) {
        let roots = self.spaces[self.shown].folders.clone();
        self.hub.update(cx, |hub, cx| hub.enter(roots, folder, cx));
        self.remember(cx);
        cx.notify();
    }

    pub(super) fn work_in(&mut self, folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if !self.spaces[self.shown].folders.contains(&folder) {
            if let Some(at) = self
                .spaces
                .iter()
                .position(|space| space.folders.contains(&folder))
            {
                return self.show_space(at, window, cx);
            }
            let folders = &mut self.spaces[self.shown].folders;
            if folders.len() <= 1 {
                *folders = vec![folder.clone()];
            }
        }
        self.show_folders(Some(folder), cx);
    }

    fn pick_folder(
        &mut self,
        prompt: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, PathBuf, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(prompt.into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(folders))) = chosen.await
                && let Some(folder) = folders.into_iter().next()
            {
                this.update_in(cx, |this, window, cx| then(this, folder, window, cx))
                    .ok();
            }
        })
        .detach();
    }

    pub(super) fn add_folder(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.pick_folder("Add", window, cx, move |this, folder, _, cx| {
            this.add_to_space(id, folder, cx);
        });
    }

    pub(super) fn add_to_space(&mut self, id: u64, folder: PathBuf, cx: &mut Context<Self>) {
        let Some(at) = self.space_at(id) else {
            return;
        };
        let folders = &mut self.spaces[at].folders;
        if !folders.contains(&folder) {
            folders.push(folder);
        }
        if at == self.shown {
            let current = self.hub.read(cx).state.folder.clone();
            self.show_folders(current, cx);
        } else {
            self.remember(cx);
        }
    }

    pub(super) fn remove_folder(&mut self, id: u64, folder: &Path, cx: &mut Context<Self>) {
        let Some(at) = self.space_at(id) else {
            return;
        };
        let space = &mut self.spaces[at];
        space.folders.retain(|known| known != folder);
        let main = space.folders.first().cloned();
        let inside = |current: &Option<PathBuf>| {
            current
                .as_ref()
                .is_some_and(|current| current.starts_with(folder))
        };
        if at == self.shown {
            let mut current = self.hub.read(cx).state.folder.clone();
            if inside(&current) {
                current = main;
            }
            self.show_folders(current, cx);
        } else {
            if inside(&space.folder) {
                space.folder = main;
            }
            self.remember(cx);
        }
    }

    pub(super) fn rename_space(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.space_at(id) else {
            return;
        };
        let now = self.spaces[at].name();
        let typed = cx.new(|cx| InputState::new(window, cx));
        typed.update(cx, |typed, cx| typed.set_value(now, window, cx));
        let this = cx.entity();
        let field = typed.clone();
        window.open_dialog(cx, move |dialog, _, cx| {
            let rename = {
                let (this, field) = (this.clone(), field.clone());
                move |window: &mut Window, cx: &mut App| {
                    let name = field.read(cx).value().trim().to_owned();
                    this.update(cx, |this, cx| this.name_space(id, name, cx));
                    window.close_dialog(cx);
                }
            };
            let entered = rename.clone();
            dialog
                .title("Rename workspace")
                .on_ok(move |_, window, cx| {
                    entered(window, cx);
                    false
                })
                .child(
                    v_flex()
                        .gap_2()
                        .text_size(px(13.))
                        .child(Input::new(&field))
                        .child(
                            div()
                                .text_color(ink(cx).muted)
                                .child("Leave it empty to use the folder's name."),
                        ),
                )
                .footer(
                    h_flex()
                        .w_full()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("keep-name")
                                .small()
                                .label("Cancel")
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("rename")
                                .primary()
                                .small()
                                .label("Rename")
                                .on_click(move |_, window, cx| rename(window, cx)),
                        ),
                )
        });
        typed.update(cx, |typed, cx| typed.focus(window, cx));
        cx.notify();
    }

    fn name_space(&mut self, id: u64, name: String, cx: &mut Context<Self>) {
        let Some(at) = self.space_at(id) else {
            return;
        };
        let space = &mut self.spaces[at];
        let standard = saved::name(None, &space.folders);
        space.name = Some(name).filter(|name| !name.is_empty() && *name != standard);
        self.remember(cx);
        cx.notify();
    }

    pub(super) fn space_actions(element: Div, cx: &mut Context<Self>) -> Div {
        element
            .on_action(cx.listener(|this, _: &NewWorkspace, window, cx| {
                this.show_palette(Mode::Open, window, cx);
            }))
            .on_action(cx.listener(|this, _: &NextWorkspace, window, cx| {
                this.step_space(1, window, cx);
            }))
            .on_action(cx.listener(|this, _: &PreviousWorkspace, window, cx| {
                this.step_space(-1, window, cx);
            }))
            .on_action(cx.listener(|this, go: &GoToWorkspace, window, cx| {
                this.show_space(go.0 - 1, window, cx);
            }))
            .on_action(cx.listener(|this, reopen: &ReopenWorkspace, window, cx| {
                this.reopen_space(reopen.0, window, cx);
            }))
            .on_action(cx.listener(|this, _: &CloseWorkspace, window, cx| {
                this.close_space(this.spaces[this.shown].id, window, cx);
            }))
            .on_action(cx.listener(|this, _: &RenameWorkspace, window, cx| {
                this.rename_space(this.spaces[this.shown].id, window, cx);
            }))
            .on_action(cx.listener(|this, _: &AddWorkspaceFolder, window, cx| {
                this.add_folder(this.spaces[this.shown].id, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ChooseWorkspaceFolder, window, cx| {
                this.pick_folder("Open", window, cx, |this, folder, window, cx| {
                    this.hub.update(cx, |hub, cx| {
                        hub.change_settings(
                            |settings| {
                                if !settings.folders.contains(&folder) {
                                    settings.folders.push(folder.clone());
                                }
                            },
                            cx,
                        );
                    });
                    this.open_space(folder, window, cx);
                });
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{SavedTab, Settings};
    use crate::terminal::Launch;
    use crate::theme;
    use crate::ui::{Hub, Paths};
    use gpui_kit::component::Root;
    use gpui_kit::{TestAppContext, VisualTestContext};
    use std::prelude::v1::test;
    use std::time::{Duration, Instant};

    struct Rig {
        folder: PathBuf,
        paths: Paths,
    }

    impl Rig {
        fn new(name: &str, cx: &mut TestAppContext) -> Self {
            cx.executor().allow_parking();
            let folder =
                std::env::temp_dir().join(format!("lattice-{name}-{}", std::process::id()));
            for project in ["one", "two", "three"] {
                std::fs::create_dir_all(folder.join(project)).unwrap();
                for file in ["a.md", "b.md", "c.md"] {
                    std::fs::write(folder.join(project).join(file), "# Title").unwrap();
                }
            }
            cx.update(|cx| {
                gpui_kit::init(cx);
                theme::init(Default::default(), cx);
                crate::ui::bind_keys(cx);
            });
            let paths = Paths {
                home: folder.clone(),
                beacon: folder.join("beacon"),
                data: folder.clone(),
                settings: folder.join("settings.json"),
                state: folder.join("state.json"),
            };
            Self { folder, paths }
        }

        fn at(&self, path: &str) -> PathBuf {
            self.folder.join(path)
        }

        fn file(&self, path: &str) -> SavedTab {
            SavedTab::File {
                path: self.at(path),
            }
        }

        fn open(
            &self,
            state: State,
            cx: &mut TestAppContext,
        ) -> (Entity<Workspace>, VisualTestContext) {
            let mut workspace = None;
            let paths = self.paths.clone();
            let (_, window) = cx.add_window_view(|window, cx| {
                let hub = cx.new(|cx| {
                    Hub::new(
                        paths,
                        Settings {
                            strata_url: "none".to_owned(),
                            ..Settings::default()
                        },
                        state,
                        false,
                        false,
                        cx,
                    )
                });
                let view = cx.new(|cx| Workspace::new(hub, window, cx));
                workspace = Some(view.clone());
                Root::new(view, window, cx)
            });
            window.simulate_resize(size(px(1_600.), px(900.)));
            window.run_until_parked();
            (workspace.unwrap(), window.clone())
        }

        fn remove(self) {
            let started = Instant::now();
            while std::fs::remove_dir_all(&self.folder).is_err() {
                assert!(started.elapsed() < Duration::from_secs(10));
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }

    fn shut(window: &mut VisualTestContext) {
        window.update(|window, _| window.remove_window());
        window.run_until_parked();
    }

    fn names(this: &Workspace) -> Vec<String> {
        this.spaces.iter().map(Space::name).collect()
    }

    fn files(this: &Workspace, at: usize, cx: &App) -> Vec<String> {
        this.tabs_of(at)
            .into_iter()
            .map(|id| this.entry(id).view.title(cx))
            .collect()
    }

    fn run(
        workspace: &Entity<Workspace>,
        folder: &Path,
        window: &mut VisualTestContext,
    ) -> (u64, Entity<crate::ui::session::SessionTab>) {
        let launch = Launch {
            program: "cmd.exe".to_owned(),
            args: ["/k", "cd.>started"].map(str::to_owned).to_vec(),
            cwd: Some(folder.to_owned()),
            env: Default::default(),
            image_paste: b"",
        };
        let opened = workspace.update_in(window, |this, window, cx| {
            let title = "Program".to_owned();
            this.open(Open::Run { title, launch }, window, cx);
            let id = this.active().unwrap();
            let Some(View::Session(view)) = this.view(id) else {
                panic!("a program opens in a terminal");
            };
            (id, view)
        });
        let started = Instant::now();
        while !folder.join("started").is_file() {
            assert!(started.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(50));
        }
        opened
    }

    #[gpui_kit::test]
    fn an_old_state_opens_as_the_first_workspace_and_everything_comes_back(
        cx: &mut TestAppContext,
    ) {
        let rig = Rig::new("spaces-back", cx);
        let old = State {
            tabs: vec![rig.file(r"one\a.md"), rig.file(r"one\b.md")],
            active_tab: 2,
            folder: Some(rig.at("one")),
            ..State::default()
        };
        let (workspace, mut window) = rig.open(old, cx);
        workspace.update_in(&mut window, |this, window, cx| {
            assert_eq!(names(this), ["one"]);
            assert_eq!(files(this, 0, cx), ["a.md", "b.md"]);
            this.open(Open::Workspace(rig.at("two")), window, cx);
            this.open(Open::File(rig.at(r"two\c.md")), window, cx);
            this.open(Open::Workspace(rig.at("three")), window, cx);
            this.open(Open::Workspace(rig.at("two")), window, cx);
            assert_eq!(names(this), ["one", "two", "three"]);
            assert_eq!(this.shown, 1);
        });
        window.run_until_parked();
        let saved = workspace.update(&mut window, |this, cx| {
            this.remember(cx);
            this.hub.read(cx).state.clone()
        });
        drop(workspace);
        shut(&mut window);
        let (workspace, mut window) = rig.open(saved.clone(), cx);
        workspace.update_in(&mut window, |this, window, cx| {
            assert_eq!(names(this), ["one", "two", "three"]);
            assert_eq!(this.shown, 1);
            assert_eq!(this.hub.read(cx).state.folder, Some(rig.at("two")));
            assert_eq!(files(this, 0, cx), ["a.md", "b.md"]);
            assert_eq!(files(this, 1, cx), ["c.md"]);
            this.show_space(0, window, cx);
            assert_eq!(this.hub.read(cx).state.folder, Some(rig.at("one")));
            assert_eq!(this.entry(this.active().unwrap()).view.title(cx), "b.md");
            this.show_space(1, window, cx);
        });
        drop(workspace);
        shut(&mut window);
        let by_an_older_lattice = State {
            workspace: None,
            panes: None,
            tabs: vec![rig.file(r"two\a.md")],
            active_tab: 1,
            ..saved
        };
        let (workspace, mut window) = rig.open(by_an_older_lattice, cx);
        workspace.read_with(&window, |this, cx| {
            assert_eq!(names(this), ["one", "two", "three"]);
            assert_eq!(files(this, 0, cx), ["a.md", "b.md"]);
            assert_eq!(files(this, 1, cx), ["a.md"]);
        });
        drop(workspace);
        shut(&mut window);
        rig.remove();
    }

    #[gpui_kit::test]
    fn terminals_keep_running_elsewhere_and_closing_their_workspace_asks(cx: &mut TestAppContext) {
        let rig = Rig::new("spaces-alive", cx);
        let state = State {
            folder: Some(rig.at("one")),
            ..State::default()
        };
        let (workspace, mut window) = rig.open(state, cx);
        let (terminal, view) = run(&workspace, &rig.at("one"), &mut window);
        workspace.update_in(&mut window, |this, window, cx| {
            this.open(Open::Workspace(rig.at("two")), window, cx);
        });
        window.run_until_parked();
        workspace.update_in(&mut window, |this, window, cx| {
            assert!(!view.read(cx).shown);
            assert!(view.read(cx).is_running(cx));
            assert!(!this.nothing_is_lost(false, window, cx));
            window.close_dialog(cx);
        });
        window.simulate_keystrokes("ctrl-alt-pageup");
        workspace.read_with(&window, |this, cx| {
            assert_eq!(this.shown, 0);
            assert_eq!(this.active(), Some(terminal));
            assert!(matches!(this.view(terminal), Some(View::Session(same)) if same == view));
            assert!(view.read(cx).is_running(cx));
        });
        window.simulate_keystrokes("ctrl-alt-2");
        workspace.read_with(&window, |this, _| assert_eq!(this.shown, 1));
        let first = workspace.read_with(&window, |this, _| this.spaces[0].id);
        workspace.update_in(&mut window, |this, window, cx| {
            this.close_space(first, window, cx);
            assert_eq!(this.spaces.len(), 2);
            assert!(window.has_active_dialog(cx));
            window.close_dialog(cx);
            this.drop_space(first, window, cx);
            assert_eq!(names(this), ["two"]);
            assert!(this.tabs.is_empty());
            let second = this.spaces[0].id;
            this.close_space(second, window, cx);
            assert_eq!(this.spaces.len(), 1);
            this.open(Open::Workspace(rig.at("one")), window, cx);
            assert_eq!(names(this), ["two", "one"]);
            assert_eq!(this.spaces[1].id, first);
            assert!(this.recent.is_empty());
        });
        drop((workspace, view));
        shut(&mut window);
        rig.remove();
    }

    #[gpui_kit::test]
    fn tabs_move_between_workspaces_and_a_session_is_found_where_it_is(cx: &mut TestAppContext) {
        let rig = Rig::new("spaces-move", cx);
        let state = State {
            tabs: vec![
                rig.file(r"one\a.md"),
                rig.file(r"one\b.md"),
                SavedTab::Session {
                    id: "made-up".to_owned(),
                },
            ],
            active_tab: 1,
            folder: Some(rig.at("one")),
            ..State::default()
        };
        let (workspace, mut window) = rig.open(state, cx);
        workspace.update_in(&mut window, |this, window, cx| {
            this.open(Open::Workspace(rig.at("two")), window, cx);
            let (first, second) = (this.spaces[0].id, this.spaces[1].id);
            this.open(Open::File(rig.at(r"one\a.md")), window, cx);
            assert_eq!(this.shown, 1);
            assert_eq!(this.tabs.len(), 4);
            this.open(Open::Session("made-up".to_owned()), window, cx);
            assert_eq!(this.shown, 0);
            assert_eq!(this.tabs.len(), 4);
            let moved = this.tabs_of(0)[0];
            this.move_to_space(moved, second, window, cx);
            assert_eq!(this.shown, 0);
            assert_eq!(files(this, 0, cx).len(), 2);
            assert_eq!(files(this, 1, cx), ["a.md", "a.md"]);
            this.activate(Some(moved), window, cx);
            assert_eq!(this.shown, 1);
            assert_eq!(this.active(), Some(moved));
            let elsewhere = this.tabs_of(0)[0];
            this.drop_tab(elsewhere, window, cx);
            assert_eq!(this.shown, 1);
            assert_eq!(files(this, 0, cx).len(), 1);
            this.move_space(second, first, cx);
            assert_eq!(names(this), ["two", "one"]);
            assert_eq!(this.shown, 0);
            this.work_in(rig.at("one"), window, cx);
            assert_eq!(this.shown, 1);
            this.work_in(rig.at("three"), window, cx);
            assert_eq!(names(this), ["two", "three"]);
            this.add_to_space(first, rig.at("one"), cx);
            assert_eq!(this.hub.read(cx).here(), [rig.at("three"), rig.at("one")]);
            this.remove_folder(first, &rig.at("three"), cx);
            assert_eq!(this.hub.read(cx).state.folder, Some(rig.at("one")));
            assert_eq!(names(this), ["two", "one"]);
        });
        drop(workspace);
        shut(&mut window);
        rig.remove();
    }

    #[gpui_kit::test]
    fn the_switcher_draws_with_many_workspaces_in_a_narrow_window(cx: &mut TestAppContext) {
        let rig = Rig::new("spaces-draw", cx);
        let state = State {
            folder: Some(rig.at("one")),
            ..State::default()
        };
        let (workspace, mut window) = rig.open(state, cx);
        workspace.update_in(&mut window, |this, window, cx| {
            for at in 0..8 {
                if at > 0 {
                    let folder = rig.at(&format!("project-{at}"));
                    this.open(Open::Workspace(folder), window, cx);
                }
                for file in [r"one\a.md", r"one\b.md", r"one\c.md"] {
                    this.open(Open::Kept(Box::new(Open::File(rig.at(file)))), window, cx);
                }
            }
        });
        for width in [760., 1_600.] {
            window.simulate_resize(size(px(width), px(800.)));
            window.simulate_keystrokes("ctrl-\\");
            window.simulate_keystrokes("ctrl-alt-pagedown");
            window.simulate_keystrokes("ctrl-alt-n");
            workspace.read_with(&window, |this, _| assert!(this.palette.is_some()));
            window.simulate_keystrokes("escape");
        }
        drop(workspace);
        shut(&mut window);
        rig.remove();
    }
}
