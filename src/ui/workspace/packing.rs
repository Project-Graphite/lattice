use super::layout::Aim;
use super::layouts::free_name;
use super::saved::{self, SavedSpace};
use super::spaces::Layout;
use super::{Load, Pane, View, Workspace, bring_forward, fresh};
use crate::docks::Area;
use crate::files;
use crate::panes::Tree;
use crate::scopes::{homes, lead};
use crate::settings::{SavedPane, SavedTab, TabGroup, WindowPlace};
use crate::ui::changes::What;
use crate::ui::parts::plural;
use crate::ui::restarting::looks_again;
use crate::ui::session::SessionTab;
use crate::ui::viewer::FileTab;
use crate::ui::windows::{self, Contents, Screen, next_to};
use crate::ui::{Open, web};
use beacon_core::idle_for;
use gpui_kit::component::{Root, WindowExt};
use gpui_kit::*;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

pub enum Parcel {
    Saved(SavedTab),
    Open(Open),
    File { path: PathBuf, drafted: bool },
    Session(u64, Entity<SessionTab>),
}

#[derive(Default)]
pub struct PackedPane {
    pub tabs: Vec<Parcel>,
    pub active: usize,
    pub preview: Vec<usize>,
    pub pinned: Vec<usize>,
    pub groups: Vec<TabGroup<usize>>,
}

pub struct Packed {
    pub space: SavedSpace,
    pub panes: Option<Tree<PackedPane>>,
    pub bottom: PackedPane,
}

impl From<SavedPane> for PackedPane {
    fn from(saved: SavedPane) -> Self {
        Self {
            tabs: saved.tabs.into_iter().map(Parcel::Saved).collect(),
            active: saved.active,
            preview: saved.preview,
            pinned: saved.pinned,
            groups: saved.groups,
        }
    }
}

impl From<SavedSpace> for Packed {
    fn from(space: SavedSpace) -> Self {
        Self {
            panes: space
                .panes
                .as_ref()
                .and_then(|panes| panes.filter_map(&mut |pane| Some(pane.clone().into()))),
            bottom: space.bottom.clone().into(),
            space,
        }
    }
}

pub struct ForYou {
    pub has_unsaved: bool,
    pub has_unsaved_files: bool,
    pub has_dialog: bool,
    pub downloads: usize,
    pub is_in_a_page: bool,
    pub watched: Vec<Subscription>,
}

#[derive(Default)]
pub(super) struct Risks {
    pub busy: usize,
    pub downloading: bool,
    pub note: bool,
    pub unsent: bool,
    pub unkept: usize,
    pub twice: BTreeSet<String>,
}

impl View {
    fn parcel(&self, tab: u64, cx: &App) -> Option<Parcel> {
        Some(match self {
            Self::Session(view) => Parcel::Session(tab, view.clone()),
            Self::File(view) => {
                let view = view.read(cx);
                Parcel::File {
                    path: view.path.clone(),
                    drafted: !view.is_saved(),
                }
            }
            Self::Web(view) if view.read(cx).driven.is_some() => return None,
            Self::Web(view) if view.read(cx).private => Parcel::Open(Open::Tab {
                url: view.read(cx).url.clone(),
                private: true,
            }),
            Self::Web(view) if view.read(cx).url == web::START => {
                Parcel::Open(Open::Web(web::START.to_owned()))
            }
            Self::Changes(view) => {
                let view = view.read(cx);
                let root = view.root.clone();
                Parcel::Open(match view.what.clone() {
                    What::File { file, staged } => Open::Diff { root, file, staged },
                    What::Commit { hash, subject } => Open::Commit {
                        root,
                        hash,
                        subject,
                    },
                    What::Compare { left, right } => Open::Compare { left, right },
                    What::Session(id) => Open::Review {
                        root,
                        id,
                        answer: None,
                    },
                    What::Proposal(_) => return None,
                    What::Stash { hash, message } => Open::Stash {
                        root,
                        hash,
                        message,
                    },
                })
            }
            Self::History(view) => {
                let view = view.read(cx);
                Parcel::Open(Open::History {
                    path: view.path.clone(),
                    lines: view.lines,
                })
            }
            Self::Preferences(_) => Parcel::Open(Open::Preferences),
            Self::Customise(_) => Parcel::Open(Open::Customise),
            view => Parcel::Saved(view.saved(cx)?),
        })
    }

    pub(super) fn reopens(&self, tab: u64, cx: &App) -> Option<Open> {
        match self {
            Self::Session(_) => match self.saved(cx)? {
                SavedTab::Shell { cwd, .. } => Some(Open::Shell(cwd)),
                SavedTab::Script { .. } | SavedTab::Agent { .. } => None,
                saved => Some(saved.into()),
            },
            Self::File(view) => Some(view.read(cx).place(cx)),
            Self::Web(view) if view.read(cx).private => None,
            view => Some(match view.parcel(tab, cx)? {
                Parcel::Open(open) => open,
                Parcel::Saved(saved) => saved.into(),
                Parcel::File { .. } | Parcel::Session(..) => unreachable!(),
            }),
        }
    }
}

impl Workspace {
    fn packed_pane(&self, pane: &Pane, cx: &App) -> PackedPane {
        let mut packed = PackedPane::default();
        let mut kept = Vec::new();
        for &id in &pane.tabs {
            let tab = self.entry(id);
            if let Some(parcel) = tab.view.parcel(id, cx) {
                kept.push(id);
                packed.tabs.push(parcel);
                if pane.active == Some(id) {
                    packed.active = packed.tabs.len();
                }
                if tab.preview {
                    packed.preview.push(packed.tabs.len() - 1);
                }
                if tab.pinned {
                    packed.pinned.push(packed.tabs.len() - 1);
                }
            }
        }
        packed.groups = pane.groups_among(&kept);
        packed
    }

    fn pack(&self, at: usize, cx: &App) -> Packed {
        Packed {
            space: self.saved_space(at, cx),
            panes: self.widened(
                self.panes_of(at)
                    .filter_map(&mut |pane| Some(self.packed_pane(pane, cx))),
                cx,
            ),
            bottom: self.packed_pane(self.bottom_of(at), cx),
        }
    }

    pub(super) fn with_layouts(&self, id: u64) -> Vec<u64> {
        self.spaces
            .iter()
            .filter(|space| space.id == id || space.parent == Some(id))
            .map(|space| space.id)
            .collect()
    }

    pub(super) fn tabs_within(&self, ids: &[u64]) -> Vec<u64> {
        ids.iter()
            .filter_map(|&id| self.space_at(id))
            .flat_map(|at| self.tabs_of(at))
            .collect()
    }

    fn hands_over(&mut self, tabs: &[u64], cx: &mut Context<Self>) -> bool {
        let mut files = self
            .tabs
            .iter()
            .filter(|tab| tabs.contains(&tab.id))
            .filter_map(|tab| match &tab.view {
                View::File(view) => Some(view.clone()),
                _ => None,
            })
            .collect::<Vec<_>>();
        let refusal = files.iter().find_map(|view| {
            let file = view.read(cx);
            let clashes = |this: &Self| {
                this.tabs.iter().any(|tab| {
                    matches!(&tab.view, View::File(twin) if file.clashes_with(twin.read(cx), cx))
                })
            };
            let reason = if clashes(self) || self.window_where(clashes, cx).is_some() {
                "is open twice with different unsaved changes, so save one first"
            } else if !file.comes_back(cx) {
                "can no longer be opened for editing, so save or undo your changes first"
            } else {
                return None;
            };
            Some(format!("{} {reason}", files::name(&file.path)))
        });
        if let Some(refusal) = refusal {
            self.say(refusal.into(), true, cx);
            return false;
        }
        files.sort_by_key(|view| view.read(cx).unsaved);
        let kept = files
            .iter()
            .all(|view| view.update(cx, |view, cx| view.keep_draft_now(cx)));
        if kept {
            for view in files {
                view.update(cx, |view, _| view.hand_over());
            }
        }
        kept
    }

    fn lift(
        &mut self,
        ids: &[u64],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Vec<Packed>> {
        let packed = ids
            .iter()
            .filter_map(|&id| Some(self.pack(self.space_at(id)?, cx)))
            .collect();
        if !self.hands_over(&self.tabs_within(ids), cx) {
            return None;
        }
        let staying = self
            .spaces
            .iter()
            .position(|space| !ids.contains(&space.id));
        if let Some(at) = staying
            && ids.contains(&self.spaces[self.shown].id)
        {
            self.show_space(at, window, cx);
        }
        self.release_pages(cx);
        for &id in ids {
            let Some(at) = self.space_at(id) else {
                continue;
            };
            let gone = self.tabs_of(at);
            for tab in self.tabs.iter().filter(|tab| gone.contains(&tab.id)) {
                tab.view.show(false, window, cx);
            }
            if at == self.shown {
                self.trade(&mut Layout::empty(fresh()));
                self.gone = true;
                window.remove_window();
            } else {
                self.spaces.remove(at);
                if at < self.shown {
                    self.shown -= 1;
                }
            }
            self.tabs.retain(|tab| !gone.contains(&tab.id));
        }
        if !self.gone {
            self.remember(cx);
            cx.notify();
        }
        Some(packed)
    }

    pub fn take_in(
        &mut self,
        packed: Vec<Packed>,
        current: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for packed in packed {
            let space = self.build_space(packed, window, cx);
            self.spaces.push(space);
        }
        if let Some(at) = self.space_at(current) {
            self.show_space(at, window, cx);
        }
        self.remember(cx);
    }

    fn moving(
        &mut self,
        ids: Vec<u64>,
        then: impl Fn(&mut Self, &[u64], &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tabs = self.tabs_within(&ids);
        let then = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            then(this, &ids, window, cx);
        };
        self.stopping_downloads("Move workspace?", tabs, then, window, cx);
    }

    fn stopping_downloads(
        &mut self,
        title: &'static str,
        tabs: Vec<u64>,
        then: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let downloading = tabs.into_iter().any(|tab| {
            matches!(
                self.view(tab),
                Some(View::Web(view) | View::Strata(view)) if view.read(cx).is_downloading()
            )
        });
        if downloading {
            self.confirm(
                (title, "Move it"),
                "Moving will stop the download in progress.".to_owned(),
                then,
                window,
                cx,
            );
        } else {
            then(self, window, cx);
        }
    }

    pub(super) fn shown_name(&self) -> String {
        self.spaces[self.shown].name()
    }

    pub(super) fn can_move_out(&self, id: u64) -> bool {
        self.with_layouts(id).len() < self.spaces.len()
    }

    pub(super) fn move_out(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.move_out_to(id, None, window, cx);
    }

    pub(super) fn move_out_to(
        &mut self,
        id: u64,
        place: Option<WindowPlace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_move_out(id) {
            self.say("Workspace already in its own window".into(), false, cx);
            return;
        }
        self.moving(
            self.with_layouts(id),
            move |this, ids, window, cx| {
                if let Some(spaces) = this.lift(ids, window, cx) {
                    this.send_away(spaces, id, place.clone(), window, cx);
                }
            },
            window,
            cx,
        );
    }

    fn send_away(
        &self,
        spaces: Vec<Packed>,
        current: u64,
        place: Option<WindowPlace>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let contents = Contents {
            dropped: place.is_some(),
            place: place.or_else(|| Some(next_to(&self.place_of(window, cx)))),
            spaces,
            current,
        };
        let (hub, notifier) = (self.hub.clone(), self.notifier.clone());
        hub.update(cx, |hub, _| {
            hub.screens.waiting.push(super::saved::SavedWindow {
                place: contents.place.clone(),
                current: contents.current,
                open: contents
                    .spaces
                    .iter()
                    .map(|packed| packed.space.clone())
                    .collect(),
            });
        });
        cx.defer(move |cx| windows::open(hub, notifier, contents, true, cx));
    }

    pub(super) fn move_into(
        &mut self,
        id: u64,
        target: Screen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.moving(
            self.with_layouts(id),
            move |this, ids, window, cx| this.hand_to(&target, ids, id, window, cx),
            window,
            cx,
        );
    }

    fn is_there(&mut self, target: &Screen, cx: &mut Context<Self>) -> bool {
        let there = self.hub.read(cx).screens.of(target.window).is_some();
        if !there {
            self.say("Window closed. Nothing moved".into(), true, cx);
        }
        there
    }

    fn hand_to(
        &mut self,
        target: &Screen,
        ids: &[u64],
        current: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.is_there(target, cx) {
            return;
        }
        if ids.len() == self.spaces.len() && self.notes.read(cx).unsaved(cx) {
            self.say(
                "Save your note first. Moving the last workspace closes the window".into(),
                true,
                cx,
            );
        } else if let Some(packed) = self.lift(ids, window, cx) {
            target.update(cx, move |other, window, cx| {
                other.take_in(packed, current, window, cx);
                bring_forward(window, cx);
            });
        }
    }

    pub(super) fn has_only(&self, what: u64) -> bool {
        let members = self.members(what);
        !self.tabs.is_empty()
            && self.tabs.iter().all(|tab| members.contains(&tab.id))
            && self.spaces.len() == 1
            && self.spaces[0].arranged
    }

    pub(super) fn tear_off(
        &mut self,
        load: Load,
        place: Option<WindowPlace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(id) = self.carried_tab(&load, cx) else {
            if let Load::Open(open) = load
                && let Some((space, tab)) = self.made_apart(open, window, cx)
            {
                self.send_tab(space, tab, place, window, cx);
            }
            return;
        };
        if self.space_of(id).is_none() {
            if let Some(other) = self.window_where(|other| other.space_of(id).is_some(), cx) {
                other.update(cx, move |other, window, cx| {
                    other.tear_off(Load::Tab(id), place, window, cx);
                });
            }
        } else if self.has_only(id) {
            self.say("Tab already in its own window".into(), false, cx);
        } else {
            let space = self.layout_for(id, cx);
            self.stopping_downloads(
                "Move tab?",
                self.members(id),
                move |this, window, cx| {
                    if let Some(tab) = this.lift_tabs(id, window, cx) {
                        this.send_tab(space.clone(), tab, place.clone(), window, cx);
                    }
                },
                window,
                cx,
            );
        }
    }

    fn made_apart(
        &mut self,
        open: Open,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<(SavedSpace, PackedPane)> {
        let (mut aside, docks) = (Layout::empty(fresh()), self.docks.clone());
        self.trade(&mut aside);
        self.docks = docks;
        let made = self
            .place(open, Some(self.focused), window, cx)
            .and_then(|id| {
                let tab = self.packed_tabs(id, cx);
                let space = self.layout_for(id, cx);
                self.retire(id, window, cx);
                Some((space, tab?))
            });
        self.trade(&mut aside);
        made
    }

    fn send_tab(
        &self,
        space: SavedSpace,
        tab: PackedPane,
        place: Option<WindowPlace>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let current = space.id;
        let packed = Packed {
            space,
            panes: Some(Tree::Pane(tab)),
            bottom: PackedPane::default(),
        };
        self.send_away(vec![packed], current, place, window, cx);
    }

    fn layout_for(&self, what: u64, cx: &mut Context<Self>) -> SavedSpace {
        let hub = self.hub.read(cx);
        let here = self.space_of(what).unwrap_or(self.shown);
        let mut parent = lead(&hub.scopes, self.spaces[here].id);
        let mut members = self.members(what).into_iter();
        if let Some(session) = members.find_map(|tab| self.session_in(tab, cx)) {
            let homes = homes(&hub.scopes, &session, hub.cwd_of(&session));
            if !homes.is_empty() && !homes.contains(&parent) {
                parent = homes[0];
            }
        }
        let folders = hub
            .scopes
            .iter()
            .find(|scope| scope.space == parent)
            .map(|scope| scope.folders.clone())
            .unwrap_or_default();
        let taken = hub
            .scopes
            .iter()
            .map(|scope| scope.name.clone())
            .collect::<Vec<_>>();
        let mut docks = self.docks.clone();
        for area in Area::SHOWN {
            docks.at_mut(area).open = false;
        }
        SavedSpace {
            name: Some(free_name(&saved::name(None, &folders), &taken)),
            folder: if self.is_home(&[parent], cx) {
                self.desk.read(cx).folder.clone()
            } else {
                folders.first().cloned()
            },
            folders,
            docks: Some(docks),
            arranged: true,
            parent: Some(parent),
            id: self.free_id(cx),
            ..SavedSpace::default()
        }
    }

    pub(super) fn hand_tab(
        &mut self,
        id: u64,
        target: Screen,
        aim: Option<Aim>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.stopping_downloads(
            "Move tab?",
            self.members(id),
            move |this, window, cx| this.give_tab(id, &target, aim, window, cx),
            window,
            cx,
        );
    }

    fn give_tab(
        &mut self,
        id: u64,
        target: &Screen,
        aim: Option<Aim>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.is_there(target, cx) {
            return;
        }
        if let Some(name) = self.is_open_there(id, target, cx) {
            let said = format!("That window has {name} open too, so close it in one of them first");
            self.say(said.into(), true, cx);
        } else if let Some(View::File(view)) = self.view(id)
            && let Some(other) = target.workspace.upgrade()
            && let Some(twin) = other.read(cx).file_tab(&view.read(cx).path, cx)
        {
            if view.read(cx).unsaved || !view.read(cx).comes_back(cx) {
                self.say(
                    "The file is also open in the other window, so save it here first".into(),
                    true,
                    cx,
                );
                return;
            }
            self.let_go_of(id, window, cx);
            target.update(cx, move |other, window, cx| {
                if let Some(aim) = aim {
                    other.land(Load::Tab(twin), aim, window, cx);
                }
                other.activate(Some(twin), window, cx);
                bring_forward(window, cx);
            });
        } else if let Some(tab) = self.lift_tabs(id, window, cx) {
            target.update(cx, move |other, window, cx| {
                other.take_tab(tab, aim, window, cx);
                bring_forward(window, cx);
            });
        }
    }

    fn is_open_there(&self, what: u64, target: &Screen, cx: &App) -> Option<String> {
        let group = self.tab_group(what)?;
        let other = target.workspace.upgrade()?;
        group.tabs.iter().find_map(|&tab| {
            let path = &self.entry(tab).view.file(cx)?.path;
            other.read(cx).file_tab(path, cx)?;
            Some(files::name(path))
        })
    }

    fn carried(&self, what: u64, cx: &App) -> Vec<u64> {
        let mut tabs = self.members(what);
        tabs.retain(|&id| {
            let tab = self.tabs.iter().find(|tab| tab.id == id);
            tab.is_some_and(|tab| tab.view.parcel(id, cx).is_some())
        });
        tabs
    }

    fn packed_tabs(&mut self, what: u64, cx: &mut Context<Self>) -> Option<PackedPane> {
        let tabs = self.carried(what, cx);
        let front = self
            .front(what)
            .filter(|front| tabs.contains(front))
            .or(tabs.first().copied())?;
        let pane = Pane {
            groups: self.tab_group(what).cloned().into_iter().collect(),
            tabs: tabs.clone(),
            active: Some(front),
            ..Pane::default()
        };
        let packed = PackedPane {
            preview: Vec::new(),
            ..self.packed_pane(&pane, cx)
        };
        self.hands_over(&tabs, cx).then_some(packed)
    }

    fn lift_tabs(
        &mut self,
        id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<PackedPane> {
        let packed = self.packed_tabs(id, cx)?;
        self.let_go_of(id, window, cx);
        Some(packed)
    }

    fn let_go_of(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.space_of(id) else {
            return;
        };
        self.release_pages(cx);
        let gone = self.carried(id, cx);
        let last = self.has_only(id) && gone.len() == self.tabs.len();
        self.gone = last && !self.notes.read(cx).unsaved(cx);
        self.within(at, |this| {
            let pane = this.holder(id);
            for tab in gone {
                this.retire(tab, window, cx);
            }
            if let Some(pane) = pane {
                this.tidy(pane);
            }
        });
        if self.gone {
            window.remove_window();
            return;
        }
        self.activate(self.active(), window, cx);
        if last {
            self.say("Window stays open for your unsaved note".into(), false, cx);
        }
    }

    fn take_tab(
        &mut self,
        tab: PackedPane,
        aim: Option<Aim>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(Aim::Space(id)) = aim
            && let Some(at) = self.space_at(id)
        {
            self.show_space(at, window, cx);
        }
        let aim = aim
            .filter(|aim| self.all_panes().any(|pane| Some(pane.id) == aim.pane()))
            .unwrap_or(Aim::Space(self.spaces[self.shown].id));
        let (pane, at) = self.spot_for(aim);
        let at = at.unwrap_or(self.pane(pane).tabs.len());
        self.restore(pane, tab, at, window, cx);
        self.tidy(pane);
        let id = self.pane(pane).active;
        if let Some(id) = id {
            if let Aim::Group { group, at, .. } = aim
                && self.group_with(id).is_none()
            {
                self.join_group(id, group, Some(at));
            }
            let moved = self.group_with(id).map(|group| group.tabs.clone());
            for tab in moved.unwrap_or_else(|| vec![id]) {
                self.claim(tab, cx);
            }
        }
        self.activate(id, window, cx);
    }

    pub(super) fn claim(&mut self, tab: u64, cx: &mut Context<Self>) {
        let Some(session) = self.session_in(tab, cx) else {
            return;
        };
        let hub = self.hub.read(cx);
        let homes = homes(&hub.scopes, &session, hub.cwd_of(&session));
        if self.is_home(&homes, cx) {
            return;
        }
        let others = hub.screens.beside(self.window).cloned().collect::<Vec<_>>();
        for other in others {
            let session = session.clone();
            other.update(cx, move |other, _, cx| {
                other.disown(&session);
                other.remember(cx);
            });
        }
        self.own(self.shown, session);
    }

    pub(super) fn risks(&self, cx: &mut Context<Self>) -> Risks {
        let mut risks = Risks {
            note: self.notes.read(cx).unsaved(cx),
            ..Risks::default()
        };
        for tab in &self.tabs {
            match &tab.view {
                View::Session(view) => {
                    risks.busy += usize::from(view.read(cx).closing_stops(cx).is_some());
                    risks.unsent |= view.read(cx).loses_notes(cx);
                }
                View::File(view) => {
                    let is_kept = view.update(cx, |view, cx| view.keep_draft_now(cx));
                    risks.unkept += usize::from(!is_kept);
                }
                View::Web(view) | View::Strata(view) => {
                    risks.downloading |= view.read(cx).is_downloading();
                }
                _ => {}
            }
        }
        risks
    }

    pub fn waits_for_you(
        &self,
        rests: Duration,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> ForYou {
        let mut watched = vec![looks_again(&self.notes, &self.hub, cx)];
        if let Some(root) = window.root::<Root>().flatten() {
            watched.push(looks_again(&root, &self.hub, cx));
        }
        let pages = self.tabs.iter().filter_map(|tab| match &tab.view {
            View::Web(view) | View::Strata(view) => Some(view),
            _ => None,
        });
        let loading = pages.filter(|page| page.read(cx).is_downloading());
        let loading = loading.cloned().collect::<Vec<_>>();
        let page = matches!(self.active_view(), Some(View::Web(_) | View::Strata(_)));
        let unsaved = self.unsaved_files(cx).collect::<Vec<_>>();
        watched.extend(unsaved.iter().map(|file| looks_again(file, &self.hub, cx)));
        watched.extend(loading.iter().map(|page| looks_again(page, &self.hub, cx)));
        ForYou {
            has_unsaved: self.notes.read(cx).unsaved(cx),
            has_unsaved_files: !unsaved.is_empty(),
            has_dialog: window.has_active_dialog(cx),
            downloads: loading.len(),
            is_in_a_page: page && window.is_window_active() && idle_for() < rests,
            watched,
        }
    }

    pub fn sessions(&self) -> impl Iterator<Item = Entity<SessionTab>> + '_ {
        self.tabs.iter().filter_map(|tab| match &tab.view {
            View::Session(view) => Some(view.clone()),
            _ => None,
        })
    }

    fn open_files(&self) -> impl Iterator<Item = Entity<FileTab>> + '_ {
        self.tabs.iter().filter_map(|tab| match &tab.view {
            View::File(view) => Some(view.clone()),
            _ => None,
        })
    }

    pub(super) fn unsaved_files<'a>(
        &'a self,
        cx: &'a App,
    ) -> impl Iterator<Item = Entity<FileTab>> + 'a {
        self.open_files().filter(|file| file.read(cx).unsaved)
    }

    pub(super) fn open_twice(&self, everywhere: bool, cx: &App) -> BTreeSet<String> {
        let others = self.hub.read(cx).screens.beside(self.window);
        let beside = others
            .filter_map(|other| other.workspace.upgrade())
            .flat_map(|other| other.read(cx).open_files().collect::<Vec<_>>())
            .collect::<Vec<_>>();
        let clash = |file: &Entity<FileTab>| {
            let file = file.read(cx);
            self.open_files()
                .chain(beside.iter().cloned())
                .any(|twin| file.clashes_with(twin.read(cx), cx))
                .then(|| files::name(&file.path))
        };
        self.open_files()
            .chain(beside.iter().filter(|_| everywhere).cloned())
            .filter_map(|file| clash(&file))
            .collect()
    }

    pub(super) fn leave_window(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let mut risks = self.risks(cx);
        risks.twice = self.open_twice(false, cx);
        if !self.leaving
            && let Some(reason) = risks.reason()
        {
            self.ask_to_leave(reason, window, cx);
            return false;
        }
        let here = self.lead_of(self.shown);
        for lead in self.leads().into_iter().filter(|&lead| lead != here) {
            self.keep_recent(self.spaces[lead].id, cx);
        }
        self.keep_recent(self.spaces[here].id, cx);
        self.gone = true;
        true
    }

    fn ask_to_leave(&mut self, reason: String, window: &mut Window, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        let Some(other) = hub.screens.beside(window.window_handle()).next().cloned() else {
            return;
        };
        let name = other
            .workspace
            .upgrade()
            .map(|other| other.read(cx).shown_name())
            .unwrap_or_default();
        self.ask(
            "Close window?",
            reason.into(),
            [
                (
                    "Close it".into(),
                    Rc::new(|this, window, cx| {
                        this.leaving = true;
                        if this.leave_window(window, cx) {
                            window.remove_window();
                        }
                    }),
                ),
                (
                    format!("Move it to {name}'s window").into(),
                    Rc::new(move |this, window, cx| {
                        let ids = this.spaces.iter().map(|space| space.id);
                        let ids = ids.collect::<Vec<_>>();
                        let shown = this.spaces[this.shown].id;
                        this.hand_to(&other, &ids, shown, window, cx);
                    }),
                ),
            ],
            window,
            cx,
        );
    }
}

impl Risks {
    pub fn and(self, other: Self) -> Self {
        Self {
            busy: self.busy + other.busy,
            downloading: self.downloading || other.downloading,
            note: self.note || other.note,
            unsent: self.unsent || other.unsent,
            unkept: self.unkept + other.unkept,
            twice: &self.twice | &other.twice,
        }
    }

    pub fn reason(&self) -> Option<String> {
        let twice = self.twice.iter().map(|name| {
            Some(format!(
                "{name} has two different unsaved versions. Only one will be kept."
            ))
        });
        let reason = [
            (self.busy > 0).then(|| {
                format!(
                    "Running terminals or sessions that will stop: {}.",
                    self.busy
                )
            }),
            self.downloading
                .then(|| "The download in progress will stop.".to_owned()),
            self.note
                .then(|| "Note has changes not saved to Strata.".to_owned()),
            self.unsent
                .then(|| "Unsent notes in a message box will be lost.".to_owned()),
            (self.unkept > 0).then(|| {
                format!(
                    "Unsaved edits in {} will be lost. No backup copy saved.",
                    plural(self.unkept, "file")
                )
            }),
        ]
        .into_iter()
        .chain(twice)
        .flatten()
        .collect::<Vec<_>>()
        .join(" ");
        (!reason.is_empty()).then_some(reason)
    }
}
