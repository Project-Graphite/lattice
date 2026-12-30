use super::packing::Packed;
use super::saved::{self, SavedSpace, Spaces};
use super::{BOTTOM, Pane, View, Workspace, bring_forward, fresh, number_above};
use crate::docks::{Docks, RAIL};
use crate::groups::{Member, summary};
use crate::live::{Activity, LiveSession};
use crate::panes::Tree;
use crate::scopes::{self, Scope, holding, homes};
use crate::settings::{self, Accent, SavedTab, State};
use crate::theme::{self, ink};
use crate::ui::Open;
use crate::ui::parts::HubExt;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{Sizable, WindowExt, h_flex, v_flex};
use gpui_kit::*;
use std::mem::swap;
use std::path::{Path, PathBuf};

const OWN_KEPT: usize = 300;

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
    closed: Vec<Open>,
    bottom: Pane,
    docks: Docks,
}

impl Layout {
    pub(super) fn empty(pane: u64) -> Self {
        Self {
            panes: Tree::Pane(Pane::new(pane)),
            focused: pane,
            visited: Vec::new(),
            closed: Vec::new(),
            bottom: Pane::new(BOTTOM),
            docks: Docks::default(),
        }
    }
}

pub(super) struct Space {
    pub id: u64,
    pub name: Option<String>,
    colour: Option<Accent>,
    pub folders: Vec<PathBuf>,
    folder: Option<PathBuf>,
    layout: Layout,
    pub arranged: bool,
    pub group: Option<u64>,
    pub members: Vec<Member>,
    pub parent: Option<u64>,
    own: Vec<String>,
    pub everything: Option<bool>,
    pub passing: bool,
    last: u64,
}

impl Space {
    pub fn name(&self) -> String {
        saved::name(self.name.as_deref(), &self.folders)
    }
}

impl Workspace {
    pub(super) fn restore_spaces(
        &mut self,
        state: &State,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = self.hub.read(cx).spaces_file();
        let mut file = settings::load::<Spaces>(&path).unwrap_or_else(|error| {
            let kept = settings::set_aside(&path);
            self.hub.fail(
                match kept {
                    Ok(kept) => format!(
                        "Couldn't read workspaces. Original file at {}",
                        kept.display()
                    ),
                    Err(_) => format!("Couldn't read workspaces: {error}"),
                },
                cx,
            );
            Spaces::default()
        });
        self.hub.update(cx, |hub, _| hub.screens.start(&file));
        let windows = file.beside.iter().flat_map(|window| &window.open);
        let tabs = windows.chain(&file.open).flat_map(SavedSpace::tabs);
        let shown = state.panes.iter().flat_map(Tree::leaves);
        let shown = shown.chain([&state.bottom]).flat_map(|pane| &pane.tabs);
        let numbers = tabs.chain(shown).filter_map(SavedTab::number);
        number_above(numbers.max().unwrap_or_default());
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
        let mut shown = 0;
        for mut saved in file.open {
            if saved.id == current {
                shown = self.spaces.len();
                saved = SavedSpace {
                    folder: state.folder.clone(),
                    panes: state.panes.clone(),
                    focused_pane: state.focused_pane,
                    docks: Some(state.docks.clone().unwrap_or_default()),
                    bottom: state.bottom.clone(),
                    ..saved
                };
            }
            let space = self.build_space(saved.into(), window, cx);
            self.spaces.push(space);
        }
        self.adopt_layouts();
        let (handle, scopes) = (self.window, self.scopes(cx));
        self.hub
            .update(cx, |hub, cx| hub.keep_scopes(handle, scopes, cx));
        self.enter_space(shown, window, cx);
    }

    fn adopt_layouts(&mut self) {
        let leads = self
            .spaces
            .iter()
            .filter(|space| !space.arranged)
            .map(|space| (space.id, space.folders.clone()))
            .collect::<Vec<_>>();
        for space in &mut self.spaces {
            if space.arranged && space.parent.is_none() {
                space.parent = leads
                    .iter()
                    .find(|(_, folders)| {
                        space
                            .folders
                            .first()
                            .is_some_and(|main| folders.contains(main))
                    })
                    .map(|(id, _)| *id);
            }
        }
    }

    pub(super) fn build_space(
        &mut self,
        packed: Packed,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Space {
        let mut layout = Layout::empty(fresh());
        let saved = packed.space;
        self.trade(&mut layout);
        self.docks = saved.docks.unwrap_or_else(Docks::standard);
        self.restore(BOTTOM, packed.bottom, 0, window, cx);
        if let Some(panes) = packed.panes {
            self.load(panes, saved.focused_pane, window, cx);
        }
        if self.is_tall(cx) {
            let width = f32::from(window.viewport_size().width) - RAIL;
            self.panes.suit(true, width);
        }
        self.normalize();
        self.trade(&mut layout);
        Space {
            id: saved.id,
            name: saved.name,
            colour: saved.colour,
            folders: saved.folders,
            folder: saved.folder,
            layout,
            arranged: saved.arranged,
            group: saved.group,
            members: saved.members,
            parent: saved.parent,
            own: saved.own,
            everything: saved.everything,
            passing: false,
            last: saved.id,
        }
    }

    pub(super) fn trade(&mut self, layout: &mut Layout) {
        swap(&mut self.panes, &mut layout.panes);
        swap(&mut self.focused, &mut layout.focused);
        swap(&mut self.visited, &mut layout.visited);
        swap(&mut self.closed, &mut layout.closed);
        swap(&mut self.bottom, &mut layout.bottom);
        swap(&mut self.docks, &mut layout.docks);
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

    pub(super) fn panes_of(&self, at: usize) -> &Tree<Pane> {
        if at == self.shown {
            &self.panes
        } else {
            &self.spaces[at].layout.panes
        }
    }

    pub(super) fn bottom_of(&self, at: usize) -> &Pane {
        if at == self.shown {
            &self.bottom
        } else {
            &self.spaces[at].layout.bottom
        }
    }

    pub(super) fn tabs_of(&self, at: usize) -> Vec<u64> {
        self.panes_of(at)
            .leaves()
            .into_iter()
            .chain([self.bottom_of(at)])
            .flat_map(|pane| pane.tabs.iter().copied())
            .collect()
    }

    pub(super) fn space_of(&self, what: u64) -> Option<usize> {
        (0..self.spaces.len()).find(|&at| {
            let mut panes = self.panes_of(at).leaves().into_iter();
            panes.any(|pane| pane.holds(what)) || self.bottom_of(at).holds(what)
        })
    }

    pub(super) fn parked_session(&self, id: &str, cx: &App) -> Option<usize> {
        let held = self
            .tabs_where(|tab| tab.view.session_id(cx) == Some(id))
            .filter_map(|tab| self.space_of(tab))
            .collect::<Vec<_>>();
        held.first()
            .copied()
            .filter(|_| !held.contains(&self.shown))
    }

    pub(super) fn saved_space(&self, at: usize, cx: &App) -> SavedSpace {
        let space = &self.spaces[at];
        let panes = self.panes_of(at);
        let (folder, focused, visited, docks) = if at == self.shown {
            let folder = &self.desk.read(cx).folder;
            (folder, self.focused, &self.visited, &self.docks)
        } else {
            let layout = &space.layout;
            (
                &space.folder,
                layout.focused,
                &layout.visited,
                &layout.docks,
            )
        };
        let focused = match visited.last() {
            Some(&last) if focused == BOTTOM => last,
            _ => focused,
        };
        SavedSpace {
            id: space.id,
            name: space.name.clone(),
            colour: space.colour,
            folders: space.folders.clone(),
            folder: folder.clone(),
            focused_pane: panes
                .leaves()
                .into_iter()
                .position(|pane| pane.id == focused)
                .unwrap_or(0),
            panes: self.widened(
                panes.filter_map(&mut |pane| Some(self.saved_pane(pane, cx))),
                cx,
            ),
            docks: Some(docks.clone()),
            bottom: self.saved_pane(self.bottom_of(at), cx),
            arranged: space.arranged,
            group: space.group,
            members: space.members.clone(),
            parent: space.parent,
            own: space.own.clone(),
            everything: space.everything,
            layouts: Vec::new(),
        }
    }

    pub(super) fn widened<L>(&self, mut panes: Option<Tree<L>>, cx: &App) -> Option<Tree<L>> {
        if let Some(panes) = panes.as_mut().filter(|_| self.is_tall(cx)) {
            panes.suit(false, self.area.w);
        }
        panes
    }

    fn scopes(&self, cx: &App) -> Vec<Scope> {
        (0..self.spaces.len())
            .map(|at| {
                let space = &self.spaces[at];
                let held = self.tabs_of(at);
                Scope {
                    space: space.id,
                    parent: space.parent,
                    name: space.name(),
                    colour: space.colour,
                    folders: space.folders.clone(),
                    own: space.own.clone(),
                    open: self
                        .tabs
                        .iter()
                        .filter(|tab| !tab.preview && held.contains(&tab.id))
                        .filter_map(|tab| tab.view.session_id(cx).map(str::to_owned))
                        .collect(),
                    everything: space.everything,
                    closed: false,
                }
            })
            .collect()
    }

    pub(super) fn lead_of(&self, at: usize) -> usize {
        self.spaces[at]
            .parent
            .and_then(|parent| self.space_at(parent))
            .unwrap_or(at)
    }

    pub(super) fn leads(&self) -> Vec<usize> {
        (0..self.spaces.len())
            .filter(|&at| self.lead_of(at) == at)
            .collect()
    }

    pub(super) fn is_here(&self, at: usize) -> bool {
        let [root, here] = [at, self.shown].map(|at| {
            let space = &self.spaces[at];
            space.parent.unwrap_or(space.id)
        });
        root == here
    }

    fn root(&self, cx: &App) -> u64 {
        let space = &self.spaces[self.shown];
        let known = |id: &u64| {
            self.hub
                .read(cx)
                .scopes
                .iter()
                .any(|scope| scope.space == *id)
        };
        space.parent.filter(known).unwrap_or(space.id)
    }

    pub(super) fn family(&self) -> Vec<usize> {
        (0..self.spaces.len())
            .filter(|&at| self.is_here(at))
            .collect()
    }

    pub(super) fn last_shown(&self, lead: usize) -> usize {
        self.space_at(self.spaces[lead].last)
            .filter(|&last| self.lead_of(last) == lead)
            .unwrap_or(lead)
    }

    pub(super) fn disown(&mut self, id: &str) {
        for space in &mut self.spaces {
            space.own.retain(|known| known != id);
        }
    }

    pub(super) fn own(&mut self, at: usize, id: String) {
        self.disown(&id);
        let lead = self.lead_of(at);
        let own = &mut self.spaces[lead].own;
        own.push(id);
        if own.len() > OWN_KEPT {
            own.remove(0);
        }
    }

    pub(super) fn started_behind(
        &mut self,
        space: u64,
        session: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(at) = self.space_at(space) else {
            return;
        };
        self.own(at, session.clone());
        self.remember(cx);
        if at == self.shown {
            self.open(Open::Session(session), window, cx);
        }
    }

    fn claim_started(&mut self, cx: &App) {
        let hub = self.hub.read(cx);
        let started = self
            .tabs
            .iter()
            .filter_map(|tab| match &tab.view {
                View::Session(view) if view.read(cx).started_here() => {
                    let view = view.read(cx);
                    Some((tab.id, view.id.clone()?, view.cwd.clone()))
                }
                _ => None,
            })
            .filter_map(|(tab, id, cwd)| {
                let at = self.lead_of(self.space_of(tab)?);
                let known = homes(&hub.scopes, &id, cwd.as_deref());
                (!known.is_empty() && !known.contains(&self.spaces[at].id)).then_some((at, id))
            })
            .collect::<Vec<_>>();
        for (at, id) in started {
            self.own(at, id);
        }
    }

    pub(super) fn remember_spaces(&mut self, cx: &mut Context<Self>) -> SavedSpace {
        self.claim_started(cx);
        let open = (0..self.spaces.len())
            .filter(|&at| !self.spaces[at].passing)
            .map(|at| self.saved_space(at, cx))
            .collect::<Vec<_>>();
        let shown = match self.spaces[self.shown].passing {
            true => self.lead_of(self.shown),
            false => self.shown,
        };
        let shown = self.saved_space(shown, cx);
        let (window, scopes) = (self.window, self.scopes(cx));
        self.hub.update(cx, |hub, cx| {
            hub.keep_screen(window, shown.id, open, scopes, cx);
        });
        shown
    }

    fn park(&mut self, cx: &App) {
        self.spaces[self.shown].folder = self.desk.read(cx).folder.clone();
        self.trade_with(self.shown);
    }

    pub(super) fn enter_space(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.shown = at;
        self.trade_with(at);
        for pane in self.panes.leaves_mut() {
            pane.enters_from = 0.;
        }
        self.aim = None;
        self.held = None;
        let space = &self.spaces[at];
        let (id, roots) = (space.id, space.folders.clone());
        let sight = self.hub.read(cx).sight(self.root(cx));
        let folder = space
            .folder
            .clone()
            .filter(|folder| sight.holds(folder))
            .or_else(|| roots.first().cloned());
        let lead = self.lead_of(at);
        self.spaces[lead].last = id;
        self.desk
            .update(cx, |desk, cx| desk.enter(id, roots, folder, cx));
        self.mark_session(cx);
        for key in self.shown_panels(window, cx) {
            self.refresh_panel(&key, cx);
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
        let (leads, here) = (self.leads(), self.lead_of(self.shown));
        let at = leads.iter().position(|&lead| lead == here);
        let next = (at.unwrap_or_default() as isize + by).rem_euclid(leads.len() as isize);
        let next = leads[next as usize];
        if next != here {
            self.show_workspace(self.spaces[next].id, window, cx);
        }
    }

    pub(super) fn space_at(&self, id: u64) -> Option<usize> {
        self.spaces.iter().position(|space| space.id == id)
    }

    pub(super) fn free_id(&self, cx: &mut Context<Self>) -> u64 {
        self.hub.update(cx, |hub, _| hub.screens.next_space())
    }

    pub(super) fn add_spaces(
        &mut self,
        saved: impl IntoIterator<Item = SavedSpace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let first = self.spaces.len();
        for saved in saved {
            let space = self.build_space(saved.into(), window, cx);
            self.spaces.push(space);
        }
        self.show_space(first, window, cx);
        if std::mem::take(&mut self.apart) {
            self.move_out(self.spaces[self.shown].id, window, cx);
        }
    }

    pub(super) fn open_space(
        &mut self,
        folder: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(at) = self.space_for(&folder) {
            self.show_space(at, window, cx);
        } else if let Some(id) = self
            .hub
            .read(cx)
            .screens
            .recent
            .iter()
            .find(|space| !space.arranged && space.folders.first() == Some(&folder))
            .map(|space| space.id)
        {
            self.reopen_space(id, window, cx);
        } else {
            let mut docks = self.docks.clone();
            docks.bottom.open &= docks.bottom.shows.is_some();
            let saved = SavedSpace {
                id: self.free_id(cx),
                folders: vec![folder.clone()],
                folder: Some(folder),
                docks: Some(docks),
                ..SavedSpace::default()
            };
            self.add_spaces([saved], window, cx);
        }
    }

    pub(super) fn space_for(&self, folder: &PathBuf) -> Option<usize> {
        self.spaces
            .iter()
            .position(|space| !space.arranged && space.folders.contains(folder))
    }

    pub(super) fn reopen_space(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let saved = self.hub.update(cx, |hub, _| {
            let recent = &mut hub.screens.recent;
            let at = recent.iter().position(|space| space.id == id)?;
            let lead = recent.remove(at);
            let (layouts, kept) = std::mem::take(recent)
                .into_iter()
                .partition::<Vec<_>, _>(|space| lead.layouts.contains(&space.id));
            *recent = kept;
            Some(std::iter::once(lead).chain(layouts))
        });
        if let Some(saved) = saved {
            self.add_spaces(saved, window, cx);
        }
    }

    pub(super) fn close_space(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        if self.space_at(id).is_none() {
            return;
        }
        if !self.can_move_out(id) {
            self.say("Only one workspace".into(), false, cx);
            return;
        }
        let tabs = self.tabs_within(&self.with_layouts(id));
        let risky = tabs
            .iter()
            .filter_map(|&tab| self.at_risk(tab, cx))
            .collect::<Vec<_>>();
        let reason = match &risky[..] {
            [] => return self.drop_space(id, window, cx),
            [reason] => reason.to_owned(),
            _ => format!(
                "Tabs with running tasks or unsaved changes: {}. Closing stops what runs.",
                risky.len()
            ),
        };
        self.ask_to_close(
            &tabs,
            ("Close workspace?", "Close it"),
            reason,
            move |this, window, cx| this.drop_space(id, window, cx),
            window,
            cx,
        );
    }

    pub(super) fn drop_space(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.space_at(id) else {
            return;
        };
        let ids = self.with_layouts(id);
        let within = self.tabs_within(&ids);
        let tabs = self.tabs.iter().filter(|tab| within.contains(&tab.id));
        let files = tabs.filter_map(|tab| match &tab.view {
            View::File(view) => Some(view.clone()),
            _ => None,
        });
        let mut files = files.collect::<Vec<_>>();
        files.sort_by_key(|file| file.read(cx).loses_text(cx));
        if !files
            .iter()
            .all(|file| file.update(cx, |file, cx| file.close(cx)))
        {
            return;
        }
        if ids.contains(&self.spaces[self.shown].id) {
            let (leads, lead) = (self.leads(), self.lead_of(at));
            let next = Some(lead).filter(|&lead| lead != at).or_else(|| {
                let before = leads.iter().rev().find(|&&lead| lead < at);
                before.or(leads.iter().find(|&&lead| lead > at)).copied()
            });
            if let Some(next) = next {
                self.show_workspace(self.spaces[next].id, window, cx);
            }
        }
        self.keep_recent(id, cx);
        for id in ids {
            self.take_down(id, window, cx);
        }
        self.remember(cx);
        cx.notify();
    }

    fn take_down(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.space_at(id) else {
            return;
        };
        let gone = self.tabs_of(at);
        for tab in &self.tabs {
            if gone.contains(&tab.id) {
                tab.view.show(false, window, cx);
            }
        }
        self.tabs.retain(|tab| !gone.contains(&tab.id));
        self.spaces.remove(at);
        if at < self.shown {
            self.shown -= 1;
        }
    }

    pub(super) fn keep_recent(&self, id: u64, cx: &mut Context<Self>) {
        let (mut leads, layouts) = self
            .with_layouts(id)
            .into_iter()
            .filter_map(|id| self.space_at(id))
            .filter(|&at| !self.spaces[at].passing)
            .filter(|&at| !self.spaces[at].arranged || !self.tabs_of(at).is_empty())
            .map(|at| self.saved_space(at, cx))
            .partition::<Vec<_>, _>(|space| space.id == id);
        let Some(mut lead) = leads.pop() else {
            return;
        };
        lead.layouts = layouts.iter().map(|layout| layout.id).collect();
        self.hub.update(cx, |hub, _| {
            hub.screens.keep_closed(lead, layouts, 10);
        });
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
        what: u64,
        id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(to), Some(from)) = (self.space_at(id), self.holder(what)) else {
            return;
        };
        if to == self.shown {
            return;
        }
        let Some((_, lifted)) = self.detach(what) else {
            return;
        };
        self.tidy(from);
        for &tab in &lifted.tabs {
            self.entry_mut(tab).preview = false;
            if let Some(session) = self.session_in(tab, cx) {
                self.own(to, session);
            }
            self.entry(tab).view.clone().show(false, window, cx);
        }
        self.within(to, |this| {
            let pane = this.vacancy().unwrap_or(this.focused);
            this.pane_mut(pane).put(lifted, None);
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
            open.extend(tab.face.session.clone());
            if held.contains(&tab.id) {
                states.extend(tab.face.activity);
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
                .map(LiveSession::shown),
        );
        summary(&states)
    }

    pub(super) fn route(&mut self, open: &Open, window: &mut Window, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        let homes = match open {
            Open::Kept(open) => return self.route(open, window, cx),
            Open::Session(id)
            | Open::Resume(id)
            | Open::Act(id, _)
            | Open::Aside(id)
            | Open::Message { session: id, .. } => {
                let homes = homes(&hub.scopes, id, hub.cwd_of(id));
                if let Some(at) = self.parked_session(id, cx) {
                    if self.is_here(at) || !self.is_home(&homes, cx) {
                        return self.show_space(at, window, cx);
                    }
                    let tab = self
                        .tabs_of(at)
                        .into_iter()
                        .find(|&tab| self.session_in(tab, cx).as_ref() == Some(id));
                    if let Some(tab) = tab {
                        let pane = self.vacancy().unwrap_or_else(|| self.editor_pane());
                        self.bring(tab, pane);
                    }
                    return;
                }
                if self.holds(id, cx) {
                    return;
                }
                homes
            }
            Open::NewSession { cwd, .. } | Open::Ask { cwd, .. } => holding(&hub.scopes, cwd),
            Open::Handed(handed) => holding(&hub.scopes, &handed.path),
            Open::Member(Member::Session { id, .. }) => {
                if let Some(at) = self.parked_session(id, cx) {
                    self.show_space(at, window, cx);
                }
                return;
            }
            _ => return,
        };
        self.go_home(&homes, window, cx);
    }

    pub(super) fn is_home(&self, homes: &[u64], cx: &App) -> bool {
        homes.contains(&self.root(cx))
    }

    fn go_home(&mut self, homes: &[u64], window: &mut Window, cx: &mut Context<Self>) {
        let home = homes
            .iter()
            .find(|&&home| self.space_at(home).is_some())
            .or(homes.first());
        if let Some(&home) = home
            && !self.is_home(homes, cx)
        {
            self.show_workspace(home, window, cx);
        }
    }

    pub(super) fn space_holding(&self, cwd: &Path) -> Option<usize> {
        let folders = self
            .spaces
            .iter()
            .map(|space| match space.arranged {
                true => &[],
                false => space.folders.as_slice(),
            })
            .collect::<Vec<_>>();
        saved::home_of(&folders, self.shown, cwd)
    }

    fn show_folders(&mut self, folder: Option<PathBuf>, cx: &mut Context<Self>) {
        let space = &self.spaces[self.shown];
        let (id, roots) = (space.id, space.folders.clone());
        self.desk
            .update(cx, |desk, cx| desk.enter(id, roots, folder, cx));
        self.remember(cx);
        cx.notify();
    }

    pub(super) fn look_in(
        &mut self,
        folder: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, PathBuf, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let homes = holding(&self.hub.read(cx).scopes, &folder);
        if let Some(screen) = self.window_of(&homes, cx) {
            screen.update(cx, move |other, window, cx| {
                bring_forward(window, cx);
                other.look_in(folder, window, cx, then);
            });
            return;
        }
        self.go_home(&homes, window, cx);
        then(self, folder, window, cx);
    }

    pub(super) fn work_in(&mut self, folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.look_in(folder, window, cx, |this, folder, _, cx| {
            let folders = &mut this.spaces[this.shown].folders;
            if folders.len() <= 1 && !folders.iter().any(|known| folder.starts_with(known)) {
                *folders = vec![folder.clone()];
            }
            this.show_folders(Some(folder.clone()), cx);
            this.desk
                .update(cx, |desk, cx| desk.pick_folder(folder, cx));
        });
    }

    pub(super) fn pick_folder(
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
            let current = self.desk.read(cx).folder.clone();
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
            let mut current = self.desk.read(cx).folder.clone();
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
        let grouped = self.spaces[at].group.is_some();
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
                        .child(div().text_color(ink(cx).muted).child(if grouped {
                            "The group will also be renamed."
                        } else {
                            "Leave it empty to use the folder's name."
                        })),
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

    pub(super) fn colour_space(&mut self, id: u64, colour: Option<Accent>, cx: &mut Context<Self>) {
        if let Some(at) = self.space_at(id) {
            self.spaces[at].colour = colour;
            self.remember(cx);
            cx.notify();
        }
    }

    pub(super) fn colour_of(&self, space: u64, cx: &App) -> Option<Hsla> {
        theme::marked(scopes::colour(&self.hub.read(cx).scopes, space)?, cx)
    }

    fn name_space(&mut self, id: u64, name: String, cx: &mut Context<Self>) {
        let Some(at) = self.space_at(id) else {
            return;
        };
        if let Some(group) = self.spaces[at].group {
            self.hub.update(cx, |hub, cx| {
                hub.change_groups(|groups| groups.rename(group, &name), cx);
            });
            return;
        }
        let space = &mut self.spaces[at];
        let standard = saved::name(None, &space.folders);
        space.name = Some(name).filter(|name| !name.is_empty() && *name != standard);
        self.remember(cx);
        cx.notify();
    }

    pub(super) fn choose_workspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pick_folder("Open", window, cx, |this, folder, window, cx| {
            this.keep_folder(folder.clone(), cx);
            this.open(Open::Workspace(folder), window, cx);
        });
    }

    pub(super) fn keep_folder(&self, folder: PathBuf, cx: &mut Context<Self>) {
        self.hub.change_settings(
            |settings| {
                if !settings.folders.contains(&folder) {
                    settings.folders.push(folder);
                }
            },
            cx,
        );
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::agents::{Agent, Origin, SessionRecord};
    use crate::docks::{Area, Dock};
    use crate::panes::Rect;
    use crate::settings::{SavedPane, SavedTab, Settings};
    use crate::terminal::tests::waiting;
    use crate::theme;
    use crate::ui::web_state::Shared;
    use crate::ui::workspace::layouts::Shape;
    use crate::ui::{Hub, Paths};
    use gpui_kit::component::Root;
    use gpui_kit::{TestAppContext, VisualTestContext};
    use std::prelude::v1::test;
    use std::time::{Duration, Instant};

    pub fn pane(tabs: Vec<SavedTab>, active: usize) -> Option<Tree<SavedPane>> {
        Some(Tree::Pane(SavedPane {
            tabs,
            active,
            ..SavedPane::default()
        }))
    }

    pub struct Rig {
        folder: PathBuf,
        pub paths: Paths,
    }

    impl Rig {
        pub fn new(name: &str, cx: &mut TestAppContext) -> Self {
            cx.executor().allow_parking();
            let folder =
                std::env::temp_dir().join(format!("lattice-{name}-{}", std::process::id()));
            std::fs::remove_dir_all(&folder).ok();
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

        pub fn at(&self, path: &str) -> PathBuf {
            self.folder.join(path)
        }

        pub fn file(&self, path: &str) -> SavedTab {
            SavedTab::File {
                path: self.at(path),
            }
        }

        pub fn open(
            &self,
            state: State,
            cx: &mut TestAppContext,
        ) -> (Entity<Workspace>, VisualTestContext) {
            self.open_after(|_| (), state, cx)
        }

        pub fn open_after(
            &self,
            prepare: impl FnOnce(&mut Hub),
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
                            ..Settings::saved_by_hand()
                        },
                        state,
                        false,
                        false,
                        cx,
                    )
                });
                hub.update(cx, |hub, _| prepare(hub));
                let view = cx.new(|cx| Workspace::new(hub, window, cx));
                workspace = Some(view.clone());
                Root::new(view, window, cx)
            });
            window.simulate_resize(size(px(1_600.), px(900.)));
            window.run_until_parked();
            (workspace.unwrap(), window.clone())
        }

        pub fn remove(self) {
            let started = Instant::now();
            while let Err(error) = std::fs::remove_dir_all(&self.folder) {
                assert!(started.elapsed() < Duration::from_secs(10), "{error}");
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }

    pub fn shut(window: &mut VisualTestContext) {
        window.update(|window, cx| {
            window.remove_window();
            if cx.has_global::<Shared>() {
                cx.remove_global::<Shared>();
            }
        });
        window.run_until_parked();
        window.cx.update(|cx| {
            let open = cx.windows();
            if !open.iter().any(|window| shows_a_workspace(window, cx)) {
                for left in open {
                    left.update(cx, |_, window, _| window.remove_window())
                        .unwrap();
                }
            }
        });
        window.run_until_parked();
    }

    fn shows_a_workspace(window: &AnyWindowHandle, cx: &mut App) -> bool {
        window
            .update(cx, |root, _, cx| {
                let root = root.downcast::<Root>().unwrap();
                root.read(cx).view().clone().downcast::<Workspace>().is_ok()
            })
            .unwrap()
    }

    pub fn names(this: &Workspace) -> Vec<String> {
        this.spaces.iter().map(Space::name).collect()
    }

    pub fn files(this: &Workspace, at: usize, cx: &App) -> Vec<String> {
        this.tabs_of(at)
            .into_iter()
            .map(|id| this.entry(id).view.title(cx))
            .collect()
    }

    pub fn run(
        workspace: &Entity<Workspace>,
        folder: &Path,
        window: &mut VisualTestContext,
    ) -> (u64, Entity<crate::ui::session::SessionTab>) {
        let launch = waiting(folder);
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
            panes: pane(vec![rig.file("one/a.md"), rig.file("one/b.md")], 2),
            folder: Some(rig.at("one")),
            ..State::default()
        };
        let (workspace, mut window) = rig.open(old, cx);
        workspace.update_in(&mut window, |this, window, cx| {
            assert_eq!(names(this), ["one"]);
            assert_eq!(files(this, 0, cx), ["a.md", "b.md"]);
            this.open(Open::Workspace(rig.at("two")), window, cx);
            this.open(Open::File(rig.at("two/c.md")), window, cx);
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
            panes: pane(vec![rig.file("two/a.md")], 1),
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
    fn the_session_that_was_open_is_marked_in_the_list_after_a_restart(cx: &mut TestAppContext) {
        let rig = Rig::new("spaces-marked", cx);
        let session = SavedTab::Session {
            id: "kept".to_owned(),
        };
        let state = State {
            folder: Some(rig.at("one")),
            panes: pane(vec![session, rig.file("one/a.md")], 1),
            ..State::default()
        };
        let (workspace, mut window) = rig.open(state, cx);
        let marked = |window: &mut VisualTestContext| {
            workspace.read_with(window, |this, cx| {
                let title = this.entry(this.active().unwrap()).view.title(cx);
                (title, this.sessions.read(cx).selected.clone())
            })
        };
        let opened = marked(&mut window);
        assert_eq!(opened.1.as_deref(), Some("kept"), "{}", opened.0);
        drop(workspace);
        shut(&mut window);
        rig.remove();
    }

    #[gpui_kit::test]
    fn a_workspace_keeps_its_colour_and_gives_it_to_its_layouts(cx: &mut TestAppContext) {
        let rig = Rig::new("spaces-colour", cx);
        let state = State {
            folder: Some(rig.at("one")),
            ..State::default()
        };
        let (workspace, mut window) = rig.open(state, cx);
        let saved = workspace.update_in(&mut window, |this, window, cx| {
            let first = this.spaces[0].id;
            this.colour_space(first, Some(Accent::Iris), cx);
            let iris = theme::marked(Accent::Iris, cx);
            assert!(iris.is_some());
            this.new_layout(Shape::Columns, window, cx);
            let layout = this.spaces[this.shown].id;
            assert_ne!(layout, first);
            assert_eq!(this.colour_of(layout, cx), iris);
            this.open(Open::Workspace(rig.at("two")), window, cx);
            assert_eq!(this.colour_of(this.spaces[this.shown].id, cx), None);
            this.remember(cx);
            this.hub.read(cx).state.clone()
        });
        drop(workspace);
        shut(&mut window);
        let (workspace, mut window) = rig.open(saved, cx);
        workspace.update_in(&mut window, |this, window, cx| {
            let first = this.spaces[0].id;
            assert_eq!(this.colour_of(first, cx), theme::marked(Accent::Iris, cx));
            this.close_space(first, window, cx);
            let closed = scopes::colour(&this.hub.read(cx).scopes, first);
            assert_eq!(closed, Some(Accent::Iris));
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
            assert!(this.hub.read(cx).screens.recent.is_empty());
        });
        drop((workspace, view));
        shut(&mut window);
        rig.remove();
    }

    #[gpui_kit::test]
    fn a_saved_tab_of_a_removed_feature_is_left_out_and_the_others_come_back(
        cx: &mut TestAppContext,
    ) {
        let rig = Rig::new("spaces-removed", cx);
        let state = State {
            panes: pane(
                vec![
                    serde_json::from_str(r#"{"kind": "suite"}"#).unwrap(),
                    rig.file("one/a.md"),
                    rig.file("one/b.md"),
                ],
                2,
            ),
            docks: Some(Docks {
                left: Dock {
                    open: true,
                    shows: Some("services".to_owned()),
                    size: None,
                },
                ..Docks::default()
            }),
            folder: Some(rig.at("one")),
            ..State::default()
        };
        let (workspace, mut window) = rig.open(state, cx);
        workspace.update_in(&mut window, |this, window, cx| {
            assert_eq!(files(this, 0, cx), ["a.md", "b.md"]);
            assert_eq!(this.active(), Some(this.tabs_of(0)[0]));
            assert_eq!(this.shown_in(Area::Left, window, cx), None);
        });
        drop(workspace);
        shut(&mut window);
        rig.remove();
    }

    #[gpui_kit::test]
    fn tabs_move_between_workspaces_and_a_session_is_found_where_it_is(cx: &mut TestAppContext) {
        let rig = Rig::new("spaces-move", cx);
        let state = State {
            panes: pane(
                vec![
                    rig.file("one/a.md"),
                    rig.file("one/b.md"),
                    SavedTab::Session {
                        id: "made-up".to_owned(),
                    },
                ],
                1,
            ),
            folder: Some(rig.at("one")),
            ..State::default()
        };
        let (workspace, mut window) = rig.open(state, cx);
        workspace.update_in(&mut window, |this, window, cx| {
            this.open(Open::Workspace(rig.at("two")), window, cx);
            let (first, second) = (this.spaces[0].id, this.spaces[1].id);
            this.open(Open::File(rig.at("one/a.md")), window, cx);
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
            assert_eq!(this.desk.read(cx).here(), [rig.at("three"), rig.at("one")]);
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
                for file in ["one/a.md", "one/b.md", "one/c.md"] {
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

    fn sessions(ids: &[&str]) -> Vec<Member> {
        ids.iter()
            .map(|&id| Member::Session {
                id: id.to_owned(),
                name: id.to_owned(),
                agent: None,
            })
            .collect()
    }

    fn swap_to(keys: &str, workspace: &Entity<Workspace>, window: &mut VisualTestContext) {
        workspace.update(window, |this, cx| {
            this.hub.update(cx, |hub, _| {
                hub.index.sessions = ["one", "two", "three", "four", "five", "six"]
                    .map(|id| SessionRecord {
                        id: id.to_owned(),
                        agent: Agent::Codex,
                        title: id.to_owned(),
                        cwd: None,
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
        });
        window.simulate_keystrokes(keys);
    }

    fn held(this: &Workspace, at: usize, cx: &App) -> Vec<Vec<String>> {
        this.panes_of(at)
            .leaves()
            .into_iter()
            .map(|pane| {
                pane.tabs
                    .iter()
                    .filter_map(|&id| match &this.entry(id).view {
                        View::Session(view) => view.read(cx).id.clone(),
                        view => Some(view.title(cx)),
                    })
                    .collect()
            })
            .collect()
    }

    #[gpui_kit::test]
    fn each_group_swaps_to_its_own_panes_and_takes_what_runs_along(cx: &mut TestAppContext) {
        let rig = Rig::new("spaces-groups", cx);
        let mut state = State {
            panes: pane(
                vec![
                    SavedTab::Session {
                        id: "one".to_owned(),
                    },
                    rig.file("one/a.md"),
                ],
                1,
            ),
            folder: Some(rig.at("one")),
            ..State::default()
        };
        let first = state
            .groups
            .create("Group 1", sessions(&["one", "two", "three", "four"]));
        let second = state.groups.create("Group 2", sessions(&["five", "six"]));
        let (workspace, mut window) = rig.open(state, cx);
        swap_to("ctrl-shift-1", &workspace, &mut window);
        workspace.read_with(&window, |this, cx| {
            assert_eq!(names(this), ["one", "Group 1"]);
            assert_eq!(held(this, 0, cx), [["a.md"]]);
            assert_eq!(held(this, 1, cx), [["one"], ["two"], ["three"], ["four"]]);
            assert_eq!(this.active(), Some(this.tabs_of(1)[0]));
            assert_eq!(this.desk.read(cx).group, Some(first));
        });
        swap_to("ctrl-shift-2", &workspace, &mut window);
        workspace.update_in(&mut window, |this, window, cx| {
            assert_eq!(names(this), ["one", "Group 1", "Group 2"]);
            assert_eq!(held(this, 2, cx), [["five"], ["six"]]);
            let closed = this.tabs_of(2)[0];
            this.drop_tab(closed, window, cx);
            this.hub.update(cx, |hub, cx| {
                hub.change_groups(
                    |groups| {
                        groups.rename(first, "Release");
                        groups.add(second, sessions(&["two"]).remove(0), None);
                    },
                    cx,
                );
            });
        });
        swap_to("ctrl-shift-1", &workspace, &mut window);
        swap_to("ctrl-shift-2", &workspace, &mut window);
        workspace.update_in(&mut window, |this, window, cx| {
            assert_eq!(names(this), ["one", "Release", "Group 2"]);
            assert_eq!(held(this, 1, cx), [["one"], ["three"], ["four"]]);
            assert_eq!(held(this, 2, cx), [["six", "two"]]);
            let id = this.spaces[1].id;
            this.drop_space(id, window, cx);
            assert_eq!(names(this), ["one", "Group 2"]);
        });
        swap_to("ctrl-shift-1", &workspace, &mut window);
        let saved = workspace.update_in(&mut window, |this, _, cx| {
            assert_eq!(names(this), ["one", "Group 2", "Release"]);
            assert_eq!(held(this, 2, cx), [["one"], ["three"], ["four"]]);
            let id = this.spaces[2].id;
            this.name_space(id, "Launch".to_owned(), cx);
            assert_eq!(
                this.hub.read(cx).state.groups.get(first).unwrap().name,
                "Launch"
            );
            this.remember(cx);
            this.hub.read(cx).state.clone()
        });
        drop(workspace);
        shut(&mut window);
        let (workspace, mut window) = rig.open(saved, cx);
        swap_to("ctrl-shift-2", &workspace, &mut window);
        let hub = workspace.read_with(&window, |this, cx| {
            assert_eq!(names(this), ["one", "Group 2", "Launch"]);
            assert_eq!(held(this, 1, cx), [["six", "two"]]);
            this.hub.clone()
        });
        hub.update(&mut window, |hub, cx| hub.delete_group(second, cx));
        window.run_until_parked();
        workspace.read_with(&window, |this, _| {
            assert_eq!(names(this), ["one", "Group 2", "Launch"]);
            assert_eq!(this.spaces[1].group, None);
        });
        drop((workspace, hub));
        shut(&mut window);
        rig.remove();
    }

    #[gpui_kit::test]
    fn a_new_layout_fills_its_empty_panes_and_stays_after_a_restart(cx: &mut TestAppContext) {
        let rig = Rig::new("spaces-shape", cx);
        let state = State {
            panes: pane(vec![rig.file("one/a.md")], 1),
            folder: Some(rig.at("one")),
            ..State::default()
        };
        let (workspace, mut window) = rig.open(state, cx);
        workspace.update_in(&mut window, |this, window, cx| {
            this.open(Open::Workspace(rig.at("two")), window, cx);
            this.show_space(0, window, cx);
        });
        window.simulate_keystrokes("ctrl-alt-l");
        workspace.read_with(&window, |this, _| assert!(this.palette.is_some()));
        window.simulate_keystrokes("down up right right right right right right right enter");
        workspace.update_in(&mut window, |this, window, cx| {
            assert!(this.palette.is_none());
            assert_eq!(names(this), ["one", "two", "one 2"]);
            assert_eq!(this.order().len(), 4);
            assert_eq!(this.hub.read(cx).state.folder, Some(rig.at("one")));
            this.open(Open::File(rig.at("one/b.md")), window, cx);
            this.open(Open::File(rig.at("two/c.md")), window, cx);
            this.open(Open::Session("made-up".to_owned()), window, cx);
            assert_eq!(this.shown, 2);
        });
        window.simulate_keystrokes("ctrl-alt-right");
        let saved = workspace.update_in(&mut window, |this, window, cx| {
            let filled = held(this, 2, cx);
            assert_eq!(
                filled,
                [vec!["b.md"], vec!["c.md"], vec!["made-up"], vec![]]
            );
            assert!(this.is_vacant(this.focused));
            this.remember(cx);
            window.refresh();
            this.hub.read(cx).state.clone()
        });
        window.run_until_parked();
        drop(workspace);
        shut(&mut window);
        let (workspace, mut window) = rig.open(saved, cx);
        workspace.read_with(&window, |this, cx| {
            assert_eq!(this.order().len(), 4);
            assert_eq!(held(this, 2, cx)[1], ["c.md"]);
        });
        window.simulate_keystrokes("ctrl-alt-up ctrl-alt-down ctrl-w");
        workspace.update_in(&mut window, |this, window, cx| {
            assert_eq!(this.order().len(), 3);
            this.open(Open::Workspace(rig.at("one")), window, cx);
            assert_eq!(this.shown, 0);
        });
        drop(workspace);
        shut(&mut window);
        rig.remove();
    }

    #[gpui_kit::test]
    fn an_arrangement_is_saved_as_it_is_wide_and_turns_with_its_window(cx: &mut TestAppContext) {
        let rig = Rig::new("spaces-tall", cx);
        let leaf = |file: &str| pane(vec![rig.file(file)], 1).unwrap();
        let state = State {
            folder: Some(rig.at("one")),
            panes: Some(Tree::Split {
                across: true,
                parts: vec![(0.6, leaf("one/a.md")), (0.4, leaf("one/b.md"))],
                turned: None,
            }),
            ..State::default()
        };
        let (workspace, mut window) = rig.open(state.clone(), cx);
        let directions = |window: &mut VisualTestContext| {
            workspace.read_with(window, |this, _| {
                let rects = this.panes.rects(Rect {
                    w: 1_000.,
                    h: 1_000.,
                    ..Rect::default()
                });
                rects
                    .into_iter()
                    .map(|(_, rect)| (rect.x.round(), rect.y.round()))
                    .collect::<Vec<_>>()
            })
        };
        let wide = directions(&mut window);
        assert_eq!(wide, [(0., 0.), (602., 0.)]);
        window.simulate_resize(size(px(1_080.), px(1_870.)));
        window.run_until_parked();
        assert_eq!(directions(&mut window), [(0., 0.), (0., 602.)]);
        window.simulate_keystrokes("ctrl-\\");
        window.run_until_parked();
        assert_eq!(directions(&mut window).len(), 3);
        assert!(directions(&mut window).iter().all(|at| at.0 == 0.));
        let saved = workspace.update(&mut window, |this, cx| {
            this.remember(cx);
            this.hub.read(cx).state.clone()
        });
        let kept = serde_json::to_value(&saved.panes).unwrap();
        assert_eq!(kept["split"]["across"], true, "{kept}");
        window.simulate_resize(size(px(1_600.), px(900.)));
        window.run_until_parked();
        let widened = directions(&mut window);
        assert!(widened.iter().all(|at| at.1 == 0.), "{widened:?}");
        drop(workspace);
        shut(&mut window);

        let (workspace, mut window) = rig.open(saved, cx);
        let count = |window: &mut VisualTestContext| {
            workspace.read_with(window, |this, _| {
                let Tree::Split { across, parts, .. } = &this.panes else {
                    panic!("the panes came back");
                };
                (*across, parts.len())
            })
        };
        assert_eq!(count(&mut window), (true, widened.len()));
        window.simulate_resize(size(px(1_080.), px(1_870.)));
        window.run_until_parked();
        assert_eq!(count(&mut window), (false, widened.len()));
        drop(workspace);
        shut(&mut window);
        rig.remove();
    }
}
