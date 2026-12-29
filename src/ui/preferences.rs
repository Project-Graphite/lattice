pub mod look;
mod text;
pub mod wanted;

use super::alert_settings::AlertSettings;
use super::beacon_settings::BeaconSettings;
use super::browser_settings::BrowserSettings;
use super::changelog::ChangelogView;
use super::controls::{
    PICTURE, Room, page, page_link, page_list, pictured, sections, small_window, switch, tick,
    ticks, tracks,
};
use super::kinds::folder_icon;
use super::motion::fade;
use super::notes::NotesPanel;
use super::parts::{HubExt, ask_for_folders, button, quiet};
use super::setup::SetupPage;
use super::viewer::sample::Sample;
use super::{
    Hub, HubEvent, Open, Setting, drag, empty, icon, segments, setting, settings_row,
    settings_section, tool, updater,
};
use crate::agents::Agent;
use crate::ask::REPOSITORY;
use crate::autostart::Start;
use crate::browsers::is_local;
use crate::settings::{Autosave, EditorSettings, Settings, Shared, SleepAfter, TopStrip};
use crate::setup::{Kind, Place};
use crate::system;
use crate::theme::{corner, ink, mono};
use crate::ui::scroll::Scrolls;
use beacon_core::Request;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{ButtonVariants, Toggle};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use look::LookSettings;
use std::cell::Cell;
use std::collections::BTreeSet;
use std::rc::Rc;

const FIELD: f32 = 260.;

#[derive(Clone, Copy, PartialEq)]
enum Page {
    General,
    Look,
    Text,
    Editor,
    Agents,
    Alerts,
    Workspaces,
    Web,
    About,
    Customise,
}

impl Page {
    const ALL: [Self; 10] = [
        Self::General,
        Self::Look,
        Self::Text,
        Self::Editor,
        Self::Agents,
        Self::Alerts,
        Self::Workspaces,
        Self::Web,
        Self::About,
        Self::Customise,
    ];

    fn shown(self) -> (&'static str, IconName) {
        match self {
            Self::General => ("General", IconName::Settings),
            Self::Look => ("Look", IconName::Palette),
            Self::Text => ("Text", IconName::Type),
            Self::Editor => ("Editor", IconName::TextCursor),
            Self::Agents => ("Agents", IconName::Bot),
            Self::Alerts => ("Alerts", IconName::Bell),
            Self::Workspaces => ("Workspaces", IconName::AppWindow),
            Self::Web => ("Web", IconName::Globe),
            Self::About => ("About", IconName::Info),
            Self::Customise => ("Customise", IconName::Blocks),
        }
    }
}

#[derive(Clone)]
struct CarriedPart {
    name: &'static str,
    part: Shared,
}

impl Render for CarriedPart {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        drag::chip(self.name.into(), cx)
    }
}

pub struct Preferences {
    page: Page,
    search: Entity<InputState>,
    room: Rc<Cell<Room>>,
    hub: Entity<Hub>,
    notes: Entity<NotesPanel>,
    beacon: Entity<BeaconSettings>,
    alerts: Entity<AlertSettings>,
    browser: Entity<BrowserSettings>,
    sample: Entity<Sample>,
    shell: Entity<InputState>,
    home_page: Entity<InputState>,
    strata: Entity<InputState>,
    fonts: Vec<SharedString>,
    look: Entity<LookSettings>,
    setup: Entity<SetupPage>,
    changelog: Entity<ChangelogView>,
    #[cfg(windows)]
    in_explorer: bool,
    _subscriptions: Vec<Subscription>,
}

type Field<T> = fn(&mut Settings) -> &mut T;

pub trait SettingsExt {
    fn set<T: 'static>(&self, field: Field<T>) -> impl Fn(T, &mut App) + Clone + 'static;
    fn switch(&self, name: &'static str, flag: Field<bool>, cx: &mut App) -> Setting;
    fn tick(&self, name: &'static str, flag: Field<bool>, cx: &mut App) -> Toggle;
    fn choice<T: Copy + PartialEq + 'static>(
        &self,
        options: &[(&'static str, T)],
        field: Field<T>,
        cx: &mut App,
    ) -> Div;
    fn sizes(
        &self,
        name: &'static str,
        shown: String,
        change: fn(&mut Settings, i32),
        cx: &App,
    ) -> Setting;
}

impl SettingsExt for Entity<Hub> {
    fn set<T: 'static>(&self, field: Field<T>) -> impl Fn(T, &mut App) + Clone + 'static {
        let hub = self.clone();
        move |picked, cx| hub.change_settings(|now| *field(now) = picked, cx)
    }

    fn switch(&self, name: &'static str, flag: Field<bool>, cx: &mut App) -> Setting {
        let on = self.update(cx, |hub, _| *flag(&mut hub.settings));
        let set = self.set(flag);
        setting(name).child(switch(name, name, on, cx).on_click(move |on, _, cx| set(*on, cx)))
    }

    fn tick(&self, name: &'static str, flag: Field<bool>, cx: &mut App) -> Toggle {
        let on = self.update(cx, |hub, _| *flag(&mut hub.settings));
        tick(name, on, cx, self.set(flag))
    }

    fn choice<T: Copy + PartialEq + 'static>(
        &self,
        options: &[(&'static str, T)],
        field: Field<T>,
        cx: &mut App,
    ) -> Div {
        let now = self.update(cx, |hub, _| *field(&mut hub.settings));
        segments(options, now, cx, self.set(field))
    }

    fn sizes(
        &self,
        name: &'static str,
        shown: String,
        change: fn(&mut Settings, i32),
        cx: &App,
    ) -> Setting {
        let [smaller, larger] = [
            ("Smaller", IconName::Minus, -1),
            ("Larger", IconName::Plus, 1),
        ]
        .map(|(side, glyph, by)| {
            let hub = self.clone();
            tool(side, glyph, side).on_click(move |_, _, cx| {
                hub.change_settings(|now| change(now, by), cx);
            })
        });
        setting(name).child(
            h_flex()
                .id(name)
                .gap_2()
                .child(smaller)
                .child(
                    div()
                        .w(px(36.))
                        .text_center()
                        .font_family(mono(cx))
                        .child(shown),
                )
                .child(larger),
        )
    }
}

pub fn joined(args: &[String]) -> String {
    args.iter()
        .map(|arg| {
            if arg.is_empty() || arg.starts_with('"') || arg.contains(char::is_whitespace) {
                format!("\"{arg}\"")
            } else {
                arg.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn split(line: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut left = line.trim_start();
    while !left.is_empty() {
        let quoted = left.strip_prefix('"').and_then(|text| {
            text.match_indices('"')
                .map(|(at, quote)| (&text[..at], &text[at + quote.len()..]))
                .find(|(_, after)| after.is_empty() || after.starts_with(char::is_whitespace))
        });
        let (arg, after) = quoted
            .or_else(|| left.split_once(char::is_whitespace))
            .unwrap_or((left, ""));
        args.push(arg.to_owned());
        left = after.trim_start();
    }
    args
}

fn texts(settings: &Settings) -> [String; 3] {
    [
        settings.shell.clone().unwrap_or_default(),
        settings.home_page.clone(),
        settings.strata_url.clone(),
    ]
}

fn told(text: &'static str, action: impl IntoElement, cx: &App) -> Div {
    settings_row(cx)
        .child(quiet(12., text, cx).flex_1().min_w(px(200.)))
        .child(action)
}

impl Preferences {
    pub fn new(
        hub: Entity<Hub>,
        notes: Entity<NotesPanel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let [shell, home_page, strata] = texts(&hub.read(cx).settings);
        let mut field = |placeholder: &'static str, value: String| {
            cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(placeholder)
                    .default_value(value)
            })
        };
        let search = field("Search settings", String::new());
        let shell = field(system::USUAL_SHELL, shell);
        let home_page = field("https://", home_page);
        let strata = field("https://", strata);
        let mut subscriptions = vec![
            cx.observe(&hub, |_, _, cx| cx.notify()),
            cx.observe(&notes, |_, _, cx| cx.notify()),
            cx.observe(&search, |this, _, cx| this.turn_to_agent(cx)),
            cx.subscribe_in(&hub, window, |this, _, event, window, cx| {
                if matches!(event, HubEvent::SettingsChanged) {
                    this.refill(window, cx);
                }
            }),
        ];
        for input in [&shell, &home_page, &strata] {
            subscriptions.push(cx.subscribe(input, |this, input, event, cx| {
                if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    this.keep(&input, cx);
                }
            }));
        }
        let beacon = cx.new(|cx| BeaconSettings::new(hub.clone(), window, cx));
        let alerts = cx.new(|cx| AlertSettings::new(hub.clone(), window, cx));
        let browser = cx.new(|cx| BrowserSettings::new(hub.clone(), cx));
        subscriptions.extend([
            cx.observe(&beacon, |_, _, cx| cx.notify()),
            cx.observe(&alerts, |_, _, cx| cx.notify()),
            cx.observe(&browser, |_, _, cx| cx.notify()),
        ]);
        Self {
            page: Page::General,
            search,
            room: Rc::new(Cell::new(Room::of(window.viewport_size().width))),
            beacon,
            alerts,
            browser,
            sample: cx.new(|cx| Sample::new(hub.clone(), window, cx)),
            look: cx.new(|cx| LookSettings::new(hub.clone(), window, cx)),
            setup: cx.new(|cx| SetupPage::new(hub.clone(), window, cx)),
            changelog: cx.new(|_| ChangelogView::new(hub.clone())),
            hub,
            notes,
            shell,
            home_page,
            strata,
            fonts: text::code_fonts(cx),
            #[cfg(windows)]
            in_explorer: crate::explorer_menu::is_on(),
            _subscriptions: subscriptions,
        }
    }

    fn keep(&mut self, input: &Entity<InputState>, cx: &mut Context<Self>) {
        let typed = input.read(cx).value().trim().to_owned();
        let (is_shell, is_home_page) = (*input == self.shell, *input == self.home_page);
        self.hub.update(cx, |hub, cx| {
            hub.reread_settings(cx);
            let mut next = hub.settings.clone();
            if is_shell {
                next.shell = Some(typed).filter(|shell| !shell.is_empty());
            } else if !typed.is_empty() {
                let scheme = match &typed {
                    typed if typed.contains("://") => "",
                    typed if is_local(typed) => "http://",
                    _ => "https://",
                };
                let address = format!("{scheme}{}", typed.trim_end_matches('/'));
                if is_home_page {
                    next.home_page = address;
                } else {
                    next.strata_url = address;
                }
            }
            if next != hub.settings {
                hub.change_settings(|now| *now = next, cx);
            }
        });
    }

    fn refill(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let texts = texts(&self.hub.read(cx).settings);
        let inputs = [&self.shell, &self.home_page, &self.strata];
        for (input, text) in inputs.into_iter().zip(texts) {
            input.update(cx, |input, cx| {
                if !input.focus_handle(cx).is_focused(window) && input.value() != text {
                    input.set_value(text, window, cx);
                }
            });
        }
    }

    fn add_folder(&mut self, cx: &mut Context<Self>) {
        self.hub.update(cx, |_, cx| {
            ask_for_folders(cx, "Add", true, |hub, folders, cx| {
                hub.change_settings(
                    |settings| {
                        for folder in folders {
                            if !settings.folders.contains(&folder) {
                                settings.folders.push(folder);
                            }
                        }
                    },
                    cx,
                );
            });
        });
    }
}

impl Preferences {
    fn go(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.page = page;
        self.stop_searching(window, cx);
        if page == Page::Agents {
            self.setup.update(cx, |setup, cx| setup.refresh(cx));
        }
        if page == Page::About {
            self.changelog
                .update(cx, |changelog, cx| changelog.look(cx));
        }
        cx.notify();
    }

    pub fn show_changelog(&mut self, version: String, window: &mut Window, cx: &mut Context<Self>) {
        self.go(Page::About, window, cx);
        self.changelog
            .update(cx, |changelog, cx| changelog.show(version, cx));
    }

    pub fn set_up(
        &mut self,
        wanted: (Place, Kind, Option<String>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.page = Page::Agents;
        self.stop_searching(window, cx);
        self.setup
            .update(cx, |setup, cx| setup.show(wanted, window, cx));
        cx.notify();
    }

    #[cfg(test)]
    pub fn set_up_at(&self, cx: &App) -> Option<(Agent, Option<Kind>)> {
        (self.page == Page::Agents).then(|| self.setup.read(cx).at())
    }

    fn turn_to_agent(&self, cx: &mut Context<Self>) {
        let typed = self.search.read(cx).value().to_lowercase();
        let mut words = typed.split_whitespace();
        let named = |word| Agent::ALL.into_iter().find(|agent| agent.key() == word);
        if let Some(agent) = words.find_map(named) {
            self.setup.update(cx, |setup, cx| setup.turn_to(agent, cx));
        }
        cx.notify();
    }

    fn stop_searching(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.search
            .update(cx, |search, cx| search.set_value("", window, cx));
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let pressed = &event.keystroke;
        if pressed.key == "f" && pressed.modifiers.secondary(cx) {
            window.focus(&self.focus_handle(cx), cx);
        } else if pressed.key == "escape" && !self.search.read(cx).value().is_empty() {
            self.stop_searching(window, cx);
        } else {
            return;
        }
        cx.stop_propagation();
    }

    fn body(&self, page: Page, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let columns = self.room.get().columns;
        let mut across = None;
        let parts = match page {
            Page::General => vec![
                ([0, 0], self.starting(cx)),
                ([1, 1], self.shell(cx)),
                ([1, 1], self.file(cx)),
            ],
            Page::Look => {
                self.look.update(cx, |look, _| look.columns = columns);
                return vec![self.look.clone().into_any_element()];
            }
            Page::Text => self.text(cx),
            Page::Editor => self.editor(cx),
            Page::Agents => {
                self.setup.update(cx, |setup, _| setup.columns = columns);
                across = Some(self.setup.clone().into_any_element());
                self.agents(cx)
            }
            Page::Alerts => {
                let [notifications, pill] =
                    self.alerts.update(cx, |alerts, cx| alerts.sections(cx));
                let away = self.beacon.update(cx, |beacon, cx| beacon.away_section(cx));
                vec![([0, 0], notifications), ([1, 1], pill), ([0, 2], away)]
            }
            Page::Workspaces => vec![([0, 0], self.workspaces(cx)), ([1, 1], self.folders(cx))],
            Page::Web => self.web(cx),
            Page::About => {
                let has_changelog = wanted::section("Changelog", cx);
                vec![
                    ([0, 0], updater::about(&self.hub, cx)),
                    (
                        [1, 1],
                        div()
                            .when(!has_changelog, |this| this.hidden())
                            .child(self.changelog.clone()),
                    ),
                ]
            }
            Page::Customise => vec![([0, 0], self.customise(cx))],
        };
        let parts = sections(columns, parts).into_any_element();
        across.into_iter().chain([parts]).collect()
    }

    fn web(&self, cx: &mut Context<Self>) -> Vec<([usize; 2], Div)> {
        let hub = self.hub.read(cx);
        let (web, strata) = (hub.on("web"), hub.on("strata"));
        let has_home_page = !hub.settings.start_page || wanted::searching(cx);
        let home_page = has_home_page.then(|| {
            setting("Home page").child(
                div()
                    .w(px(FIELD))
                    .child(Input::new(&self.home_page).small()),
            )
        });
        [
            web.then(|| {
                let browser = self
                    .browser
                    .update(cx, |browser, cx| browser.section(home_page, cx));
                ([0, 0], browser)
            }),
            strata.then(|| ([1, 1], self.strata(cx))),
        ]
        .into_iter()
        .flatten()
        .collect()
    }

    fn editor(&self, cx: &mut Context<Self>) -> Vec<([usize; 2], Div)> {
        let mut editor = self.hub.read(cx).settings.editor.clone();
        let flags = EditorSettings::FLAGS
            .into_iter()
            .filter(|(name, _)| !wanted::is_in_the_file(name))
            .map(|(name, flag)| {
                let hub = self.hub.clone();
                tick(name, *flag(&mut editor), cx, move |on, cx| {
                    hub.change_settings(|now| *flag(&mut now.editor) = on, cx);
                })
            })
            .collect::<Vec<_>>();
        let help = [
            self.hub
                .tick("Inlay hints", |now| &mut now.language.inlay_hints, cx),
            self.hub
                .tick("Code lens", |now| &mut now.language.code_lens, cx),
        ];
        let text = settings_section("Text in files", cx).child(
            settings_row(cx)
                .child(div().w_full().child(self.sample.clone()))
                .child(ticks(flags.into_iter().chain(help)).w_full()),
        );
        let saving = settings_section("Saving", cx)
            .child(
                setting("Autosave").child(self.hub.choice(
                    &Autosave::CHOICES,
                    |now| &mut now.editor.autosave,
                    cx,
                )),
            )
            .child(
                self.hub
                    .switch("Format on save", |now| &mut now.language.format_on_save, cx),
            )
            .child(self.hub.switch(
                "Organise imports on save",
                |now| &mut now.language.organise_on_save,
                cx,
            ));
        vec![([0, 0], text), ([1, 1], saving)]
    }

    fn shell(&self, cx: &mut Context<Self>) -> Div {
        settings_section("Terminal", cx).child(
            setting("Shell").child(div().w(px(FIELD)).child(Input::new(&self.shell).small())),
        )
    }

    fn conversations(&self, cx: &mut Context<Self>) -> Div {
        settings_section("Conversations", cx)
            .child(setting("New sessions open in").child(self.hub.choice(
                &[("Terminal", false), ("Conversation", true)],
                |now| &mut now.conversation_first,
                cx,
            )))
            .child(
                self.hub
                    .switch("Live conversations", |now| &mut now.live_view, cx)
                    .about("Show replies as the agent writes and respond to requests here"),
            )
            .child(
                self.hub
                    .switch(
                        "Tell the agent which file is open",
                        |now| &mut now.tell_open_file,
                        cx,
                    )
                    .about("Tell the agent which file and lines are open with your message"),
            )
            .child(
                self.hub
                    .switch(
                        "Ctrl+Enter sends a message",
                        |now| &mut now.ctrl_enter_sends,
                        cx,
                    )
                    .about("Enter starts a new line"),
            )
    }

    fn starting(&self, cx: &mut Context<Self>) -> Div {
        let hub = self.hub.clone();
        let (on, start) = (hub.read(cx).on("beacon"), hub.read(cx).starts);
        let section = settings_section("Starting and closing", cx).when(on, |section| {
            section
                .child(setting("Start Lattice").child(segments(
                    &[
                        ("Manually", Start::ByHand),
                        (system::AT_SIGN_IN, Start::AtSignIn),
                        ("When a session starts", Start::WithSession),
                    ],
                    start,
                    cx,
                    move |start, cx| hub.update(cx, |hub, cx| hub.choose_start(start, cx)),
                )))
                .child(
                    self.hub
                        .switch("When I close Lattice", |now| &mut now.keep_running, cx)
                        .about("Keep running in the system tray"),
                )
        });
        #[cfg(windows)]
        let section = section.child(self.explorer(cx));
        section
    }

    fn file(&self, cx: &mut Context<Self>) -> Div {
        settings_section("Settings file", cx)
            .children(
                wanted::found_in_the_file(cx)
                    .into_iter()
                    .map(|(name, key)| {
                        setting(name)
                            .child(div().font_family(mono(cx)).text_size(px(12.)).child(key))
                    }),
            )
            .child(told(
                "Edit advanced settings here. Changes apply on save.",
                h_flex()
                    .gap_2()
                    .child(
                        button("settings-guide", "Settings reference")
                            .ghost()
                            .on_click(cx.listener(|this, _, _, cx| {
                                let guide = format!("{REPOSITORY}/blob/main/docs/settings.md");
                                this.hub.open(Open::Web(guide), cx);
                            })),
                    )
                    .child(
                        button("settings-file", "Open settings.json").on_click(cx.listener(
                            |this, _, _, cx| {
                                this.hub.update(cx, |hub, cx| hub.open_settings_file(cx));
                            },
                        )),
                    ),
                cx,
            ))
    }

    #[cfg(windows)]
    fn explorer(&self, cx: &mut Context<Self>) -> Setting {
        setting("Open with Lattice")
                .about("Adds Open with Lattice to the right-click menu for files and folders. On Windows 11, select Show more options.")
                .child(
                    switch("in-explorer", "Open with Lattice", self.in_explorer, cx)
                        .on_click(cx.listener(|this, on: &bool, _, cx| {
                            let program = crate::versions::program();
                            let changed = match program {
                                Ok(_) if !crate::versions::is_installed() => {
                                    Err("Install Lattice to add it to File Explorer".to_owned())
                                }
                                Ok(program) => {
                                    crate::explorer_menu::set(on.then_some(program.as_path()))
                                        .map_err(|error| error.to_string())
                                }
                                Err(error) => Err(error.to_string()),
                            };
                            if let Err(problem) = changed {
                                this.hub.fail(problem, cx);
                            }
                            this.in_explorer = crate::explorer_menu::is_on();
                            cx.notify();
                        })),
                )
    }

    fn agents(&self, cx: &mut Context<Self>) -> Vec<([usize; 2], Div)> {
        let hub = self.hub.read(cx);
        let claude = hub.on(Agent::Claude.key());
        let headless = hub.live.config.filter(|_| hub.on("beacon"));
        let has_beacon = hub.on("beacon");
        let sessions = settings_section("Sessions", cx)
            .children(claude.then(|| {
                self.hub
                    .switch("Status line", |now| &mut now.status_line, cx)
                    .about("Claude Code shows the model, context and limits under its prompt")
            }))
            .child(
                self.hub
                    .switch("Trust folders automatically", |now| &mut now.trust_folders, cx)
                    .about("Code and commands a project brings along, such as its hooks, can run without asking. Folders trusted this way stay trusted when you turn this off"),
            )
            .child(
                self.hub
                    .switch("Started elsewhere", |now| &mut now.open_started, cx)
                    .about("Open a session as a tab when it starts outside Lattice"),
            )
            .child(
                self.hub
                    .switch("Closing its tab", |now| &mut now.keep_closed, cx)
                    .about("Keep working agents and their tasks running without asking"),
            )
            .children(claude.then(|| {
                setting("Put idle sessions to sleep").child(self.hub.choice(
                    &SleepAfter::CHOICES,
                    |now| &mut now.sleep_after,
                    cx,
                ))
            }))
            .child(
                self.hub
                    .switch("Keep the PC awake", |now| &mut now.keep_awake, cx)
                    .about("While an agent or a task it started is running"),
            );
        let headless = headless.map(|config| self.headless(config.answer_unattended, cx));
        let beacon = has_beacon.then(|| self.beacon.read(cx).section(headless, cx));
        [([0, 0], self.conversations(cx)), ([1, 1], sessions)]
            .into_iter()
            .chain(beacon.map(|beacon| ([0, 2], beacon)))
            .collect()
    }

    fn headless(&self, answers: bool, cx: &mut Context<Self>) -> Setting {
        setting("Headless sessions")
            .about("Hold requests from sessions without a window until you respond")
            .child(
                switch("headless", "Headless sessions", answers, cx).on_click(cx.listener(
                    |this, on: &bool, _, cx| {
                        let on = *on;
                        this.hub.update(cx, |hub, cx| {
                            hub.tell_beacon(
                                Request::SetConfig {
                                    stall_minutes: None,
                                    answer_unattended: Some(on),
                                    clear_finished_minutes: None,
                                },
                                cx,
                            );
                        });
                    },
                )),
            )
    }

    fn strata(&self, cx: &mut Context<Self>) -> Div {
        let notes = setting("Notes");
        settings_section("Strata", cx)
            .child(
                setting("Address")
                    .child(div().w(px(FIELD)).child(Input::new(&self.strata).small())),
            )
            .child(if self.notes.read(cx).connected() {
                notes.child(button("disconnect", "Disconnect").on_click(cx.listener(
                    |this, _, _, cx| {
                        this.notes.update(cx, |notes, cx| notes.disconnect(cx));
                    },
                )))
            } else {
                notes.about("Not connected. Open notes with Ctrl+J to connect.")
            })
    }

    fn workspaces(&self, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let rules = self.hub.read(cx).settings.workspaces.clone();
        settings_section("Workspaces", cx)
            .child(self.hub.switch(
                "Isolate workspaces",
                |now| &mut now.workspaces.keep_apart,
                cx,
            ))
            .when(rules.keep_apart || wanted::searching(cx), |section| {
                section.child(self.boards(&rules.shared, cx))
            })
            .child(setting("Top bar").below().child(pictured(
                [
                    (
                        "Layouts",
                        TopStrip::Layouts,
                        small_window(ink, &["Code", "Review"], Some("Shop")),
                    ),
                    (
                        "All workspaces",
                        TopStrip::Workspaces,
                        small_window(ink, &["Shop", "Blog", "App"], Some("Shop")),
                    ),
                    (
                        "Hidden",
                        TopStrip::Hidden,
                        small_window(ink, &[], Some("Shop")),
                    ),
                ],
                PICTURE,
                rules.strip,
                cx,
                self.hub.set(|now| &mut now.workspaces.strip),
            )))
    }

    fn share(&self, part: Shared, everywhere: bool, cx: &mut Context<Self>) {
        self.hub.change_settings(
            |now| {
                let shared = &mut now.workspaces.shared;
                if everywhere {
                    shared.insert(part);
                } else {
                    shared.remove(&part);
                }
            },
            cx,
        );
    }

    fn boards(&self, shared: &BTreeSet<Shared>, cx: &mut Context<Self>) -> Div {
        let hub = self.hub.read(cx);
        let parts = Shared::ALL
            .into_iter()
            .filter(|(_, part)| part.feature().is_none_or(|feature| hub.on(feature)))
            .collect::<Vec<_>>();
        let is_wanted = parts.iter().any(|(name, _)| wanted::setting(name, cx));
        settings_row(cx)
            .when(!is_wanted, |this| this.hidden())
            .child(
                h_flex()
                    .w_full()
                    .items_stretch()
                    .gap_3()
                    .child(self.board("Per workspace", false, &parts, shared, cx))
                    .child(self.board("Shared across workspaces", true, &parts, shared, cx)),
            )
    }

    fn board(
        &self,
        title: &'static str,
        everywhere: bool,
        parts: &[(&'static str, Shared)],
        shared: &BTreeSet<Shared>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let ink = ink(cx);
        let here = parts
            .iter()
            .filter(|(_, part)| shared.contains(part) == everywhere)
            .map(|&(name, part)| {
                h_flex()
                    .id(name)
                    .role(Role::Button)
                    .aria_label(format!("{name}: {title}"))
                    .tab_index(0)
                    .h(px(28.))
                    .px_2p5()
                    .gap_1p5()
                    .rounded(corner(7.))
                    .border_1()
                    .border_color(ink.outline_strong)
                    .bg(ink.overlay)
                    .cursor_pointer()
                    .text_size(px(12.5))
                    .hover(|style| style.border_color(ink.muted))
                    .focus_visible(|style| style.border_color(ink.text))
                    .when(everywhere, |this| {
                        this.child(icon(IconName::ArrowLeft, 12.).text_color(ink.muted))
                    })
                    .child(name)
                    .when(!everywhere, |this| {
                        this.child(icon(IconName::ArrowRight, 12.).text_color(ink.muted))
                    })
                    .on_drag(CarriedPart { name, part }, |carried, _, _, cx| {
                        cx.new(|_| carried.clone())
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.share(part, !everywhere, cx);
                    }))
            })
            .collect::<Vec<_>>();
        let nothing = here.is_empty() && everywhere;
        v_flex()
            .id(title)
            .flex_1()
            .min_w_0()
            .min_h(px(154.))
            .p_3()
            .gap_3()
            .rounded(corner(10.))
            .border_1()
            .border_color(ink.outline_strong)
            .drag_over::<CarriedPart>(move |style, _, _, _| style.border_color(ink.text))
            .on_drop(cx.listener(move |this, carried: &CarriedPart, _, cx| {
                this.share(carried.part, everywhere, cx);
            }))
            .child(div().text_size(px(12.5)).child(title))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .text_size(px(12.5))
                    .text_color(ink.text)
                    .when(!everywhere, |this| {
                        this.child(
                            div()
                                .h(px(28.))
                                .flex()
                                .items_center()
                                .pr_1()
                                .text_color(ink.muted)
                                .child("Sessions and agents"),
                        )
                    })
                    .when(nothing, |this| {
                        this.child(
                            div()
                                .w_full()
                                .text_color(ink.muted)
                                .child("Nothing shared. Click or drag items here to share them."),
                        )
                    })
                    .children(here),
            )
    }

    fn folders(&self, cx: &mut Context<Self>) -> Div {
        let folders = self.hub.read(cx).settings.folders.clone();
        settings_section("Folders", cx)
            .children(folders.iter().enumerate().map(|(at, folder)| {
                settings_row(cx)
                    .child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_2()
                            .child(folder_icon(folder, false).mark(13., Some(ink(cx).muted)))
                            .child(
                                div()
                                    .flex_1()
                                    .truncate()
                                    .child(self.hub.read(cx).short(folder)),
                            ),
                    )
                    .child(
                        tool(("forget", at), IconName::Close, "Remove from list").on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.hub.change_settings(
                                    |now| {
                                        now.folders.remove(at);
                                    },
                                    cx,
                                );
                            }),
                        ),
                    )
            }))
            .child(told(
                "Lattice finds your working folders automatically. Add a folder to keep it at the top.",
                button("add-folder", "Add a folder")
                    .on_click(cx.listener(|this, _, _, cx| this.add_folder(cx))),
                cx,
            ))
    }

    fn customise(&self, cx: &mut Context<Self>) -> Div {
        settings_section("Customise", cx).child(told(
            "Change the appearance, side bar, features and shortcuts. Add mods or ask an agent to customise Lattice.",
            button("customise", "Customise Lattice").on_click(cx.listener(|this, _, _, cx| {
                this.hub.open(Open::Customise, cx);
            })),
            cx,
        ))
    }
}

impl Focusable for Preferences {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.search.focus_handle(cx)
    }
}

impl Render for Preferences {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let hub = self.hub.read(cx);
        let off = ["beacon", "web", "strata"]
            .into_iter()
            .filter(|feature| !hub.on(feature))
            .collect::<Vec<_>>();
        let pages = Page::ALL
            .into_iter()
            .filter(|page| *page != Page::Customise && wanted::has_settings(*page, &off))
            .collect::<Vec<_>>();
        if !pages.contains(&self.page) {
            self.page = Page::General;
        }
        let typed = self.search.read(cx).value();
        let found = wanted::look_for(&typed, &off, cx);
        let searching = found.is_some();
        let (shown, at) = match found {
            Some(found) => (
                Page::ALL
                    .into_iter()
                    .filter(|page| found.contains(page))
                    .collect(),
                Page::ALL.len(),
            ),
            None => (vec![self.page], self.page as usize),
        };
        if !shown.contains(&Page::Agents) {
            self.setup.update(cx, |setup, _| setup.leave());
        }
        let body = if shown.is_empty() {
            empty(
                IconName::Search,
                "No setting matches",
                "Try another search term.",
                None,
                cx,
            )
        } else {
            let parts = shown.into_iter().flat_map(|page| self.body(page, cx));
            page(parts.collect::<Vec<_>>())
        };
        let room = self.room.get();
        let is_wide = room.is_wide;
        let this = cx.weak_entity();
        let listed = pages.into_iter().map(|page| (page, page.shown()));
        let now = (!searching).then_some(self.page);
        let (name, glyph) = Page::Customise.shown();
        let customise = page_link(name, glyph, false, is_wide, cx)
            .when(is_wide, |this| {
                this.child(div().flex_1())
                    .child(icon(IconName::ExternalLink, 12.))
            })
            .on_click(cx.listener(|this, _, _, cx| this.hub.open(Open::Customise, cx)));
        let list = page_list(
            "Settings",
            &listed.collect::<Vec<_>>(),
            now,
            room,
            window,
            cx,
            move |page, window, cx| {
                this.update(cx, |this, cx| this.go(page, window, cx)).ok();
            },
        )
        .child(
            div()
                .mt_2()
                .pt_2()
                .border_t_1()
                .border_color(ink(cx).outline)
                .child(customise),
        );
        let field = Input::new(&self.search)
            .cleanable(true)
            .prefix(icon(IconName::Search, 14.).text_color(ink(cx).muted));
        let field = tracks(room.columns, [div().child(field)]).into_any_element();
        let around = room.around();
        let shown = div().id(("preferences", at)).flex_1().min_h_0();
        Room::follow(&self.room, cx)
            .capture_key_down(cx.listener(Self::key))
            .child(list)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(
                        div()
                            .flex_shrink_0()
                            .px(around)
                            .pt_6()
                            .pb_3()
                            .child(page([field])),
                    )
                    .child(
                        match now {
                            Some(Page::About) => shown.scrolls_by(&self.changelog.read(cx).scroll),
                            Some(Page::Agents) => shown.scrolls_by(&self.setup.read(cx).scroll),
                            _ => shown.scrolls(),
                        }
                        .child(fade(
                            ("page-in", at),
                            div().px(around).pt_3().pb_6().child(body),
                        )),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme;
    use crate::ui::Paths;
    use crate::ui::desk::Desk;
    use crate::ui::session::tests::Told;
    use crate::ui::setup::tests::{fill_in, fill_lists};
    use crate::ui::web_state;
    use gpui_kit::TestAppContext;
    use gpui_kit::component::Root;
    use std::fs;
    use std::prelude::v1::test;

    #[gpui_kit::test]
    fn a_search_shows_matching_settings_from_every_page_until_escape(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let folder = std::env::temp_dir().join(format!("lattice-prefs-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::init(Default::default(), cx);
        });
        let paths = Paths {
            home: folder.clone(),
            beacon: folder.join("beacon"),
            data: folder.clone(),
            settings: folder.join("settings.json"),
            state: folder.join("state.json"),
        };
        let mut made = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let settings = Settings {
                strata_url: "none".to_owned(),
                ..Settings::default()
            };
            let hub = cx.new(|cx| Hub::new(paths, settings, Default::default(), false, false, cx));
            let desk = cx.new(|_| Desk::new(hub.clone()));
            let notes = cx.new(|cx| NotesPanel::new(desk, window, cx));
            let view = cx.new(|cx| Preferences::new(hub, notes, window, cx));
            made = Some(view.clone());
            Root::new(view, window, cx)
        });
        let view = made.unwrap();
        for page in Page::ALL {
            view.update_in(cx, |view, window, cx| view.go(page, window, cx));
            cx.run_until_parked();
        }
        let leaves: [fn(&mut Preferences, &mut Window, &mut Context<Preferences>); 2] = [
            |view, window, cx| view.go(Page::General, window, cx),
            |view, window, cx| {
                view.search
                    .update(cx, |search, cx| search.set_value("wrap", window, cx));
            },
        ];
        for leave in leaves {
            let secret = view.update_in(cx, |view, window, cx| {
                view.go(Page::Agents, window, cx);
                view.setup.update(cx, |page, cx| fill_in(page, window, cx))
            });
            cx.run_until_parked();
            assert!(secret.upgrade().is_some());
            view.update_in(cx, leave);
            cx.run_until_parked();
            assert!(secret.upgrade().is_none(), "a key goes with its page");
        }
        for (typed, agent) in [("codex hooks", Agent::Codex), ("claude mcp", Agent::Claude)] {
            view.update_in(cx, |view, window, cx| {
                view.search
                    .update(cx, |search, cx| search.set_value(typed, window, cx));
            });
            cx.run_until_parked();
            view.update(cx, |view, cx| {
                assert!(wanted::setting(Kind::Hooks.name(), cx) == (agent == Agent::Codex));
                assert_eq!(view.setup.read(cx).at().0, agent);
            });
        }
        view.update_in(cx, |view, window, cx| {
            view.stop_searching(window, cx);
            window.focus(&view.focus_handle(cx), cx);
        });
        cx.simulate_input("wrap");
        cx.run_until_parked();
        cx.update(|_, cx| {
            assert!(wanted::section("Text in files", cx) && wanted::setting("Word wrap", cx));
            assert!(!wanted::section("About", cx) && !wanted::setting("Whitespace", cx));
        });
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.update(|_, cx| {
            assert!(view.read(cx).search.read(cx).value().is_empty());
            assert!(wanted::section("About", cx) && wanted::setting("Whitespace", cx));
        });
        let shared = |cx: &mut VisualTestContext| {
            view.read_with(cx, |view, cx| {
                view.hub.read(cx).settings.workspaces.shared.clone()
            })
        };
        view.update(cx, |view, cx| view.share(Shared::Folders, true, cx));
        assert_eq!(shared(cx), BTreeSet::from([Shared::Folders]));
        view.update(cx, |view, cx| view.share(Shared::Folders, false, cx));
        assert!(shared(cx).is_empty());
        for (typed, kept) in [
            ("gardens.example/", "https://gardens.example"),
            ("localhost:3000", "http://localhost:3000"),
            ("http://plums.example", "http://plums.example"),
            ("", "http://plums.example"),
        ] {
            view.update_in(cx, |view, window, cx| {
                let input = view.home_page.clone();
                input.update(cx, |input, cx| input.set_value(typed, window, cx));
                view.keep(&input, cx);
                assert_eq!(view.hub.read(cx).settings.home_page, kept);
            });
        }
        drop(view);
        cx.update(|window, _| window.remove_window());
        cx.run_until_parked();
        fs::remove_dir_all(folder).ok();
    }

    #[gpui_kit::test]
    fn sections_keep_their_column_and_a_way_in_reaches_the_second(cx: &mut TestAppContext) {
        let mut told = Told::new("settings-columns", cx);
        told.hub
            .update(told.cx, |hub, _| hub.installed = Agent::ALL.into());
        let view = told.cx.update(|window, cx| {
            let desk = cx.new(|_| Desk::new(told.hub.clone()));
            let notes = cx.new(|cx| NotesPanel::new(desk, window, cx));
            cx.new(|cx| Preferences::new(told.hub.clone(), notes, window, cx))
        });
        told.show(&view);
        told.cx.simulate_resize(size(px(1320.), px(500.)));
        let left = |cx: &mut VisualTestContext| {
            cx.run_until_parked();
            [
                cx.debug_bounds("Conversations").unwrap().left(),
                cx.debug_bounds("Sessions").unwrap().left(),
            ]
        };
        view.update_in(told.cx, |view, window, cx| {
            view.go(Page::Agents, window, cx);
        });
        let columns = left(told.cx);
        assert!(columns[1] - columns[0] > px(400.));
        let setup = view.read_with(told.cx, |view, _| view.setup.clone());
        setup.update(told.cx, |setup, cx| setup.open(Agent::Codex, cx));
        assert_eq!(left(told.cx), columns, "an opened agent moves no section");
        let place = setup.update(told.cx, fill_lists);
        assert_eq!(left(told.cx), columns, "nor does a list that loads");
        view.update_in(told.cx, |view, window, cx| {
            view.set_up((place, Kind::Account, None), window, cx);
        });
        setup.update(told.cx, fill_lists);
        told.cx.run_until_parked();
        told.cx.update(|window, cx| window.simulate_next_frame(cx));
        assert_eq!(left(told.cx), columns);
        let reached = told.cx.debug_bounds(Kind::Account.name()).unwrap();
        assert!(reached.left() >= columns[1]);
        assert!(reached.top() > px(0.) && reached.bottom() < px(500.));
        view.update_in(told.cx, |view, window, cx| {
            view.search
                .update(cx, |search, cx| search.set_value("agent", window, cx));
        });
        assert_eq!(left(told.cx), columns, "a search keeps them too");
        told.cx.simulate_resize(size(px(900.), px(500.)));
        let [first, second] = left(told.cx);
        assert_eq!(first, second);
        drop((view, setup));
        told.cx.update(|_, cx| {
            cx.remove_global::<web_state::Shared>();
        });
        told.end();
    }

    #[test]
    fn extra_arguments_keep_their_spaces_and_quotes() {
        for (typed, args) in [
            ("", vec![]),
            ("--verbose  --model x", vec!["--verbose", "--model", "x"]),
            (
                r#"--add-dir "C:\My Garden" -c names=["a","b"]"#,
                vec!["--add-dir", r"C:\My Garden", "-c", r#"names=["a","b"]"#],
            ),
            (r#""" "a "b" c="#, vec!["", "a \"b", "c="]),
            (r#""not closed"#, vec!["\"not", "closed"]),
        ] {
            assert_eq!(split(typed), args);
            assert_eq!(split(&joined(&split(typed))), args);
        }
    }
}
