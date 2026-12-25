use super::controls::{ticks, toggle};
use super::customised::{ModPart, mod_icon};
use super::workspace::ResetLayout;
use super::{Hub, Open, heading, icon, lasted, now_ms, segments, setting, tool};
use crate::agents::Agent;
use crate::agents::options::Picks;
use crate::ask::{self, Level};
use crate::custom::{
    self, Custom, DEBUG_SHORTCUTS, EDITOR_SHORTCUTS, FILE_SHORTCUTS, FIXED, GROUPS, SHORTCUTS,
    TERMINAL_SHORTCUTS, WORKSPACES,
};
use crate::discord::LINK;
use crate::docks::Area;
use crate::features::{self, Check, FEATURES, Feature};
use crate::live::Activity;
use crate::mods::{self, Mod, Run};
use crate::settings::DiscordSettings;
use crate::strata::{self, CREDENTIAL};
use crate::theme::{DISPLAY_FONT, MONO_FONT, ink};
use crate::versions::{self, Install};
use crate::{beacon, settings, system};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, Sizable, StyledExt, WindowExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::Duration;

const EVERYDAY: usize = 8;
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
    Features,
    Mods,
    Layout,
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
    group: usize,
    key: SharedString,
    icon: IconName,
    title: SharedString,
}

impl Render for Dragged {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        h_flex()
            .h(px(32.))
            .px_3()
            .gap_2()
            .rounded(px(8.))
            .bg(ink.overlay)
            .text_color(ink.text)
            .text_size(px(13.))
            .child(icon(self.icon, 14.))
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
    _subscriptions: [Subscription; 3],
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
        .rounded(px(10.))
        .overflow_hidden()
}

fn note(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_size(px(12.5))
        .text_color(ink(cx).muted)
        .child(text.into())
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
        let mut this = Self {
            _subscriptions: [
                cx.observe(&find, |_, _, cx| cx.notify()),
                cx.observe(&hub, |_, _, cx| cx.notify()),
                cx.observe_window_activation(window, |this, window, cx| {
                    if window.is_window_active() {
                        this.look_around(cx);
                    } else {
                        this.show(false, cx);
                    }
                }),
            ],
            hub,
            section: Section::Features,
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
        if !shown && self.capturing.take().is_some() {
            cx.notify();
        }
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
        let looking = cx.background_spawn(async move {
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
        });
        cx.spawn(async move |this, cx| {
            let (found, versions, ready) = looking.await;
            this.update(cx, |this, cx| {
                this.found = Some(found);
                (this.custom_running, this.original_kept) = versions.unwrap_or_default();
                this.ready = ready;
                cx.notify();
            })
            .ok();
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
                (format!("Get {}", feature.name), feature.get?.to_owned())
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
            Button::new(SharedString::from(format!("get-{}", feature.id)))
                .small()
                .label(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    let address = address.clone();
                    this.hub
                        .update(cx, |hub, cx| hub.open(Open::Web(address), cx));
                })),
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
                            .rounded(px(4.))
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
                this.child(
                    div()
                        .text_size(px(11.5))
                        .text_color(ink.faint)
                        .child(format!("Needs: {}", feature.needs)),
                )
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
        div()
            .grid()
            .grid_cols(2)
            .gap_2()
            .children(rows)
            .children(on_discord.then(|| self.on_discord(cx).col_span_full()))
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
                                    .rounded(px(14.))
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
                                    .rounded(px(6.))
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
                hub.update(cx, |hub, cx| {
                    hub.change_settings(|settings| *flag(&mut settings.discord) = on, cx);
                });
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
                                .rounded(px(8.))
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

    fn move_on_rail(
        &mut self,
        dragged: &Dragged,
        group: usize,
        onto: &str,
        cx: &mut Context<Self>,
    ) {
        if dragged.group != group {
            return;
        }
        self.hub.update(cx, |hub, cx| {
            let area = hub.custom().area(&dragged.key);
            hub.arrange(&dragged.key, group == 0, area, Some(onto), cx);
        });
    }

    fn area_picker(&self, key: SharedString, panel: bool, cx: &App) -> impl IntoElement + use<> {
        let area = self.hub.read(cx).custom().area(&key);
        let hub = self.hub.clone();
        Button::new(SharedString::from(format!("area-{key}")))
            .ghost()
            .xsmall()
            .label(area.name())
            .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                for known in [Area::Left, Area::Right, Area::Bottom, Area::Hidden] {
                    let (hub, key) = (hub.clone(), key.clone());
                    menu = menu.item(
                        PopupMenuItem::new(known.name())
                            .checked(known == area)
                            .on_click(move |_, _, cx| {
                                hub.update(cx, |hub, cx| {
                                    hub.arrange(&key, panel, known, Some(&key), cx);
                                });
                            }),
                    );
                }
                menu
            })
    }

    fn layout(&self, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let hub = self.hub.read(cx);
        let groups = [hub.panels(), hub.tools()];
        let rail = groups.into_iter().enumerate().map(|(group, items)| {
            let name = ["Panels, and where each one sits", "Pages and tools"][group];
            v_flex()
                .flex_1()
                .gap_1()
                .child(note(name, cx))
                .child(card(cx).children(items.into_iter().map(|item| {
                    let dragged = Dragged {
                        group,
                        key: item.key.clone(),
                        icon: item.icon,
                        title: item.title.clone(),
                    };
                    let onto = item.key.clone();
                    let picker = (group == 0 || item.key != "notes")
                        .then(|| self.area_picker(item.key.clone(), group == 0, cx));
                    h_flex()
                        .id(item.key.clone())
                        .h(px(34.))
                        .px_3()
                        .gap_2p5()
                        .cursor_grab()
                        .text_size(px(13.))
                        .hover(|style| style.bg(ink.raised))
                        .child(icon(IconName::GripVertical, 13.).text_color(ink.faint))
                        .child(icon(item.icon, 14.).text_color(ink.muted))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .child(item.title.clone()),
                        )
                        .children(picker)
                        .on_drag(dragged, |dragged, _, _, cx| cx.new(|_| dragged.clone()))
                        .drag_over::<Dragged>(move |style, dragged, _, _| {
                            if dragged.group == group {
                                style.bg(ink.overlay)
                            } else {
                                style
                            }
                        })
                        .on_drop(cx.listener(move |this, dragged: &Dragged, _, cx| {
                            this.move_on_rail(dragged, group, &onto, cx);
                        }))
                })))
        });
        let rail = rail.collect::<Vec<_>>();
        v_flex()
            .gap_6()
            .child(
                v_flex()
                    .gap_3()
                    .child(title_block(
                        "Side rail",
                        "Drag to change the order, and choose where each one sits. You can also right-click or drag the icons themselves.",
                        cx,
                    ))
                    .child(
                        h_flex().child(
                            Button::new("reset-layout")
                                .small()
                                .label("Reset the layout")
                                .on_click(|_, window, cx| {
                                    window.dispatch_action(Box::new(ResetLayout), cx);
                                }),
                        ),
                    )
                    .child(h_flex().items_start().gap_3().children(rail)),
            )
            .child(self.shortcuts(cx))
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
            .chain(DEBUG_SHORTCUTS.iter().filter(|_| custom.on("debug")))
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
        built_in.chain(added).collect()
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
        self.hub.update(cx, |hub, cx| {
            hub.change_custom(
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
        });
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
                    .px_3()
                    .py_1()
                    .when(at > 0, |this| this.border_t_1().border_color(ink.outline))
                    .child(
                        h_flex()
                            .min_h(px(28.))
                            .gap_2()
                            .text_size(px(13.))
                            .child(div().flex_1().min_w_0().truncate().child(label.clone()))
                            .map(|this| {
                                if waiting {
                                    this.child(
                                        div()
                                            .text_size(px(12.))
                                            .text_color(ink.warning)
                                            .child("Press the new keys, or Esc"),
                                    )
                                } else if keys.is_empty() {
                                    this.child(
                                        div()
                                            .text_size(px(12.))
                                            .text_color(ink.faint)
                                            .child("None"),
                                    )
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
                    .children(clash.map(|clash| {
                        div()
                            .text_size(px(12.))
                            .text_color(ink.warning)
                            .child(clash)
                    }))
            });
        let lines = lines.collect::<Vec<_>>();
        v_flex()
            .gap_3()
            .child(title_block(
                "Shortcuts",
                "Inside a terminal, a plain Ctrl and letter goes to the program there. Add Shift or Alt to reach Lattice from a terminal.",
                cx,
            ))
            .child(
                Input::new(&self.find)
                    .cleanable(true)
                    .prefix(icon(IconName::Search, 14.).text_color(ink.muted)),
            )
            .map(|this| {
                if lines.is_empty() {
                    this.child(note("No shortcut matches. Try another word or its keys.", cx))
                } else {
                    this.child(card(cx).children(lines))
                }
            })
            .child(
                h_flex()
                    .gap_2()
                    .when(typed.is_empty(), |this| {
                        this.child(
                            Button::new("every-shortcut")
                                .small()
                                .label(if shortened {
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
                            Button::new("reset-all-keys")
                                .small()
                                .label("Reset every shortcut")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.hub.update(cx, |hub, cx| {
                                        hub.change_custom(|custom| custom.shortcuts.clear(), cx);
                                    });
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
        let writing = cx.background_spawn(async move {
            let name = mods::folder_name(&title, |name| folder.join(name).exists());
            let target = folder.join(name);
            std::fs::create_dir_all(&target)
                .and_then(|()| std::fs::write(target.join(mods::MANIFEST), manifest))
                .map_err(|error| format!("{}: {error}", target.display()))?;
            Ok::<_, String>(mods::read(&target))
        });
        let hub = self.hub.clone();
        cx.spawn(async move |_, cx| {
            let written = writing.await;
            hub.update(cx, |hub, cx| match written {
                Ok(found) => {
                    if turn_on {
                        hub.change_custom(
                            |custom| {
                                custom
                                    .mods
                                    .insert(found.id.clone(), found.fingerprint.clone());
                            },
                            cx,
                        );
                    }
                    hub.reload_mods(cx);
                }
                Err(problem) => hub.fail(problem, cx),
            });
        })
        .detach();
    }

    fn remove(&mut self, found: &Mod, window: &mut Window, cx: &mut Context<Self>) {
        let (hub, id, folder) = (self.hub.clone(), found.id.clone(), found.folder.clone());
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let (hub, id, folder) = (hub.clone(), id.clone(), folder.clone());
            dialog
                .title("Remove this mod?")
                .description(format!("Its folder, {}, is deleted.", folder.display()))
                .ok_text("Remove it")
                .show_cancel(true)
                .on_ok(move |_, _, cx| {
                    let (id, folder) = (id.clone(), folder.clone());
                    hub.update(cx, |hub, cx| {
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
                    });
                    true
                })
        });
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
                        {
                            let this = cx.weak_entity();
                            move |quietly, cx| {
                                this.update(cx, |this, cx| {
                                    if let Some(form) = &mut this.form {
                                        form.quietly = quietly;
                                    }
                                    cx.notify();
                                })
                                .ok();
                            }
                        },
                    )))
            })
            .children(form.problem.clone().map(|problem| {
                div()
                    .text_size(px(12.))
                    .text_color(ink.danger)
                    .child(problem)
            }))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("add-mod")
                            .small()
                            .primary()
                            .label("Add and turn on")
                            .on_click(cx.listener(|this, _, _, cx| this.submit(cx))),
                    )
                    .child(Button::new("cancel-mod").small().label("Cancel").on_click(
                        cx.listener(|this, _, _, cx| {
                            this.form = None;
                            cx.notify();
                        }),
                    )),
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
        card(cx)
            .p_4()
            .gap_2()
            .child(
                h_flex()
                    .gap_3()
                    .child(
                        icon(
                            mod_icon(manifest.and_then(|manifest| manifest.icon.as_deref())),
                            17.,
                        )
                        .text_color(if on { ink.text } else { ink.muted }),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_size(px(13.5))
                                    .font_medium()
                                    .child(found.name().to_owned()),
                            )
                            .children(
                                manifest
                                    .filter(|manifest| !manifest.about.is_empty())
                                    .map(|manifest| note(manifest.about.clone(), cx)),
                            ),
                    )
                    .when(on, |this| {
                        this.child(
                            tool(("mod-what", at), IconName::Info, "What it may run").on_click(
                                cx.listener(move |this, _, _, cx| {
                                    if !this.open.remove(&toggle) {
                                        this.open.insert(toggle.clone());
                                    }
                                    cx.notify();
                                }),
                            ),
                        )
                    })
                    .child(
                        tool(("mod-edit", at), IconName::SquarePen, "Edit mod.json").on_click(
                            cx.listener(move |this, _, _, cx| {
                                let path = edited.clone();
                                this.hub
                                    .update(cx, |hub, cx| hub.open(Open::File(path), cx));
                            }),
                        ),
                    )
                    .child(
                        tool(("mod-folder", at), IconName::FolderOpen, "Open its folder").on_click(
                            move |_, _, cx| cx.open_with_system(&opened),
                        ),
                    )
                    .child(
                        tool(("mod-remove", at), IconName::Trash, "Remove").on_click(cx.listener(
                            move |this, _, window, cx| this.remove(&removed, window, cx),
                        )),
                    )
                    .child(
                        Switch::new(("mod-on", at))
                            .checked(on)
                            .disabled(manifest.is_none())
                            .on_click(cx.listener(move |this, &on, _, cx| {
                                this.hub.update(cx, |hub, cx| {
                                    hub.change_custom(
                                        |custom: &mut Custom| {
                                            if on {
                                                custom.mods.insert(id.clone(), fingerprint.clone());
                                            } else {
                                                custom.mods.remove(&id);
                                            }
                                        },
                                        cx,
                                    );
                                });
                            })),
                    ),
            )
            .children(found.manifest.as_ref().err().map(|problem| {
                div()
                    .text_size(px(12.))
                    .text_color(ink.danger)
                    .child(problem.clone())
            }))
            .when(changed, |this| {
                this.child(
                    div()
                        .text_size(px(12.))
                        .text_color(ink.warning)
                        .child("What it runs has changed since you turned it on. Read it again, then turn it back on."),
                )
            })
            .children(lines.map(|lines| {
                v_flex()
                    .p_3()
                    .gap_2()
                    .rounded(px(8.))
                    .bg(ink.raised)
                    .when(lines.is_empty(), |this| {
                        this.child(note("It runs and opens nothing. It only changes how Lattice looks.", cx))
                    })
                    .children(lines.into_iter().map(|(when, what)| {
                        v_flex()
                            .gap_0p5()
                            .child(note(when, cx))
                            .child(
                                div()
                                    .font_family(MONO_FONT)
                                    .text_size(px(12.))
                                    .child(what),
                            )
                    }))
            }))
    }

    fn mods(&self, cx: &mut Context<Self>) -> Div {
        let found = self.hub.read(cx).mods.clone();
        let folder = self.hub.read(cx).mods_folder();
        let cards = found
            .iter()
            .enumerate()
            .map(|(at, found)| self.one_mod(at, found, cx))
            .collect::<Vec<_>>();
        let add = |id: &'static str, label: &'static str, adding, cx: &mut Context<Self>| {
            Button::new(id).small().label(label).on_click(cx.listener(
                move |this, _, window, cx| {
                    this.start_form(adding, window, cx);
                },
            ))
        };
        let examples = EXAMPLES
            .iter()
            .filter(|(id, ..)| !found.iter().any(|known| known.id == *id))
            .map(|&(id, name, manifest)| {
                Button::new(id)
                    .small()
                    .ghost()
                    .label(name)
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
            .child(
                title_block(
                    "Your own",
                    "A folder with a mod.json file. It adds pages, commands, panels, tables at the round table, shortcuts to folders, or changes the look. Nothing in it runs until you turn it on.",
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
                        Button::new("open-mods")
                            .small()
                            .ghost()
                            .label("Open the mods folder")
                            .on_click(move |_, _, cx| cx.open_with_system(&folder)),
                    ),
            )
            .children(self.form.as_ref().map(|form| self.form(form, cx)))
            .children(cards)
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

    fn change_it(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let request = self.request.read(cx).value().trim().to_owned();
        let agents = self.hub.read(cx).agents().collect::<Vec<_>>();
        let Some(agent) = self
            .agent
            .filter(|agent| agents.contains(agent))
            .or(agents.first().copied())
        else {
            return;
        };
        if request.is_empty() {
            self.hub.update(cx, |hub, cx| {
                hub.fail("Write what you want changed first", cx)
            });
            return;
        }
        let source = source_of(self.hub.read(cx));
        if self.level != Level::App || source.join(".git").exists() {
            self.start(agent, request, cx);
            return;
        }
        let this = cx.entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let (this, request) = (this.clone(), request.clone());
            dialog
                .title("Copy Lattice's source?")
                .description(format!(
                    "Lattice clones {} into {} and {} works on a branch there. Building it needs Rust and the Visual Studio Build Tools.",
                    ask::REPOSITORY,
                    source.display(),
                    agent.name()
                ))
                .ok_text("Copy and start")
                .show_cancel(true)
                .on_ok(move |_, _, cx| {
                    this.update(cx, |this, cx| this.start(agent, request.clone(), cx));
                    true
                })
        });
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
        let preparing = cx.background_spawn(async move {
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
        });
        cx.spawn(async move |this, cx| {
            let prepared = preparing.await;
            this.update(cx, |this, cx| {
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
            .ok();
        })
        .detach();
    }

    fn choose_source(&mut self, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Use this source".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(folders))) = chosen.await else {
                return;
            };
            this.update(cx, |this, cx| {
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
            })
            .ok();
        })
        .detach();
    }

    fn switch_version(&mut self, back: bool, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        let source = source_of(hub);
        let saved = [hub.paths.settings.clone(), hub.paths.state.clone()];
        self.installing = true;
        cx.notify();
        let switching = cx.background_spawn(async move {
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
        });
        cx.spawn(async move |this, cx| {
            let switched = switching.await;
            this.update(cx, |this, cx| {
                this.installing = false;
                this.hub.update(cx, |hub, cx| match switched {
                    Ok(()) => hub.say("Done. It starts the next time you open Lattice", cx),
                    Err(problem) => hub.fail(problem, cx),
                });
                this.look_around(cx);
            })
            .ok();
        })
        .detach();
    }

    fn ask(&self, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let agents = self.hub.read(cx).agents().collect::<Vec<_>>();
        let agent = self
            .agent
            .filter(|agent| agents.contains(agent))
            .or(agents.first().copied());
        let hub = self.hub.read(cx);
        let source = source_of(hub);
        let chosen = hub.state.source.is_some();
        let shown = hub.short(&source);
        let this = cx.weak_entity();
        let options = agents
            .iter()
            .map(|&agent| (agent.name(), agent))
            .collect::<Vec<_>>();
        let pick_agent = {
            let this = this.clone();
            move |agent, cx: &mut App| {
                this.update(cx, |this, cx| {
                    this.agent = Some(agent);
                    cx.notify();
                })
                .ok();
            }
        };
        let pick_level = move |level, cx: &mut App| {
            this.update(cx, |this, cx| {
                this.level = level;
                cx.notify();
            })
            .ok();
        };
        v_flex()
            .gap_6()
            .child(
                v_flex()
                    .gap_3()
                    .child(note(
                        "Say what you want in your own words. A session opens in its own tab, where you see what the agent does and answer it.",
                        cx,
                    ))
                    .child(Textarea::new(&self.request).text_size(px(13.)))
                    .child(setting("Agent").map(|this| match agent {
                        Some(agent) => this.child(segments(&options, agent, cx, pick_agent)),
                        None => this.child(note("No agent is installed and turned on", cx)),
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
                    )))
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
                                .child(div().flex_1().min_w_0().truncate().text_color(ink.muted).child(
                                    if chosen {
                                        shown.clone()
                                    } else {
                                        format!("A copy in {shown}")
                                    },
                                ))
                                .child(
                                    Button::new("choose-source")
                                        .small()
                                        .label("Choose a folder")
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
                    ),
            )
            .child(
                v_flex()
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
                                Button::new("use-version")
                                    .small()
                                    .label(if self.installing { "Checking" } else { "Use this version" })
                                    .disabled(!self.ready || self.installing)
                                    .on_click(cx.listener(|this, _, _, cx| this.switch_version(false, cx))),
                            )
                            .child(
                                Button::new("go-back")
                                    .small()
                                    .label("Go back to the original")
                                    .disabled(!(self.custom_running && self.original_kept) || self.installing)
                                    .on_click(cx.listener(|this, _, _, cx| this.switch_version(true, cx))),
                            )
                            .child(
                                tool("check-build", IconName::RefreshCw, "Look for a new build")
                                    .on_click(cx.listener(|this, _, _, cx| this.look_around(cx))),
                            ),
                    )
                    .when(!self.ready, |this| this.child(note("No newer build yet", cx))),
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
                    let bundle = std::rc::Rc::new(bundle);
                    window.open_alert_dialog(cx, move |dialog, _, _| {
                        let (hub, bundle) = (hub.clone(), bundle.clone());
                        let names = bundle.mods.keys().cloned().collect::<Vec<_>>().join(", ");
                        dialog
                            .title("Import this customisation?")
                            .description(format!(
                                "It replaces your features, rail, shortcuts and look. Mods with these names are replaced and arrive turned off: {}",
                                if names.is_empty() { "none" } else { &names }
                            ))
                            .ok_text("Import")
                            .show_cancel(true)
                            .on_ok(move |_, _, cx| {
                                hub.update(cx, |hub, cx| {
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
                                });
                                true
                            })
                    });
                    cx.notify();
                }
                Err(problem) => hub.update(cx, |hub, cx| hub.fail(problem, cx)),
            })
            .ok();
        })
        .detach();
    }

    fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let hub = self.hub.clone();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let hub = hub.clone();
            dialog
                .title("Reset to standard?")
                .description("Every feature goes back on, the rail and shortcuts go back to standard and every mod is turned off. Mod folders are kept.")
                .ok_text("Reset")
                .show_cancel(true)
                .on_ok(move |_, _, cx| {
                    hub.update(cx, |hub, cx| {
                        hub.change_settings(
                            |settings| {
                                settings.custom = Custom::default();
                                settings.beacon_inside = true;
                            },
                            cx,
                        );
                    });
                    true
                })
        });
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
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let plain = self.hub.read(cx).plain;
        let this = cx.weak_entity();
        let body = match self.section {
            Section::Features => self.features(cx),
            Section::Mods => self.mods(cx),
            Section::Layout => self.layout(cx),
            Section::Ask => self.ask(cx),
        };
        let tool_button = |id: &'static str, label: &'static str, glyph: IconName| {
            Button::new(id)
                .xsmall()
                .ghost()
                .icon(icon(glyph, 13.))
                .label(label)
        };
        div()
            .id("customise")
            .size_full()
            .overflow_y_scroll()
            .child(
                v_flex()
                    .max_w(px(760.))
                    .mx_auto()
                    .p_8()
                    .gap_5()
                    .child(
                        h_flex()
                            .flex_wrap()
                            .justify_between()
                            .gap_2()
                            .child(
                                div()
                                    .font_family(DISPLAY_FONT)
                                    .font_semibold()
                                    .text_size(px(22.))
                                    .child("Customise"),
                            )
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
                                .rounded(px(8.))
                                .border_1()
                                .border_color(ink.warning)
                                .text_size(px(12.5))
                                .child("Lattice started plain, with your customisation off. What you change here takes effect the next time you open it normally."),
                        )
                    })
                    .child(h_flex().child(segments(
                        &[
                            ("Features", Section::Features),
                            ("Mods", Section::Mods),
                            ("Rail and shortcuts", Section::Layout),
                            ("Ask an agent", Section::Ask),
                        ],
                        self.section,
                        cx,
                        move |section, cx| {
                            this.update(cx, |this, cx| {
                                this.section = section;
                                this.capturing = None;
                                if section == Section::Ask {
                                    this.look_around(cx);
                                }
                                cx.notify();
                            })
                            .ok();
                        },
                    )))
                    .child(body)
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(ink.faint)
                            .child("If something goes wrong, hold Shift while Lattice starts, or start it with --plain: it opens with everything here switched off."),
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
