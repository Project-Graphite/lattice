use super::layout::Aim;
use super::{BOTTOM, Dragged, NewBottomTerminal, Open, Panel, SHIFT, View, Workspace};
use crate::council::convening;
use crate::custom::{self, SHORTCUTS};
use crate::devsuite::ServiceState;
use crate::docks::{Area, BOTH_SIDES_FIT, Docks, RAIL};
use crate::live::Activity;
use crate::panes::Rect;
use crate::settings::Shared;
use crate::theme::ink;
use crate::ui::customised::{Item, ModPart};
use crate::ui::drag::chip;
use crate::ui::mod_panel::ModPanel;
use crate::ui::motion::{fade, rise, slide_in};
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

impl Render for CarriedPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        chip(self.title.clone(), cx)
    }
}

#[derive(Clone)]
struct Edge(Area);

impl Render for Edge {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

impl Workspace {
    pub(super) fn escape_cancels_drags(cx: &mut Context<Self>) -> Subscription {
        cx.intercept_keystrokes(|event, window, cx| {
            if event.keystroke.key == "escape" && cx.has_active_drag() {
                cx.stop_active_drag(window);
                cx.stop_propagation();
            }
        })
    }

    pub(super) fn carries_tab(
        &mut self,
        _: &DragMoveEvent<Dragged>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.carry(Carrying::Tab, cx);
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

    fn sizes(&self, window: &Window, cx: &App) -> [Option<f32>; 3] {
        let open = Area::SHOWN.map(|area| {
            self.docks.at(area).open
                && (area == Area::Bottom
                    || self.bare == Some(area)
                    || self.holds_something(area, cx))
        });
        let size = window.viewport_size();
        self.docks
            .sizes(open, size.width.into(), size.height.into())
    }

    pub(super) fn shown_in(&self, area: Area, window: &Window, cx: &App) -> Option<SharedString> {
        let at = Area::SHOWN.iter().position(|&known| known == area)?;
        self.sizes(window, cx)[at]?;
        self.chosen(area, cx)
    }

    pub(super) fn shown_panels(&self, window: &Window, cx: &App) -> Vec<SharedString> {
        Area::SHOWN
            .into_iter()
            .filter_map(|area| self.shown_in(area, window, cx))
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
        let height = self.sizes(window, cx)[2].filter(|_| self.tabs_shown_below(cx))?;
        Some(Rect {
            y: self.area.y + self.area.h + 1.,
            h: height,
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

    pub(super) fn watch_mod_panels(
        &mut self,
        shown: &[SharedString],
        awake: bool,
        cx: &mut Context<Self>,
    ) {
        for key in shown {
            if Panel::of(key) == Some(Panel::Mods) {
                self.mod_panel(key, cx);
            }
        }
        for (key, panel) in &self.mod_panels {
            panel.update(cx, |panel, cx| {
                panel.set_watching(awake && shown.contains(key), cx);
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
            Panel::Debug => self.debugging.clone().into_any_element(),
            Panel::Services => self.services.clone().into_any_element(),
            Panel::Groups => self.groups.clone().into_any_element(),
            Panel::Mods => self.mod_panel(key, cx).into_any_element(),
            Panel::Notes => self.notes.clone().into_any_element(),
        })
    }

    fn open_area(&mut self, area: Area, window: &Window) {
        self.docks.at_mut(area).open = true;
        if f32::from(window.viewport_size().width) < BOTH_SIDES_FIT {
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
        self.open_area(area, window);
        self.docks.at_mut(area).shows = Some(key.to_string());
        self.refresh_panel(key, cx);
        self.rearranged(window, cx);
    }

    pub(super) fn refresh_panel(&mut self, key: &str, cx: &mut Context<Self>) {
        match Panel::of(key) {
            Some(Panel::Files) => self
                .explorer
                .update(cx, |explorer, cx| explorer.refresh(cx)),
            Some(Panel::Debug) => self
                .debugging
                .update(cx, |debugging, cx| debugging.refresh(cx)),
            Some(Panel::Groups) => self.hub.update(cx, |hub, cx| hub.look_for_groups(cx)),
            Some(Panel::Notes) => self.notes.update(cx, |notes, cx| notes.refresh(cx)),
            _ => {}
        }
    }

    pub(super) fn show_panel(
        &mut self,
        panel: Option<Panel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match panel {
            Some(panel) => self.show_key(&panel.key().into(), window, cx),
            None => self.close_area(Area::Left, window, cx),
        }
    }

    pub(super) fn close_area(&mut self, area: Area, window: &mut Window, cx: &mut Context<Self>) {
        self.docks.at_mut(area).open = false;
        self.bare = self.bare.filter(|&bare| bare != area);
        self.focus_active(window, cx);
        self.rearranged(window, cx);
    }

    pub(super) fn toggle_area(&mut self, area: Area, window: &mut Window, cx: &mut Context<Self>) {
        let at = Area::SHOWN.iter().position(|&known| known == area);
        if at.is_some_and(|at| self.sizes(window, cx)[at].is_some()) {
            self.close_area(area, window, cx);
            return;
        }
        let empty_of_panels = self
            .offered(self.hub.read(cx).panels_in(area), cx)
            .is_empty();
        if area == Area::Bottom {
            self.open_area(area, window);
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
            self.open_area(area, window);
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
        if from != area {
            for known in Area::SHOWN {
                let holds = self.holds_something(known, cx);
                let dock = self.docks.at_mut(known);
                if dock.shows.as_deref() == Some(key.as_ref()) {
                    dock.shows = None;
                }
                if known == from && known != Area::Bottom {
                    dock.open &= holds;
                }
            }
            if area != Area::Hidden && (panel || area != Area::Left) {
                self.open_area(area, window);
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
        let from = self.area_of(&carried.key, cx);
        let panel = carried.panel && !(carried.tool && onto.is_some_and(|(_, tool)| tool));
        let beside = onto
            .filter(|&(key, tool)| tool != panel && *key != carried.key)
            .and_then(|(key, _)| {
                let after = landing.is_some_and(|(known, after)| after && known == *key);
                self.hub.read(cx).landing(&carried.key, key, after, panel)
            });
        if onto.is_some() && beside.is_none() && from == area {
            return;
        }
        let area = if carried.panel && !panel { from } else { area };
        self.move_item(&carried.key, panel, area, beside.as_deref(), window, cx);
    }

    fn is_panel(key: &str) -> bool {
        Panel::of(key).is_some()
    }

    fn every_item(&self, cx: &App) -> Vec<Item> {
        let hub = self.hub.read(cx);
        let mut tools = hub.tools();
        tools.retain(|tool| !Self::is_panel(&tool.key));
        self.offered(hub.panels().into_iter().chain(tools).collect(), cx)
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
        let this = this.clone();
        PopupMenuItem::new("Reset the layout")
            .icon(icon(IconName::Undo2, 14.))
            .on_click(move |_, window, cx| {
                this.update(cx, |this, cx| this.reset_layout(window, cx))
                    .ok();
            })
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
        let menu = PopupMenu::build(window, cx, move |menu, _, _| {
            items.iter().filter(|(_, from)| *from != area).fold(
                menu.min_w(px(200.)),
                |menu, (item, _)| {
                    let (this, key) = (this.clone(), item.key.clone());
                    menu.item(
                        PopupMenuItem::new(item.title.clone())
                            .icon(icon(item.icon, 14.))
                            .on_click(move |_, window, cx| {
                                this.update(cx, |this, cx| {
                                    let panel = Self::is_panel(&key);
                                    this.move_item(&key, panel, area, None, window, cx);
                                })
                                .ok();
                            }),
                    )
                },
            )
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
        let id = self.insert(BOTTOM, view, subscription, None);
        self.activate(Some(id), window, cx);
    }

    pub(super) fn as_before(&self, cx: &App) -> (Option<String>, Option<String>, bool) {
        let left = self.chosen(Area::Left, cx).filter(|_| self.docks.left.open);
        let (panel, mod_panel) = match left {
            Some(key) if Panel::of(&key) == Some(Panel::Mods) => {
                (Some(Panel::Mods.key().to_owned()), Some(key.to_string()))
            }
            key => (key.map(|key| key.to_string()), None),
        };
        let notes = self.area_of(Panel::Notes.key(), cx);
        let notes_open = notes != Area::Hidden
            && self.docks.at(notes).open
            && self.chosen(notes, cx).as_deref() == Some(Panel::Notes.key());
        (panel, mod_panel, notes_open)
    }

    fn item_menu(
        &self,
        key: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<PopupMenu> {
        let this = cx.weak_entity();
        let here = self.area_of(&key, cx);
        let items = self.placed_items(cx);
        PopupMenu::build(window, cx, move |menu, window, cx| {
            let moving = |label: &'static str, glyph, area: Area| {
                let (this, key) = (this.clone(), key.clone());
                PopupMenuItem::new(label)
                    .icon(icon(glyph, 14.))
                    .on_click(move |_, window, cx| {
                        this.update(cx, |this, cx| {
                            let panel = Self::is_panel(&key);
                            this.move_item(&key, panel, area, Some(&key), window, cx);
                        })
                        .ok();
                    })
            };
            let menu = [
                (Area::Left, "Move to the left", IconName::PanelLeft),
                (Area::Right, "Move to the right", IconName::PanelRight),
                (Area::Bottom, "Move to the bottom", IconName::PanelBottom),
                (Area::Hidden, "Hide", IconName::EyeOff),
            ]
            .into_iter()
            .filter(|(area, ..)| *area != here)
            .fold(menu.min_w(px(200.)), |menu, (area, label, glyph)| {
                menu.item(moving(label, glyph, area))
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
                let takes = carried.key != over && if tool { carried.tool } else { carried.panel };
                if !takes {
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
                    let menu = this.item_menu(menu.clone(), window, cx);
                    this.show_menu(event.position, menu, window, cx);
                }),
            )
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
            View::Usage(_) => "usage".into(),
            View::Preferences(_) => "settings".into(),
            View::Customise(_) => "customise".into(),
            _ => return None,
        })
    }

    pub(super) fn badge(&self, key: &str, cx: &App) -> Option<Div> {
        let ink = ink(cx);
        let hub = self.hub.read(cx);
        let color = match key {
            "sessions" => {
                let sight = self.desk.read(cx).sight(hub);
                hub.live
                    .sessions
                    .iter()
                    .any(|session| {
                        session.activity == Activity::NeedsYou
                            && sight.calls(&session.id, session.cwd.as_deref())
                    })
                    .then_some(ink.warning)
            }
            "services" => self
                .services
                .read(cx)
                .services_in(self.desk.read(cx).sight(hub))
                .iter()
                .any(|service| service.state == ServiceState::Crashed)
                .then_some(ink.danger),
            "table" => {
                let sight = self.desk.read(cx).sight(hub).of(Shared::Table);
                let mut here = hub.live.sessions.clone();
                here.retain(|session| sight.calls(&session.id, session.cwd.as_deref()));
                convening(&here).then_some(ink.text)
            }
            _ => None,
        }?;
        Some(
            div()
                .absolute()
                .size(px(7.))
                .rounded_full()
                .border_1()
                .border_color(ink.surface)
                .bg(color),
        )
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
                    .relative()
                    .size(px(28.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(7.))
                    .cursor_pointer()
                    .text_color(if on { ink.text } else { ink.muted })
                    .when(on, |this| this.bg(ink.overlay))
                    .hover(|style| style.text_color(ink.text))
                    .child(icon(item.icon, 15.))
                    .children(badge.map(|badge| badge.top(px(3.)).right(px(3.))))
                    .tooltip(move |window, cx| Tooltip::new(title.clone()).build(window, cx))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if tool {
                            this.pressed(&key, window, cx);
                        } else {
                            this.show_key(&key, window, cx);
                        }
                    }));
                let button = self.movable(button, &item, area, tool, cx);
                if item.key == Panel::Groups.key() {
                    self.groups_button(button, cx)
                } else {
                    button
                }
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
            .rounded(px(9.))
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
        let holder = div().size_full();
        self.takes_panels(area, holder, cx)
            .overflow_hidden()
            .children(panel.map(|panel| {
                let holder = div().size_full().child(panel);
                let id = SharedString::from(key.to_string());
                match area {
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
            .when(area == Area::Left && !self.has_switcher(cx), |this| {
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
            "Start one, or drag a tab down here.",
            Some(
                Button::new("first-bottom-terminal")
                    .small()
                    .label("New terminal here")
                    .on_click(|_, window, cx| {
                        window.dispatch_action(Box::new(NewBottomTerminal), cx);
                    })
                    .into_any_element(),
            ),
            cx,
        )
    }

    fn divider(&self, area: Area, open: bool, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let across = area != Area::Bottom;
        let line = if open { 1. } else { CLOSED_EDGE };
        let name = SharedString::from(format!("edge-{}", area.name()));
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
            .child(
                div()
                    .group_hover(name, |style| style.bg(ink.muted))
                    .map(|this| {
                        if across {
                            this.w(px(2.)).h_full()
                        } else {
                            this.h(px(2.)).w_full()
                        }
                    }),
            )
            .on_drag(Edge(area), |edge, _, _, cx| cx.new(|_| edge.clone()))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                if event.click_count() == 2 && open {
                    this.docks.at_mut(area).size = None;
                    this.rearranged(window, cx);
                }
            }));
        div()
            .relative()
            .flex_shrink_0()
            .when(open, |this| this.bg(ink.outline))
            .map(|this| {
                if across {
                    this.w(px(line)).h_full()
                } else {
                    this.h(px(line)).w_full()
                }
            })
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
            .rounded(px(9.))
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
                this.drop_on_strip(Some(dragged.load.clone()), None, window, cx);
            }))
    }

    pub(super) fn docked(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let [left, right, bottom] = self.sizes(window, cx);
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
                - left.unwrap_or_default()
                - right.unwrap_or_default()
        };
        let beside = f32::from(window.viewport_size().width)
            - RAIL
            - left.map_or(if has_left { CLOSED_EDGE } else { 0. }, |left| left + 1.);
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
        let below_is_closed = bottom.is_none();
        let center = v_flex()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(div().flex_1().min_h_0().child(content))
            .child(self.divider(Area::Bottom, !below_is_closed, cx))
            .children(bottom)
            .when(below_is_closed && carrying.is_some(), |this| {
                let place = match carrying {
                    Some(Carrying::Item) => zone(Area::Bottom, self, cx),
                    _ => self.drop_below(cx).absolute(),
                };
                this.child(fade(
                    "drop-below",
                    place.left_1().right_1().bottom_1().h(px(40.)),
                ))
            });
        let panels = carrying == Some(Carrying::Item);
        let left_zone =
            (panels && left.is_none()).then(|| zone(Area::Left, self, cx).left(px(RAIL + 2.)));
        let right_zone = (panels && right.is_none()).then(|| zone(Area::Right, self, cx).right_1());
        h_flex()
            .id("docked")
            .relative()
            .flex_1()
            .min_h_0()
            .items_stretch()
            .on_drag_move(
                cx.listener(|this, event: &DragMoveEvent<Edge>, window, cx| {
                    let area = event.drag(cx).0;
                    let spot = event.event.position - event.bounds.origin;
                    let size = match area {
                        Area::Left => f32::from(spot.x) - RAIL,
                        Area::Right => f32::from(event.bounds.size.width - spot.x),
                        Area::Bottom | Area::Hidden => f32::from(event.bounds.size.height - spot.y),
                    };
                    let was = this.docks.at(area).open;
                    this.docks.dragged_to(area, size);
                    if !was && this.docks.at(area).open {
                        this.open_area(area, window);
                    }
                    this.carrying = Some(Carrying::Edge);
                    cx.notify();
                }),
            )
            .child(rail)
            .children(
                left.is_none()
                    .then_some(())
                    .filter(|_| has_left)
                    .map(|_| self.divider(Area::Left, false, cx)),
            )
            .when_some(left, |this, left| {
                this.child(left).child(self.divider(Area::Left, true, cx))
            })
            .child(
                v_flex().flex_1().min_w_0().h_full().child(title_bar).child(
                    h_flex()
                        .flex_1()
                        .min_h_0()
                        .items_stretch()
                        .child(center)
                        .children(
                            right
                                .is_none()
                                .then_some(())
                                .filter(|_| has_right)
                                .map(|_| self.divider(Area::Right, false, cx)),
                        )
                        .when_some(right, |this, right| {
                            this.child(self.divider(Area::Right, true, cx)).child(right)
                        }),
                ),
            )
            .children(left_zone.map(|zone| zone.top_1().bottom_1().w(px(44.))))
            .children(right_zone.map(|zone| zone.top(px(HEADING + 4.)).bottom_1().w(px(44.))))
    }

    pub(super) fn area_buttons(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let sizes = self.sizes(window, cx);
        let custom = &self.hub.read(cx).settings.custom;
        let tip = |action: &str, what: &str| {
            let keys = SHORTCUTS
                .iter()
                .find(|shortcut| shortcut.action == action)
                .and_then(|shortcut| custom::keys_of(shortcut, custom).into_iter().next());
            match keys {
                Some(keys) => format!("{what} ({})", spelled(&keys)),
                None => what.to_owned(),
            }
        };
        let buttons = [
            (
                Area::Left,
                IconName::PanelLeft,
                tip("lattice::TogglePanel", "Show or hide the left side"),
            ),
            (
                Area::Bottom,
                IconName::PanelBottom,
                tip("lattice::ToggleBottom", "Show or hide the bottom area"),
            ),
            (
                Area::Right,
                IconName::PanelRight,
                tip("lattice::ToggleRight", "Show or hide the right side"),
            ),
        ];
        let layouts = tip(
            "lattice::SwitchWorkspace",
            "Switch every tab and pane at once",
        );
        h_flex()
            .h_full()
            .occlude()
            .child(
                div().w(px(26.)).flex().justify_center().child(
                    tool("layouts-button", IconName::LayoutGrid, "")
                        .tooltip(layouts.clone())
                        .accessibility_label(layouts)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.show_layouts(window, cx);
                        })),
                ),
            )
            .children(buttons.into_iter().map(|(area, glyph, tip)| {
                let at = Area::SHOWN.iter().position(|&known| known == area);
                let open = at.is_some_and(|at| sizes[at].is_some());
                div().w(px(26.)).flex().justify_center().child(
                    tool(SharedString::from(area.name()), glyph, "")
                        .tooltip(tip.clone())
                        .accessibility_label(tip)
                        .selected(open)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.toggle_area(area, window, cx);
                        })),
                )
            }))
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
    use crate::settings::{Settings, State};
    use crate::theme;
    use crate::ui::{Hub, Paths};
    use gpui_kit::component::Root;
    use gpui_kit::{Modifiers, TestAppContext, VisualTestContext};
    use serde::Deserialize;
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
                off: ["scripts", "debug"].map(str::to_owned).into(),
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

    #[derive(Deserialize)]
    struct Before {
        panel: Option<String>,
        notes_open: bool,
    }

    #[gpui_kit::test]
    fn panels_move_between_areas_and_are_saved_for_both_versions(cx: &mut TestAppContext) {
        let folder = folder("panels", cx);
        let state = State {
            panel: Some("git".to_owned()),
            notes_open: true,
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
            assert_eq!(keys(Area::Left), ["sessions", "search", "services"]);
            assert_eq!(keys(Area::Right), ["notes", "git"]);
            assert_eq!(keys(Area::Hidden), ["files"]);
            (hub.settings.clone(), hub.state.clone())
        });
        let before: Before = serde_json::from_str(&serde_json::to_string(&state).unwrap()).unwrap();
        assert_eq!(before.panel.as_deref(), Some("sessions"));
        assert!(!before.notes_open);
        close(workspace, window);
        let (workspace, mut window) = open(&folder, settings, state, cx);
        workspace.update_in(&mut window, |this, window, cx| {
            assert_eq!(this.shown_panels(window, cx), ["sessions", "git", "groups"]);
            this.show_panel(Some(Panel::Files), window, cx);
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
            panel: Some("sessions".to_owned()),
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
        let services = (22., 36. + 8. + 3. * 38. + 17.);
        drag(&mut window, sessions, services);
        release(&mut window, services);
        workspace.read_with(&window, |this, cx| {
            let left = this.hub.read(cx).panels_in(Area::Left);
            let keys = left
                .iter()
                .map(|item| item.key.as_ref())
                .collect::<Vec<_>>();
            assert_eq!(keys, ["files", "search", "services", "sessions", "groups"]);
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
            notes_open: true,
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
            panel: Some("sessions".to_owned()),
            ..State::default()
        };
        let (workspace, mut window) = open(&folder, quiet(), state, cx);
        let panels = |window: &mut VisualTestContext| {
            workspace.read_with(window, |this, cx| {
                keys(this.hub.read(cx).panels_in(Area::Left))
            })
        };
        let at = |place: f32, below: f32| (22., 36. + 8. + place * 38. + 17. + below);
        let standard = ["sessions", "files", "search", "git", "services", "groups"];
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
            panel: Some("sessions".to_owned()),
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
}
