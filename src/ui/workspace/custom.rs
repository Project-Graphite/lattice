use super::docking::CarriedPanel;
use super::{
    GoToTab, GoToWorkspace, OpenGroup, Panel, RAIL_BUTTON, RAIL_EDGE, RAIL_STEP, SavedTab, View,
    Workspace,
};
use crate::custom::{
    self, Custom, EDITOR_SHORTCUTS, FILE_SHORTCUTS, SHORTCUTS, Shortcut, TERMINAL_SHORTCUTS,
};
use crate::docks::{AROUND_THE_BOTTOM, Area, RAIL};
use crate::features;
use crate::frame::{Frame, ZOOMS_LIVE};
use crate::theme::{self, corner, ink};
use crate::ui::changes::What;
use crate::ui::customised::{Item, ModPart};
use crate::ui::kinds;
use crate::ui::links::runs;
use crate::ui::motion::{self, fade, glide};
use crate::ui::parts::Pressed;
use crate::ui::scroll::Scrolls;
use crate::ui::{Hub, Open};
use gpui_kit::assets::IconName;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::v_flex;
use gpui_kit::*;
use std::rc::Rc;

const NOT_TERMINAL: &str = "Workspace && !Terminal";
const ANY: &str = "Workspace";
const IN_FILE: &str = "FileTab";
const IN_EDITOR: &str = "FileEditor > Input";
const IN_TERMINAL: &str = "Terminal";
const IN_BOARD: &str = "Board";
const IN_CONVERSATION: [&str; 2] = ["Conversation", "Conversation > Input"];
const IN_PAGE: [&str; 2] = [ANY, "WebTab > Input"];

#[derive(Clone, PartialEq, Action)]
#[action(namespace = lattice, no_json)]
pub struct RunMod(pub SharedString);

#[derive(Default)]
struct Bound(Vec<(String, &'static str)>);

impl Global for Bound {}

fn binding(keys: &str, action: Box<dyn Action>, context: &str, cx: &App) -> Option<KeyBinding> {
    let predicate = KeyBindingContextPredicate::parse(context).ok().map(Rc::new);
    KeyBinding::load(keys, action, predicate, false, None, cx).ok()
}

pub fn bind_shortcuts(custom: &Custom, commands: &[(SharedString, String)], cx: &mut App) {
    let before = std::mem::take(&mut cx.default_global::<Bound>().0);
    let unbound = before
        .into_iter()
        .filter_map(|(keys, context)| binding(&keys, Box::new(NoAction), context, cx))
        .collect::<Vec<_>>();
    cx.bind_keys(unbound);
    let mut wanted = Vec::<(String, Box<dyn Action>)>::new();
    for shortcut in SHORTCUTS {
        if features::of_action(shortcut.action).is_some_and(|feature| !custom.on(feature)) {
            continue;
        }
        for keys in custom::keys_of(shortcut, custom) {
            if let Ok(action) = cx.build_action(shortcut.action, None) {
                wanted.push((keys, action));
            }
        }
    }
    for (keys, at) in custom::FIXED.into_iter().zip(1..) {
        wanted.push((keys.to_owned(), Box::new(GoToTab(at))));
    }
    for (keys, at) in custom::WORKSPACES.into_iter().zip(1..) {
        wanted.push((keys.to_owned(), Box::new(GoToWorkspace(at))));
    }
    if custom.on("groups") {
        for (keys, at) in custom::GROUPS.into_iter().zip(1..) {
            wanted.push((keys.to_owned(), Box::new(OpenGroup(at))));
        }
    }
    for (key, keys) in commands {
        wanted.push((keys.clone(), Box::new(RunMod(key.clone()))));
    }
    let mut placed = wanted
        .into_iter()
        .map(|(keys, action)| {
            let context = if custom::reaches_the_terminal(&keys) {
                NOT_TERMINAL
            } else {
                ANY
            };
            (keys, action, context)
        })
        .collect::<Vec<_>>();
    let mut inside = TERMINAL_SHORTCUTS
        .iter()
        .map(|shortcut| (shortcut, IN_TERMINAL))
        .collect::<Vec<(&Shortcut, &str)>>();
    let reading = TERMINAL_SHORTCUTS.iter().filter(|shortcut| {
        matches!(
            shortcut.action,
            "terminal::Find" | "terminal::PreviousCommand" | "terminal::NextCommand"
        )
    });
    inside.extend(reading.flat_map(|shortcut| IN_CONVERSATION.map(|context| (shortcut, context))));
    let find = TERMINAL_SHORTCUTS
        .iter()
        .filter(|shortcut| shortcut.action == "terminal::Find");
    inside.extend(find.flat_map(|shortcut| IN_PAGE.map(|context| (shortcut, context))));
    let noting = FILE_SHORTCUTS
        .iter()
        .filter(|shortcut| shortcut.action == "editor::WriteNote");
    inside.extend(noting.map(|shortcut| (shortcut, IN_BOARD)));
    if custom.on("files") {
        let file = FILE_SHORTCUTS
            .iter()
            .flat_map(|shortcut| [(shortcut, IN_FILE), (shortcut, IN_EDITOR)]);
        let editor = EDITOR_SHORTCUTS
            .iter()
            .map(|shortcut| (shortcut, IN_EDITOR));
        let panes = SHORTCUTS
            .iter()
            .filter(|shortcut| matches!(shortcut.action, "lattice::FocusUp" | "lattice::FocusDown"))
            .map(|shortcut| (shortcut, IN_EDITOR));
        inside.extend(file.chain(editor).chain(panes));
    }
    for (shortcut, context) in inside {
        for keys in custom::keys_of(shortcut, custom) {
            if let Ok(action) = cx.build_action(shortcut.action, None) {
                placed.push((keys, action, context));
            }
        }
    }
    let mut bound = Vec::new();
    let mut bindings = Vec::new();
    for (keys, action, context) in placed {
        if let Some(binding) = binding(&keys, action, context, cx) {
            bound.push((keys, context));
            bindings.push(binding);
        }
    }
    cx.bind_keys(bindings);
    cx.set_global(Bound(bound));
}

pub fn mod_keys(hub: &Hub) -> Vec<(SharedString, String)> {
    hub.active_mods()
        .flat_map(|(found, manifest)| {
            manifest
                .commands
                .iter()
                .enumerate()
                .filter_map(|(at, command)| {
                    let key = ModPart::Command.key(&found.id, at);
                    let keys = hub
                        .custom()
                        .shortcuts
                        .get(key.as_ref())
                        .or(command.keys.as_ref())
                        .filter(|keys| !keys.is_empty())?
                        .clone();
                    Some((key, keys))
                })
        })
        .chain(hub.shared_shortcuts().filter_map(|(key, _)| {
            let keys = hub.custom().shortcuts.get(key.as_ref())?.clone();
            Some((key, keys))
        }))
        .collect()
}

pub fn tab_feature(view: &View, cx: &App) -> Option<&'static str> {
    Some(match view {
        View::Session(view) => view.read(cx).agent?.key(),
        View::File(_) => "files",
        View::Web(_) => "web",
        View::Strata(_) => "strata",
        View::Changes(view)
            if matches!(view.read(cx).what, What::Session(_) | What::Proposal(_)) =>
        {
            return None;
        }
        View::Changes(_) => "git",
        View::Plan(_) => return None,
        View::History(_) => "files",
        View::Usage(_) => "usage",
        View::Table(_) => "table",
        View::SharedPage(_) | View::Preferences(_) | View::Customise(_) => return None,
    })
}

pub fn saved_feature(saved: &SavedTab) -> Option<&'static str> {
    Some(match saved {
        SavedTab::File { .. } | SavedTab::History { .. } => "files",
        SavedTab::Commit { .. } | SavedTab::Compare { .. } => "git",
        SavedTab::Web { .. } => "web",
        SavedTab::Strata => "strata",
        SavedTab::Usage => "usage",
        SavedTab::Table => "table",
        SavedTab::Session { .. }
        | SavedTab::Shell { .. }
        | SavedTab::Script { .. }
        | SavedTab::Agent { .. }
        | SavedTab::SharedPage { .. }
        | SavedTab::Settings
        | SavedTab::Customise
        | SavedTab::Unknown => return None,
    })
}

impl Workspace {
    pub(super) fn turned_off(&mut self, open: &Open, cx: &mut Context<Self>) -> bool {
        let feature = match open {
            Open::File(_)
            | Open::FileAt { .. }
            | Open::Place(_)
            | Open::Handed(_)
            | Open::History { .. }
            | Open::Restore { .. } => "files",
            Open::Web(_) | Open::Tab { .. } | Open::Page(_) => "web",
            Open::Strata(_) | Open::StrataPage(_) => "strata",
            Open::Script(_) => "scripts",
            Open::Diff { .. } | Open::Commit { .. } | Open::Stash { .. } => "git",
            Open::Usage => "usage",
            Open::Table => "table",
            Open::Member(_) | Open::Group(_) | Open::GroupHere { .. } => "groups",
            Open::NewSession { agent, .. } | Open::Ask { agent, .. } => agent.key(),
            _ => return false,
        };
        if self.hub.read(cx).on(feature) {
            return false;
        }
        match open {
            Open::File(path) | Open::FileAt { path, .. } if runs(path) => cx.reveal_path(path),
            Open::File(path) | Open::FileAt { path, .. } => cx.open_with_system(path),
            Open::Place(path) => cx.open_with_system(&path.join("")),
            Open::Web(url) | Open::Tab { url, .. } | Open::Page(url) => {
                self.hub.update(cx, |hub, cx| hub.open_outside(url, cx));
            }
            _ => {
                let name = features::FEATURES
                    .iter()
                    .find(|known| known.id == feature)
                    .map_or(feature, |known| known.name);
                self.say(
                    format!("{name} is turned off in Customise").into(),
                    true,
                    cx,
                );
            }
        }
        true
    }

    pub(super) fn keep_zoom(&self, window: &Window, cx: &mut Context<Self>) {
        let zoomed = self.zoomed;
        if let Some(frame) = Frame::of(window)
            && !frame.is_zoomed(window, zoomed)
        {
            cx.spawn(async move |_, _| frame.zoom(zoomed)).detach();
        }
    }

    pub(super) fn zoom(&mut self, step: i32, cx: &mut Context<Self>) {
        self.hub.update(cx, |hub, cx| {
            hub.change_settings(|settings| settings.zoom_by(step), cx);
            if !ZOOMS_LIVE {
                hub.say(
                    format!(
                        "Zoom will change to {}% when you restart Lattice",
                        hub.settings.zoom
                    ),
                    cx,
                );
            }
        });
    }

    pub(super) fn customised(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        let (look, custom, commands) = (hub.look(), hub.custom().clone(), mod_keys(hub));
        self.zoomed = (look.size.unwrap_or(100) * hub.settings.zoom / 100).clamp(40, 300);
        let (motion, mark) = (hub.settings.motion, hub.settings.working_mark);
        let file_icons = hub.settings.file_icons;
        theme::paint(&look, cx);
        motion::set(motion, mark, cx);
        kinds::set(file_icons, cx);
        self.keep_zoom(window, cx);
        bind_shortcuts(&custom, &commands, cx);
        let mut kept = 0;
        let gone = self
            .tabs
            .iter()
            .filter(|tab| match &tab.view {
                View::SharedPage(page) => page.read(cx).is_gone(cx),
                view => tab_feature(view, cx).is_some_and(|feature| !custom.on(feature)),
            })
            .filter_map(|tab| {
                let busy = match &tab.view {
                    View::Session(view) => view.read(cx).is_running(cx),
                    _ => self.at_risk(tab.id, cx).is_some(),
                };
                kept += usize::from(busy);
                (!busy).then_some(tab.id)
            })
            .collect::<Vec<_>>();
        for id in gone {
            self.drop_tab(id, window, cx);
        }
        if kept > 0 {
            self.say(
                "Tabs with running tasks or unsaved changes stay open until you close them".into(),
                false,
                cx,
            );
        }
        self.close_what_is_gone(cx);
        if !custom.on("panes") {
            for at in 0..self.spaces.len() {
                self.within(at, Self::join_panes);
            }
        }
        if !custom.on("tab-groups") {
            for at in 0..self.spaces.len() {
                self.within(at, Self::ungroup_all);
            }
        }
        self.settle(window, cx);
        self.remember(cx);
        cx.notify();
    }

    pub(super) fn run_mod(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let space = self.desk.read(cx).space;
        if !self.hub.read(cx).offers(key, space) {
            self.say("Mod is for other workspaces".into(), false, cx);
        } else if Panel::of(key).is_some() {
            self.show_key(&key.to_owned().into(), window, cx);
        } else {
            self.hub.update(cx, |hub, cx| hub.run_item(key, cx));
        }
    }

    pub(super) fn page_tab(
        &mut self,
        url: String,
        target: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> u64 {
        let open = self.tabs.iter().find(|tab| {
            self.holder(tab.id).is_some()
                && matches!(&tab.view, View::Web(view) if view.read(cx).url.starts_with(&url))
        });
        match open {
            Some(tab) => tab.id,
            None => self.fetch(Open::Kept(Box::new(Open::Web(url))), target, window, cx),
        }
    }

    pub(super) fn pressed(
        &mut self,
        key: &SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match key.as_ref() {
            "web" => self.open_home_page(window, cx),
            "strata" => self.open(Open::Strata("/"), window, cx),
            "notes" => self.toggle_notes(window, cx),
            "table" => self.open(Open::Table, window, cx),
            "usage" => self.open(Open::Usage, window, cx),
            "customise" => self.open(Open::Customise, window, cx),
            "settings" => self.open(Open::Preferences, window, cx),
            key if Panel::of(key).is_some() => {
                let key = SharedString::from(key.to_owned());
                if self.shows(&key, window, cx) {
                    self.close_area(self.area_of(&key, cx), window, cx);
                } else {
                    self.show_key(&key, window, cx);
                }
            }
            key => self.run_mod(key, window, cx),
        }
    }

    pub(super) fn rail(&self, window: &mut Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let ink = ink(cx);
        let hub = self.hub.read(cx);
        let [top, bottom] = hub.rail().map(|items| self.offered(items, cx));
        let fits = (top.len() + bottom.len() + 1) as f32 * RAIL_STEP
            <= f32::from(window.viewport_size().height) - AROUND_THE_BOTTOM - RAIL_EDGE;
        let compact = hub.look().compact == Some(true) || !fits;
        let step = if compact { RAIL_STEP - 6. } else { RAIL_STEP };
        let size = if compact {
            RAIL_BUTTON - 4.
        } else {
            RAIL_BUTTON
        };
        let gap = step - size;
        let active_page = self.active_page(cx);
        let settings = Item {
            key: "settings".into(),
            icon: IconName::Settings,
            title: "Settings".into(),
            feature: "",
        };
        let open_panel = self.shown_in(Area::Left, window, cx);
        let notes = self.notes_shown(window, cx);
        let button = |item: &Item, cx: &mut Context<Self>| {
            let on = open_panel.as_ref() == Some(&item.key)
                || active_page.as_ref() == Some(&item.key)
                || (item.key == "notes" && notes);
            let (key, tip) = (item.key.clone(), item.title.clone());
            let badge = self.badge(&item.key, cx);
            let button = div()
                .id(item.key.clone())
                .pressable(item.title.clone(), ink)
                .aria_toggled(on.into())
                .relative()
                .flex_shrink_0()
                .size(px(size))
                .flex()
                .items_center()
                .justify_center()
                .rounded(corner(8.))
                .cursor_pointer()
                .text_color(if on { ink.text } else { ink.muted })
                .hover(|style| {
                    let style = style.text_color(ink.text);
                    if on { style } else { style.bg(ink.raised) }
                })
                .child(self.hub.read(cx).bar_icon(item.icon, 17.))
                .children(badge.map(|badge| badge.top(px(3.)).right(px(3.))))
                .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                .on_click(cx.listener(move |this, _, window, cx| this.pressed(&key, window, cx)));
            if item.key == settings.key {
                return button;
            }
            let tool = item.key == "notes" || Panel::of(&item.key).is_none();
            self.movable(button, item, Area::Left, tool, cx)
        };
        let slot = |place: Div| {
            place
                .absolute()
                .left_0()
                .w_full()
                .h(px(size))
                .child(
                    div()
                        .absolute()
                        .left(px((43. - size) / 2.))
                        .size(px(size))
                        .rounded(corner(8.))
                        .bg(ink.overlay),
                )
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .top(px((size - 16.) / 2.))
                        .w(px(3.))
                        .h(px(16.))
                        .rounded_r(px(2.))
                        .bg(ink.mark),
                )
        };
        let mark =
            |name: &'static str, key: Option<&SharedString>, window: &mut Window, cx: &mut App| {
                let place = |items: &[Item]| items.iter().position(|item| Some(&item.key) == key);
                if let Some(at) = place(&top) {
                    let down = RAIL_EDGE + at as f32 * step;
                    Some(slot(div().top(glide(
                        (name, 0_u32),
                        down,
                        true,
                        window,
                        cx,
                    ))))
                } else {
                    let up = gap + (bottom.len() - 1 - place(&bottom)?) as f32 * step;
                    Some(slot(div().bottom(glide(
                        (name, 1_u32),
                        up,
                        true,
                        window,
                        cx,
                    ))))
                }
            };
        let marks = [
            mark("rail-panel", open_panel.as_ref(), window, cx),
            mark("rail-view", active_page.as_ref(), window, cx),
            mark("rail-notes", notes.then_some(&"notes".into()), window, cx),
        ];
        let on_settings = (active_page.as_ref() == Some(&settings.key))
            .then(|| fade("settings-mark", slot(div().top_0())));
        let top = top.iter().map(|item| button(item, cx)).collect::<Vec<_>>();
        let bottom = bottom
            .iter()
            .map(|item| button(item, cx))
            .collect::<Vec<_>>();
        let settings = button(&settings, cx);
        v_flex()
            .id("rail")
            .drag_over::<CarriedPanel>({
                let shade = ink.raised;
                move |style, _, _, _| style.bg(shade)
            })
            .on_drop(cx.listener(|this, carried: &CarriedPanel, window, cx| {
                this.land_item(carried, Area::Left, None, window, cx);
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    this.show_bar_menu(event.position, window, cx);
                }),
            )
            .w(px(RAIL))
            .flex_1()
            .min_h_0()
            .flex_shrink_0()
            .bg(ink.surface)
            .border_r_1()
            .border_color(ink.outline)
            .child(
                div()
                    .id("rail-icons")
                    .flex_1()
                    .min_h_0()
                    .scrolls()
                    .slim()
                    .child(
                        v_flex()
                            .relative()
                            .w_full()
                            .min_h_full()
                            .flex_shrink_0()
                            .items_center()
                            .pt(px(RAIL_EDGE))
                            .pb(px(gap))
                            .gap(px(gap))
                            .children(
                                marks
                                    .into_iter()
                                    .enumerate()
                                    .filter_map(|(at, mark)| Some(fade(("rail-mark", at), mark?))),
                            )
                            .children(top)
                            .child(div().flex_1())
                            .children(bottom),
                    ),
            )
            .child(
                v_flex()
                    .relative()
                    .flex_shrink_0()
                    .items_center()
                    .pb(px(RAIL_EDGE))
                    .children(on_settings)
                    .child(settings),
            )
    }
}
