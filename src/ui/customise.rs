mod added;

use super::controls::{
    Card, Room, cards, page, page_list, sections, stacked, switch, ticks, toggle, tracks,
};
use super::customised::{Item, ModPart, mod_icon};
use super::motion::fade;
use super::parts::{
    HubExt, ask_for_folders, button, confirm, dispatches, link, one_line, picks, quiet,
    small_button, spawn_then, tinted,
};
use super::preferences::look::LookSettings;
use super::preferences::wanted;
use super::welcome::offer;
use super::workspace::{ResetLayout, SetUpAgents};
use super::{Hub, Open, icon, lasted, now_ms, segments, setting, settings_section, tool};
use crate::agents::Agent;
use crate::agents::options::Picks;
use crate::ask::{self, Level};
use crate::custom::{
    self, Custom, EDITOR_SHORTCUTS, FILE_SHORTCUTS, FIXED, GROUPS, SHORTCUTS, TERMINAL_SHORTCUTS,
    WORKSPACES,
};
use crate::discord::LINK;
use crate::docks::{Area, End};
use crate::features::{self, Check, FEATURES, Feature};
use crate::frame::GRAB;
use crate::live::Activity;
use crate::mods::{self, Mod, Run};
use crate::settings::DiscordSettings;
use crate::strata::{self, CREDENTIAL};
use crate::theme::{corner, ink};
use crate::ui::buttons::{Button, ButtonVariants};
use crate::ui::floating::DropdownMenu;
use crate::ui::scroll::Scrolls;
use crate::unfinished::Place;
use crate::versions::{self, Install};
use crate::{beacon, remote, settings, system};
use added::{Added, Line, boxed, line, review, runs};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::{Disableable, Icon, Sizable, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::cell::Cell;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

const EVERYDAY: usize = 8;
const LOOK_EVERY: Duration = Duration::from_secs(2);
const PLACES: [(&str, Area, End); 5] = [
    ("Top of the bar", Area::Left, End::Top),
    ("Bottom of the bar", Area::Left, End::Bottom),
    ("Right side", Area::Right, End::Top),
    ("Below", Area::Bottom, End::Top),
    ("Hidden", Area::Hidden, End::Top),
];
const EXAMPLES: [(&str, &str, &str); 2] = [
    (
        "github-pull-requests",
        "GitHub pull requests",
        include_str!("../../examples/mods/github-pull-requests/mod.json"),
    ),
    (
        "devdocs",
        "DevDocs",
        include_str!("../../examples/mods/devdocs/mod.json"),
    ),
];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Section {
    Look,
    SideBar,
    Features,
    Shortcuts,
    Mods,
    Ask,
    Save,
}

impl Section {
    const ALL: [(Self, (&'static str, IconName)); 7] = [
        (Self::Look, ("Look", IconName::Palette)),
        (Self::SideBar, ("Side bar", IconName::PanelLeft)),
        (Self::Features, ("Features", IconName::ToggleRight)),
        (Self::Shortcuts, ("Shortcuts", IconName::Keyboard)),
        (Self::Mods, ("Mods", IconName::Puzzle)),
        (Self::Ask, ("Ask an agent", IconName::Sparkles)),
        (Self::Save, ("Export and reset", IconName::Save)),
    ];
}

#[derive(Clone, Copy, PartialEq)]
enum Adding {
    Page,
    Command,
    Place,
}

struct Form {
    adding: Adding,
    title: Entity<InputState>,
    value: Entity<InputState>,
    folder: Entity<InputState>,
    quietly: bool,
    problem: Option<String>,
}

#[derive(Clone)]
struct Dragged {
    is_icon: bool,
    key: SharedString,
    icon: Icon,
    title: SharedString,
}

impl Render for Dragged {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        h_flex()
            .h(px(32.))
            .px_3()
            .gap_2()
            .rounded(corner(8.))
            .bg(ink.overlay)
            .text_color(ink.text)
            .text_size(px(13.))
            .child(self.icon.clone())
            .child(self.title.clone())
    }
}

#[derive(Clone, Default)]
struct Found {
    git: bool,
    slate: bool,
    duet: bool,
    beacon: bool,
    strata: bool,
}

impl Found {
    fn has(&self, check: Check) -> bool {
        if check == Check::Duet {
            self.duet
        } else {
            self.slate
        }
    }
}

pub struct Customise {
    hub: Entity<Hub>,
    section: Section,
    room: Rc<Cell<Room>>,
    look: Entity<LookSettings>,
    landing: Option<(ElementId, bool)>,
    open: HashSet<String>,
    found: Option<Found>,
    running: Option<Vec<&'static str>>,
    _looking: Option<Task<()>>,
    form: Option<Form>,
    capturing: Option<(SharedString, Subscription)>,
    find: Entity<InputState>,
    every_shortcut: bool,
    request: Entity<TextareaState>,
    agent: Option<Agent>,
    level: Level,
    preparing: bool,
    ready: bool,
    installing: bool,
    custom_running: bool,
    original_kept: bool,
    is_shown: bool,
    added: Entity<Added>,
    _subscriptions: [Subscription; 5],
}

fn connection(watched: Option<bool>, runs: bool, is_installed: bool) -> (bool, &'static str) {
    match watched {
        Some(true) => (true, "Connected"),
        None => (false, "Start failed"),
        Some(false) if runs => (false, "Nothing shown"),
        Some(false) if is_installed => (false, "Not open"),
        Some(false) => (false, "Not installed"),
    }
}

fn install() -> Result<Install, String> {
    versions::program()
        .map(|exe| Install { exe })
        .map_err(|error| error.to_string())
}

fn source_of(hub: &Hub) -> PathBuf {
    hub.state
        .source
        .clone()
        .unwrap_or_else(|| hub.paths.data.join("source"))
}

fn has_newer_build(source: &Path) -> bool {
    let modified = |path: &Path| std::fs::metadata(path).and_then(|file| file.modified());
    modified(&ask::built(source))
        .ok()
        .zip(versions::program().and_then(|exe| modified(&exe)).ok())
        .is_some_and(|(built, running)| built > running)
}

fn card(cx: &App) -> Div {
    let ink = ink(cx);
    v_flex()
        .border_1()
        .border_color(ink.outline_strong)
        .rounded(corner(10.))
        .overflow_hidden()
}

fn note(text: impl Into<SharedString>, cx: &App) -> Div {
    quiet(12.5, text.into(), cx)
}

fn place_id(key: &str, area: Area) -> SharedString {
    format!("{key} in {}", area.name()).into()
}

fn titled(title: &'static str, text: &'static str, cx: &App) -> Div {
    settings_section(title, cx).child(note(text, cx).pb_3())
}

impl Customise {
    pub fn new(hub: Entity<Hub>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let kept = hub.read(cx).unfinished(&Place::Request);
        let kept = kept.unwrap_or_default().to_owned();
        let request = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder("Example: add a button to open our team's build page")
                .auto_grow(3, 10)
                .default_value(kept)
        });
        let find =
            cx.new(|cx| InputState::new(window, cx).placeholder("Find a shortcut by name or keys"));
        let added = cx.new(|cx| Added::new(hub.clone(), window, cx));
        let mut this = Self {
            _subscriptions: [
                cx.subscribe(&request, |this, request, event, cx| {
                    if matches!(event, InputEvent::Change) {
                        let text = request.read(cx).value();
                        this.hub.update(cx, |hub, cx| {
                            hub.keep_unfinished(Place::Request, &text, cx);
                        });
                    }
                }),
                cx.observe(&find, |_, _, cx| cx.notify()),
                cx.observe(&hub, |_, _, cx| cx.notify()),
                cx.observe(&added, |_, _, cx| cx.notify()),
                cx.observe_window_activation(window, |this, window, cx| {
                    if window.is_window_active() {
                        this.look_around(cx);
                    } else {
                        this.stop_capturing(cx);
                    }
                }),
            ],
            is_shown: false,
            added,
            look: cx.new(|cx| LookSettings::new(hub.clone(), window, cx)),
            hub,
            section: Section::Look,
            room: Rc::new(Cell::new(Room::of(window.viewport_size().width))),
            landing: None,
            open: HashSet::new(),
            found: None,
            running: None,
            _looking: None,
            form: None,
            capturing: None,
            find,
            every_shortcut: false,
            request,
            agent: None,
            level: Level::Decide,
            preparing: false,
            ready: false,
            installing: false,
            custom_running: false,
            original_kept: false,
        };
        this.look_around(cx);
        this
    }

    pub fn show(&mut self, shown: bool, cx: &mut Context<Self>) {
        if !shown {
            self.stop_capturing(cx);
        }
        self.is_shown = shown;
        self.follow_shared(cx);
    }

    fn go(&mut self, section: Section, cx: &mut Context<Self>) {
        self.section = section;
        self.capturing = None;
        if section == Section::Ask {
            self.look_around(cx);
        }
        self.follow_shared(cx);
        cx.notify();
    }

    fn stop_capturing(&mut self, cx: &mut Context<Self>) {
        if self.capturing.take().is_some() {
            cx.notify();
        }
    }

    fn follow_shared(&mut self, cx: &mut Context<Self>) {
        let (page, is_shown) = (cx.entity_id(), self.is_shown);
        let shared = self.hub.read(cx).shared.clone();
        let wanted = shared.update(cx, |shared, _| shared.wanted.take_if(|_| is_shown));
        if let Some(wanted) = wanted {
            self.section = Section::Mods;
            self.added.update(cx, |added, cx| added.unfold(wanted, cx));
        }
        let reads = is_shown && self.section == Section::Mods;
        self._looking = (reads && system::RUNS_SLATE_AND_DUET).then(|| Self::follow_running(cx));
        cx.defer(move |cx| {
            shared.update(cx, |shared, cx| shared.read_list(page, reads, cx));
        });
    }

    fn follow_running(cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            loop {
                let running = cx.background_spawn(async { remote::running() }).await;
                let told = this.update(cx, |this, cx| {
                    this.hub.read(cx).let_go_of_gone();
                    if this.running.as_ref() != Some(&running) {
                        this.running = Some(running);
                        cx.notify();
                    }
                });
                if told.is_err() {
                    break;
                }
                cx.background_executor().timer(LOOK_EVERY).await;
            }
        })
    }

    fn look_around(&mut self, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        let (home, beacon, source, strata) = (
            hub.paths.home.clone(),
            hub.paths.beacon.clone(),
            source_of(hub),
            hub.settings.strata_url.clone(),
        );
        self.hub.update(cx, |hub, cx| {
            hub.reload_mods(cx);
            hub.look_for_agents(cx);
        });
        let looking = async move {
            let found = Found {
                git: mods::program("git", &home, std::env::var_os("PATH").as_deref()).is_file(),
                slate: system::data("Programs")
                    .is_some_and(|programs| programs.join(r"Slate\Slate.exe").is_file()),
                duet: std::env::var_os("ProgramFiles")
                    .is_some_and(|programs| Path::new(&programs).join(r"Duet\Duet.exe").is_file()),
                beacon: beacon::is_connected(&beacon),
                strata: strata::saved_token(CREDENTIAL, &strata).is_ok_and(|token| token.is_some()),
            };
            let versions = install().map(|install| (install.is_custom(), install.has_original()));
            (found, versions, has_newer_build(&source))
        };
        spawn_then(cx, looking, |this, (found, versions, ready), cx| {
            this.found = Some(found);
            (this.custom_running, this.original_kept) = versions.unwrap_or_default();
            this.ready = ready;
            cx.notify();
        })
        .detach();
    }

    fn runs(&self, feature: &Feature) -> Option<bool> {
        Some(self.running.as_ref()?.contains(&feature.id))
    }

    fn standing(&self, feature: &Feature, cx: &App) -> Option<(bool, &'static str)> {
        let hub = self.hub.read(cx);
        if feature.is_mod && !hub.settings.custom.on(feature.id) {
            return None;
        }
        let found = self.found.as_ref()?;
        let answer =
            |yes: bool, on: &'static str, off: &'static str| (yes, if yes { on } else { off });
        Some(match feature.check {
            Check::Agent(agent) => answer(hub.is_installed(agent), "Installed", "Not installed"),
            Check::Git => answer(found.git, "Installed", "Not installed"),
            Check::Beacon => answer(found.beacon, "Connected", "No agent connected"),
            Check::Strata => answer(found.strata, "Signed in", "Not signed in"),
            Check::Discord => answer(hub.on_discord, "Connected", "Discord is not open"),
            Check::Slate | Check::Duet => connection(
                hub.is_watched_by(feature.id),
                self.runs(feature)?,
                found.has(feature.check),
            ),
            Check::Nothing => return None,
        })
    }

    fn remedy(&self, feature: &'static Feature, cx: &mut Context<Self>) -> Option<Button> {
        let hub = self.hub.read(cx);
        let found = self.found.as_ref()?;
        let (label, address) = match feature.check {
            Check::Agent(agent) if !hub.is_installed(agent) => {
                return Some(
                    button(SharedString::from(format!("get-{}", feature.id)), "Set up")
                        .on_click(dispatches(SetUpAgents)),
                );
            }
            Check::Git if !found.git => ("Get Git".to_owned(), feature.get?.to_owned()),
            Check::Slate | Check::Duet
                if !found.has(feature.check) && self.runs(feature) == Some(false) =>
            {
                (format!("Get {}", feature.name), feature.get?.to_owned())
            }
            Check::Strata if !found.strata => {
                ("Open Strata".to_owned(), hub.settings.strata_url.clone())
            }
            _ => return None,
        };
        Some(
            button(SharedString::from(format!("get-{}", feature.id)), label).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.hub.open(Open::Web(address.clone()), cx);
                },
            )),
        )
    }

    fn feature(&self, feature: &'static Feature, cx: &mut Context<Self>) -> Card {
        let ink = ink(cx);
        let on = self.hub.read(cx).settings.custom.on(feature.id);
        let state = self.standing(feature, cx);
        let is_met = feature.needs == "Nothing" || state.is_some_and(|(yes, _)| yes);
        let is_discord = feature.check == Check::Discord && on;
        let is_open = self.open.contains(feature.id);
        let needs = (!is_met).then(|| {
            let needs = if state == Some((false, "Nothing shown")) {
                feature.once_open.to_owned()
            } else {
                format!("Needs: {}", feature.needs)
            };
            tinted(12., ink.faint, needs)
        });
        let remedy = self.remedy(feature, cx).map(IntoElement::into_any_element);
        let switch = switch(feature.id, feature.name, on, cx).on_click(cx.listener(
            move |this, &on, _, cx| {
                this.hub
                    .update(cx, |hub, cx| hub.switch_feature(feature.id, on, cx));
            },
        ));
        line(
            self.room.get().columns,
            Line {
                id: format!("feature {}", feature.id).into(),
                icon: feature.icon,
                name: feature.name.into(),
                state,
                about: feature.about.into(),
                on,
                is_indented: feature.is_mod,
                fold: is_discord.then(|| {
                    let turn = cx.listener(|this, _, _, cx| this.turn(feature.id, cx));
                    (is_open, Box::new(turn) as _)
                }),
                acts: remedy
                    .into_iter()
                    .chain([switch.into_any_element()])
                    .collect(),
                notes: needs
                    .map(IntoElement::into_any_element)
                    .into_iter()
                    .collect(),
                inside: if is_discord && is_open {
                    vec![self.on_discord(cx).into_any_element()]
                } else {
                    Vec::new()
                },
            },
            cx,
        )
    }

    fn turn(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.open.remove(id) {
            self.open.insert(id.to_owned());
        }
        cx.notify();
    }

    fn rows(&self, wanted: fn(&Feature) -> bool, cx: &mut Context<Self>) -> Div {
        let rows = FEATURES
            .iter()
            .filter(|feature| {
                wanted(feature)
                    && (system::RUNS_SLATE_AND_DUET
                        || !matches!(feature.check, Check::Slate | Check::Duet))
            })
            .map(|feature| self.feature(feature, cx))
            .collect::<Vec<_>>();
        cards(self.room.get().columns, rows, cx)
    }

    fn on_discord(&self, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let hub = self.hub.read(cx);
        let badge = |at_work| match at_work {
            Activity::Working => ink.positive,
            Activity::Waiting => ink.muted,
            _ => ink.warning,
        };
        let line = |text: String| div().text_size(px(12.5)).child(text);
        let profile = hub.shown_on_discord().map(|shown| {
            h_flex()
                .gap_3()
                .when(shown.pictures, |this| {
                    this.child(
                        div()
                            .relative()
                            .size(px(64.))
                            .flex_shrink_0()
                            .child(
                                div()
                                    .size_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(corner(14.))
                                    .bg(rgb(0x0D0D0F))
                                    .child(
                                        svg()
                                            .path("lattice/mark.svg")
                                            .size(px(44.))
                                            .text_color(rgb(0xE8E8EA)),
                                    ),
                            )
                            .children(shown.at_work.map(|at_work| {
                                div()
                                    .absolute()
                                    .right(px(-5.))
                                    .bottom(px(-5.))
                                    .size(px(22.))
                                    .rounded_full()
                                    .border_3()
                                    .border_color(ink.surface)
                                    .bg(badge(at_work))
                            })),
                    )
                })
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(div().text_size(px(13.5)).font_medium().child("Lattice"))
                        .children(shown.details.map(line))
                        .children(shown.state.map(line))
                        .children(shown.since_ms.map(|since_ms| {
                            let open = Duration::from_millis(now_ms().saturating_sub(since_ms));
                            line(format!("{} so far", lasted(open))).text_color(ink.muted)
                        }))
                        .when(shown.link, |this| {
                            this.child(
                                div()
                                    .mt_1p5()
                                    .py_1()
                                    .rounded(corner(6.))
                                    .bg(ink.overlay)
                                    .text_center()
                                    .text_size(px(12.))
                                    .child(LINK.0),
                            )
                        }),
                )
        });
        let wanted = hub.settings.discord.clone();
        let choices = DiscordSettings::FLAGS.map(|(name, flag)| {
            let hub = self.hub.clone();
            toggle(name, *flag(&mut wanted.clone()), cx, move |on, cx| {
                hub.change_settings(|settings| *flag(&mut settings.discord) = on, cx);
            })
            .label(name)
        });
        h_flex()
                .flex_wrap()
                .items_start()
                .gap_5()
                .child(
                    v_flex()
                        .flex_1()
                        .min_w(px(240.))
                        .gap_2()
                        .child(note("What others see", cx))
                        .child(
                            div()
                                .p_3()
                                .rounded(corner(8.))
                                .bg(ink.surface)
                                .child(profile.unwrap_or_else(|| note("Nothing until an agent starts working.", cx))),
                        ),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w(px(240.))
                        .gap_2()
                        .child(note("What to show", cx))
                        .child(ticks(choices))
                        .child(note(
                            "Folder names, branches and session titles can reveal your work, so they are off by default. Discord hides the link on your own profile.",
                            cx,
                        )),
                )
    }

    fn features(&self, cx: &mut Context<Self>) -> Vec<Div> {
        vec![
            titled(
                "Features",
                "Turning off a feature immediately removes its controls, shortcuts and commands and stops its background tasks.",
                cx,
            )
            .child(self.rows(
                |feature| !feature.is_mod && !matches!(feature.check, Check::Agent(_)),
                cx,
            )),
            settings_section("Agents", cx).child(self.rows(|feature| matches!(feature.check, Check::Agent(_)), cx)),
        ]
    }

    fn drop_in(
        &mut self,
        dragged: &Dragged,
        area: Area,
        end: End,
        onto: Option<&Item>,
        cx: &mut Context<Self>,
    ) {
        let landing = self.landing.take();
        if dragged.key == "customise" && !matches!(area, Area::Left | Area::Hidden)
            || onto.is_some_and(|item| item.key == dragged.key)
        {
            return;
        }
        let onto = onto.map(|item| {
            let id = ElementId::from(place_id(&item.key, area));
            let after = landing.is_some_and(|(known, after)| after && known == id);
            (item.key.as_ref(), after)
        });
        self.hub.update(cx, |hub, cx| {
            hub.settle((&dragged.key, dragged.is_icon), area, end, onto, cx);
        });
    }

    fn place_menu(&self, item: &Item, now: usize) -> impl IntoElement + use<> {
        let (hub, key) = (self.hub.clone(), item.key.clone());
        tool(
            SharedString::from(format!("place-{now}-{key}")),
            IconName::Ellipsis,
            "Set position",
        )
        .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
            PLACES
                .into_iter()
                .enumerate()
                .filter(|(_, (_, area, _))| {
                    key != "customise" || matches!(area, Area::Left | Area::Hidden)
                })
                .fold(menu, |menu, (at, (name, area, end))| {
                    let (hub, key) = (hub.clone(), key.clone());
                    menu.item(PopupMenuItem::new(name).checked(at == now).on_click(
                        move |_, _, cx| {
                            hub.update(cx, |hub, cx| {
                                let is_icon = PLACES[now].1 == Area::Left;
                                hub.settle((&key, is_icon), area, end, Some((&key, false)), cx);
                            });
                        },
                    ))
                })
        })
    }

    fn placed(
        &self,
        item: Item,
        at: usize,
        (area, end): (Area, End),
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let ink = ink(cx);
        let id = ElementId::from(place_id(&item.key, area));
        let after = self
            .landing
            .as_ref()
            .and_then(|(known, after)| (*known == id).then_some(*after));
        let (over, passed, menu) = (item.key.clone(), id.clone(), self.place_menu(&item, at));
        let dragged = Dragged {
            is_icon: area == Area::Left,
            key: item.key.clone(),
            icon: self.hub.read(cx).bar_icon(item.icon, 14.),
            title: item.title.clone(),
        };
        h_flex()
            .id(id)
            .h(px(34.))
            .pl_2()
            .pr_1()
            .gap_2p5()
            .rounded(corner(7.))
            .border_y_1()
            .border_color(transparent_black())
            .cursor(GRAB)
            .text_size(px(13.))
            .hover(|style| style.bg(ink.raised))
            .child(
                self.hub
                    .read(cx)
                    .bar_icon(item.icon, 15.)
                    .text_color(ink.muted),
            )
            .child(one_line(item.title.clone()))
            .child(menu)
            .on_drag(dragged, |dragged, _, _, cx| cx.new(|_| dragged.clone()))
            .on_drag_move(
                cx.listener(move |this, event: &DragMoveEvent<Dragged>, _, cx| {
                    if !event.bounds.contains(&event.event.position) {
                        return;
                    }
                    let after = event.event.position.y >= event.bounds.center().y;
                    let landing = Some((passed.clone(), after));
                    if this.landing != landing {
                        this.landing = landing;
                        cx.notify();
                    }
                }),
            )
            .drag_over::<Dragged>(move |style, dragged, _, _| {
                if dragged.key == over {
                    return style;
                }
                let style = style.border_color(ink.text);
                if after == Some(true) {
                    style.border_t_0()
                } else {
                    style.border_b_0()
                }
            })
            .on_drop(cx.listener(move |this, dragged: &Dragged, _, cx| {
                this.drop_in(dragged, area, end, Some(&item), cx);
            }))
    }

    fn side_bar(&self, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let hub = self.hub.read(cx);
        let [top, bottom] = hub.rail();
        let away = |area| {
            let mut items = hub.panels_in(area);
            items.extend(hub.tools_in(area));
            items
        };
        let mut hidden = hub.icons();
        hidden.retain(|item| hub.custom().area(&item.key) == Area::Hidden);
        let places = [top, bottom, away(Area::Right), away(Area::Bottom), hidden];
        let places = PLACES
            .into_iter()
            .zip(places)
            .enumerate()
            .map(|(at, ((name, area, end), items))| {
                let is_empty = items.is_empty();
                v_flex()
                    .id(name)
                    .p_2()
                    .gap_0p5()
                    .rounded(corner(10.))
                    .border_1()
                    .border_color(ink.outline_strong)
                    .drag_over::<Dragged>(move |style, _, _, _| style.border_color(ink.muted))
                    .on_drop(cx.listener(move |this, dragged: &Dragged, _, cx| {
                        this.drop_in(dragged, area, end, None, cx);
                    }))
                    .child(
                        div()
                            .px_2()
                            .pt_1()
                            .pb_2()
                            .text_size(px(12.5))
                            .text_color(ink.muted)
                            .child(name),
                    )
                    .children(
                        items
                            .into_iter()
                            .map(|item| self.placed(item, at, (area, end), cx)),
                    )
                    .when(is_empty, |this| {
                        this.child(note("Drag an icon here", cx).px_2())
                    })
                    .when(at == 1, |this| {
                        this.child(
                            h_flex()
                                .h(px(34.))
                                .pl_2()
                                .pr_3()
                                .gap_2p5()
                                .text_size(px(13.))
                                .text_color(ink.muted)
                                .child(icon(IconName::Settings, 15.))
                                .child(one_line("Settings"))
                                .child(icon(IconName::Lock, 12.)),
                        )
                    })
            })
            .collect::<Vec<_>>();
        let stands = [[0, 0], [0, 1], [1, 2], [1, 2], [1, 2]];
        let places = stands.into_iter().zip(places);
        titled(
            "Side bar",
            "Drag icons to rearrange or right-click to hide. Settings stays visible and opens here if Customise is hidden.",
            cx,
        )
            .child(stacked(self.room.get().columns, px(12.), places))
            .child(
                h_flex().pt_3().child(
                    button("reset-layout", "Reset the layout")
                        .on_click(|_, window, cx| {
                            window.dispatch_action(Box::new(ResetLayout), cx);
                        }),
                ),
            )
    }

    fn shortcut_rows(&self, cx: &App) -> Vec<(SharedString, SharedString, Vec<String>)> {
        let hub = self.hub.read(cx);
        let custom = &hub.settings.custom;
        let in_files = FILE_SHORTCUTS
            .iter()
            .chain(EDITOR_SHORTCUTS)
            .filter(|_| custom.on("files"));
        let built_in = SHORTCUTS
            .iter()
            .filter(|shortcut| {
                features::of_action(shortcut.action).is_none_or(|feature| custom.on(feature))
            })
            .chain(TERMINAL_SHORTCUTS)
            .chain(in_files)
            .map(|shortcut| {
                (
                    shortcut.action.into(),
                    shortcut.label.into(),
                    custom::keys_of(shortcut, custom),
                )
            });
        let added = hub.active_mods().flat_map(|(found, manifest)| {
            manifest.commands.iter().enumerate().map(|(at, command)| {
                let key = ModPart::Command.key(&found.id, at);
                let keys = custom
                    .shortcuts
                    .get(key.as_ref())
                    .cloned()
                    .or_else(|| command.keys.clone())
                    .filter(|keys| !keys.is_empty());
                (
                    key,
                    SharedString::from(command.title.clone()),
                    keys.into_iter().collect(),
                )
            })
        });
        let shared = hub.shared_shortcuts().map(|(key, title)| {
            let keys = custom.shortcuts.get(key.as_ref()).cloned();
            (key, title, keys.into_iter().collect())
        });
        built_in.chain(added).chain(shared).collect()
    }

    fn capture(&mut self, action: SharedString, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        let listening = action.clone();
        let interceptor = cx.intercept_keystrokes(move |event, _, cx| {
            let pressed = &event.keystroke;
            cx.stop_propagation();
            let keys = if pressed.key == "escape" {
                None
            } else if custom::can_be_bound(pressed) {
                Some(pressed.unparse(cx.platform_info().os))
            } else {
                return;
            };
            this.update(cx, |this, cx| {
                this.capturing = None;
                if let Some(keys) = keys {
                    this.set_shortcut(&listening, Some(keys), cx);
                }
                cx.notify();
            })
            .ok();
        });
        self.capturing = Some((action, interceptor));
        cx.notify();
    }

    fn set_shortcut(&mut self, action: &str, keys: Option<String>, cx: &mut Context<Self>) {
        self.hub.change_custom(
            |custom| match keys {
                Some(keys) => {
                    custom.shortcuts.insert(action.to_owned(), keys);
                }
                None => {
                    custom.shortcuts.remove(action);
                }
            },
            cx,
        );
    }

    fn shortcuts(&self, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let rows = self.shortcut_rows(cx);
        let place = |action: &str| match action.split_once("::") {
            Some(("editor" | "input", _)) => 1,
            Some(("terminal", _)) => 2,
            _ => 0,
        };
        let mut placed = [const { Vec::new() }; 3];
        for (action, label, keys) in &rows {
            placed[place(action)].extend(keys.iter().map(|keys| (label.to_string(), keys.clone())));
        }
        let bound = &mut placed[0];
        bound.extend(FIXED.map(|keys| ("Go to tab by position".to_owned(), keys.to_owned())));
        bound.extend(
            WORKSPACES.map(|keys| ("Go to workspace by position".to_owned(), keys.to_owned())),
        );
        if self.hub.read(cx).settings.custom.on("groups") {
            bound.extend(GROUPS.map(|keys| ("Open group by position".to_owned(), keys.to_owned())));
        }
        let clashes = placed.map(|bound| custom::clashes(&bound));
        let changed = self.hub.read(cx).settings.custom.shortcuts.clone();
        let is_waiting = |action: &SharedString| {
            self.capturing
                .as_ref()
                .is_some_and(|(known, _)| known == action)
        };
        let clash = |action: &str, label: &str, keys: &[String]| {
            keys.iter().find_map(|keys| {
                let others = clashes[place(action)]
                    .get(keys)?
                    .iter()
                    .filter(|other| **other != *label)
                    .cloned()
                    .collect::<Vec<_>>();
                (!others.is_empty()).then(|| {
                    format!(
                        "{keys} is also used by {}. Only one of them will work.",
                        others.join(", ")
                    )
                })
            })
        };
        let typed = self.find.read(cx).value().trim().to_lowercase();
        let count = rows.len();
        let shortened = typed.is_empty() && !self.every_shortcut;
        let lines = rows
            .into_iter()
            .enumerate()
            .filter(|(at, (action, label, keys))| {
                if shortened {
                    *at < EVERYDAY
                        || changed.contains_key(action.as_ref())
                        || is_waiting(action)
                        || clash(action, label, keys).is_some()
                } else {
                    label.to_lowercase().contains(&typed)
                        || keys
                            .iter()
                            .any(|keys| keys.replace('-', "+").contains(&typed.replace(' ', "")))
                }
            })
            .map(|(_, row)| row)
            .enumerate()
            .map(|(at, (action, label, keys))| {
                let waiting = is_waiting(&action);
                let clash = clash(&action, &label, &keys);
                let altered = changed.contains_key(action.as_ref());
                let (change, reset) = (action.clone(), action.clone());
                let row = v_flex()
                    .py_1()
                    .border_b_1()
                    .border_color(ink.outline)
                    .child(
                        h_flex()
                            .min_h(px(28.))
                            .gap_2()
                            .text_size(px(13.))
                            .child(one_line(label.clone()))
                            .map(|this| {
                                if waiting {
                                    this.child(tinted(
                                        12.,
                                        ink.warning,
                                        "New keys or Esc to cancel",
                                    ))
                                } else if keys.is_empty() {
                                    this.child(tinted(12., ink.faint, "None"))
                                } else {
                                    this.children(
                                        keys.iter()
                                            .filter_map(|keys| custom::keystroke(keys))
                                            .map(Kbd::new),
                                    )
                                }
                            })
                            .child(
                                tool(
                                    ("change-keys", at),
                                    IconName::SquarePen,
                                    "Change the shortcut",
                                )
                                .on_click(cx.listener(
                                    move |this, _, _, cx| {
                                        this.capture(change.clone(), cx);
                                    },
                                )),
                            )
                            .child(
                                tool(("reset-keys", at), IconName::RotateCcw, "Reset to default")
                                    .disabled(!altered)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.set_shortcut(&reset, None, cx);
                                    })),
                            ),
                    )
                    .children(clash.map(|clash| tinted(12., ink.warning, clash)));
                Card {
                    name: label,
                    row,
                    opened: None,
                }
            });
        let lines = lines.collect::<Vec<_>>();
        let columns = self.room.get().columns;
        titled(
            "Shortcuts",
            "Terminals handle Ctrl+letter shortcuts. Add Shift or Alt to use a Lattice shortcut in a terminal.",
            cx,
        )
            .child(tracks(
                columns,
                [div().pb_2().child(
                    Input::new(&self.find)
                        .cleanable(true)
                        .prefix(icon(IconName::Search, 14.).text_color(ink.muted)),
                )],
            ))
            .map(|this| {
                if lines.is_empty() {
                    this.child(note("No matches. Search by command name or shortcut.", cx))
                } else {
                    this.child(cards(columns, lines, cx))
                }
            })
            .child(
                h_flex()
                    .pt_3()
                    .gap_2()
                    .when(typed.is_empty(), |this| {
                        this.child(
                            button("every-shortcut", if shortened {
                                    format!("Show all {count}")
                                } else {
                                    "Show fewer".to_owned()
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.every_shortcut ^= true;
                                    cx.notify();
                                })),
                        )
                    })
                    .when(!changed.is_empty(), |this| {
                        this.child(
                            button("reset-all-keys", "Reset all shortcuts")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.hub
                                        .change_custom(|custom| custom.shortcuts.clear(), cx);
                                })),
                        )
                    }),
            )
    }

    fn start_form(&mut self, adding: Adding, window: &mut Window, cx: &mut Context<Self>) {
        let mut field = |placeholder: &'static str| {
            cx.new(|cx| InputState::new(window, cx).placeholder(placeholder))
        };
        let value = match adding {
            Adding::Page => "https://",
            Adding::Command => "Program and arguments, for example git fetch --all",
            Adding::Place => r"A folder or file, for example ~\notes",
        };
        self.form = Some(Form {
            adding,
            title: field("Name"),
            value: field(value),
            folder: field("Working folder. Leave blank for the current folder"),
            quietly: false,
            problem: None,
        });
        cx.notify();
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        let Some(form) = &self.form else {
            return;
        };
        let typed = |input: &Entity<InputState>| input.read(cx).value().trim().to_owned();
        let (title, value, folder) = (typed(&form.title), typed(&form.value), typed(&form.folder));
        let manifest = written(form.adding, &title, &value, &folder, form.quietly);
        let checked = mods::parse(&manifest);
        let problem = match (title.is_empty(), value.is_empty(), checked) {
            (true, ..) => Some("Enter a name".to_owned()),
            (_, true, _) => Some("Fill in the second field".to_owned()),
            (_, _, Err(problem)) => Some(problem),
            _ => None,
        };
        if let Some(problem) = problem {
            if let Some(form) = &mut self.form {
                form.problem = Some(problem);
            }
            cx.notify();
            return;
        }
        self.form = None;
        self.add_mod(title, manifest, true, cx);
    }

    fn add_mod(&mut self, title: String, manifest: String, turn_on: bool, cx: &mut Context<Self>) {
        let folder = self.hub.read(cx).mods_folder();
        let writing = async move {
            let name = mods::folder_name(&title, |name| folder.join(name).exists());
            let target = folder.join(name);
            std::fs::create_dir_all(&target)
                .and_then(|()| std::fs::write(target.join(mods::MANIFEST), manifest))
                .map_err(|error| format!("{}: {error}", target.display()))?;
            Ok::<_, String>(mods::read(&target))
        };
        self.hub.update(cx, |_, cx| {
            spawn_then(cx, writing, move |hub, written, cx| match written {
                Ok(found) => {
                    if turn_on {
                        hub.change_custom(
                            |custom| {
                                custom.mods.insert(found.id, found.fingerprint);
                            },
                            cx,
                        );
                    }
                    hub.reload_mods(cx);
                }
                Err(problem) => hub.fail(problem, cx),
            })
            .detach();
        });
    }

    fn remove(&mut self, found: &Mod, window: &mut Window, cx: &mut Context<Self>) {
        let (id, folder) = (found.id.clone(), found.folder.clone());
        confirm(
            &self.hub,
            "Remove mod?",
            format!("Deletes the mod folder at {}.", folder.display()),
            "Remove it",
            move |hub, _, cx| {
                let folder = folder.clone();
                hub.change_custom(
                    |custom| {
                        custom.mods.remove(&id);
                    },
                    cx,
                );
                hub.in_background(
                    move || {
                        std::fs::remove_dir_all(&folder)
                            .map_err(|error| format!("{}: {error}", folder.display()))
                    },
                    cx,
                );
            },
            window,
            cx,
        );
        cx.notify();
    }

    fn form(&self, form: &Form, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let name = match form.adding {
            Adding::Page => "Add a web page button",
            Adding::Command => "Add a search command",
            Adding::Place => "Add a folder or file shortcut",
        };
        card(cx)
            .p_4()
            .gap_3()
            .child(div().text_size(px(13.5)).font_medium().child(name))
            .child(Input::new(&form.title).small())
            .child(Input::new(&form.value).small())
            .when(form.adding == Adding::Command, |this| {
                this.child(Input::new(&form.folder).small())
                    .child(h_flex().child(segments(
                        &[("In a terminal tab", false), ("In background", true)],
                        form.quietly,
                        cx,
                        picks(cx, |this, quietly, cx| {
                            if let Some(form) = &mut this.form {
                                form.quietly = quietly;
                            }
                            cx.notify();
                        }),
                    )))
            })
            .children(
                form.problem
                    .clone()
                    .map(|problem| tinted(12., ink.danger, problem)),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        button("add-mod", "Add and enable")
                            .primary()
                            .on_click(cx.listener(|this, _, _, cx| this.submit(cx))),
                    )
                    .child(button("cancel-mod", "Cancel").on_click(cx.listener(
                        |this, _, _, cx| {
                            this.form = None;
                            cx.notify();
                        },
                    ))),
            )
    }

    fn one_mod(&self, at: usize, found: &Mod, cx: &mut Context<Self>) -> Card {
        let ink = ink(cx);
        let consents = &self.hub.read(cx).settings.custom.mods;
        let on = found.active(consents).is_some();
        let changed = found.changed(consents);
        let manifest = found.manifest.as_ref().ok();
        let is_open = self.open.contains(&found.id);
        let lines = manifest
            .filter(|_| is_open)
            .map(|manifest| mods::may_run(manifest, &found.files));
        let (id, fingerprint) = (found.id.clone(), found.fingerprint.clone());
        let (turned, edited, opened, removed) = (
            found.id.clone(),
            found.folder.join(mods::MANIFEST),
            found.folder.clone(),
            found.clone(),
        );
        let tools = h_flex()
            .flex_wrap()
            .gap_2()
            .child(
                small_button(("mod-edit", at), "Edit mod.json").on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.hub.open(Open::File(edited.clone()), cx);
                    },
                )),
            )
            .child(
                small_button(("mod-folder", at), "Open folder")
                    .on_click(move |_, _, cx| cx.open_with_system(&opened)),
            )
            .child(small_button(("mod-remove", at), "Remove").on_click(
                cx.listener(move |this, _, window, cx| this.remove(&removed, window, cx)),
            ));
        let turn =
            move |this: &mut Self, _: &ClickEvent, _: &mut Window, cx: &mut Context<Self>| {
                this.turn(&turned, cx);
            };
        let act = if on || is_open || manifest.is_none() {
            switch(("mod-on", at), found.name().to_owned(), on, cx)
                .disabled(manifest.is_none())
                .on_click(cx.listener(move |this, &on, _, cx| {
                    this.hub.change_custom(
                        |custom| {
                            if on {
                                custom.mods.insert(id.clone(), fingerprint.clone());
                            } else {
                                custom.mods.remove(&id);
                            }
                        },
                        cx,
                    );
                }))
                .into_any_element()
        } else {
            review(&found.id)
                .on_click(cx.listener(turn.clone()))
                .into_any_element()
        };
        let problem = found.manifest.as_ref().err();
        let changed = changed.then_some("Mod changed. Review what it can run before re-enabling.");
        let notes = problem
            .map(|problem| tinted(12., ink.danger, problem.clone()))
            .into_iter()
            .chain(changed.map(|changed| tinted(12., ink.warning, changed)));
        let inside = lines.map(|lines| {
            boxed(cx)
                .when(lines.is_empty(), |this| {
                    this.child(note(
                        "Changes appearance only. Runs no commands and opens no pages.",
                        cx,
                    ))
                })
                .children(lines.into_iter().map(|line| runs(line, cx)))
        });
        let shown = Line {
            id: found.id.clone().into(),
            icon: mod_icon(manifest.and_then(|manifest| manifest.icon.as_deref())),
            name: found.name().to_owned().into(),
            state: None,
            about: manifest
                .map(|manifest| manifest.about.clone())
                .unwrap_or_default()
                .into(),
            on,
            is_indented: true,
            fold: Some((is_open, Box::new(cx.listener(turn)))),
            acts: vec![act],
            notes: notes.map(IntoElement::into_any_element).collect(),
            inside: inside
                .into_iter()
                .chain([tools])
                .map(IntoElement::into_any_element)
                .collect(),
        };
        line(self.room.get().columns, shown, cx)
    }

    fn mods(&self, cx: &mut Context<Self>) -> Vec<Div> {
        let found = self.hub.read(cx).mods.clone();
        let folder = self.hub.read(cx).mods_folder();
        let columns = self.room.get().columns;
        let mut added = self.added.update(cx, |added, cx| added.lines(columns, cx));
        added.extend(
            found
                .iter()
                .enumerate()
                .map(|(at, found)| self.one_mod(at, found, cx)),
        );
        let is_shared = self.hub.read(cx).shared.read(cx).is_there();
        let add = |id: &'static str, label: &'static str, adding, cx: &mut Context<Self>| {
            button(id, label).on_click(cx.listener(move |this, _, window, cx| {
                this.start_form(adding, window, cx);
            }))
        };
        let examples = EXAMPLES
            .iter()
            .filter(|(id, ..)| !found.iter().any(|known| known.id == *id))
            .map(|&(id, name, manifest)| {
                link(id, name, cx).on_click(cx.listener(move |this, _, _, cx| {
                    this.add_mod(id.to_owned(), manifest.to_owned(), false, cx);
                }))
            })
            .collect::<Vec<_>>();
        let own = titled(
            "Your own",
            "A mod folder contains mod.json. Mods can add pages, commands, panels, round table entries or folder shortcuts, or change how Lattice looks.",
            cx,
        )
        .child(
            h_flex()
                .flex_wrap()
                .gap_2()
                .child(add("new-page", "Add a page", Adding::Page, cx))
                .child(add("new-command", "Add a command", Adding::Command, cx))
                .child(add("new-place", "Add a folder or file", Adding::Place, cx))
                .child(
                    link("open-mods", "Open the mods folder", cx)
                        .on_click(move |_, _, cx| cx.open_with_system(&folder)),
                ),
        )
        .children(self.form.as_ref().map(|form| self.form(form, cx).mt_3()))
        .when(!examples.is_empty(), |this| {
            this.child(
                h_flex()
                    .pt_3()
                    .flex_wrap()
                    .gap_2()
                    .child(note("Add an example:", cx))
                    .children(examples),
            )
        });
        let added = (!added.is_empty()).then(|| {
            titled(
                "Added",
                "Review what a mod may do before turning it on.",
                cx,
            )
            .child(cards(columns, added, cx))
        });
        let built_in =
            settings_section("Built in", cx).child(self.rows(|feature| feature.is_mod, cx));
        let more = is_shared.then(|| {
            titled(
                "Add a mod",
                "Each compatible Graphite app asks for permission separately.",
                cx,
            )
            .child(self.added.update(cx, |added, cx| added.more(cx)))
        });
        let more = more.map(|more| ([0, 0], more));
        let adding = sections(columns, more.into_iter().chain([([1, 1], own)]));
        added.into_iter().chain([built_in, adding]).collect()
    }

    fn chosen_agent(&self, cx: &App) -> Option<Agent> {
        let hub = self.hub.read(cx);
        self.agent
            .filter(|agent| hub.agents().any(|known| known == *agent))
            .or_else(|| hub.agents().next())
    }

    fn change_it(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let request = self.request.read(cx).value().trim().to_owned();
        let Some(agent) = self.chosen_agent(cx) else {
            return;
        };
        if request.is_empty() {
            self.hub.fail("Describe the change you want first", cx);
            return;
        }
        let source = source_of(self.hub.read(cx));
        if self.level != Level::App || source.join(".git").exists() {
            self.start(agent, request, cx);
            return;
        }
        confirm(
            &cx.entity(),
            "Copy Lattice's source?",
            format!(
                "Lattice clones {} into {}. {} works on a branch there. Building requires Rust and Visual Studio Build Tools.",
                ask::REPOSITORY,
                source.display(),
                agent.name()
            ),
            "Copy and start",
            move |this, _, cx| this.start(agent, request.clone(), cx),
            window,
            cx,
        );
        cx.notify();
    }

    fn start(&mut self, agent: Agent, request: String, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        let (level, data, mods_folder, source) = (
            self.level,
            hub.paths.data.clone(),
            hub.mods_folder(),
            source_of(hub),
        );
        self.preparing = true;
        cx.notify();
        let sent = request.clone();
        let preparing = async move {
            let lattice = versions::program().map_err(|error| error.to_string())?;
            let (cwd, brief) = if level == Level::App {
                ask::prepare_source(&source, ask::REPOSITORY)?;
                let brief = ask::app_brief(&request, &source);
                (source, brief)
            } else {
                let brief = ask::mod_brief(level, &request, &mods_folder, &lattice);
                (mods_folder, brief)
            };
            Ok::<_, String>((cwd, ask::prompt(&data, &brief)?))
        };
        spawn_then(cx, preparing, move |this, prepared, cx| {
            this.preparing = false;
            this.hub.update(cx, |hub, cx| match prepared {
                Ok((cwd, prompt)) => {
                    hub.used(&Place::Request, &sent, cx);
                    hub.open(
                        Open::Ask {
                            agent,
                            cwd,
                            prompt,
                            picks: Picks::default(),
                        },
                        cx,
                    );
                }
                Err(problem) => hub.fail(problem, cx),
            });
            cx.notify();
        })
        .detach();
    }

    fn choose_source(&mut self, cx: &mut Context<Self>) {
        ask_for_folders(cx, "Use source", false, |this, folders, cx| {
            let Some(folder) = folders.into_iter().next() else {
                return;
            };
            this.hub.update(cx, |hub, cx| {
                if ask::is_source(&folder) {
                    hub.state.source = Some(folder);
                    hub.save_state(cx);
                } else {
                    hub.fail("Choose a folder containing the Lattice source code", cx);
                }
            });
            this.look_around(cx);
        });
    }

    fn switch_version(&mut self, back: bool, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        let source = source_of(hub);
        let saved = [hub.paths.settings.clone(), hub.paths.state.clone()];
        self.installing = true;
        cx.notify();
        let switching = async move {
            let install = install()?;
            if back {
                return install.go_back().map_err(|error| error.to_string());
            }
            let build = ask::built(&source);
            let check = Run {
                program: build.display().to_string(),
                args: vec!["--self-check".to_owned()],
                folder: None,
            };
            mods::run_quietly(&check, &source).map_err(|problem| {
                format!("New build did not start. Your version is unchanged. {problem}")
            })?;
            let original = !install.is_custom();
            for file in &saved {
                settings::keep(file, original)
                    .map_err(|error| format!("{}: {error}", file.display()))?;
            }
            install.install(&build).map_err(|error| error.to_string())
        };
        spawn_then(cx, switching, |this, switched, cx| {
            this.installing = false;
            this.hub.update(cx, |hub, cx| match switched {
                Ok(()) => hub.say("The new build will run next time you open Lattice", cx),
                Err(problem) => hub.fail(problem, cx),
            });
            this.look_around(cx);
        })
        .detach();
    }

    fn ask(&self, cx: &mut Context<Self>) -> Vec<Div> {
        let ink = ink(cx);
        let agent = self.chosen_agent(cx);
        let hub = self.hub.read(cx);
        let source = source_of(hub);
        let chosen = hub.state.source.is_some();
        let shown = hub.short(&source);
        let options = hub
            .agents()
            .map(|agent| (agent.name(), agent))
            .collect::<Vec<_>>();
        let pick_agent = picks(cx, |this: &mut Self, agent, cx| {
            this.agent = Some(agent);
            cx.notify();
        });
        let pick_level = picks(cx, |this: &mut Self, level, cx| {
            this.level = level;
            cx.notify();
        });
        let request = titled(
            "Ask an agent",
            "Describe the change you want. A new tab opens so you can follow the agent's work and reply.",
            cx,
        ).child(v_flex()
                    .gap_3()
                    .child(Textarea::new(&self.request).text_size(px(13.)))
                    .child(v_flex()
                    .child(setting("Agent").map(|this| match agent {
                        Some(agent) => this.child(segments(&options, agent, cx, pick_agent)),
                        None => this.child(offer("Install or turn on an agent to continue", cx)),
                    }))
                    .child(setting("What to change").child(segments(
                        &[
                            ("Let the agent decide", Level::Decide),
                            ("A mod", Level::Mod),
                            ("The app itself", Level::App),
                        ],
                        self.level,
                        cx,
                        pick_level,
                    ))))
                    .child(note(
                        match self.level {
                            Level::Decide => "The agent creates a mod if possible or tells you when Lattice itself needs to change.",
                            Level::Mod => "The new mod starts disabled. Review it under Mods before turning it on.",
                            Level::App => "The agent edits and builds a copy of Lattice for changes a mod can't make. May take a while.",
                        },
                        cx,
                    ))
                    .when(self.level == Level::App, |block| {
                        block.child(
                            setting("Source")
                                .child(
                                    one_line(if chosen {
                                        shown.clone()
                                    } else {
                                        format!("A copy in {shown}")
                                    })
                                    .text_color(ink.muted),
                                )
                                .child(
                                    button("choose-source", "Choose a folder")
                                        .on_click(cx.listener(|this, _, _, cx| this.choose_source(cx))),
                                ),
                        )
                    })
                    .child(
                        h_flex().child(
                            Button::new("change-it")
                                .primary()
                                .label(if self.preparing { "Preparing" } else { "Change it" })
                                .disabled(self.preparing || agent.is_none())
                                .on_click(cx.listener(|this, _, window, cx| this.change_it(window, cx))),
                        ),
                    ));
        let version = titled(
                        "Your version",
                        if self.custom_running {
                            "You're running a local build. The original version is saved alongside it."
                        } else {
                            "Once an agent builds a custom version, you can switch to it here. Lattice keeps the original."
                        },
                        cx,
                    )
                    .child(
                        h_flex()
                            .flex_wrap()
                            .gap_2()
                            .child(
                                button("use-version", if self.installing { "Checking" } else { "Use version" })
                                    .disabled(!self.ready || self.installing)
                                    .on_click(cx.listener(|this, _, _, cx| this.switch_version(false, cx))),
                            )
                            .child(
                                button("go-back", "Go back to the original")
                                    .disabled(!(self.custom_running && self.original_kept) || self.installing)
                                    .on_click(cx.listener(|this, _, _, cx| this.switch_version(true, cx))),
                            )
                            .child(
                                tool("check-build", IconName::RefreshCw, "Check for builds")
                                    .on_click(cx.listener(|this, _, _, cx| this.look_around(cx))),
                            ),
                    )
                    .when(!self.ready, |this| this.child(note("No newer build yet", cx).pt_2()));
        vec![sections(
            self.room.get().columns,
            [([0, 0], request), ([1, 1], version)],
        )]
    }

    fn save(&self, cx: &mut Context<Self>) -> Vec<Div> {
        let ink = ink(cx);
        let kept = settings_section("Export and import", cx)
            .child(
                setting("Export")
                    .about("Save your look, features, side bar, shortcuts and mods to a file")
                    .child(
                        button("export", "Export")
                            .on_click(cx.listener(|this, _, _, cx| this.export(cx))),
                    ),
            )
            .child(
                setting("Import")
                    .about("Replace them with the ones from a file")
                    .child(button("import", "Import").on_click(cx.listener(
                        |this, _, window, cx| {
                            this.import(window, cx);
                        },
                    ))),
            );
        let reset = settings_section("Reset", cx)
                .child(
                    setting("Restore defaults")
                        .about("Your look and the mod folders stay as they are")
                        .child(button("reset", "Restore defaults").on_click(cx.listener(
                            |this, _, window, cx| {
                                this.reset(window, cx);
                            },
                        ))),
                )
                .child(
                    note("To start without customisations, hold Shift while opening Lattice or start it with --plain.", cx)
                        .text_color(ink.faint)
                        .pt_2(),
                );
        let columns = self.room.get().columns;
        vec![sections(columns, [([0, 0], kept), ([1, 1], reset)])]
    }

    fn export(&mut self, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        let (settings, folder, home) = (
            hub.settings.clone(),
            hub.mods_folder(),
            hub.paths.home.clone(),
        );
        let chosen = cx.prompt_for_new_path(&home, Some("lattice-customisation.json"));
        let hub = self.hub.clone();
        cx.spawn(async move |_, cx| {
            let Ok(Ok(Some(path))) = chosen.await else {
                return;
            };
            let written = cx
                .background_spawn(async move {
                    let bundle = custom::bundle(&settings, &folder)?;
                    let text = serde_json::to_string_pretty(&bundle).map_err(|e| e.to_string())?;
                    std::fs::write(&path, text).map_err(|error| error.to_string())
                })
                .await;
            hub.update(cx, |hub, cx| match written {
                Ok(()) => hub.say("Exported", cx),
                Err(problem) => hub.fail(problem, cx),
            });
        })
        .detach();
    }

    fn import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Import".into()),
        });
        let hub = self.hub.clone();
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let read = cx
                .background_spawn(async move {
                    let text = std::fs::read_to_string(path).map_err(|error| error.to_string())?;
                    custom::read_bundle(&text)
                })
                .await;
            this.update_in(cx, |_, window, cx| match read {
                Ok(bundle) => {
                    let names = bundle.mods.keys().cloned().collect::<Vec<_>>().join(", ");
                    confirm(
                        &hub,
                        "Import customisation?",
                        format!(
                            "Replaces your feature settings, side bar, shortcuts and appearance. Mods replaced and disabled: {}",
                            if names.is_empty() { "none" } else { &names }
                        ),
                        "Import",
                        move |hub, _, cx| {
                            let folder = hub.mods_folder();
                            let mut restored = Ok(());
                            hub.change_settings(
                                |settings| {
                                    restored = custom::restore(&bundle, settings, &folder);
                                },
                                cx,
                            );
                            if let Err(problem) = restored {
                                hub.fail(problem, cx);
                            }
                            hub.reload_mods(cx);
                        },
                        window,
                        cx,
                    );
                    cx.notify();
                }
                Err(problem) => hub.fail(problem, cx),
            })
            .ok();
        })
        .detach();
    }

    fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        confirm(
            &self.hub,
            "Restore defaults?",
            "Enables all features, resets the side bar and shortcuts, and disables all mods. Appearance settings and mod folders stay unchanged.".to_owned(),
            "Reset",
            |hub, _, cx| {
                hub.change_settings(
                    |settings| {
                        settings.custom = Custom::default();
                        settings.beacon_inside = true;
                    },
                    cx,
                );
            },
            window,
            cx,
        );
        cx.notify();
    }
}

fn written(adding: Adding, title: &str, value: &str, folder: &str, quietly: bool) -> String {
    let entry = match adding {
        Adding::Page => serde_json::json!({"pages": [{"title": title, "url": value}]}),
        Adding::Place => serde_json::json!({"places": [{"title": title, "path": value}]}),
        Adding::Command => serde_json::json!({"commands": [{
            "title": title,
            "run": mods::split(value),
            "folder": if folder.is_empty() { "current" } else { folder },
            "in": if quietly { "quietly" } else { "terminal" },
        }]}),
    };
    let mut manifest = serde_json::json!({"name": title});
    if let (Some(manifest), Some(entry)) = (manifest.as_object_mut(), entry.as_object()) {
        manifest.extend(entry.clone());
    }
    format!("{manifest:#}\n")
}

impl Render for Customise {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let plain = self.hub.read(cx).plain;
        if self.section == Section::Mods {
            self.added.update(cx, |added, cx| added.prepare(window, cx));
        }
        wanted::show_everything(cx);
        let room = self.room.get();
        self.look.update(cx, |look, _| look.columns = room.columns);
        let body = match self.section {
            Section::Look => vec![div().child(self.look.clone())],
            Section::SideBar => vec![self.side_bar(cx)],
            Section::Features => self.features(cx),
            Section::Shortcuts => vec![self.shortcuts(cx)],
            Section::Mods => self.mods(cx),
            Section::Ask => self.ask(cx),
            Section::Save => self.save(cx),
        };
        let this = cx.weak_entity();
        let list = page_list(
            "Customise",
            &Section::ALL,
            Some(self.section),
            room,
            window,
            cx,
            move |section, _, cx| {
                this.update(cx, |this, cx| this.go(section, cx)).ok();
            },
        );
        let off = plain.then(|| {
            div()
                .p_3()
                .rounded(corner(8.))
                .border_1()
                .border_color(ink.warning)
                .text_size(px(12.5))
                .child("Customisations are off for this launch. Changes apply when you next start Lattice normally.")
        });
        let at = self.section as usize;
        let parts = off
            .into_iter()
            .chain(body)
            .map(IntoElement::into_any_element);
        Room::follow(&self.room, cx).child(list).child(
            div()
                .id(("customise", at))
                .flex_1()
                .min_w_0()
                .h_full()
                .scrolls()
                .child(fade(
                    ("part-in", at),
                    div().px(room.around()).py_6().child(page(parts)),
                )),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(windows)]
    use crate::ui::session::tests::Told;
    #[cfg(windows)]
    use gpui_kit::TestAppContext;
    #[cfg(windows)]
    use std::io::Write;
    use std::prelude::v1::test;

    #[test]
    fn slate_and_duet_say_whether_they_are_there_open_or_connected() {
        for (watched, runs, is_installed, says) in [
            (Some(false), false, false, "Not installed"),
            (Some(false), false, true, "Not open"),
            (Some(false), true, true, "Nothing shown"),
            (Some(false), true, false, "Nothing shown"),
            (Some(true), true, true, "Connected"),
            (Some(true), false, false, "Connected"),
            (None, true, true, "Start failed"),
        ] {
            let is_well = says == "Connected";
            assert_eq!(connection(watched, runs, is_installed), (is_well, says));
        }
        for id in features::CONNECTED {
            let feature = FEATURES.iter().find(|feature| feature.id == id).unwrap();
            assert!(feature.once_open.contains(feature.name));
        }
    }

    #[cfg(windows)]
    #[gpui_kit::test]
    fn the_page_is_told_when_a_program_connects_and_leaves(cx: &mut TestAppContext) {
        let mut told = Told::new("customise", cx);
        let hub = told.hub.clone();
        hub.update(told.cx, |hub, cx| {
            for agent in Agent::ALL {
                hub.switch_feature(agent.key(), false, cx);
            }
            hub.switch_feature("slate", true, cx);
        });
        let page = told
            .cx
            .update(|window, cx| cx.new(|cx| Customise::new(hub, window, cx)));
        page.update(told.cx, |page, cx| {
            page.show(true, cx);
            page.go(Section::Mods, cx);
        });
        let program = std::env::current_exe().unwrap();
        let program = program.file_stem().unwrap().to_string_lossy();
        let program = program.to_ascii_lowercase();
        let seen = Rc::new(Cell::new(None));
        let sees = seen.clone();
        let _seeing = told.cx.update(|_, cx| {
            cx.observe(&page, move |page, cx| {
                sees.set(page.read(cx).hub.read(cx).is_watched_by(&program));
            })
        });
        told.until(|cx| page.read_with(cx, |page, _| page.running.is_some()));
        let data = told.hub.read_with(told.cx, |hub, _| hub.paths.data.clone());
        let endpoint = std::fs::read_to_string(data.join("endpoint")).unwrap();
        let (name, token) = endpoint.split_once('\n').unwrap();
        let hello = format!("LAT1{}{{\"op\":\"subscribe\"}}\n", &token[..64]);
        let mut pipe = crate::pipe::connect(name).unwrap();
        pipe.write_all(hello.as_bytes()).unwrap();
        told.until(|_| seen.get() == Some(true));
        drop(pipe);
        told.until(|_| seen.get() == Some(false));
        page.update(told.cx, |page, cx| page.show(false, cx));
        page.read_with(told.cx, |page, _| assert!(page._looking.is_none()));
    }

    #[test]
    fn the_form_writes_a_mod_that_reads_back() {
        let command = written(
            Adding::Command,
            "Fetch",
            r#"git log -1 "--format=%s %an""#,
            "",
            true,
        );
        let command = mods::parse(&command).unwrap();
        assert_eq!(
            command.commands[0].run.args,
            ["log", "-1", "--format=%s %an"]
        );
        assert_eq!(command.commands[0].run.folder.as_deref(), Some("current"));
        assert!(command.commands[0].quietly);
        let page = written(Adding::Page, "Docs", "https://example.com", "", false);
        assert_eq!(mods::parse(&page).unwrap().pages[0].title, "Docs");
        assert!(mods::parse(&written(Adding::Page, "x", "nope", "", false)).is_err());
    }

    #[test]
    fn the_shipped_examples_offered_in_the_page_are_valid() {
        for (_, name, manifest) in EXAMPLES {
            assert_eq!(mods::parse(manifest).unwrap().name, name);
        }
    }

    #[cfg(windows)]
    #[gpui_kit::test]
    fn the_request_for_a_change_waits_until_an_agent_has_it(cx: &mut TestAppContext) {
        let told = Told::new("requested", cx);
        let hub = told.hub.clone();
        let opened = |cx: &mut gpui_kit::VisualTestContext| {
            cx.update(|window, cx| cx.new(|cx| Customise::new(hub.clone(), window, cx)))
        };
        let page = opened(told.cx);
        page.update_in(told.cx, |page, window, cx| {
            page.request.clone().update(cx, |request, cx| {
                request.replace_all("Paint it green", window, cx);
            });
        });
        told.cx.run_until_parked();
        drop(page);
        let page = opened(told.cx);
        page.read_with(told.cx, |page, cx| {
            assert_eq!(page.request.read(cx).value(), "Paint it green");
        });
        hub.update(told.cx, |hub, cx| {
            hub.used(&Place::Request, "Paint it", cx);
            assert_eq!(hub.unfinished(&Place::Request), Some("Paint it green"));
            hub.used(&Place::Request, "Paint it green", cx);
            assert_eq!(hub.unfinished(&Place::Request), None);
        });
        drop((page, hub));
        told.end();
    }
}
