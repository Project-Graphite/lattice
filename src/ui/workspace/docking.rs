use super::layout::Aim;
use super::{BOTTOM, Dragged, NewBottomTerminal, Open, Panel, SHIFT, View, Workspace, crossing};
use crate::custom::{self, SHORTCUTS};
use crate::docks::{Area, Docks, End, Placed, RAIL, both_fit};
use crate::live::Activity;
use crate::panes::Rect;
use crate::settings::Shared;
use crate::shared_mods::Part;
use crate::theme::{corner, ink};
use crate::ui::customised::{Item, ModPart};
use crate::ui::drag::chip;
use crate::ui::mod_panel::ModPanel;
use crate::ui::motion::{fade, rise, slide_in};
use crate::ui::parts::{Pressed, dispatches, menu_item};
use crate::ui::shared_panel::SharedPanel;
use crate::ui::{empty, icon, tool};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Selectable, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

const HEADING: f32 = 36.;
const CLOSED_EDGE: f32 = 4.;
const CUSTOMISE: &str = "customise";

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Carrying {
    Tab,
    Item,
    Edge,
}

#[derive(Clone)]
pub(super) struct CarriedPanel {
    pub key: SharedString,
    pub title: SharedString,
    pub panel: bool,
    pub tool: bool,
}

impl CarriedPanel {
    fn goes_beside(&self, area: Area, tool: bool) -> bool {
        match (tool, area) {
            (true, _) if self.tool => true,
            (false, _) if self.panel => true,
            (_, Area::Left) => self.key != Panel::Notes.key(),
            _ => false,
        }
    }
}

impl Render for CarriedPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        chip(self.title.clone(), cx)
    }
}

pub(super) fn sliver(across: bool, thick: f32) -> Div {
    if across {
        div().w(px(thick)).h_full()
    } else {
        div().h(px(thick)).w_full()
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Edge {
    Of(Area),
    Band([bool; 2]),
    Middle,
}

impl Edge {
    fn name(self) -> &'static str {
        match self {
            Self::Of(area) => area.name(),
            Self::Band(_) => "Band",
            Self::Middle => "Middle",
        }
    }

    fn across(self) -> bool {
        match self {
            Self::Of(area) => area != Area::Bottom,
            Self::Band(_) => false,
            Self::Middle => true,
        }
    }
}

impl Render for Edge {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

impl Workspace {
    pub(super) fn escape_cancels_drags(cx: &mut Context<Self>) -> Subscription {
        let this = cx.weak_entity();
        cx.intercept_keystrokes(move |event, window, cx| {
            if event.keystroke.key != "escape" {
                return;
            }
            if cx.has_active_drag() {
                crossing::stop(window, cx);
                cx.stop_propagation();
            }
            this.update(cx, Self::put_tab_back).ok();
        })
    }

    pub(super) fn carries_tab(
        &mut self,
        event: &DragMoveEvent<Dragged>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.bounds.contains(&event.event.position) {
            self.carry(Carrying::Tab, cx);
        } else if self.carrying.take().is_some() {
            cx.notify();
        }
    }

    pub(super) fn carries_panel(
        &mut self,
        _: &DragMoveEvent<CarriedPanel>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.carry(Carrying::Item, cx);
    }

    fn carry(&mut self, carrying: Carrying, cx: &mut Context<Self>) {
        if self.carrying != Some(carrying) {
            self.carrying = Some(carrying);
            cx.notify();
        }
    }

    pub(super) fn area_of(&self, key: &str, cx: &App) -> Area {
        self.hub.read(cx).custom().area(key)
    }

    pub(super) fn offered(&self, mut items: Vec<Item>, cx: &App) -> Vec<Item> {
        let (hub, space) = (self.hub.read(cx), self.desk.read(cx).space);
        items.retain(|item| hub.offers(&item.key, space));
        items
    }

    fn holds_something(&self, area: Area, cx: &App) -> bool {
        let hub = self.hub.read(cx);
        !self.offered(hub.panels_in(area), cx).is_empty()
            || (area != Area::Left && !self.offered(hub.tools_in(area), cx).is_empty())
    }

    fn chosen(&self, area: Area, cx: &App) -> Option<SharedString> {
        let panels = self.offered(self.hub.read(cx).panels_in(area), cx);
        let known = self
            .docks
            .at(area)
            .shows
            .as_ref()
            .and_then(|shows| panels.iter().find(|panel| panel.key == *shows));
        if known.is_none() && area == Area::Bottom && !self.bottom.tabs.is_empty() {
            return None;
        }
        known.or(panels.first()).map(|panel| panel.key.clone())
    }

    pub(super) fn is_tall(&self, cx: &App) -> bool {
        self.hub.read(cx).screens.is_tall(self.window)
    }

    pub(super) fn suit_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_tall = self.hub.read(cx).is_tall(window);
        if is_tall == self.is_tall(cx) {
            return;
        }
        let (handle, width) = (self.window, f32::from(window.viewport_size().width) - RAIL);
        self.hub
            .update(cx, |hub, _| hub.screens.turn(handle, is_tall));
        for at in 0..self.spaces.len() {
            self.within(at, |this| this.panes.suit(is_tall, width));
        }
        cx.defer_in(window, Self::rearranged);
    }

    fn sizes(&self, window: &Window, cx: &App) -> [Option<f32>; 3] {
        self.places(window, cx).sizes
    }

    fn places(&self, window: &Window, cx: &App) -> Placed {
        let open = Area::SHOWN.map(|area| {
            self.docks.at(area).open
                && (area == Area::Bottom
                    || self.bare == Some(area)
                    || self.holds_something(area, cx))
        });
        let size = window.viewport_size();
        let is_tall = self.is_tall(cx);
        self.docks
            .placed(open, size.width.into(), size.height.into(), is_tall)
    }

    fn size_of(&self, area: Area, window: &Window, cx: &App) -> Option<f32> {
        let at = Area::SHOWN.iter().position(|&known| known == area)?;
        self.sizes(window, cx)[at]
    }

    pub(super) fn shown_in(&self, area: Area, window: &Window, cx: &App) -> Option<SharedString> {
        self.size_of(area, window, cx)?;
        self.chosen(area, cx)
    }

    pub(super) fn shown_panels(&self, window: &Window, cx: &App) -> Vec<SharedString> {
        Area::SHOWN
            .into_iter()
            .zip(self.sizes(window, cx))
            .filter(|(_, size)| size.is_some())
            .filter_map(|(area, _)| self.chosen(area, cx))
            .collect()
    }

    pub(super) fn shows(&self, key: &str, window: &Window, cx: &App) -> bool {
        self.shown_panels(window, cx)
            .iter()
            .any(|known| known == key)
    }

    pub(super) fn notes_shown(&self, window: &Window, cx: &App) -> bool {
        self.shows(Panel::Notes.key(), window, cx)
    }

    pub(super) fn tabs_shown_below(&self, cx: &App) -> bool {
        self.docks.bottom.open && self.chosen(Area::Bottom, cx).is_none()
    }

    pub(super) fn shown_tabs(&self, cx: &App) -> Vec<u64> {
        let below = self
            .tabs_shown_below(cx)
            .then_some(self.bottom.active)
            .flatten();
        self.panes
            .leaves()
            .into_iter()
            .filter_map(|pane| pane.active)
            .chain(below)
            .collect()
    }

    pub(super) fn tabs_below(&self, window: &Window, cx: &App) -> Option<Rect> {
        let height = self.size_of(Area::Bottom, window, cx);
        Some(Rect {
            y: self.area.y + self.area.h + 1.,
            h: height.filter(|_| self.tabs_shown_below(cx))?,
            ..self.area
        })
    }

    fn mod_panel(&mut self, key: &SharedString, cx: &mut Context<Self>) -> Entity<ModPanel> {
        if let Some(panel) = self.mod_panels.get(key) {
            return panel.clone();
        }
        let desk = self.desk.clone();
        let panel = cx.new(|cx| ModPanel::new(desk, cx));
        panel.update(cx, |panel, cx| panel.show(key.clone(), cx));
        self.mod_panels.insert(key.clone(), panel.clone());
        panel
    }

    pub(super) fn shared_panel(
        &mut self,
        key: &SharedString,
        cx: &mut Context<Self>,
    ) -> Entity<SharedPanel> {
        if let Some(panel) = self.shared_panels.get(key) {
            return panel.clone();
        }
        let hub = self.hub.clone();
        let panel = cx.new(|cx| SharedPanel::new(hub, key, cx));
        self.shared_panels.insert(key.clone(), panel.clone());
        panel
    }

    pub(super) fn watch_mod_panels(
        &mut self,
        shown: &[SharedString],
        is_visible: bool,
        cx: &mut Context<Self>,
    ) {
        for key in shown {
            if Part::read(key).is_some() {
                self.shared_panel(key, cx);
            } else if Panel::of(key) == Some(Panel::Mods) {
                self.mod_panel(key, cx);
            }
        }
        for (key, panel) in &self.shared_panels {
            panel.update(cx, |panel, cx| {
                panel.set_watching(is_visible && shown.contains(key), cx);
            });
        }
        for (key, panel) in &self.mod_panels {
            panel.update(cx, |panel, cx| {
                panel.set_watching(is_visible && shown.contains(key), cx);
            });
        }
    }

    fn panel_view(&mut self, key: &SharedString, cx: &mut Context<Self>) -> Option<AnyElement> {
        Some(match Panel::of(key)? {
            Panel::Sessions => self.sessions.clone().into_any_element(),
            Panel::Files => self.explorer.clone().into_any_element(),
            Panel::Search => self.search.clone().into_any_element(),
            Panel::Git => self.source.clone().into_any_element(),
            Panel::Scripts => self.scripts.clone().into_any_element(),
            Panel::Groups => self.groups.clone().into_any_element(),
            Panel::Mods if Part::read(key).is_some() => {
                self.shared_panel(key, cx).into_any_element()
            }
            Panel::Mods => self.mod_panel(key, cx).into_any_element(),
            Panel::Notes => self.notes.clone().into_any_element(),
        })
    }

    fn open_area(&mut self, area: Area, window: &Window, cx: &App) {
        self.docks.at_mut(area).open = true;
        if !both_fit(window.viewport_size().width.into(), self.is_tall(cx)) {
            match area {
                Area::Left => self.docks.right.open = false,
                Area::Right => self.docks.left.open = false,
                Area::Bottom | Area::Hidden => {}
            }
        }
    }

    pub(super) fn rearranged(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.focused == BOTTOM && !self.tabs_shown_below(cx) {
            self.focused = self.editor_pane();
            self.focus_active(window, cx);
        }
        let left_behind = [
            (Panel::Sessions, self.sessions.focus_handle(cx)),
            (Panel::Files, self.explorer.focus_handle(cx)),
            (Panel::Search, self.search.focus_handle(cx)),
        ]
        .into_iter()
        .any(|(panel, focus)| {
            focus.contains_focused(window, cx) && !self.shows(panel.key(), window, cx)
        });
        if left_behind {
            self.focus_active(window, cx);
        }
        self.settle(window, cx);
        self.remember(cx);
        cx.notify();
    }

    pub(super) fn show_key(
        &mut self,
        key: &SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self
            .offered(self.hub.read(cx).panels(), cx)
            .iter()
            .any(|panel| panel.key == *key)
        {
            return;
        }
        let mut area = self.area_of(key, cx);
        if area == Area::Hidden {
            area = Area::standard(key);
            self.hub
                .update(cx, |hub, cx| hub.arrange(key, true, area, Some(key), cx));
        }
        self.open_area(area, window, cx);
        self.docks.at_mut(area).shows = Some(key.to_string());
        self.refresh_panel(key, cx);
        self.rearranged(window, cx);
    }

    pub(super) fn refresh_panel(&mut self, key: &str, cx: &mut Context<Self>) {
        match Panel::of(key) {
            Some(Panel::Files) => self
                .explorer
                .update(cx, |explorer, cx| explorer.refresh(cx)),
            Some(Panel::Groups) => self.hub.update(cx, |hub, cx| hub.look_for_groups(cx)),
            Some(Panel::Notes) => self.notes.update(cx, |notes, cx| notes.refresh(cx)),
            _ => {}
        }
    }

    pub(super) fn show_panel(&mut self, panel: Panel, window: &mut Window, cx: &mut Context<Self>) {
        self.show_key(&panel.key().into(), window, cx);
    }

    pub(super) fn close_area(&mut self, area: Area, window: &mut Window, cx: &mut Context<Self>) {
        self.docks.at_mut(area).open = false;
        self.bare = self.bare.filter(|&bare| bare != area);
        self.focus_active(window, cx);
        self.rearranged(window, cx);
    }

    pub(super) fn toggle_area(&mut self, area: Area, window: &mut Window, cx: &mut Context<Self>) {
        if self.size_of(area, window, cx).is_some() {
            self.close_area(area, window, cx);
            return;
        }
        let empty_of_panels = self
            .offered(self.hub.read(cx).panels_in(area), cx)
            .is_empty();
        if area == Area::Bottom {
            self.open_area(area, window, cx);
            match self.bottom.active {
                Some(id) if self.tabs_shown_below(cx) => self.activate(Some(id), window, cx),
                None if empty_of_panels => self.new_bottom_terminal(window, cx),
                _ => match self.chosen(area, cx) {
                    Some(key) => self.show_key(&key, window, cx),
                    None => self.rearranged(window, cx),
                },
            }
        } else if let Some(key) = self.chosen(area, cx) {
            self.show_key(&key, window, cx);
        } else {
            self.bare = Some(area);
            self.open_area(area, window, cx);
            self.rearranged(window, cx);
        }
    }

    pub(super) fn toggle_notes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.hub.read(cx).on("strata") {
            return;
        }
        if self.notes_shown(window, cx) {
            let area = self.area_of(Panel::Notes.key(), cx);
            self.close_area(area, window, cx);
        } else {
            self.show_key(&Panel::Notes.key().into(), window, cx);
        }
    }

    pub(super) fn move_item(
        &mut self,
        key: &SharedString,
        panel: bool,
        area: Area,
        onto: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let from = self.area_of(key, cx);
        self.hub
            .update(cx, |hub, cx| hub.arrange(key, panel, area, onto, cx));
        self.redock(key, panel, from, area, window, cx);
    }

    fn redock(
        &mut self,
        key: &str,
        panel: bool,
        from: Area,
        area: Area,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if from != area {
            for known in Area::SHOWN {
                let holds = self.holds_something(known, cx);
                let dock = self.docks.at_mut(known);
                if dock.shows.as_deref() == Some(key) {
                    dock.shows = None;
                }
                if known == from && known != Area::Bottom {
                    dock.open &= holds;
                }
            }
            if area != Area::Hidden && (panel || area != Area::Left) {
                self.open_area(area, window, cx);
                if panel {
                    self.docks.at_mut(area).shows = Some(key.to_string());
                }
            }
        }
        self.rearranged(window, cx);
    }

    pub(super) fn land_item(
        &mut self,
        carried: &CarriedPanel,
        area: Area,
        onto: Option<(&SharedString, bool)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let landing = self.landing.take();
        if carried.key == CUSTOMISE && area != Area::Left {
            return;
        }
        let from = self.area_of(&carried.key, cx);
        let mut beside = onto
            .filter(|&(key, tool)| carried.goes_beside(area, tool) && *key != carried.key)
            .map(|(key, _)| {
                let after = landing.is_some_and(|(known, after)| after && known == *key);
                (key.clone(), after)
            });
        if onto.is_some() && beside.is_none() && from == area {
            return;
        }
        let middle = window.viewport_size().height / 2.;
        let end = match onto {
            Some((key, _)) => self.hub.read(cx).end_of(key),
            None if self.is_tall(cx) && window.mouse_position().x > px(RAIL) => End::Top,
            None if window.mouse_position().y < middle => End::Top,
            None => {
                let [_, below] = self.hub.read(cx).rail();
                let mut below = below.into_iter().map(|item| item.key);
                beside = below
                    .find(|key| area == Area::Left && *key != carried.key)
                    .map(|first| (first, false));
                End::Bottom
            }
        };
        let carried_as = (carried.key.as_ref(), carried.tool);
        let beside = beside.as_ref().map(|(key, after)| (key.as_ref(), *after));
        let (panel, area) = self
            .hub
            .update(cx, |hub, cx| hub.settle(carried_as, area, end, beside, cx));
        self.redock(&carried.key, panel, from, area, window, cx);
    }

    fn is_panel(key: &str) -> bool {
        Panel::of(key).is_some()
    }

    fn every_item(&self, cx: &App) -> Vec<Item> {
        self.offered(self.hub.read(cx).icons(), cx)
    }

    fn shown_or_hidden(
        menu: PopupMenu,
        items: &[(Item, Area)],
        this: &WeakEntity<Self>,
    ) -> PopupMenu {
        items.iter().fold(menu, |menu, (item, area)| {
            let (this, key, area) = (this.clone(), item.key.clone(), *area);
            menu.item(
                PopupMenuItem::new(item.title.clone())
                    .checked(area != Area::Hidden)
                    .on_click(move |_, window, cx| {
                        let next = if area == Area::Hidden {
                            Area::standard(&key)
                        } else {
                            Area::Hidden
                        };
                        this.update(cx, |this, cx| {
                            this.move_item(
                                &key,
                                Self::is_panel(&key),
                                next,
                                Some(&key),
                                window,
                                cx,
                            );
                        })
                        .ok();
                    }),
            )
        })
    }

    fn reset_item(this: &WeakEntity<Self>) -> PopupMenuItem {
        menu_item(
            this,
            "Reset the layout",
            IconName::Undo2,
            Self::reset_layout,
        )
    }

    fn placed_items(&self, cx: &App) -> Vec<(Item, Area)> {
        self.every_item(cx)
            .into_iter()
            .map(|item| {
                let area = self.area_of(&item.key, cx);
                (item, area)
            })
            .collect()
    }

    pub(super) fn show_bar_menu(
        &mut self,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (this, items) = (cx.weak_entity(), self.placed_items(cx));
        let menu = PopupMenu::build(window, cx, move |menu, _, _| {
            Self::shown_or_hidden(menu.min_w(px(200.)), &items, &this)
                .separator()
                .item(Self::reset_item(&this))
        });
        self.show_menu(at, menu, window, cx);
    }

    fn show_adding_menu(
        &mut self,
        area: Area,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (this, items) = (cx.weak_entity(), self.placed_items(cx));
        let hub = self.hub.clone();
        let menu = PopupMenu::build(window, cx, move |menu, _, cx| {
            let others = items
                .into_iter()
                .filter(|(item, from)| *from != area && item.key != CUSTOMISE);
            others.fold(menu.min_w(px(200.)), |menu, (item, _)| {
                menu.item(menu_item(
                    &this,
                    item.title,
                    hub.read(cx).bar_icon(item.icon, 14.),
                    move |this, window, cx| {
                        let panel = Self::is_panel(&item.key);
                        this.move_item(&item.key, panel, area, None, window, cx);
                    },
                ))
            })
        });
        self.show_menu(at, menu, window, cx);
    }

    pub(super) fn close_what_is_gone(&mut self, cx: &App) {
        let panels = self.hub.read(cx).panels();
        for area in Area::SHOWN {
            let dock = self.docks.at_mut(area);
            if dock
                .shows
                .as_ref()
                .is_some_and(|shows| !panels.iter().any(|panel| panel.key == *shows))
            {
                dock.shows = None;
                dock.open = false;
            }
        }
    }

    pub(super) fn reset_layout(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.hub.update(cx, |hub, cx| hub.reset_arrangement(cx));
        self.docks = Docks::standard();
        self.focus_active(window, cx);
        self.rearranged(window, cx);
    }

    pub(super) fn new_bottom_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let folder = self.desk.read(cx).folder.clone();
        let (view, subscription) = self.make(Open::Shell(folder), window, cx);
        let id = self.insert(BOTTOM, view, subscription, None, cx);
        self.activate(Some(id), window, cx);
    }

    fn item_menu(
        &self,
        key: SharedString,
        on_the_bar: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<PopupMenu> {
        let this = cx.weak_entity();
        let here = self.area_of(&key, cx);
        let other_end = on_the_bar.then(|| match self.hub.read(cx).end_of(&key) {
            End::Top => (
                End::Bottom,
                "Move to bottom icons",
                IconName::ArrowDownToLine,
            ),
            End::Bottom => (End::Top, "Move to top icons", IconName::ArrowUpToLine),
        });
        let items = self.placed_items(cx);
        PopupMenu::build(window, cx, move |menu, window, cx| {
            let mut menu = menu.min_w(px(200.));
            if let Some((end, label, glyph)) = other_end {
                let key = key.clone();
                menu = menu.item(menu_item(&this, label, glyph, move |this, _, cx| {
                    this.hub.update(cx, |hub, cx| hub.put_at(&key, end, cx));
                }));
            }
            let menu = [
                (Area::Left, "Move to the left", IconName::PanelLeft),
                (Area::Right, "Move to the right", IconName::PanelRight),
                (Area::Bottom, "Move to the bottom", IconName::PanelBottom),
                (Area::Hidden, "Hide", IconName::EyeOff),
            ]
            .into_iter()
            .filter(|(area, ..)| *area != here && (key != CUSTOMISE || *area == Area::Hidden))
            .fold(menu, |menu, (area, label, glyph)| {
                let key = key.clone();
                menu.item(menu_item(&this, label, glyph, move |this, window, cx| {
                    let panel = Self::is_panel(&key);
                    this.move_item(&key, panel, area, Some(&key), window, cx);
                }))
            });
            let listed = this.clone();
            menu.separator()
                .submenu_with_icon(
                    Some(icon(IconName::Eye, 14.)),
                    "Show or hide",
                    window,
                    cx,
                    move |menu, _, _| Self::shown_or_hidden(menu, &items, &listed),
                )
                .item(Self::reset_item(&this))
        })
    }

    pub(super) fn movable(
        &self,
        button: Stateful<Div>,
        item: &Item,
        area: Area,
        tool: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let carried = CarriedPanel {
            key: item.key.clone(),
            title: item.title.clone(),
            panel: Self::is_panel(&item.key),
            tool,
        };
        let [onto, menu, over, passed] = [(); 4].map(|()| item.key.clone());
        let after = self.landing == Some((item.key.clone(), true));
        let line = ink(cx).text;
        let across = area != Area::Left;
        button
            .on_drag(carried, |carried, _, _, cx| cx.new(|_| carried.clone()))
            .on_drag_move(
                cx.listener(move |this, event: &DragMoveEvent<CarriedPanel>, _, cx| {
                    let (spot, middle) = (event.event.position, event.bounds.center());
                    if !event.bounds.contains(&spot) {
                        return;
                    }
                    let after = if across {
                        spot.x >= middle.x
                    } else {
                        spot.y >= middle.y
                    };
                    let landing = Some((passed.clone(), after));
                    if this.landing != landing {
                        this.landing = landing;
                        cx.notify();
                    }
                }),
            )
            .drag_over::<CarriedPanel>(move |style, carried, _, _| {
                if carried.key == over || !carried.goes_beside(area, tool) {
                    return style;
                }
                let style = style.border_color(line);
                match (across, after) {
                    (false, false) => style.border_t_2(),
                    (false, true) => style.border_b_2(),
                    (true, false) => style.border_l_2(),
                    (true, true) => style.border_r_2(),
                }
            })
            .on_drop(
                cx.listener(move |this, carried: &CarriedPanel, window, cx| {
                    this.land_item(carried, area, Some((&onto, tool)), window, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    let menu = this.item_menu(menu.clone(), area == Area::Left, window, cx);
                    this.show_menu(event.position, menu, window, cx);
                }),
            )
            .when(item.key == Panel::Groups.key(), |this| {
                this.on_drag_move(cx.listener(
                    |this, event: &DragMoveEvent<Dragged>, window, cx| {
                        if event.bounds.contains(&event.event.position)
                            && !this.shows(Panel::Groups.key(), window, cx)
                        {
                            this.show_panel(Panel::Groups, window, cx);
                        }
                    },
                ))
            })
    }

    pub(super) fn active_page(&self, cx: &App) -> Option<SharedString> {
        Some(match self.view(self.active()?)? {
            View::Web(view) => {
                let url = view.read(cx).url.clone();
                self.hub
                    .read(cx)
                    .active_mods()
                    .flat_map(|(found, manifest)| {
                        manifest
                            .pages
                            .iter()
                            .enumerate()
                            .map(|(at, page)| (ModPart::Page.key(&found.id, at), page.url.clone()))
                    })
                    .find(|(_, page)| url.starts_with(page))
                    .map_or_else(|| "web".into(), |(key, _)| key)
            }
            View::Strata(_) => "strata".into(),
            View::Table(_) => "table".into(),
            View::SharedPage(view) => view.read(cx).key.clone(),
            View::Usage(_) => "usage".into(),
            View::Preferences(_) => "settings".into(),
            View::Customise(_) => "customise".into(),
            _ => return None,
        })
    }

    pub(super) fn badge(&self, key: &str, cx: &App) -> Option<Div> {
        let ink = ink(cx);
        match key {
            "sessions" => match self.count(Activity::NeedsYou, cx) {
                0 => None,
                calling => Some(
                    div()
                        .absolute()
                        .rounded_full()
                        .flex()
                        .justify_center()
                        .min_w(px(15.))
                        .px(px(3.))
                        .bg(ink.warning)
                        .text_size(px(11.))
                        .line_height(px(15.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(ink.background)
                        .child(calling.to_string()),
                ),
            },
            "table" => {
                let hub = self.hub.read(cx);
                let sight = self.desk.read(cx).sight(hub).of(Shared::Table);
                let mut here = hub.gatherings(sight);
                here.any(|gathering| !gathering.over).then(|| {
                    div()
                        .absolute()
                        .size(px(7.))
                        .rounded_full()
                        .border_1()
                        .border_color(ink.surface)
                        .bg(ink.text)
                })
            }
            _ => None,
        }
    }

    pub(super) fn count(&self, activity: Activity, cx: &App) -> usize {
        let hub = self.hub.read(cx);
        let sight = self.desk.read(cx).sight(hub);
        let live = hub.live.sessions.iter();
        live.filter(|session| {
            session.activity == activity && sight.calls(&session.id, session.cwd.as_deref())
        })
        .count()
    }

    fn headings(&mut self, area: Area, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let ink = ink(cx);
        let (chosen, page) = (self.chosen(area, cx), self.active_page(cx));
        let hub = self.hub.read(cx);
        let panels = self.offered(hub.panels_in(area), cx);
        let panels = panels.into_iter().map(|item| (item, false));
        let tools = self.offered(hub.tools_in(area), cx);
        let tools = tools.into_iter().map(|item| (item, true));
        panels
            .chain(tools)
            .collect::<Vec<_>>()
            .into_iter()
            .map(|(item, tool)| {
                let shown = if tool { &page } else { &chosen };
                let on = shown.as_ref() == Some(&item.key);
                let (key, title) = (item.key.clone(), item.title.clone());
                let badge = self.badge(&item.key, cx);
                let button = div()
                    .id(SharedString::from(format!("heading-{}", item.key)))
                    .pressable(item.title.clone(), ink)
                    .aria_toggled(on.into())
                    .relative()
                    .size(px(28.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(corner(7.))
                    .cursor_pointer()
                    .text_color(if on { ink.text } else { ink.muted })
                    .when(on, |this| this.bg(ink.overlay))
                    .hover(|style| style.text_color(ink.text))
                    .child(self.hub.read(cx).bar_icon(item.icon, 15.))
                    .children(badge.map(|badge| badge.top(px(3.)).right(px(3.))))
                    .tooltip(move |window, cx| Tooltip::new(title.clone()).build(window, cx))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if tool {
                            this.pressed(&key, window, cx);
                        } else {
                            this.show_key(&key, window, cx);
                        }
                    }));
                self.movable(button, &item, area, tool, cx)
                    .into_any_element()
            })
            .collect()
    }

    fn lands_in(&self, area: Area, id: &'static str, cx: &mut Context<Self>) -> Stateful<Div> {
        let ink = ink(cx);
        let hub = self.hub.clone();
        let (shade, line) = (ink.text.opacity(0.09), ink.text.opacity(0.45));
        div()
            .id(id)
            .rounded(corner(9.))
            .border_2()
            .border_dashed()
            .border_color(ink.outline_strong)
            .drag_over::<CarriedPanel>(move |style, carried, _, cx| {
                if hub.read(cx).custom().area(&carried.key) == area {
                    style
                } else {
                    style.bg(shade).border_color(line)
                }
            })
            .on_drop(
                cx.listener(move |this, carried: &CarriedPanel, window, cx| {
                    if this.area_of(&carried.key, cx) != area {
                        this.land_item(carried, area, None, window, cx);
                    }
                }),
            )
    }

    fn panel_body(&mut self, area: Area, key: &SharedString, cx: &mut Context<Self>) -> Div {
        let panel = self.panel_view(key, cx);
        let is_tall = self.is_tall(cx);
        let holder = self.pointed_at(key, div().size_full(), cx);
        self.takes_panels(area, holder, cx)
            .overflow_hidden()
            .children(panel.map(|panel| {
                let holder = div().size_full().child(panel);
                let id = SharedString::from(key.to_string());
                match area {
                    _ if is_tall => rise(id, 0, holder).into_any_element(),
                    Area::Left => slide_in(id, -SHIFT, holder).into_any_element(),
                    Area::Right => slide_in(id, SHIFT, holder).into_any_element(),
                    Area::Bottom | Area::Hidden => rise(id, 0, holder).into_any_element(),
                }
            }))
    }

    fn takes_panels(&self, area: Area, holder: Div, cx: &mut Context<Self>) -> Div {
        let carried = self.carrying == Some(Carrying::Item);
        holder.relative().overflow_hidden().when(carried, |this| {
            this.child(deferred(
                self.lands_in(area, "lands-here", cx)
                    .absolute()
                    .inset_1()
                    .border_color(transparent_black()),
            ))
        })
    }

    fn nothing_here(&self, area: Area, cx: &mut Context<Self>) -> Div {
        empty(
            if area == Area::Left {
                IconName::PanelLeft
            } else {
                IconName::PanelRight
            },
            "Nothing here yet",
            "Add a panel, or drag one here.",
            Some(
                Button::new("first-panel-here")
                    .small()
                    .label("Add a panel")
                    .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                        this.show_adding_menu(area, event.position(), window, cx);
                    }))
                    .into_any_element(),
            ),
            cx,
        )
    }

    fn side(&mut self, area: Area, width: f32, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let tops_window = area == Area::Left && !self.has_switcher(cx) && !self.is_tall(cx);
        let headings = (area != Area::Left).then(|| {
            let last = self.lands_in(area, "after-headings", cx);
            h_flex()
                .h(px(HEADING))
                .flex_shrink_0()
                .px_2()
                .gap_1()
                .border_b_1()
                .border_color(ink.outline)
                .children(self.headings(area, cx))
                .child(last.flex_1().h(px(24.)).border_color(transparent_black()))
                .child(
                    tool("add-here", IconName::Plus, "Add to this side").on_click(cx.listener(
                        move |this, event: &ClickEvent, window, cx| {
                            this.show_adding_menu(area, event.position(), window, cx);
                        },
                    )),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, event: &MouseDownEvent, window, cx| {
                        this.show_bar_menu(event.position, window, cx);
                    }),
                )
        });
        let body = match self.chosen(area, cx) {
            Some(key) => self.panel_body(area, &key, cx),
            None => {
                let nothing = self.nothing_here(area, cx);
                self.takes_panels(area, div().size_full(), cx)
                    .child(nothing)
            }
        };
        v_flex()
            .w(px(width))
            .h_full()
            .flex_shrink_0()
            .overflow_hidden()
            .bg(ink.surface)
            .children(headings)
            .child(div().flex_1().min_h_0().child(body))
            .when(tops_window, |this| {
                this.relative().child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .w(px(width * 0.3))
                        .h(px(HEADING))
                        .window_control_area(WindowControlArea::Drag),
                )
            })
    }

    fn below(
        &mut self,
        height: f32,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let ink = ink(cx);
        let chosen = self.chosen(Area::Bottom, cx);
        let headings = self.headings(Area::Bottom, cx);
        let icons = if headings.is_empty() {
            0.
        } else {
            headings.len() as f32 * 32. + 9.
        };
        let tabs = self.lower_strip(BOTTOM, (width - icons).max(0.), window, cx);
        let body = match &chosen {
            Some(key) => self.panel_body(Area::Bottom, key, cx),
            None => {
                let tabs = self.body(BOTTOM, window, cx);
                self.takes_panels(Area::Bottom, div().size_full(), cx)
                    .child(tabs.capture_any_mouse_down(cx.listener(|this, _, _, cx| {
                        this.focus_pane(BOTTOM, cx);
                    })))
            }
        };
        v_flex()
            .h(px(height))
            .w_full()
            .flex_shrink_0()
            .overflow_hidden()
            .child(
                h_flex()
                    .flex_shrink_0()
                    .items_stretch()
                    .when(icons > 0., |this| {
                        this.child(
                            h_flex()
                                .w(px(icons))
                                .flex_shrink_0()
                                .pl_1()
                                .gap_1()
                                .bg(ink.surface)
                                .border_b_1()
                                .border_r_1()
                                .border_color(ink.outline)
                                .children(headings),
                        )
                    })
                    .child(div().flex_1().min_w_0().child(tabs)),
            )
            .child(div().flex_1().min_h_0().child(body))
    }

    pub(super) fn no_terminal(&self, cx: &mut Context<Self>) -> Div {
        empty(
            IconName::SquareTerminal,
            "No terminal here",
            "Start a terminal or drag a tab here.",
            Some(
                Button::new("first-bottom-terminal")
                    .small()
                    .label("New terminal here")
                    .on_click(dispatches(NewBottomTerminal))
                    .into_any_element(),
            ),
            cx,
        )
    }

    fn divider(&self, edge: Edge, open: bool, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let across = edge.across();
        let line = if open { 1. } else { CLOSED_EDGE };
        let name = SharedString::from(format!("edge-{}", edge.name()));
        let handle = div()
            .id(name.clone())
            .group(name.clone())
            .absolute()
            .occlude()
            .flex()
            .justify_center()
            .items_center()
            .map(|this| {
                if across {
                    this.top_0()
                        .bottom_0()
                        .left(px(line / 2. - 3.5))
                        .w(px(7.))
                        .cursor_col_resize()
                } else {
                    this.left_0()
                        .right_0()
                        .top(px(line / 2. - 3.5))
                        .h(px(7.))
                        .cursor_row_resize()
                }
            })
            .child(sliver(across, 2.).group_hover(name, |style| style.bg(ink.muted)))
            .on_drag(edge, |edge, _, _, cx| cx.new(|_| *edge))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                if event.click_count() == 2 && open {
                    let is_tall = this.is_tall(cx);
                    let stacked = &mut this.docks.stacked;
                    match edge {
                        Edge::Band(_) => stacked.band = None,
                        Edge::Middle => stacked.left_share = None,
                        Edge::Of(Area::Bottom) if is_tall => stacked.bottom = None,
                        Edge::Of(area) => this.docks.at_mut(area).size = None,
                    }
                    this.rearranged(window, cx);
                }
            }));
        sliver(across, line)
            .relative()
            .flex_shrink_0()
            .when(open, |this| this.bg(ink.outline))
            .child(deferred(handle))
    }

    fn drop_below(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let ink = ink(cx);
        let (shade, line) = (ink.text.opacity(0.09), ink.text.opacity(0.45));
        div()
            .id("drop-below")
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .rounded(corner(9.))
            .border_2()
            .border_dashed()
            .border_color(ink.outline_strong)
            .bg(ink.surface)
            .text_size(px(12.))
            .text_color(ink.muted)
            .child("Bottom")
            .drag_over::<Dragged>(move |style, _, _, _| style.bg(shade).border_color(line))
            .on_drop(cx.listener(|this, dragged: &Dragged, window, cx| {
                this.aim = Some(Aim::Strip {
                    pane: BOTTOM,
                    at: this.bottom.tabs.len(),
                });
                this.land_aimed(&dragged.load, window, cx);
            }))
    }

    pub(super) fn docked(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let is_tall = self.is_tall(cx);
        let Placed {
            sizes: [left, right, bottom],
            band,
        } = self.places(window, cx);
        let [has_left, has_right] =
            [Area::Left, Area::Right].map(|area| self.holds_something(area, cx));
        let carrying = self
            .carrying
            .filter(|&carried| carried != Carrying::Edge && cx.has_active_drag());
        let width = if self.area.w > 0. {
            self.area.w
        } else {
            f32::from(window.viewport_size().width)
                - RAIL
                - if is_tall {
                    0.
                } else {
                    left.unwrap_or_default() + right.unwrap_or_default()
                }
        };
        let beside = f32::from(window.viewport_size().width)
            - RAIL
            - match left {
                _ if is_tall => 0.,
                Some(left) => left + 1.,
                None if has_left => CLOSED_EDGE,
                None => 0.,
            };
        let title_bar = self.title_bar(beside, window, cx);
        let rail = v_flex()
            .h_full()
            .w(px(RAIL))
            .flex_shrink_0()
            .bg(ink(cx).surface)
            .child(
                div()
                    .border_r_1()
                    .border_color(ink(cx).outline)
                    .child(self.overview_button(cx)),
            )
            .child(self.rail(window, cx));
        let left = left.map(|width| self.side(Area::Left, width, cx));
        let content = self.content(window, cx);
        let bottom = bottom.map(|height| self.below(height, width, window, cx));
        let right = right.map(|width| self.side(Area::Right, width, cx));
        let zone = |area: Area, this: &Self, cx: &mut Context<Self>| {
            this.lands_in(area, "closed-area", cx)
                .absolute()
                .occlude()
                .bg(ink(cx).surface)
        };
        let [left_open, right_open] = [&left, &right].map(Option::is_some);
        let below_is_closed = bottom.is_none();
        let lifted = if is_tall && band == 0. { 48. } else { 4. };
        let center = v_flex()
            .relative()
            .flex_1()
            .min_w_0()
            .map(|this| match is_tall {
                true => this.min_h_0(),
                false => this.h_full(),
            })
            .child(div().flex_1().min_h_0().child(content))
            .child(self.divider(Edge::Of(Area::Bottom), !below_is_closed, cx))
            .children(bottom)
            .when(below_is_closed && carrying.is_some(), |this| {
                let place = match carrying {
                    Some(Carrying::Item) => zone(Area::Bottom, self, cx),
                    _ => self.drop_below(cx).absolute(),
                };
                this.child(fade(
                    "drop-below",
                    place.left_1().right_1().bottom(px(lifted)).h(px(40.)),
                ))
            });
        let panels = carrying == Some(Carrying::Item);
        let left_zone =
            (panels && !left_open).then(|| zone(Area::Left, self, cx).left(px(RAIL + 2.)));
        let right_zone = (panels && !right_open).then(|| zone(Area::Right, self, cx).right_1());
        let place = |zone: Stateful<Div>, top: f32| match (is_tall, band > 0.) {
            (false, _) => zone.top(px(top)).bottom_1().w(px(44.)),
            (true, true) => zone.bottom_1().h(px(band - 8.)).w(px(44.)),
            (true, false) => {
                zone.bottom_1()
                    .h(px(40.))
                    .w(px(
                        (f32::from(window.viewport_size().width) - RAIL) / 2. - 6.
                    ))
            }
        };
        let left_zone = left_zone.map(|zone| place(zone, 4.));
        let right_zone = right_zone.map(|zone| place(zone, HEADING + 4.));
        let mut inside = v_flex().flex_1().min_w_0().h_full().child(title_bar);
        let mut before = Vec::new();
        if is_tall {
            let sides = if band > 0. {
                [left_open, right_open]
            } else {
                [has_left, has_right && !has_left]
            };
            inside = inside
                .child(center)
                .when(sides.contains(&true), |this| {
                    this.child(self.divider(Edge::Band(sides), band > 0., cx))
                })
                .when(band > 0., |this| {
                    this.child(
                        h_flex()
                            .h(px(band))
                            .flex_shrink_0()
                            .items_stretch()
                            .children(left)
                            .when(left_open && right_open, |this| {
                                this.child(self.divider(Edge::Middle, true, cx))
                            })
                            .children(right),
                    )
                });
        } else {
            before.extend(left.map(IntoElement::into_any_element));
            if has_left || left_open {
                let edge = self.divider(Edge::Of(Area::Left), left_open, cx);
                before.push(edge.into_any_element());
            }
            inside = inside.child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_stretch()
                    .child(center)
                    .when(has_right || right_open, |this| {
                        this.child(self.divider(Edge::Of(Area::Right), right_open, cx))
                    })
                    .children(right),
            );
        }
        h_flex()
            .id("docked")
            .relative()
            .flex_1()
            .min_h_0()
            .items_stretch()
            .on_drag_move(
                cx.listener(|this, event: &DragMoveEvent<Edge>, window, cx| {
                    let edge = *event.drag(cx);
                    let spot = event.event.position - event.bounds.origin;
                    let below = f32::from(event.bounds.size.height - spot.y);
                    let area = match edge {
                        Edge::Of(area) => area,
                        Edge::Band([true, _]) | Edge::Middle => Area::Left,
                        Edge::Band(_) => Area::Right,
                    };
                    let was = this.docks.at(area).open;
                    match edge {
                        Edge::Band(sides) => this.docks.band_dragged_to(sides, below),
                        Edge::Middle => {
                            let room = f32::from(event.bounds.size.width) - RAIL;
                            let width = f32::from(spot.x) - RAIL;
                            this.docks.band_shared_at(width, room);
                        }
                        Edge::Of(Area::Bottom) if this.is_tall(cx) => {
                            let band = this.places(window, cx).band;
                            this.docks.bottom_dragged_to(below - band);
                        }
                        Edge::Of(area) => {
                            let size = match area {
                                Area::Left => f32::from(spot.x) - RAIL,
                                Area::Right => f32::from(event.bounds.size.width - spot.x),
                                Area::Bottom | Area::Hidden => below,
                            };
                            this.docks.dragged_to(area, size);
                        }
                    }
                    if !was && this.docks.at(area).open {
                        this.open_area(area, window, cx);
                    }
                    this.carrying = Some(Carrying::Edge);
                    cx.notify();
                }),
            )
            .child(rail)
            .children(before)
            .child(inside)
            .children(left_zone)
            .children(right_zone)
    }

    pub(super) fn area_buttons(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let [left, right, bottom] = self.sizes(window, cx).map(|size| size.is_some());
        let custom = &self.hub.read(cx).settings.custom;
        let button = |id: &'static str, glyph, action: &str, what: &str| {
            let keys = SHORTCUTS
                .iter()
                .find(|shortcut| shortcut.action == action)
                .and_then(|shortcut| custom::keys_of(shortcut, custom).into_iter().next());
            let tip = match keys {
                Some(keys) => format!("{what} ({})", spelled(&keys)),
                None => what.to_owned(),
            };
            tool(id, glyph, "")
                .tooltip(tip.clone())
                .accessibility_label(tip)
        };
        let layouts = button(
            "layouts-button",
            IconName::LayoutGrid,
            "lattice::SwitchWorkspace",
            "Switch every tab and pane at once",
        )
        .on_click(cx.listener(|this, _, window, cx| this.show_layouts(window, cx)));
        let sides = [
            (
                (Area::Left, left, IconName::PanelLeft),
                ("lattice::TogglePanel", "Show or hide the left side"),
            ),
            (
                (Area::Bottom, bottom, IconName::PanelBottom),
                ("lattice::ToggleBottom", "Show or hide the bottom area"),
            ),
            (
                (Area::Right, right, IconName::PanelRight),
                ("lattice::ToggleRight", "Show or hide the right side"),
            ),
        ]
        .map(|((area, open, glyph), (action, what))| {
            button(area.name(), glyph, action, what)
                .selected(open)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.toggle_area(area, window, cx);
                }))
        });
        h_flex().h_full().occlude().children(
            [layouts]
                .into_iter()
                .chain(sides)
                .map(|button| div().w(px(26.)).flex().justify_center().child(button)),
        )
    }
}

fn spelled(keys: &str) -> String {
    keys.split('-')
        .map(|key| {
            let mut letters = key.chars();
            letters
                .next()
                .map(|first| first.to_uppercase().chain(letters).collect::<String>())
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join("+")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::{Agent, Origin, SessionRecord};
    use crate::custom::Custom;
    use crate::docks::Dock;
    use crate::settings::{Settings, State};
    use crate::tall::WindowLayout;
    use crate::theme;
    use crate::ui::shared_mods::tests::{asked, dice, hears_of};
    use crate::ui::{Hub, Paths};
    use gpui_kit::component::Root;
    use gpui_kit::{Modifiers, TestAppContext, VisualTestContext};
    use graphite_mods::Listed;
    use std::path::{Path, PathBuf};
    use std::prelude::v1::test;
    use std::time::{Duration, Instant};

    fn folder(name: &str, cx: &mut TestAppContext) -> PathBuf {
        cx.executor().allow_parking();
        let folder =
            std::env::temp_dir().join(format!("lattice-docks-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::init(Default::default(), cx);
            crate::ui::bind_keys(cx);
        });
        folder
    }

    fn open(
        folder: &Path,
        settings: Settings,
        state: State,
        cx: &mut TestAppContext,
    ) -> (Entity<Workspace>, VisualTestContext) {
        let paths = Paths {
            home: folder.to_owned(),
            beacon: folder.join("beacon"),
            data: folder.to_owned(),
            settings: folder.join("settings.json"),
            state: folder.join("state.json"),
        };
        let mut workspace = None;
        let (_, window) = cx.add_window_view(|window, cx| {
            let hub = cx.new(|cx| Hub::new(paths, settings, state, false, false, cx));
            let view = cx.new(|cx| Workspace::new(hub, window, cx));
            workspace = Some(view.clone());
            Root::new(view, window, cx)
        });
        window.simulate_resize(size(px(1_360.), px(860.)));
        window.run_until_parked();
        (workspace.unwrap(), window.clone())
    }

    impl Workspace {
        fn move_panel(
            &mut self,
            key: &SharedString,
            area: Area,
            onto: Option<&str>,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) {
            self.move_item(key, true, area, onto, window, cx);
        }
    }

    fn quiet() -> Settings {
        Settings {
            strata_url: "none".to_owned(),
            custom: Custom {
                off: ["scripts".to_owned()].into(),
                ..Custom::before_mods()
            },
            ..Settings::default()
        }
    }

    fn close(workspace: Entity<Workspace>, mut window: VisualTestContext) {
        drop(workspace);
        window.update(|window, _| window.remove_window());
        window.run_until_parked();
    }

    fn remove(folder: PathBuf) {
        let started = Instant::now();
        while std::fs::remove_dir_all(&folder).is_err() {
            assert!(started.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn drag(window: &mut VisualTestContext, from: (f32, f32), to: (f32, f32)) {
        let at = |(x, y): (f32, f32)| point(px(x), px(y));
        let none = Modifiers::default();
        window.simulate_mouse_down(at(from), MouseButton::Left, none);
        window.simulate_mouse_move(at((from.0 + 12., from.1)), MouseButton::Left, none);
        window.run_until_parked();
        window.simulate_mouse_move(at(to), MouseButton::Left, none);
        window.run_until_parked();
        window.simulate_mouse_move(at(to), MouseButton::Left, none);
        window.run_until_parked();
    }

    fn release(window: &mut VisualTestContext, at: (f32, f32)) {
        window.simulate_mouse_up(
            point(px(at.0), px(at.1)),
            MouseButton::Left,
            Modifiers::default(),
        );
        window.run_until_parked();
    }

    #[gpui_kit::test]
    fn a_widget_of_a_shared_mod_is_a_panel_while_the_mod_is_on(cx: &mut TestAppContext) {
        let folder = folder("shared", cx);
        let (workspace, mut window) = open(&folder, quiet(), State::default(), cx);
        let shared = workspace.read_with(&window, |this, cx| this.hub.read(cx).shared.clone());
        let lists = |mods: Vec<Listed>, window: &mut VisualTestContext| {
            shared.update(window, |shared, cx| hears_of(shared, mods, cx));
            window.run_until_parked();
        };
        lists(vec![dice()], &mut window);
        let key = SharedString::from(Part::Widget.key("dice", "last"));
        workspace.update_in(&mut window, |this, window, cx| {
            let sheet = Open::Sheet {
                key: key.clone(),
                with: Some("four".into()),
            };
            this.open(sheet, window, cx);
        });
        window.run_until_parked();
        let is_shown = |window: &mut VisualTestContext| {
            workspace.update_in(window, |this, window, cx| {
                Area::SHOWN
                    .into_iter()
                    .any(|area| this.shown_in(area, window, cx).as_ref() == Some(&key))
            })
        };
        assert!(is_shown(&mut window));
        let sent = shared.read_with(&window, |shared, _| asked(shared));
        assert_eq!(sent.last().unwrap().1["with"], "four");
        lists(
            vec![Listed {
                on: false,
                ..dice()
            }],
            &mut window,
        );
        assert!(!is_shown(&mut window));
        drop(shared);
        close(workspace, window);
        remove(folder);
    }

    #[gpui_kit::test]
    fn a_page_of_a_shared_mod_is_a_tab_while_the_mod_is_on(cx: &mut TestAppContext) {
        let folder = folder("shared-page", cx);
        let (workspace, mut window) = open(&folder, quiet(), State::default(), cx);
        let shared = workspace.read_with(&window, |this, cx| this.hub.read(cx).shared.clone());
        let lists = |mods: Vec<Listed>, window: &mut VisualTestContext| {
            shared.update(window, |shared, cx| hears_of(shared, mods, cx));
            window.run_until_parked();
        };
        lists(vec![dice()], &mut window);
        let key = SharedString::from(Part::Widget.key("dice", "all"));
        workspace.update_in(&mut window, |this, window, cx| {
            this.open(Open::SharedPage(key.clone()), window, cx);
            this.open(Open::SharedPage(key.clone()), window, cx);
            let sheet = Open::Sheet {
                key: key.clone(),
                with: Some("four".into()),
            };
            this.open(sheet, window, cx);
        });
        window.run_until_parked();
        let pages = |window: &mut VisualTestContext| {
            workspace.update_in(window, |this, window, cx| {
                assert!(!this.shows(&key, window, cx));
                let pages = this.tabs.iter();
                pages
                    .filter(|tab| matches!(tab.view, View::SharedPage(_)))
                    .count()
            })
        };
        assert_eq!(pages(&mut window), 1);
        let sent = shared.read_with(&window, |shared, _| asked(shared));
        assert_eq!(sent.last().unwrap().1["with"], "four");
        lists(
            vec![Listed {
                on: false,
                ..dice()
            }],
            &mut window,
        );
        assert_eq!(pages(&mut window), 0);
        drop(shared);
        close(workspace, window);
        remove(folder);
    }

    #[gpui_kit::test]
    fn panels_move_between_areas_and_are_saved(cx: &mut TestAppContext) {
        let folder = folder("panels", cx);
        let state = State {
            docks: Some(Docks {
                left: Dock {
                    open: true,
                    shows: Some("git".to_owned()),
                    size: None,
                },
                right: Dock {
                    open: true,
                    ..Dock::default()
                },
                ..Docks::default()
            }),
            folder: Some(folder.clone()),
            ..State::default()
        };
        let (workspace, mut window) = open(&folder, quiet(), state, cx);
        let shown = |area, window: &mut VisualTestContext| {
            workspace.update_in(window, |this, window, cx| this.shown_in(area, window, cx))
        };
        assert_eq!(shown(Area::Left, &mut window).as_deref(), Some("git"));
        assert_eq!(shown(Area::Right, &mut window).as_deref(), Some("notes"));
        assert_eq!(shown(Area::Bottom, &mut window), None);
        workspace.update_in(&mut window, |this, window, cx| {
            this.move_panel(&"git".into(), Area::Right, Some("notes"), window, cx);
            this.move_panel(&"groups".into(), Area::Bottom, None, window, cx);
            this.move_panel(&"files".into(), Area::Hidden, None, window, cx);
        });
        window.run_until_parked();
        assert_eq!(shown(Area::Left, &mut window).as_deref(), Some("sessions"));
        assert_eq!(shown(Area::Right, &mut window).as_deref(), Some("git"));
        assert_eq!(shown(Area::Bottom, &mut window).as_deref(), Some("groups"));
        let (settings, state) = workspace.read_with(&window, |this, cx| {
            let hub = this.hub.read(cx);
            let keys = |area| {
                hub.panels_in(area)
                    .into_iter()
                    .map(|item| item.key.to_string())
                    .collect::<Vec<_>>()
            };
            assert_eq!(keys(Area::Left), ["sessions", "search"]);
            assert_eq!(keys(Area::Right), ["notes", "git"]);
            assert_eq!(keys(Area::Hidden), ["files"]);
            (hub.settings.clone(), hub.state.clone())
        });
        close(workspace, window);
        let (workspace, mut window) = open(&folder, settings, state, cx);
        workspace.update_in(&mut window, |this, window, cx| {
            assert_eq!(this.shown_panels(window, cx), ["sessions", "git", "groups"]);
            this.show_panel(Panel::Files, window, cx);
        });
        window.run_until_parked();
        workspace.update_in(&mut window, |this, window, cx| {
            assert!(this.shows("files", window, cx));
            this.reset_layout(window, cx);
        });
        window.run_until_parked();
        workspace.update_in(&mut window, |this, window, cx| {
            assert_eq!(this.shown_panels(window, cx), ["sessions"]);
            assert!(this.hub.read(cx).settings.custom.areas.is_empty());
            assert!(this.hub.read(cx).settings.custom.rail.is_empty());
        });
        close(workspace, window);
        remove(folder);
    }

    #[gpui_kit::test]
    fn a_panel_is_dragged_from_the_rail_and_escape_leaves_it_where_it_was(cx: &mut TestAppContext) {
        let folder = folder("drag", cx);
        let state = State {
            docks: Some(Docks::standard()),
            ..State::default()
        };
        let (workspace, mut window) = open(&folder, quiet(), state, cx);
        let area = |key: &'static str, window: &mut VisualTestContext| {
            workspace.read_with(window, |this, cx| this.area_of(key, cx))
        };
        let git = (22., 36. + 8. + 3. * 38. + 17.);
        let right = (1_340., 400.);
        drag(&mut window, git, right);
        window.simulate_keystrokes("escape");
        window.run_until_parked();
        release(&mut window, right);
        assert_eq!(area("git", &mut window), Area::Left);
        drag(&mut window, git, right);
        release(&mut window, right);
        assert_eq!(area("git", &mut window), Area::Right);
        let sessions = (22., 36. + 8. + 17.);
        let groups = (22., 36. + 8. + 3. * 38. + 17.);
        drag(&mut window, sessions, groups);
        release(&mut window, groups);
        workspace.read_with(&window, |this, cx| {
            let left = this.hub.read(cx).panels_in(Area::Left);
            let keys = left
                .iter()
                .map(|item| item.key.as_ref())
                .collect::<Vec<_>>();
            assert_eq!(keys, ["files", "search", "groups", "sessions"]);
        });
        let edge = (344., 400.);
        let wider = (444., 400.);
        drag(&mut window, edge, wider);
        release(&mut window, wider);
        workspace.read_with(&window, |this, cx| {
            let saved = this.hub.read(cx).state.docks.as_ref().unwrap();
            assert_eq!(saved.left.size, this.docks.left.size);
            assert!(saved.left.size.is_some_and(|size| size > 380.));
        });
        close(workspace, window);
        remove(folder);
    }

    fn keys(items: Vec<Item>) -> Vec<String> {
        items.into_iter().map(|item| item.key.to_string()).collect()
    }

    #[gpui_kit::test]
    fn every_icon_moves_to_another_side_and_hides(cx: &mut TestAppContext) {
        let folder = folder("icons", cx);
        let (workspace, mut window) = open(&folder, quiet(), State::default(), cx);
        workspace.update_in(&mut window, |this, window, cx| {
            let tools = |this: &Workspace, area, cx: &App| keys(this.hub.read(cx).tools_in(area));
            let standard = ["web", "strata", "notes", "table", "usage"];
            assert_eq!(tools(this, Area::Left, cx), standard);
            this.move_item(&"usage".into(), false, Area::Right, None, window, cx);
            assert_eq!(tools(this, Area::Left, cx), standard[..4]);
            assert_eq!(tools(this, Area::Right, cx), ["usage"]);
            assert_eq!(
                this.shown_in(Area::Right, window, cx).as_deref(),
                Some("notes")
            );
            let hide = |this: &mut Workspace,
                        key: &'static str,
                        area,
                        window: &mut Window,
                        cx: &mut Context<Workspace>| {
                this.move_item(
                    &key.into(),
                    Workspace::is_panel(key),
                    area,
                    Some(key),
                    window,
                    cx,
                );
            };
            hide(this, "notes", Area::Hidden, window, cx);
            assert_eq!(tools(this, Area::Left, cx), ["web", "strata", "table"]);
            assert!(this.docks.right.open);
            hide(this, "usage", Area::Left, window, cx);
            assert!(!this.docks.right.open);
            this.toggle_notes(window, cx);
            assert_eq!(tools(this, Area::Left, cx), standard);
            let panels = keys(this.hub.read(cx).panels_in(Area::Left));
            hide(this, "files", Area::Hidden, window, cx);
            assert_ne!(keys(this.hub.read(cx).panels_in(Area::Left)), panels);
            hide(this, "files", Area::Left, window, cx);
            assert_eq!(keys(this.hub.read(cx).panels_in(Area::Left)), panels);
        });
        close(workspace, window);
        remove(folder);
    }

    #[gpui_kit::test]
    fn any_icon_sits_at_either_end_of_the_bar_and_customise_can_be_hidden(cx: &mut TestAppContext) {
        let folder = folder("ends", cx);
        let state = State {
            docks: Some(Docks::standard()),
            ..State::default()
        };
        let (workspace, mut window) = open(&folder, quiet(), state, cx);
        let rail = |window: &mut VisualTestContext| {
            workspace.read_with(window, |this, cx| this.hub.read(cx).rail().map(keys))
        };
        let above = |place: f32, below: f32| (22., 36. + 8. + place * 38. + 17. + below);
        let usage = (22., 733.);
        let upward = |steps: f32| (22., 733. - steps * 38.);
        assert_eq!(
            rail(&mut window),
            [
                vec!["sessions", "files", "search", "git", "groups"],
                vec!["web", "strata", "notes", "table", "usage", "customise"],
            ]
        );
        drag(&mut window, upward(4.), above(1., -8.));
        release(&mut window, above(1., -8.));
        assert_eq!(
            rail(&mut window)[0],
            ["sessions", "web", "files", "search", "git", "groups"]
        );
        drag(&mut window, above(0., 0.), (22., 500.));
        release(&mut window, (22., 500.));
        assert_eq!(
            rail(&mut window),
            [
                vec!["web", "files", "search", "git", "groups"],
                vec!["sessions", "strata", "notes", "table", "usage", "customise"],
            ]
        );
        drag(&mut window, usage, (22., 300.));
        release(&mut window, (22., 300.));
        assert_eq!(
            rail(&mut window)[0],
            ["web", "files", "search", "git", "groups", "usage"]
        );
        drag(&mut window, above(1., 0.), upward(2.));
        release(&mut window, (22., 733. - 2. * 38. - 8.));
        assert_eq!(
            rail(&mut window)[1],
            ["sessions", "strata", "files", "notes", "table", "customise"]
        );
        workspace.update_in(&mut window, |this, window, cx| {
            let customise = SharedString::from("customise");
            this.move_item(
                &customise,
                false,
                Area::Hidden,
                Some("customise"),
                window,
                cx,
            );
            let hidden = this.hub.read(cx).rail().map(keys);
            assert!(!hidden.concat().contains(&"customise".to_owned()));
            let known = this.placed_items(cx);
            assert!(
                known
                    .iter()
                    .any(|(item, area)| item.key == "customise" && *area == Area::Hidden)
            );
            this.reset_layout(window, cx);
        });
        assert_eq!(
            rail(&mut window),
            [
                vec!["sessions", "files", "search", "git", "groups"],
                vec!["web", "strata", "notes", "table", "usage", "customise"],
            ]
        );
        close(workspace, window);
        remove(folder);
    }

    #[gpui_kit::test]
    fn an_empty_side_opens_so_that_something_can_be_added(cx: &mut TestAppContext) {
        let folder = folder("empty", cx);
        let settings = Settings {
            custom: Custom {
                off: ["strata"].map(str::to_owned).into(),
                ..quiet().custom
            },
            ..quiet()
        };
        let state = State {
            docks: Some(Docks {
                right: Dock {
                    open: true,
                    ..Dock::default()
                },
                ..Docks::default()
            }),
            ..State::default()
        };
        let (workspace, mut window) = open(&folder, settings, state, cx);
        let right = |window: &mut VisualTestContext| {
            workspace.update_in(window, |this, window, cx| {
                this.sizes(window, cx)[1].is_some()
            })
        };
        assert!(!right(&mut window));
        window.simulate_keystrokes("ctrl-alt-b");
        window.run_until_parked();
        assert!(right(&mut window));
        window.simulate_keystrokes("ctrl-alt-b");
        window.run_until_parked();
        assert!(!right(&mut window));
        window.simulate_keystrokes("ctrl-alt-b");
        workspace.update_in(&mut window, |this, window, cx| {
            this.move_panel(&"git".into(), Area::Right, None, window, cx);
            assert_eq!(
                this.shown_in(Area::Right, window, cx).as_deref(),
                Some("git")
            );
        });
        close(workspace, window);
        remove(folder);
    }

    #[gpui_kit::test]
    fn an_icon_lands_on_the_side_of_the_one_it_is_dropped_on(cx: &mut TestAppContext) {
        let folder = folder("halves", cx);
        let state = State {
            docks: Some(Docks::standard()),
            ..State::default()
        };
        let (workspace, mut window) = open(&folder, quiet(), state, cx);
        let panels = |window: &mut VisualTestContext| {
            workspace.read_with(window, |this, cx| {
                keys(this.hub.read(cx).panels_in(Area::Left))
            })
        };
        let at = |place: f32, below: f32| (22., 36. + 8. + place * 38. + 17. + below);
        let standard = ["sessions", "files", "search", "git", "groups"];
        assert_eq!(panels(&mut window), standard);
        drag(&mut window, at(3., 0.), at(1., -8.));
        release(&mut window, at(1., -8.));
        assert_eq!(
            panels(&mut window)[..4],
            ["sessions", "git", "files", "search"]
        );
        drag(&mut window, at(1., 0.), at(3., 8.));
        release(&mut window, at(3., 8.));
        assert_eq!(panels(&mut window), standard);
        drag(&mut window, at(0., 0.), at(2., -8.));
        release(&mut window, at(2., -8.));
        assert_eq!(panels(&mut window)[..3], ["files", "sessions", "search"]);
        let (usage, right) = ((22., 733.), (1_340., 400.));
        drag(&mut window, usage, right);
        release(&mut window, right);
        workspace.read_with(&window, |this, cx| {
            assert_eq!(this.area_of("usage", cx), Area::Right);
            assert!(this.docks.right.open);
        });
        close(workspace, window);
        remove(folder);
    }

    #[gpui_kit::test]
    fn a_terminal_at_the_bottom_keeps_running_through_moves_and_a_closed_area(
        cx: &mut TestAppContext,
    ) {
        let folder = folder("terminal", cx);
        let state = State {
            folder: Some(folder.clone()),
            ..State::default()
        };
        let (workspace, mut window) = open(&folder, quiet(), state, cx);
        window.simulate_keystrokes("ctrl-shift-`");
        window.run_until_parked();
        let (id, terminal) = workspace.read_with(&window, |this, cx| {
            assert_eq!(this.focused, BOTTOM);
            assert!(this.tabs_shown_below(cx) && this.docks.bottom.open);
            let id = this.bottom.tabs[0];
            let Some(super::super::View::Session(view)) = this.view(id) else {
                panic!("the bottom tab is a terminal");
            };
            (id, view.read(cx).terminal.clone().unwrap())
        });
        let running = |window: &mut VisualTestContext| {
            terminal.read_with(window, |terminal, _| terminal.exit_code().is_none())
        };
        window.simulate_keystrokes("ctrl-`");
        window.run_until_parked();
        workspace.read_with(&window, |this, _| {
            assert!(!this.docks.bottom.open);
            assert_ne!(this.focused, BOTTOM);
            assert_eq!(this.bottom.tabs, [id]);
        });
        assert!(running(&mut window));
        window.simulate_keystrokes("ctrl-`");
        window.run_until_parked();
        workspace.update_in(&mut window, |this, window, cx| {
            assert_eq!(this.focused, BOTTOM);
            this.move_to_pane(id, this.editor_pane(), window, cx);
            assert!(this.bottom.tabs.is_empty() && !this.docks.bottom.open);
            assert_eq!(this.holder(id), Some(this.focused));
            this.move_to_pane(id, BOTTOM, window, cx);
            assert_eq!(this.bottom.tabs, [id]);
        });
        assert!(running(&mut window));
        let saved = workspace.read_with(&window, |this, cx| this.hub.read(cx).state.clone());
        assert_eq!(saved.bottom.tabs.len(), 1);
        assert!(saved.docks.as_ref().is_some_and(|docks| docks.bottom.open));
        workspace.update_in(&mut window, |this, window, cx| {
            this.drop_tab(id, window, cx)
        });
        drop(terminal);
        close(workspace, window);
        let (workspace, mut window) = open(&folder, quiet(), saved, cx);
        workspace.update_in(&mut window, |this, window, cx| {
            assert_eq!(this.bottom.tabs.len(), 1);
            assert!(this.docks.bottom.open);
            this.drop_tab(this.bottom.tabs[0], window, cx);
            assert!(!this.docks.bottom.open);
        });
        close(workspace, window);
        remove(folder);
    }

    #[gpui_kit::test]
    fn pinned_sessions_and_an_own_order_stay_as_arranged(cx: &mut TestAppContext) {
        let folder = folder("order", cx);
        let state = State {
            docks: Some(Docks::standard()),
            ..State::default()
        };
        let (workspace, mut window) = open(&folder, quiet(), state, cx);
        let hub = workspace.read_with(&window, |this, _| this.hub.clone());
        hub.update(&mut window, |hub, cx| {
            hub.index.sessions = ["a", "b", "c"]
                .map(|id| SessionRecord {
                    id: id.to_owned(),
                    agent: Agent::Claude,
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
            hub.arrange_session("c", "a", cx);
            assert!(hub.state.session_order.is_empty());
            hub.state.own_order = true;
            hub.arrange_session("c", "a", cx);
            assert_eq!(hub.state.session_order, ["c", "a", "b"]);
            hub.toggle_pinned("a", cx);
            hub.toggle_pinned("b", cx);
            hub.arrange_session("b", "a", cx);
            assert_eq!(hub.state.pinned_order, ["b", "a"]);
        });
        drop(hub);
        close(workspace, window);
        remove(folder);
    }

    fn resize(window: &mut VisualTestContext, width: f32, height: f32) {
        window.simulate_resize(size(px(width), px(height)));
        window.run_until_parked();
    }

    #[gpui_kit::test]
    fn a_tall_window_has_its_panels_below_and_a_wide_one_is_as_it_was(cx: &mut TestAppContext) {
        let folder = folder("tall", cx);
        let state = State {
            docks: Some(Docks {
                left: Dock {
                    open: true,
                    size: Some(380.),
                    ..Dock::default()
                },
                right: Dock {
                    open: true,
                    ..Dock::default()
                },
                ..Docks::default()
            }),
            ..State::default()
        };
        let (workspace, mut window) = open(&folder, quiet(), state, cx);
        workspace.update_in(&mut window, |this, window, cx| {
            this.new_bottom_terminal(window, cx);
        });
        window.run_until_parked();
        let placed = |window: &mut VisualTestContext| {
            workspace.update_in(window, |this, window, cx| {
                (this.places(window, cx), this.area)
            })
        };
        let wide = placed(&mut window);
        assert_eq!(wide.0.band, 0.);
        assert_eq!(wide.0.sizes[0], Some(380.));
        resize(&mut window, 1_080., 1_870.);
        let (tall, area) = placed(&mut window);
        let [left, right, bottom] = tall.sizes.map(Option::unwrap);
        assert_eq!((left + 1. + right, area.w), (1_036., 1_036.));
        assert!(area.y + area.h + bottom + tall.band <= 1_870.);

        let band = area.y + area.h + bottom + 2.;
        drag(&mut window, (300., band), (300., band - 200.));
        release(&mut window, (300., band - 200.));
        let (higher, _) = placed(&mut window);
        assert!((higher.band - tall.band - 200.).abs() < 6., "{higher:?}");
        let (_, area) = placed(&mut window);
        let edge = area.y + area.h;
        drag(&mut window, (700., edge), (700., edge - 100.));
        release(&mut window, (700., edge - 100.));
        let (deeper, area) = placed(&mut window);
        let grown = deeper.sizes[2].unwrap() - higher.sizes[2].unwrap();
        assert!((grown - 100.).abs() < 6., "{grown}");
        assert_eq!(deeper.band, higher.band);
        let inside = area.y + area.h + deeper.sizes[2].unwrap() + 100.;
        let middle = RAIL + deeper.sizes[0].unwrap();
        drag(&mut window, (middle, inside), (400., inside));
        release(&mut window, (400., inside));
        let (shared, _) = placed(&mut window);
        assert!((shared.sizes[0].unwrap() - 356.).abs() < 3., "{shared:?}");
        workspace.update(&mut window, |this, cx| {
            let saved = this.hub.read(cx).state.docks.as_ref().unwrap();
            assert_eq!(saved.stacked, this.docks.stacked);
            assert_eq!(saved.left.size, Some(380.));
        });

        resize(&mut window, 1_360., 860.);
        assert_eq!(placed(&mut window), wide);
        resize(&mut window, 1_080., 1_870.);
        assert_eq!(placed(&mut window).0, shared);
        workspace.update_in(&mut window, |this, window, cx| {
            this.toggle_area(Area::Left, window, cx);
        });
        window.run_until_parked();
        assert_eq!(placed(&mut window).0.sizes[1], Some(1_036.));
        assert_eq!(placed(&mut window).0.band, shared.band);
        close(workspace, window);
        remove(folder);
    }

    #[gpui_kit::test]
    fn a_window_turns_by_its_shape_or_as_chosen(cx: &mut TestAppContext) {
        let folder = folder("turns", cx);
        let (workspace, mut window) = open(&folder, quiet(), State::default(), cx);
        let is_tall = |window: &mut VisualTestContext| {
            workspace.read_with(window, |this, cx| this.is_tall(cx))
        };
        for (width, height, tall) in [
            (1_000., 1_200., false),
            (1_000., 1_300., true),
            (1_000., 1_150., true),
            (1_000., 1_050., false),
            (1_000., 1_200., false),
            (760., 1_400., true),
            (760., 480., false),
        ] {
            resize(&mut window, width, height);
            assert_eq!(is_tall(&mut window), tall, "{width}x{height}");
        }
        let choose = |layout, window: &mut VisualTestContext| {
            workspace.update(window, |this, cx| {
                this.hub.update(cx, |hub, cx| {
                    hub.settings.layout = layout;
                    cx.notify();
                });
            });
            window.run_until_parked();
        };
        choose(WindowLayout::Tall, &mut window);
        assert!(is_tall(&mut window));
        choose(WindowLayout::Wide, &mut window);
        resize(&mut window, 760., 1_400.);
        assert!(!is_tall(&mut window));
        choose(WindowLayout::Automatic, &mut window);
        assert!(is_tall(&mut window));
        close(workspace, window);
        remove(folder);
    }
}
