mod added;

use super::controls::{columns, sections, ticks, toggle};
use super::customised::{Item, ModPart, mod_icon};
use super::parts::{
    HubExt, ask_for_folders, button, confirm, dispatches, headline, one_line, picks, quiet,
    small_button, spawn_then, tinted,
};
use super::preferences::look::LookSettings;
use super::preferences::wanted;
use super::welcome::offer;
use super::workspace::{ResetLayout, SetUpAgents};
use super::{Hub, Open, heading, icon, lasted, now_ms, segments, setting, tool};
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
use crate::live::Activity;
use crate::mods::{self, Mod, Run};
use crate::settings::DiscordSettings;
use crate::strata::{self, CREDENTIAL};
use crate::theme::{corner, ink};
use crate::versions::{self, Install};
use crate::{beacon, settings, system};
use added::{Added, Card, boxed, mod_card, runs};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, Icon, Sizable, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

const EVERYDAY: usize = 8;
const CARDS: Size<Pixels> = size(px(8.), px(8.));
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

#[derive(Clone, Copy, PartialEq)]
enum Section {
    Look,
    SideBar,
    Features,
    Shortcuts,
    Mods,
    Ask,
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
    look: Entity<LookSettings>,
    landing: Option<(ElementId, bool)>,
    open: HashSet<String>,
    found: Option<Found>,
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
    _subscriptions: [Subscription; 4],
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

fn title_block(title: &'static str, text: &'static str, cx: &App) -> Div {
    v_flex()
        .gap_1()
        .child(heading(title, cx))
        .child(note(text, cx))
}

impl Customise {
    pub fn new(hub: Entity<Hub>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let request = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder("For example: add a button that opens our team's build page")
                .auto_grow(3, 10)
        });
        let find =
            cx.new(|cx| InputState::new(window, cx).placeholder("Find a shortcut by name or keys"));
        let added = cx.new(|cx| Added::new(hub.clone(), window, cx));
        let mut this = Self {
            _subscriptions: [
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
            landing: None,
            open: HashSet::new(),
            found: None,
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
        cx.defer(move |cx| {
            shared.update(cx, |shared, cx| shared.read_list(page, reads, cx));
        });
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

    fn standing(&self, feature: &Feature, cx: &App) -> Option<(bool, &'static str)> {
        let hub = self.hub.read(cx);
        if feature.is_mod && !hub.settings.custom.on(feature.id) {
            return Some((false, "Off"));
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
            Check::Slate | Check::Duet => match hub.is_watched_by(feature.id) {
                Some(true) => (true, "Connected"),
                Some(false) if found.has(feature.check) => (false, "Waiting for it to connect"),
                Some(false) => (false, "Not installed"),
                None => (false, "Could not start"),
            },
            Check::Nothing => return None,
        })
    }

    fn remedy(&self, feature: &'static Feature, cx: &mut Context<Self>) -> Option<Button> {
        let hub = self.hub.read(cx);
        let found = self.found.as_ref()?;
        let (label, address) = match feature.check {
            Check::Agent(agent) if !hub.is_installed(agent) => {
                return Some(
                    button(
                        SharedString::from(format!("get-{}", feature.id)),
                        "Set it up",
                    )
                    .on_click(dispatches(SetUpAgents)),
                );
            }
            Check::Git if !found.git => ("Get Git".to_owned(), feature.get?.to_owned()),
            Check::Slate | Check::Duet
                if !found.has(feature.check) && hub.is_watched_by(feature.id) != Some(true) =>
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

    fn feature(&self, feature: &'static Feature, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let on = self.hub.read(cx).settings.custom.on(feature.id);
        let state = self.standing(feature, cx);
        let is_met = feature.needs == "Nothing" || state.is_some_and(|(yes, _)| yes);
        let remedy = self.remedy(feature, cx);
        card(cx)
            .p_3()
            .gap_1p5()
            .child(
                h_flex()
                    .gap_2()
                    .text_color(if on { ink.text } else { ink.muted })
                    .child(icon(feature.icon, 15.))
                    .child(div().text_size(px(13.5)).font_medium().child(feature.name))
                    .children(state.map(|(yes, text)| {
                        div()
                            .px_1p5()
                            .rounded(corner(4.))
                            .bg(ink.raised)
                            .text_size(px(11.))
                            .text_color(if yes { ink.positive } else { ink.muted })
                            .child(text)
                    }))
                    .child(div().flex_1())
                    .child(
                        Switch::new(feature.id)
                            .small()
                            .checked(on)
                            .on_click(cx.listener(move |this, &on, _, cx| {
                                this.hub
                                    .update(cx, |hub, cx| hub.switch_feature(feature.id, on, cx));
                            })),
                    ),
            )
            .child(note(feature.about, cx))
            .when(!is_met, |this| {
                this.child(tinted(11.5, ink.faint, format!("Needs: {}", feature.needs)))
            })
            .children(remedy.map(|remedy| h_flex().pt_1().child(remedy)))
    }

    fn rows(&self, mods: bool, cx: &mut Context<Self>) -> Div {
        let rows = FEATURES
            .iter()
            .filter(|feature| {
                feature.is_mod == mods
                    && (system::RUNS_SLATE_AND_DUET
                        || !matches!(feature.check, Check::Slate | Check::Duet))
            })
            .map(|feature| self.feature(feature, cx))
            .collect::<Vec<_>>();
        let on_discord = mods && self.hub.read(cx).settings.custom.on("discord");
        v_flex()
            .gap_2()
            .child(columns(
                if mods { "built-in-mods" } else { "features" },
                330.,
                CARDS,
                rows,
            ))
            .children(on_discord.then(|| self.on_discord(cx)))
    }

    fn on_discord(&self, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let hub = self.hub.read(cx);
        let badge = |at_work| match at_work {
            Activity::Working => ink.positive,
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
        card(cx).p_3().child(
            h_flex()
                .items_start()
                .gap_5()
                .child(
                    v_flex()
                        .w(px(300.))
                        .flex_shrink_0()
                        .gap_2()
                        .child(note("What others see", cx))
                        .child(
                            div()
                                .p_3()
                                .rounded(corner(8.))
                                .bg(ink.surface)
                                .child(profile.unwrap_or_else(|| note("Nothing, until an agent works.", cx))),
                        ),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_2()
                        .child(note("What to show", cx))
                        .child(ticks(choices))
                        .child(note(
                            "Folder, branch and session title can give away what you work on, so they are off until you choose them. Discord doesn't show you the link on your own profile.",
                            cx,
                        )),
                ),
        )
    }

    fn features(&self, cx: &mut Context<Self>) -> Div {
        v_flex()
            .gap_3()
            .child(note(
                "Turning something off removes its buttons, commands, shortcuts and background work at once. Nothing needs a restart.",
                cx,
            ))
            .child(self.rows(false, cx))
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
            "Choose its place",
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
            .cursor_grab()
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
                    .flex_grow(1.)
                    .flex_basis(px(200.))
                    .min_h(px(132.))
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
                        this.child(div().flex_1()).child(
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
        v_flex()
            .gap_3()
            .child(note(
                "Drag an icon to where you want it, or hide it. You can also drag and right-click the icons themselves. Settings stays, and opens this page when Customise is hidden.",
                cx,
            ))
            .child(h_flex().flex_wrap().items_stretch().gap_2().children(places))
            .child(
                h_flex().child(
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
        bound.extend(FIXED.map(|keys| ("Go to a tab by its place".to_owned(), keys.to_owned())));
        bound.extend(
            WORKSPACES.map(|keys| ("Go to a workspace by its place".to_owned(), keys.to_owned())),
        );
        if self.hub.read(cx).settings.custom.on("groups") {
            bound.extend(
                GROUPS.map(|keys| ("Open a group by its place".to_owned(), keys.to_owned())),
            );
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
                v_flex()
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
                                        "Press the new keys, or Esc",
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
                                tool(("reset-keys", at), IconName::RotateCcw, "Back to standard")
                                    .disabled(!altered)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.set_shortcut(&reset, None, cx);
                                    })),
                            ),
                    )
                    .children(clash.map(|clash| tinted(12., ink.warning, clash)))
            });
        let lines = lines.collect::<Vec<_>>();
        v_flex()
            .gap_3()
            .child(note(
                "Inside a terminal, a plain Ctrl and letter goes to the program there. Add Shift or Alt to reach Lattice from a terminal.",
                cx,
            ))
            .child(
                Input::new(&self.find)
                    .max_w(px(520.))
                    .cleanable(true)
                    .prefix(icon(IconName::Search, 14.).text_color(ink.muted)),
            )
            .map(|this| {
                if lines.is_empty() {
                    this.child(note("No shortcut matches. Try another word or its keys.", cx))
                } else {
                    this.child(columns("shortcuts", 460., size(px(40.), px(0.)), lines))
                }
            })
            .child(
                h_flex()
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
                            button("reset-all-keys", "Reset every shortcut")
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
            folder: field("Folder it runs in. Empty: the folder you work in"),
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
            (true, ..) => Some("Give it a name".to_owned()),
            (_, true, _) => Some("The second field is empty".to_owned()),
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
            "Remove this mod?",
            format!("Its folder, {}, is deleted.", folder.display()),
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
            Adding::Page => "A web page with its own button",
            Adding::Command => "A command in search",
            Adding::Place => "A folder or file in search",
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
                        &[("In a terminal tab", false), ("Quietly", true)],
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
                        button("add-mod", "Add and turn on")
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

    fn one_mod(&self, at: usize, found: &Mod, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let consents = &self.hub.read(cx).settings.custom.mods;
        let on = found.active(consents).is_some();
        let changed = found.changed(consents);
        let manifest = found.manifest.as_ref().ok();
        let shows = manifest.is_some() && (!on || self.open.contains(&found.id));
        let lines = manifest
            .filter(|_| shows)
            .map(|manifest| mods::may_run(manifest, &found.files));
        let (id, fingerprint) = (found.id.clone(), found.fingerprint.clone());
        let (toggle, edited, opened, removed) = (
            found.id.clone(),
            found.folder.join(mods::MANIFEST),
            found.folder.clone(),
            found.clone(),
        );
        let mut tools = Vec::new();
        if on {
            tools.push(
                tool(("mod-what", at), IconName::Info, "What it may run")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.open.remove(&toggle) {
                            this.open.insert(toggle.clone());
                        }
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        tools.extend([
            tool(("mod-edit", at), IconName::SquarePen, "Edit mod.json")
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.hub.open(Open::File(edited.clone()), cx);
                }))
                .into_any_element(),
            tool(("mod-folder", at), IconName::FolderOpen, "Open its folder")
                .on_click(move |_, _, cx| cx.open_with_system(&opened))
                .into_any_element(),
            tool(("mod-remove", at), IconName::Trash, "Remove")
                .on_click(cx.listener(move |this, _, window, cx| this.remove(&removed, window, cx)))
                .into_any_element(),
            Switch::new(("mod-on", at))
                .small()
                .checked(on)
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
                .into_any_element(),
        ]);
        let problem = found.manifest.as_ref().err();
        let changed = changed.then_some(
            "What it runs has changed since you turned it on. Read it again, then turn it back on.",
        );
        let inside = problem
            .map(|problem| tinted(12., ink.danger, problem.clone()))
            .into_iter()
            .chain(changed.map(|changed| tinted(12., ink.warning, changed)))
            .chain(lines.map(|lines| {
                boxed(cx)
                    .when(lines.is_empty(), |this| {
                        this.child(note(
                            "It runs and opens nothing. It only changes how Lattice looks.",
                            cx,
                        ))
                    })
                    .children(lines.into_iter().map(|line| runs(line, cx)))
            }));
        let shown = Card {
            icon: mod_icon(manifest.and_then(|manifest| manifest.icon.as_deref())),
            name: found.name().to_owned(),
            about: manifest
                .map(|manifest| manifest.about.clone())
                .unwrap_or_default(),
            on,
            tools,
            inside: inside.map(IntoElement::into_any_element).collect(),
        };
        mod_card(shown, cx)
    }

    fn mods(&self, cx: &mut Context<Self>) -> Div {
        let found = self.hub.read(cx).mods.clone();
        let folder = self.hub.read(cx).mods_folder();
        let mut cards = self.added.update(cx, |added, cx| added.cards(cx));
        cards.extend(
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
                button(id, name)
                    .ghost()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.add_mod(id.to_owned(), manifest.to_owned(), false, cx);
                    }))
            })
            .collect::<Vec<_>>();
        v_flex()
            .gap_3()
            .child(title_block(
                "Built in",
                "Lattice works without any of these. One that is off shows nothing and runs nothing.",
                cx,
            ))
            .child(self.rows(true, cx))
            .when(!cards.is_empty(), |this| {
                this.child(
                    title_block(
                        "Added",
                        "Nothing in these runs until you turn it on. Each one says first what it may do.",
                        cx,
                    )
                    .pt_3(),
                )
                .child(columns("own-mods", 480., CARDS, cards))
            })
            .when(is_shared, |this| {
                this.child(
                    title_block(
                        "Add a mod",
                        "It runs in every Graphite app that knows it, and each app asks you separately.",
                        cx,
                    )
                    .pt_3(),
                )
                .child(self.added.update(cx, |added, cx| added.more(cx)))
            })
            .child(
                title_block(
                    "Your own",
                    "A folder with a mod.json file. It adds pages, commands, panels, tables at the round table, shortcuts to folders, or changes the look.",
                    cx,
                )
                .pt_3(),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .child(add("new-page", "Add a page", Adding::Page, cx))
                    .child(add("new-command", "Add a command", Adding::Command, cx))
                    .child(add("new-place", "Add a folder or file", Adding::Place, cx))
                    .child(div().flex_1())
                    .child(
                        button("open-mods", "Open the mods folder")
                            .ghost()
                            .on_click(move |_, _, cx| cx.open_with_system(&folder)),
                    ),
            )
            .children(self.form.as_ref().map(|form| self.form(form, cx).max_w(px(760.))))
            .when(!examples.is_empty(), |this| {
                this.child(
                    h_flex()
                        .flex_wrap()
                        .gap_2()
                        .child(note("Add an example:", cx))
                        .children(examples),
                )
            })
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
            self.hub.fail("Write what you want changed first", cx);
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
                "Lattice clones {} into {} and {} works on a branch there. Building it needs Rust and the Visual Studio Build Tools.",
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
                Ok((cwd, prompt)) => hub.open(
                    Open::Ask {
                        agent,
                        cwd,
                        prompt,
                        picks: Picks::default(),
                    },
                    cx,
                ),
                Err(problem) => hub.fail(problem, cx),
            });
            cx.notify();
        })
        .detach();
    }

    fn choose_source(&mut self, cx: &mut Context<Self>) {
        ask_for_folders(cx, "Use this source", false, |this, folders, cx| {
            let Some(folder) = folders.into_iter().next() else {
                return;
            };
            this.hub.update(cx, |hub, cx| {
                if ask::is_source(&folder) {
                    hub.state.source = Some(folder);
                    hub.save_state(cx);
                } else {
                    hub.fail("That folder does not hold Lattice's source", cx);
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
                format!("The new build does not start, so nothing changed. {problem}")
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
                Ok(()) => hub.say("Done. It starts the next time you open Lattice", cx),
                Err(problem) => hub.fail(problem, cx),
            });
            this.look_around(cx);
        })
        .detach();
    }

    fn ask(&self, cx: &mut Context<Self>) -> Div {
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
        let request = v_flex()
                    .gap_3()
                    .child(note(
                        "Say what you want in your own words. A session opens in its own tab, where you see what the agent does and answer it.",
                        cx,
                    ))
                    .child(Textarea::new(&self.request).text_size(px(13.)))
                    .child(v_flex()
                    .child(setting("Agent").map(|this| match agent {
                        Some(agent) => this.child(segments(&options, agent, cx, pick_agent)),
                        None => this.child(offer("No agent is installed and turned on", cx)),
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
                            Level::Decide => "The agent makes a mod if a mod can do it, and tells you if the app itself has to change.",
                            Level::Mod => "Quick and safe. The new mod shows up under Mods, turned off, for you to read and turn on.",
                            Level::App => "For what a mod cannot do. The agent changes a copy of Lattice's source and builds it, which takes a while.",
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
                    );
        let version = v_flex()
                    .gap_3()
                    .child(title_block(
                        "Your version",
                        if self.custom_running {
                            "You are using a version built on this PC. The original is kept beside it."
                        } else {
                            "When an agent has built a changed Lattice, you can switch to it here. The original is always kept."
                        },
                        cx,
                    ))
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                button("use-version", if self.installing { "Checking" } else { "Use this version" })
                                    .disabled(!self.ready || self.installing)
                                    .on_click(cx.listener(|this, _, _, cx| this.switch_version(false, cx))),
                            )
                            .child(
                                button("go-back", "Go back to the original")
                                    .disabled(!(self.custom_running && self.original_kept) || self.installing)
                                    .on_click(cx.listener(|this, _, _, cx| this.switch_version(true, cx))),
                            )
                            .child(
                                tool("check-build", IconName::RefreshCw, "Look for a new build")
                                    .on_click(cx.listener(|this, _, _, cx| this.look_around(cx))),
                            ),
                    )
                    .when(!self.ready, |this| this.child(note("No newer build yet", cx)));
        sections(
            vec![request.into_any_element(), version.into_any_element()],
            cx,
        )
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
                        "Import this customisation?",
                        format!(
                            "It replaces your features, side bar, shortcuts and look. Mods with these names are replaced and arrive turned off: {}",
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
            "Reset to standard?",
            "Every feature goes back on, the side bar and shortcuts go back to standard and every mod is turned off. The look and the mod folders are kept.".to_owned(),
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
        let body = match self.section {
            Section::Look => div().child(self.look.clone()),
            Section::SideBar => self.side_bar(cx),
            Section::Features => self.features(cx),
            Section::Shortcuts => self.shortcuts(cx),
            Section::Mods => self.mods(cx),
            Section::Ask => self.ask(cx),
        };
        let tool_button = |id: &'static str, label: &'static str, glyph: IconName| {
            small_button(id, label).ghost().icon(icon(glyph, 13.))
        };
        div()
            .id("customise")
            .size_full()
            .overflow_y_scroll()
            .child(
                v_flex()
                    .p_8()
                    .gap_5()
                    .child(
                        h_flex()
                            .flex_wrap()
                            .justify_between()
                            .gap_2()
                            .child(headline(22., "Customise"))
                            .child(
                                h_flex()
                                    .gap_1()
                                    .child(
                                        tool_button("export", "Export", IconName::ArrowUpFromLine)
                                            .on_click(cx.listener(|this, _, _, cx| this.export(cx))),
                                    )
                                    .child(
                                        tool_button("import", "Import", IconName::ArrowDownToLine)
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.import(window, cx);
                                            })),
                                    )
                                    .child(
                                        tool_button("reset", "Reset to standard", IconName::RotateCcw)
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.reset(window, cx);
                                            })),
                                    ),
                            ),
                    )
                    .when(plain, |block| {
                        block.child(
                            div()
                                .p_3()
                                .rounded(corner(8.))
                                .border_1()
                                .border_color(ink.warning)
                                .text_size(px(12.5))
                                .child("Lattice started plain, with your customisation off. What you change here takes effect the next time you open it normally."),
                        )
                    })
                    .child(h_flex().child(segments(
                        &[
                            ("Look", Section::Look),
                            ("Side bar", Section::SideBar),
                            ("Features", Section::Features),
                            ("Shortcuts", Section::Shortcuts),
                            ("Mods", Section::Mods),
                            ("Ask an agent", Section::Ask),
                        ],
                        self.section,
                        cx,
                        picks(cx, |this, section, cx| {
                            this.section = section;
                            this.capturing = None;
                            if section == Section::Ask {
                                this.look_around(cx);
                            }
                            this.follow_shared(cx);
                            cx.notify();
                        }),
                    )))
                    .child(body)
                    .child(
                        tinted(11.5, ink.faint, "If something goes wrong, hold Shift while Lattice starts, or start it with --plain: it opens with everything here switched off."),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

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
}
