use super::layout::{NARROWEST, Parts};
use super::linking::Destination;
use super::rules::{self, Sort};
use super::switcher::{colours, painted};
use super::{Load, Pane, Panel, USED_KEPT, View, Workspace, fresh};
use crate::live::Activity;
use crate::panes::{GAP, Rect, Tree};
use crate::settings::{Accent, TabGroup};
use crate::tall::WindowLayout;
use crate::ui::changes::What;
use crate::ui::parts::{HubExt, grows, menu_item, plural};
use crate::ui::{Open, dialogs, icon};
use gpui_kit::assets::IconName;
use gpui_kit::component::Side as MenuSide;
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::collections::BTreeMap;

pub(super) const SIDE_BY_SIDE: usize = 4;

actions!(lattice, [DuplicateTab, NewTabGroup, SideBySide, Ungroup]);

pub(super) struct Lifted {
    pub tabs: Vec<u64>,
    pub front: u64,
    group: Option<TabGroup<u64>>,
}

#[derive(Clone)]
pub(super) enum Joins {
    Tabs(Vec<u64>),
    Link(Open),
}

fn is_empty(closed: &Open) -> bool {
    matches!(closed, Open::Closed { tabs, .. } if tabs.is_empty())
}

impl Joins {
    fn join(
        self,
        group: Option<u64>,
        this: &mut Workspace,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        match (self, group) {
            (Self::Tabs(tabs), Some(group)) => this.add_to_group(tabs, group, window, cx),
            (Self::Tabs(tabs), None) => this.new_tab_group(tabs, window, cx),
            (Self::Link(open), group) => {
                let to = group.map_or(Destination::NewGroup, Destination::Group);
                this.send_to(open, to, window, cx);
            }
        }
    }
}

pub(super) struct Joinable {
    joins: Joins,
    own: Option<u64>,
    groups: Vec<(u64, String, Accent)>,
}

impl Joinable {
    pub(super) fn add_to(
        self,
        menu: PopupMenu,
        this: &WeakEntity<Workspace>,
        window: &mut Window,
        cx: &mut Context<PopupMenu>,
    ) -> PopupMenu {
        let Self { joins, own, groups } = self;
        let new = {
            let (this, joins) = (this.clone(), joins.clone());
            move || {
                let joins = joins.clone();
                let label = Destination::NewGroup.label();
                menu_item(&this, label, IconName::Group, move |this, window, cx| {
                    joins.clone().join(None, this, window, cx);
                })
            }
        };
        if groups.is_empty() {
            return menu.item(new());
        }
        let member = match &joins {
            Joins::Tabs(tabs) if own.is_some() && tabs.len() == 1 => Some(tabs[0]),
            _ => None,
        };
        let joined = this.clone();
        menu.submenu_with_icon(
            Some(icon(IconName::Group, 14.)),
            Destination::Group(0).label(),
            window,
            cx,
            move |menu, window, _| {
                let menu = grows(menu.min_w(px(180.)), window).check_side(MenuSide::Right);
                let menu = groups.iter().fold(menu, |menu, (id, name, colour)| {
                    let (id, name, colour) = (*id, name.clone(), *colour);
                    let (this, joins) = (joined.clone(), joins.clone());
                    menu.item(
                        painted(name, Some(colour))
                            .checked(own == Some(id))
                            .on_click(move |_, window, cx| {
                                let joins = joins.clone();
                                this.update(cx, |this, cx| {
                                    joins.join(Some(id), this, window, cx);
                                })
                                .ok();
                            }),
                    )
                });
                menu.separator().item(new())
            },
        )
        .when_some(member, |menu, leaves| {
            let label = "Take out of the tab group";
            menu.item(menu_item(
                this,
                label,
                IconName::Ungroup,
                move |this, window, cx| this.leave_group(leaves, window, cx),
            ))
        })
    }
}

fn arranged(tabs: &[u64]) -> Tree<u64> {
    let split = |across, parts: Vec<Tree<u64>>| Tree::Split {
        across,
        turned: None,
        parts: parts
            .iter()
            .map(|part| (1. / parts.len() as f32, part.clone()))
            .collect(),
    };
    let row = |tabs: &[u64]| split(true, tabs.iter().map(|&tab| Tree::Pane(tab)).collect());
    if tabs.len() < SIDE_BY_SIDE {
        row(tabs)
    } else {
        split(false, tabs.chunks(2).map(row).collect())
    }
}

impl Pane {
    pub(super) fn holds(&self, what: u64) -> bool {
        self.tabs.contains(&what) || self.group(what).is_some()
    }

    pub(super) fn group(&self, id: u64) -> Option<&TabGroup<u64>> {
        self.groups.iter().find(|group| group.id == id)
    }

    pub(super) fn group_of(&self, tab: u64) -> Option<&TabGroup<u64>> {
        self.groups.iter().find(|group| group.tabs.contains(&tab))
    }

    fn group_mut(&mut self, id: u64) -> Option<&mut TabGroup<u64>> {
        self.groups.iter_mut().find(|group| group.id == id)
    }

    pub(super) fn members(&self, what: u64) -> Vec<u64> {
        self.group(what)
            .map_or_else(|| vec![what], |group| group.tabs.clone())
    }

    pub(super) fn side(&self) -> Option<(&TabGroup<u64>, &Tree<u64>)> {
        let group = self.group_of(self.active?)?;
        let side = group.side.as_ref()?;
        side.leaves()
            .contains(&&self.active?)
            .then_some((group, side))
    }

    pub(super) fn facing(&self) -> Vec<u64> {
        let Some((_, side)) = self.side() else {
            return self.active.into_iter().collect();
        };
        let mut shown = side.leaves().into_iter().copied().collect::<Vec<_>>();
        shown.sort_by_key(|&tab| {
            let used = self.used.iter().rposition(|&used| used == Some(tab));
            (self.active != Some(tab), std::cmp::Reverse(used))
        });
        shown
    }

    pub(super) fn unfolded(&self) -> Vec<u64> {
        let folded = |tab| self.group_of(tab).is_some_and(|group| group.folded);
        let tabs = self.tabs.iter().copied();
        tabs.filter(|&tab| !folded(tab)).collect()
    }

    pub(super) fn show(&mut self, tab: u64) {
        self.active = Some(tab);
        if let Some(group) = self.groups.iter_mut().find(|g| g.tabs.contains(&tab)) {
            group.folded = false;
        }
    }

    pub(super) fn come(&mut self, tab: Option<u64>) {
        match tab {
            Some(tab) => self.show(tab),
            None => self.active = None,
        }
        self.used.retain(|&used| used != tab);
        self.used.push(tab);
        if self.used.len() > USED_KEPT {
            self.used.remove(0);
        }
    }

    pub(super) fn gather(&mut self) {
        let mut lined = Vec::with_capacity(self.tabs.len());
        for tab in &self.tabs {
            if lined.contains(tab) {
                continue;
            }
            match self.groups.iter().find(|group| group.tabs.contains(tab)) {
                Some(group) => {
                    let left = |tab: &&u64| group.tabs.contains(tab) && !lined.contains(tab);
                    let members = self.tabs.iter().filter(left).copied().collect::<Vec<_>>();
                    lined.extend(members);
                }
                None => lined.push(*tab),
            }
        }
        let mut taken = Vec::new();
        for group in &mut self.groups {
            let own = |tab: &&u64| group.tabs.contains(tab) && !taken.contains(*tab);
            group.tabs = lined.iter().filter(own).copied().collect();
            taken.extend(group.tabs.iter().copied());
            let there = |tab: &u64| group.tabs.contains(tab).then_some(*tab);
            let side = group.side.take();
            let side = side.and_then(|side| side.filter_map(&mut |tab| there(tab)));
            group.side = side.filter(|side| matches!(side, Tree::Split { .. }));
            if let Some(side) = &mut group.side {
                let shown = side.leaves().into_iter().copied().collect::<Vec<_>>();
                let order = group.tabs.iter().filter(|tab| shown.contains(tab));
                for (part, tab) in side.leaves_mut().into_iter().zip(order) {
                    *part = *tab;
                }
            }
        }
        self.groups.retain(|group| !group.tabs.is_empty());
        self.tabs = lined;
    }

    pub(super) fn leave(&mut self, tab: u64) {
        for group in &mut self.groups {
            group.tabs.retain(|&known| known != tab);
        }
        self.gather();
    }

    pub(super) fn shift(&mut self, what: u64, at: usize) {
        let moved = self.members(what);
        self.tabs.retain(|tab| !moved.contains(tab));
        let at = at.min(self.tabs.len());
        self.tabs.splice(at..at, moved);
        self.gather();
    }

    pub(super) fn join(&mut self, tab: u64, into: u64, at: Option<usize>) {
        if self.group_of(tab).is_some_and(|group| group.id != into) {
            self.leave(tab);
        }
        let Some(group) = self.group(into) else {
            return;
        };
        let mut others = group.tabs.clone();
        others.retain(|&member| member != tab);
        self.tabs.retain(|&known| known != tab);
        let place = |member: Option<&u64>| {
            let member = member?;
            self.tabs.iter().position(|known| known == member)
        };
        let first = place(others.first()).unwrap_or(self.tabs.len());
        let end = place(others.last()).map_or(first, |last| last + 1);
        self.tabs
            .insert(at.map_or(end, |at| at.clamp(first, end)), tab);
        if let Some(group) = self.group_mut(into) {
            group.tabs.retain(|&member| member != tab);
            group.tabs.push(tab);
        }
        self.gather();
    }

    pub(super) fn set_beside(&mut self, tab: u64) {
        if let Some(group) = self.groups.iter_mut().find(|g| g.tabs.contains(&tab))
            && let Some(side) = &group.side
        {
            let mut shown = side.leaves().into_iter().copied().collect::<Vec<_>>();
            if shown.len() < SIDE_BY_SIDE && !shown.contains(&tab) {
                shown.push(tab);
                group.side = Some(arranged(&shown));
                self.gather();
            }
        }
    }

    pub(super) fn stand_in(&mut self, new: u64, old: u64) {
        let Some(at) = self.group_of(old).map(|group| group.id) else {
            return;
        };
        let after = self.tabs.iter().filter(|&&tab| tab != new);
        let after = after.take_while(|&&tab| tab != old).count() + 1;
        self.join(new, at, Some(after));
        let side = self.group_mut(at).and_then(|group| group.side.as_mut());
        for part in side.into_iter().flat_map(Tree::leaves_mut) {
            if *part == old {
                *part = new;
            }
        }
    }

    pub(super) fn lift(&mut self, what: u64) -> Lifted {
        let tabs = self.members(what);
        let shown = self.active.filter(|tab| tabs.contains(tab));
        let part = self.facing().into_iter().find(|tab| !tabs.contains(tab));
        if let Some(shown) = shown {
            let mut left = self.unfolded();
            left.retain(|&tab| tab == shown || !tabs.contains(&tab));
            self.used.retain(|used| {
                *used == Some(shown) || !used.is_some_and(|tab| tabs.contains(&tab))
            });
            self.active = part.or_else(|| rules::after_closing(&self.used, &left, shown));
        }
        let at = self.groups.iter().position(|group| group.id == what);
        let group = at.map(|at| self.groups.remove(at));
        self.tabs.retain(|tab| !tabs.contains(tab));
        self.used
            .retain(|used| !used.is_some_and(|tab| tabs.contains(&tab)));
        self.gather();
        Lifted {
            front: shown.unwrap_or(tabs[0]),
            tabs,
            group,
        }
    }

    pub(super) fn put(&mut self, lifted: Lifted, at: Option<usize>) {
        let at = at.unwrap_or(self.tabs.len()).min(self.tabs.len());
        self.tabs.splice(at..at, lifted.tabs);
        self.groups.extend(lifted.group);
        self.gather();
        self.show(lifted.front);
    }

    pub(super) fn groups_among(&self, kept: &[u64]) -> Vec<TabGroup<usize>> {
        let place = |tab: &u64| kept.iter().position(|known| known == tab);
        let groups = self.groups.iter();
        groups.filter_map(|group| group.keep(place)).collect()
    }

    pub(super) fn drawn_side(
        &self,
        area: Rect,
        layout: WindowLayout,
    ) -> Option<(Parts, Tree<u64>)> {
        let (group, side) = self.side()?;
        let mut side = side.clone();
        let is_narrow = side
            .rects(area)
            .iter()
            .any(|(_, part)| part.w < NARROWEST - GAP);
        if is_narrow || layout.is_tall(false, area.w, area.h) {
            side.suit(true, area.w);
        }
        Some((
            Parts {
                group: group.id,
                shown: self.active?,
                colour: group.colour,
            },
            side,
        ))
    }
}

pub(super) fn titled(group: &TabGroup<u64>) -> String {
    if group.name.is_empty() {
        plural(group.tabs.len(), "tab")
    } else {
        group.name.clone()
    }
}

impl Workspace {
    fn panes_everywhere(&self) -> impl Iterator<Item = &Pane> {
        (0..self.spaces.len()).flat_map(|at| {
            let panes = self.panes_of(at).leaves().into_iter();
            panes.chain([self.bottom_of(at)])
        })
    }

    pub(super) fn members(&self, what: u64) -> Vec<u64> {
        self.panes_everywhere()
            .find(|pane| pane.holds(what))
            .map_or_else(|| vec![what], |pane| pane.members(what))
    }

    pub(super) fn tab_group(&self, id: u64) -> Option<&TabGroup<u64>> {
        self.panes_everywhere().find_map(|pane| pane.group(id))
    }

    pub(super) fn group_with(&self, tab: u64) -> Option<&TabGroup<u64>> {
        self.pane(self.holder(tab)?).group_of(tab)
    }

    pub(super) fn is_group(&self, what: u64, cx: &App) -> bool {
        self.tab_group(what).is_some()
            || self
                .window_where(|other| other.tab_group(what).is_some(), cx)
                .is_some()
    }

    pub(super) fn swap_group(&mut self, id: u64, act: impl FnOnce(&mut TabGroup<u64>)) {
        if let Some(pane) = self.holder(id)
            && let Some(group) = self.pane_mut(pane).group_mut(id)
        {
            act(group);
        }
    }

    pub(super) fn picked_with(&self, tab: u64) -> Vec<u64> {
        let picked = self.picked.contains(&tab).then(|| self.picked.clone());
        let mut chosen = picked.unwrap_or_else(|| vec![tab]);
        chosen.retain(|&tab| self.holder(tab).is_some());
        chosen
    }

    pub(super) fn pick(&mut self, tab: u64, as_far: bool, cx: &mut Context<Self>) {
        let Some(pane) = self.holder(tab) else {
            return;
        };
        let known = self.pane(pane);
        let (tabs, active) = (known.unfolded(), known.active);
        self.picked.retain(|picked| tabs.contains(picked));
        if self.picked.is_empty() {
            self.picked.extend(active);
        }
        let place = |tab: u64| tabs.iter().position(|&known| known == tab);
        if as_far
            && let Some(last) = self.picked.last().copied()
            && let Some((from, to)) = place(last).zip(place(tab))
        {
            for &tab in &tabs[from.min(to)..=from.max(to)] {
                if !self.picked.contains(&tab) {
                    self.picked.push(tab);
                }
            }
        } else if self.picked.contains(&tab) {
            self.picked.retain(|&picked| picked != tab);
        } else {
            self.picked.push(tab);
        }
        cx.notify();
    }

    fn unpin(&mut self, tab: u64) {
        let tab = self.entry_mut(tab);
        (tab.pinned, tab.preview) = (false, false);
        self.line_up();
    }

    pub(super) fn group_tabs(
        &mut self,
        mut tabs: Vec<u64>,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<u64> {
        let pane = tabs.iter().find_map(|&tab| self.holder(tab))?;
        tabs.retain(|&tab| self.holder(tab) == Some(pane));
        for &tab in &tabs {
            self.unpin(tab);
        }
        let used = self
            .panes_everywhere()
            .flat_map(|pane| &pane.groups)
            .map(|group| group.colour)
            .collect::<Vec<_>>();
        let colours = Accent::CHOICES.iter().map(|(_, colour)| *colour).skip(2);
        let colour = colours
            .min_by_key(|colour| used.iter().filter(|used| *used == colour).count())
            .unwrap_or_default();
        let known = self.pane_mut(pane);
        for &tab in &tabs {
            known.leave(tab);
        }
        let id = fresh();
        known.groups.push(TabGroup {
            id,
            tabs,
            name,
            colour,
            folded: false,
            side: None,
        });
        known.gather();
        self.refresh_groups(window, cx);
        Some(id)
    }

    pub(super) fn refresh_groups(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.picked.clear();
        self.settle(window, cx);
        self.remember(cx);
        cx.notify();
    }

    pub(super) fn name_group(
        &mut self,
        (title, does): (&'static str, &'static str),
        now: String,
        named: impl Fn(&mut Self, String, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this = cx.weak_entity();
        dialogs::after_menu(window, cx, move |window, cx| {
            dialogs::name(
                (title, does),
                now,
                move |name, window, cx| {
                    this.update(cx, |this, cx| named(this, name, window, cx))
                        .ok();
                },
                window,
                cx,
            );
        });
    }

    pub(super) fn new_tab_group(
        &mut self,
        tabs: Vec<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.name_group(
            ("New tab group", "Create"),
            String::new(),
            move |this, name, window, cx| {
                this.group_tabs(tabs.clone(), name, window, cx);
            },
            window,
            cx,
        );
    }

    fn rename_group(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(group) = self.tab_group(id) else {
            return;
        };
        self.name_group(
            ("Rename tab group", "Rename"),
            group.name.clone(),
            move |this, name, _, cx| {
                this.swap_group(id, |group| group.name = name);
                this.remember(cx);
                cx.notify();
            },
            window,
            cx,
        );
    }

    fn colour_group(&mut self, id: u64, colour: Option<Accent>, cx: &mut Context<Self>) {
        self.swap_group(id, |group| group.colour = colour.unwrap_or_default());
        self.remember(cx);
        cx.notify();
    }

    pub(super) fn add_to_group(
        &mut self,
        tabs: Vec<u64>,
        group: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pane) = self.holder(group) else {
            return;
        };
        let active = self.active();
        for &tab in &tabs {
            if self.holder(tab) != Some(pane) {
                self.move_tab_to(tab, pane, None);
            }
            self.join_group(tab, group, None);
        }
        self.refresh_groups(window, cx);
        if active.is_some_and(|tab| tabs.contains(&tab)) {
            self.activate(active, window, cx);
        }
    }

    pub(super) fn join_group(&mut self, tab: u64, group: u64, at: Option<usize>) {
        if let Some(pane) = self.holder(group) {
            self.unpin(tab);
            let pane = self.pane_mut(pane);
            pane.join(tab, group, at);
            pane.set_beside(tab);
        }
    }

    pub(super) fn front(&self, what: u64) -> Option<u64> {
        if self.tabs.iter().any(|tab| tab.id == what) {
            return Some(what);
        }
        let pane = self.pane(self.holder(what)?);
        let group = pane.group(what)?;
        let shown = pane.active.filter(|tab| group.tabs.contains(tab));
        shown.or(group.tabs.first().copied())
    }

    pub(super) fn leave_group(&mut self, tab: u64, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(pane) = self.holder(tab) {
            self.pane_mut(pane).leave(tab);
            self.refresh_groups(window, cx);
        }
    }

    pub(super) fn ungroup(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(pane) = self.holder(id) {
            self.pane_mut(pane).groups.retain(|group| group.id != id);
            self.refresh_groups(window, cx);
        }
    }

    pub(super) fn ungroup_all(&mut self) {
        let panes = self.panes.leaves_mut().into_iter();
        for pane in panes.chain([&mut self.bottom]) {
            pane.groups.clear();
        }
    }

    pub(super) fn fold(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pane) = self.holder(id) else {
            return;
        };
        let known = self.pane(pane);
        let Some(group) = known.group(id) else {
            return;
        };
        let folds = !group.folded;
        let is_in_use = known.active.is_some_and(|tab| group.tabs.contains(&tab));
        if !folds || !is_in_use {
            self.swap_group(id, |group| group.folded = folds);
            return self.refresh_groups(window, cx);
        }
        let last = known.tabs.iter().position(|&tab| tab == group.tabs[0]);
        let last = last.map_or(0, |first| first + group.tabs.len());
        let is_next = |tab: &&u64| {
            known
                .group_of(**tab)
                .is_none_or(|other| other.id != id && !other.folded)
        };
        let (before, after) = known.tabs.split_at(last);
        let next = after.iter().find(is_next);
        let next = next.or_else(|| before.iter().rev().find(is_next)).copied();
        if next.is_none() && pane != self.order()[0] {
            self.say("Nothing else is open in this pane".into(), false, cx);
            return;
        }
        self.swap_group(id, |group| group.folded = true);
        self.activate(next, window, cx);
    }

    pub(super) fn can_be_beside(&self, group: &TabGroup<u64>) -> bool {
        group.side.is_some() || (2..=SIDE_BY_SIDE).contains(&group.tabs.len())
    }

    pub(super) fn put_side_by_side(
        &mut self,
        id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pane) = self.holder(id) else {
            return;
        };
        let Some(group) = self.pane(pane).group(id) else {
            return;
        };
        if !self.can_be_beside(group) {
            return self.say(
                format!("Side by side shows 2 to {SIDE_BY_SIDE} tabs").into(),
                false,
                cx,
            );
        }
        let side = group.side.is_none().then(|| arranged(&group.tabs));
        let first = group.tabs[0];
        let active = self.pane(pane).active;
        let shown = active.filter(|tab| group.tabs.contains(tab));
        let front = match side {
            Some(_) => shown.or(Some(first)),
            None => active,
        };
        self.swap_group(id, |group| group.side = side);
        self.activate(front, window, cx);
    }

    pub(super) fn side_by_side(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.active() else {
            return;
        };
        let chosen = self.picked_with(tab);
        let group = if chosen.len() > 1 {
            self.group_tabs(chosen, String::new(), window, cx)
        } else {
            self.group_with(tab).map(|group| group.id)
        };
        match group {
            Some(group) => self.put_side_by_side(group, window, cx),
            None => self.say("Group this tab with others first".into(), false, cx),
        }
    }

    fn new_tab_in(&mut self, group: u64, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(pane) = self.holder(group) {
            self.focus_pane(pane, cx);
            self.palette = None;
            self.show_launcher(window, cx);
            self.into_group = Some(group);
        }
    }

    pub(super) fn close_group(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(group) = self.tab_group(id).cloned() else {
            return;
        };
        let active = self.active();
        let mut tabs = group.tabs.clone();
        tabs.sort_by_key(|&tab| Some(tab) == active);
        self.closed.retain(|open| !is_empty(open));
        self.closed.push(Open::Closed {
            tabs: Vec::new(),
            group,
            whole: true,
        });
        self.close_several(tabs, Some(id), window, cx);
    }

    pub(super) fn note_closed(&mut self, tab: u64, open: Open, group: Option<TabGroup<u64>>) {
        let Some(group) = group else {
            return self.closed.push(open);
        };
        let whole = self
            .closed
            .iter_mut()
            .rev()
            .find_map(|closed| match closed {
                Open::Closed {
                    tabs,
                    group: known,
                    whole: true,
                } if known.id == group.id && self.closing_group == Some(group.id) => Some(tabs),
                _ => None,
            });
        match whole {
            Some(tabs) => tabs.push((tab, open)),
            None => self.closed.push(Open::Closed {
                tabs: vec![(tab, open)],
                group,
                whole: false,
            }),
        }
    }

    pub(super) fn reopen_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut closed = std::iter::from_fn(|| self.closed.pop());
        let (tabs, group) = match closed.find(|open| !is_empty(open)) {
            Some(Open::Closed { tabs, group, .. }) => (tabs, Some(group)),
            Some(open) => (vec![(0, open)], None),
            None => return,
        };
        let group = group.filter(|_| self.hub.read(cx).on("tab-groups"));
        let was = self
            .all_panes()
            .map(|pane| (pane.id, pane.groups.clone()))
            .collect::<BTreeMap<_, _>>();
        let mut target = group.as_ref().and_then(|group| self.holder(group.id));
        let mut back = BTreeMap::new();
        for (id, open) in tabs {
            let open = Open::Kept(Box::new(open));
            let Some(new) = self.place(open, target, window, cx) else {
                continue;
            };
            let Some(pane) = self.holder(new) else {
                continue;
            };
            if target.is_none()
                && let Some(groups) = was.get(&pane)
            {
                let pane = self.pane_mut(pane);
                pane.groups.clone_from(groups);
                pane.gather();
            }
            if group.is_some() {
                target = target.or(Some(pane));
            }
            back.insert(id, new);
        }
        let front = back.values().next_back().copied();
        if let Some((group, pane)) = group.zip(target) {
            back.retain(|_, new| self.holder(*new) == Some(pane));
            self.regroup(&group, &back, pane);
        }
        if let Some(front) = front {
            self.activate(Some(front), window, cx);
        }
    }

    fn regroup(&mut self, group: &TabGroup<u64>, back: &BTreeMap<u64, u64>, pane: u64) {
        let known = self.pane_mut(pane);
        if known.group(group.id).is_some() {
            let shown = group.side.iter().flat_map(Tree::leaves);
            let shown = shown.collect::<Vec<_>>();
            for (old, &new) in back {
                known.join(new, group.id, None);
                if shown.contains(&old) {
                    known.set_beside(new);
                }
            }
            let side = group.side.clone().filter(|_| shown.len() == 2);
            let side = side.map(|side| side.map(&mut |old| *back.get(&old).unwrap_or(&old)));
            if let Some(group) = known.group_mut(group.id) {
                group.side = group.side.take().or(side);
            }
            known.gather();
        } else if let Some(mut group) = group.keep(|old| back.get(old).copied()) {
            group.folded = false;
            for &tab in &group.tabs {
                known.leave(tab);
            }
            let first = known.tabs.iter().position(|tab| group.tabs.contains(tab));
            known.tabs.retain(|tab| !group.tabs.contains(tab));
            let first = first.unwrap_or(known.tabs.len());
            known.tabs.splice(first..first, group.tabs.clone());
            known.groups.push(group);
            known.gather();
        }
    }

    pub(super) fn joins(&self, pane: u64, sort: Sort) -> Option<u64> {
        let pane = self.pane(pane);
        let group = pane.group_of(self.opener.or(pane.active)?)?;
        sort.is_looked_at().then_some(group.id)
    }

    pub(super) fn place_for(
        &mut self,
        own: u64,
        open: Open,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<u64> {
        self.opener = Some(own);
        let id = self.place(open, None, window, cx);
        self.opener = None;
        id
    }

    pub(super) fn take_part(&mut self, id: u64, instead: Option<u64>, cx: &App) {
        if matches!(
            self.sending,
            Some(Destination::Behind | Destination::NewGroup)
        ) {
            return;
        }
        let Some(pane) = self.holder(id) else {
            return;
        };
        let known = self.pane(pane);
        let Some((group, side)) = known.side() else {
            return;
        };
        let holds = |tab| group.tabs.contains(&tab);
        if !holds(id) || !self.opener.is_none_or(holds) || side.leaves().contains(&&id) {
            return;
        }
        let sort = self.entry(id).view.sort(cx);
        let facing = known.facing();
        let old = instead.filter(|old| facing.contains(old)).or_else(|| {
            let is_alike = |&tab: &u64| self.entry(tab).view.sort(cx).is_akin(sort);
            facing.into_iter().find(is_alike)
        });
        if let Some(old) = old {
            self.pane_mut(pane).stand_in(id, old);
        }
    }

    pub(super) fn come_to(&mut self, tab: u64, cx: &mut Context<Self>) {
        let Some(pane) = self.holder(tab) else {
            return;
        };
        let known = self.pane_mut(pane);
        let is_other = known.active != Some(tab) && known.facing().contains(&tab);
        if is_other {
            known.come(Some(tab));
        }
        if is_other || self.focused != pane {
            self.visit(pane);
            self.moved_focus(cx);
        }
    }

    pub(super) fn can_do(&self, action: &str, cx: &App) -> bool {
        let Some(tab) = self.active() else {
            return !matches!(
                action,
                "lattice::DuplicateTab"
                    | "lattice::NewTabGroup"
                    | "lattice::SideBySide"
                    | "lattice::Ungroup"
            );
        };
        let group = self.group_with(tab);
        match action {
            "lattice::DuplicateTab" => self.can_duplicate(tab, cx),
            "lattice::SideBySide" => {
                self.picked.len() > 1 || group.is_some_and(|group| self.can_be_beside(group))
            }
            "lattice::Ungroup" => group.is_some(),
            _ => true,
        }
    }

    pub(super) fn let_go_beside(&mut self, was: &Pane, tab: u64) {
        let Some(id) = self.group_with(tab).map(|group| group.id) else {
            return;
        };
        let before = was.group(id).filter(|group| group.tabs.contains(&tab));
        let side = before.and_then(|group| group.side.clone());
        if side.is_some() {
            self.swap_group(id, |group| group.side = side);
        }
        if let Some(pane) = self.holder(id) {
            let pane = self.pane_mut(pane);
            pane.gather();
            if before.is_none() {
                pane.set_beside(tab);
            }
        }
    }

    pub(super) fn twin(&self, tab: u64, cx: &App) -> Option<Open> {
        let view = self.view(tab)?;
        match &view {
            View::Web(page) => {
                let page = page.read(cx);
                page.driven.is_none().then(|| Open::Tab {
                    url: page.url.clone(),
                    private: page.private,
                })
            }
            View::Strata(page) => {
                let page = page.read(cx).url.strip_prefix(&self.strata_url("", cx));
                Some(Open::StrataPage(page.unwrap_or("/").to_owned()))
            }
            View::Session(shell) => {
                let shell = shell.read(cx);
                let is_plain =
                    shell.agent.is_none() && shell.id.is_none() && !shell.runs_a_program();
                is_plain.then(|| Open::Shell(shell.folder(cx)))
            }
            View::Changes(changes) if !matches!(changes.read(cx).what, What::Proposal(_)) => {
                view.reopens(tab, cx)
            }
            View::History(_) => view.reopens(tab, cx),
            _ => None,
        }
    }

    pub(super) fn can_duplicate(&self, what: u64, cx: &App) -> bool {
        let tabs = self.members(what);
        tabs.into_iter().all(|tab| self.twin(tab, cx).is_some())
    }

    pub(super) fn duplicate(&mut self, what: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pane) = self.holder(what) else {
            return;
        };
        let tabs = self.members(what);
        let twins = tabs.iter().map(|&tab| self.twin(tab, cx));
        let Some(twins) = twins.collect::<Option<Vec<_>>>() else {
            return self.say("This tab can't be duplicated".into(), false, cx);
        };
        let mut after = tabs[tabs.len() - 1];
        let mut made = BTreeMap::new();
        for (&tab, open) in tabs.iter().zip(twins) {
            let (view, subscription) = self.make(open, window, cx);
            let place = self.pane(pane).tabs.iter().position(|&tab| tab == after);
            let place = place.map(|at| at + 1);
            after = self.insert(pane, view, subscription, place, cx);
            self.entry_mut(after).pinned = self.entry(tab).pinned;
            made.insert(tab, after);
        }
        let front = made[&tabs[0]];
        let known = self.pane_mut(pane);
        if let Some(group) = known.group(what).cloned() {
            let twin = group.keep(|tab| made.get(tab).copied());
            known.groups.extend(twin.map(|twin| TabGroup {
                id: fresh(),
                ..twin
            }));
            known.gather();
        } else if let Some(group) = known.group_of(what).map(|group| group.id) {
            let at = known.tabs.iter().position(|&tab| tab == what);
            known.join(front, group, at.map(|at| at + 1));
            known.set_beside(front);
        }
        self.activate(Some(front), window, cx);
    }

    fn save_to_groups(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(group) = self.tab_group(id).cloned() else {
            return;
        };
        let tabs = group.tabs.iter();
        let members = tabs
            .filter_map(|&tab| self.tab_member(tab, cx))
            .collect::<Vec<_>>();
        if members.is_empty() {
            self.hub.say("No open tabs can be grouped", cx);
        } else if group.name.is_empty() {
            self.new_group(members, window, cx);
        } else {
            self.hub
                .update(cx, |hub, cx| hub.create_group(&group.name, members, cx));
            self.show_panel(Panel::Groups, window, cx);
        }
    }

    pub(super) fn state_within(&self, group: &TabGroup<u64>) -> (Option<Activity>, bool) {
        let faces = group.tabs.iter().map(|&tab| &self.entry(tab).face);
        let is_unsaved = faces.clone().any(|face| face.unsaved);
        let states = faces.filter_map(|face| face.activity);
        let state = states.filter(|state| *state != Activity::Idle).min();
        (state, is_unsaved)
    }

    pub(super) fn groups_here(&self, cx: &App) -> Option<Vec<(u64, String, Accent)>> {
        let groups = self.all_panes().flat_map(|pane| &pane.groups);
        self.hub.read(cx).on("tab-groups").then(|| {
            groups
                .map(|group| (group.id, titled(group), group.colour))
                .collect()
        })
    }

    pub(super) fn joinable(&self, tabs: Vec<u64>, cx: &App) -> Option<Joinable> {
        self.joining(Joins::Tabs(tabs), cx)
    }

    pub(super) fn joining(&self, joins: Joins, cx: &App) -> Option<Joinable> {
        let own = match &joins {
            Joins::Tabs(tabs) => self.group_with(*tabs.first()?).map(|group| group.id),
            Joins::Link(_) => None,
        };
        Some(Joinable {
            own,
            groups: self.groups_here(cx)?,
            joins,
        })
    }

    pub(super) fn picked_menu(
        &mut self,
        tabs: Vec<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<PopupMenu> {
        let this = cx.weak_entity();
        let joinable = self.joinable(tabs.clone(), cx);
        PopupMenu::build(window, cx, move |menu, window, cx| {
            let beside = tabs.clone();
            menu.min_w(px(190.))
                .when_some(joinable, |menu, joinable| {
                    joinable
                        .add_to(menu, &this, window, cx)
                        .when(tabs.len() <= SIDE_BY_SIDE, |menu| {
                            menu.item(menu_item(
                                &this,
                                "Side by side",
                                IconName::Columns2,
                                move |this, window, cx| {
                                    let (tabs, name) = (beside.clone(), String::new());
                                    if let Some(id) = this.group_tabs(tabs, name, window, cx) {
                                        this.put_side_by_side(id, window, cx);
                                    }
                                },
                            ))
                        })
                        .separator()
                })
                .item(menu_item(
                    &this,
                    format!("Close {}", plural(tabs.len(), "tab")),
                    IconName::Close,
                    move |this, window, cx| this.close_several(tabs.clone(), None, window, cx),
                ))
        })
    }

    pub(super) fn group_menu(
        &mut self,
        id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<PopupMenu>> {
        let group = self.tab_group(id)?;
        let (colour, is_beside) = (group.colour, group.side.is_some());
        let can_be_beside = self.can_be_beside(group);
        let can_duplicate = self.can_duplicate(id, cx);
        let saves = self.hub.read(cx).on("groups");
        let apart = !self.has_only(id);
        let windows = self.other_windows(cx);
        let this = cx.weak_entity();
        Some(PopupMenu::build(window, cx, move |menu, window, cx| {
            let item = |label: &'static str, glyph, act: super::DeedOn| {
                menu_item(&this, label, glyph, move |this, window, cx| {
                    act(this, id, window, cx);
                })
            };
            let coloured = this.clone();
            let menu = menu
                .min_w(px(190.))
                .item(item("Rename…", IconName::SquarePen, Self::rename_group))
                .submenu_with_icon(
                    Some(icon(IconName::Palette, 14.)),
                    "Colour",
                    window,
                    cx,
                    move |menu, _, _| {
                        let this = coloured.clone();
                        colours(menu, Some(colour), false, move |colour, _, cx| {
                            this.update(cx, |this, cx| this.colour_group(id, colour, cx))
                                .ok();
                        })
                    },
                )
                .separator()
                .item(item(
                    "New tab in the group",
                    IconName::Plus,
                    Self::new_tab_in,
                ))
                .when(can_be_beside, |menu| {
                    let label = "Side by side";
                    let beside = item(label, IconName::Columns2, Self::put_side_by_side);
                    menu.item(beside.checked(is_beside))
                })
                .when(can_duplicate, |menu| {
                    menu.item(item("Duplicate", IconName::Copy, Self::duplicate))
                })
                .when(saves, |menu| {
                    menu.item(item(
                        "Save to Groups",
                        IconName::Boxes,
                        Self::save_to_groups,
                    ))
                })
                .separator()
                .when(apart, |menu| {
                    menu.item(item(
                        "Move to its own window",
                        IconName::ExternalLink,
                        |this, id, window, cx| this.tear_off(Load::Tab(id), None, window, cx),
                    ))
                });
            let menu = windows.into_iter().fold(menu, |menu, (name, screen)| {
                menu.item(menu_item(
                    &this,
                    format!("Move to {name}'s window"),
                    IconName::AppWindow,
                    move |this, window, cx| {
                        this.hand_tab(id, screen.clone(), None, window, cx);
                    },
                ))
            });
            menu.separator()
                .item(item("Ungroup", IconName::Ungroup, Self::ungroup))
                .item(item("Close the group", IconName::Close, Self::close_group))
        }))
    }
}
