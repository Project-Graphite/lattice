pub mod wanted;

use super::alert_settings::AlertSettings;
use super::beacon_settings::BeaconSettings;
use super::browser_settings::BrowserSettings;
use super::controls::{fold, pictured, small_window, tick, ticks};
use super::motion::{fade, glide};
use super::notes::NotesPanel;
use super::viewer::sample::Sample;
use super::{
    Hub, HubEvent, Open, Setting, drag, empty, icon, segments, setting, settings_section, tool,
    updater,
};
use crate::agents::{Agent, launch};
use crate::ask::REPOSITORY;
use crate::autostart::{self, Start};
use crate::settings::{Appearance, Autosave, EditorSettings, Settings, Shared, TopStrip};
use crate::system;
use crate::theme::{DISPLAY_FONT, MONO_FONT, dark_and_light, ink};
use beacon_core::Request;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants, Toggle};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Sizable, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::collections::BTreeSet;

const PAGE: f32 = 34.;
const NARROW: f32 = 640.;

#[derive(Clone, Copy, PartialEq)]
enum Page {
    General,
    Editor,
    Agents,
    Alerts,
    Workspaces,
    Web,
    About,
    Customise,
}

impl Page {
    const ALL: [Self; 8] = [
        Self::General,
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
    width: f32,
    hub: Entity<Hub>,
    notes: Entity<NotesPanel>,
    beacon: Entity<BeaconSettings>,
    alerts: Entity<AlertSettings>,
    browser: Entity<BrowserSettings>,
    sample: Entity<Sample>,
    shell: Entity<InputState>,
    home_page: Entity<InputState>,
    strata: Entity<InputState>,
    args: [Entity<InputState>; 3],
    found: [Option<String>; 3],
    start: Start,
    #[cfg(windows)]
    in_explorer: bool,
    _subscriptions: Vec<Subscription>,
}

fn texts(settings: &Settings) -> ([String; 3], [String; 3]) {
    let args = Agent::ALL.map(|agent| {
        settings
            .agent_args
            .get(agent.key())
            .map(|args| args.join(" "))
            .unwrap_or_default()
    });
    let typed = [
        settings.shell.clone().unwrap_or_default(),
        settings.home_page.clone(),
        settings.strata_url.clone(),
    ];
    (typed, args)
}

impl Preferences {
    pub fn new(
        hub: Entity<Hub>,
        notes: Entity<NotesPanel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let home = hub.read(cx).paths.home.clone();
        let (texts, arguments) = texts(&hub.read(cx).settings);
        let mut field = |placeholder: &'static str, value: String| {
            cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(placeholder)
                    .default_value(value)
            })
        };
        let search = field("Search settings", String::new());
        let [shell, home_page, strata] = texts;
        let shell = field(system::USUAL_SHELL, shell);
        let home_page = field("https://", home_page);
        let strata = field("https://", strata);
        let args = arguments.map(|arguments| field("Extra arguments", arguments));
        let mut subscriptions = vec![
            cx.observe(&hub, |_, _, cx| cx.notify()),
            cx.observe(&notes, |_, _, cx| cx.notify()),
            cx.observe(&search, |_, _, cx| cx.notify()),
            cx.subscribe_in(&hub, window, |this, _, event, window, cx| {
                if matches!(event, HubEvent::SettingsChanged) {
                    this.refill(window, cx);
                }
            }),
        ];
        for input in [&shell, &home_page, &strata].into_iter().chain(&args) {
            subscriptions.push(cx.subscribe(input, |this, input, event, cx| {
                if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    this.keep(&input, cx);
                }
            }));
        }
        Self {
            page: Page::General,
            search,
            width: 0.,
            beacon: cx.new(|cx| BeaconSettings::new(hub.clone(), window, cx)),
            alerts: cx.new(|cx| AlertSettings::new(hub.clone(), window, cx)),
            browser: cx.new(|cx| BrowserSettings::new(hub.clone(), cx)),
            sample: cx.new(|cx| Sample::new(hub.clone(), window, cx)),
            start: autostart::now(&hub.read(cx).paths.beacon),
            hub,
            notes,
            shell,
            home_page,
            strata,
            args,
            found: Agent::ALL
                .map(|agent| launch::binary(agent, &home).map(|path| path.display().to_string())),
            #[cfg(windows)]
            in_explorer: crate::explorer_menu::is_on(),
            _subscriptions: subscriptions,
        }
    }

    fn keep(&mut self, input: &Entity<InputState>, cx: &mut Context<Self>) {
        let typed = input.read(cx).value().trim().to_owned();
        let agent = self
            .args
            .iter()
            .zip(Agent::ALL)
            .find_map(|(args, agent)| (args == input).then_some(agent));
        let (is_shell, is_home_page) = (*input == self.shell, *input == self.home_page);
        self.hub.update(cx, |hub, cx| {
            hub.reread_settings(cx);
            let mut next = hub.settings.clone();
            if let Some(agent) = agent {
                let args = typed
                    .split_whitespace()
                    .map(str::to_owned)
                    .collect::<Vec<_>>();
                if args.is_empty() {
                    next.agent_args.remove(agent.key());
                } else {
                    next.agent_args.insert(agent.key().to_owned(), args);
                }
            } else if is_shell {
                next.shell = Some(typed).filter(|shell| !shell.is_empty());
            } else if typed.starts_with("https://") || typed.starts_with("http://") {
                let address = typed.trim_end_matches('/').to_owned();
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
        let (texts, arguments) = texts(&self.hub.read(cx).settings);
        let inputs = [&self.shell, &self.home_page, &self.strata]
            .into_iter()
            .chain(&self.args);
        for (input, text) in inputs.zip(texts.into_iter().chain(arguments)) {
            input.update(cx, |input, cx| {
                if !input.focus_handle(cx).is_focused(window) && input.value() != text {
                    input.set_value(text, window, cx);
                }
            });
        }
    }

    fn add_folder(&mut self, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: true,
            prompt: Some("Add".into()),
        });
        let hub = self.hub.clone();
        cx.spawn(async move |_, cx| {
            if let Ok(Ok(Some(folders))) = chosen.await {
                hub.update(cx, |hub, cx| {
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
            }
        })
        .detach();
    }

    fn sizes(
        &self,
        id: &'static str,
        shown: String,
        change: fn(&mut Settings, i32),
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let [smaller, larger] = [
            ("smaller", IconName::Minus, -1),
            ("larger", IconName::Plus, 1),
        ]
        .map(|(side, glyph, by)| {
            tool(side, glyph, "Change the size").on_click(cx.listener(move |this, _, _, cx| {
                this.hub.update(cx, |hub, cx| {
                    hub.change_settings(|now| change(now, by), cx);
                });
            }))
        });
        h_flex()
            .id(id)
            .gap_2()
            .child(smaller)
            .child(
                div()
                    .w(px(36.))
                    .text_center()
                    .font_family(MONO_FONT)
                    .child(shown),
            )
            .child(larger)
    }
}

impl Preferences {
    fn go(&mut self, page: Page, window: &mut Window, cx: &mut Context<Self>) {
        self.page = page;
        self.stop_searching(window, cx);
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

    fn switch(
        &self,
        name: &'static str,
        on: bool,
        set: impl Fn(&mut Settings, bool) + 'static,
        cx: &mut Context<Self>,
    ) -> Setting {
        setting(name).child(Switch::new(name).small().checked(on).on_click(cx.listener(
            move |this, on: &bool, _, cx| {
                this.hub.update(cx, |hub, cx| {
                    hub.change_settings(|now| set(now, *on), cx);
                });
            },
        )))
    }

    fn tick(
        &self,
        name: &'static str,
        on: bool,
        set: impl Fn(&mut Settings, bool) + 'static,
        cx: &App,
    ) -> Toggle {
        let hub = self.hub.clone();
        tick(name, on, cx, move |on, cx| {
            hub.update(cx, |hub, cx| hub.change_settings(|now| set(now, on), cx));
        })
    }

    fn body(&self, page: Page, cx: &mut Context<Self>) -> Div {
        match page {
            Page::General => self.general(cx),
            Page::Editor => self.editor(cx),
            Page::Agents => self.agents(cx),
            Page::Alerts => div().child(self.alerts.clone()),
            Page::Workspaces => v_flex()
                .gap_8()
                .child(self.workspaces(cx))
                .child(self.folders(cx)),
            Page::Web => self.web(cx),
            Page::About => updater::about(&self.hub, cx),
            Page::Customise => self.customise(cx),
        }
    }

    fn web(&self, cx: &mut Context<Self>) -> Div {
        let hub = self.hub.read(cx);
        let (web, strata) = (hub.on("web"), hub.on("strata"));
        let has_home_page = web && (!hub.settings.start_page || wanted::searching(cx));
        v_flex()
            .gap_8()
            .when(web, |this| this.child(self.browser.clone()))
            .when(has_home_page, |this| this.child(self.home_page(cx)))
            .when(strata, |this| this.child(self.strata(cx)))
    }

    fn editor(&self, cx: &mut Context<Self>) -> Div {
        let Settings {
            mut editor,
            language,
            ..
        } = self.hub.read(cx).settings.clone();
        let flags = EditorSettings::FLAGS
            .into_iter()
            .filter(|(name, _)| !wanted::is_in_the_file(name))
            .map(|(name, flag)| {
                self.tick(
                    name,
                    *flag(&mut editor),
                    move |now, on| *flag(&mut now.editor) = on,
                    cx,
                )
            })
            .collect::<Vec<_>>();
        let help = [
            self.tick(
                "Types and names in the code",
                language.inlay_hints,
                |now, on| now.language.inlay_hints = on,
                cx,
            ),
            self.tick(
                "Code lens",
                language.code_lens,
                |now, on| now.language.code_lens = on,
                cx,
            ),
        ];
        let hub = self.hub.clone();
        v_flex()
            .gap_8()
            .child(
                settings_section("Text in files", cx)
                    .child(self.sample.clone())
                    .child(ticks(flags.into_iter().chain(help)))
                    .child(setting("Size of the text").child(self.sizes(
                        "editor-text",
                        editor.text_size.to_string(),
                        |now, by| now.editor.text_size_by(by as f32),
                        cx,
                    ))),
            )
            .child(
                settings_section("Saving", cx)
                    .child(setting("Save files").child(segments(
                        &Autosave::CHOICES,
                        editor.autosave,
                        cx,
                        move |autosave, cx| {
                            hub.update(cx, |hub, cx| {
                                hub.change_settings(|now| now.editor.autosave = autosave, cx);
                            });
                        },
                    )))
                    .child(
                        ticks([
                            self.tick(
                                "Format on save",
                                language.format_on_save,
                                |now, on| now.language.format_on_save = on,
                                cx,
                            ),
                            self.tick(
                                "Organise imports on save",
                                language.organise_on_save,
                                |now, on| now.language.organise_on_save = on,
                                cx,
                            ),
                        ])
                        .pl(px(206.)),
                    ),
            )
    }

    fn general(&self, cx: &mut Context<Self>) -> Div {
        let settings = self.hub.read(cx).settings.clone();
        let hub = self.hub.clone();
        let half = |ink| {
            div()
                .w_1_2()
                .h_full()
                .overflow_hidden()
                .child(small_window(ink, &["Code"], None).w(px(130.)).h_full())
        };
        let [dark, light] = dark_and_light(cx);
        v_flex()
            .gap_8()
            .child(
                settings_section("Look", cx)
                    .child(setting("Appearance").items_start().child(pictured(
                        [
                            (
                                system::LIKE_IT,
                                Appearance::System,
                                h_flex().child(half(dark)).child(half(light)),
                            ),
                            (
                                "Dark",
                                Appearance::Dark,
                                small_window(dark, &["Code"], None),
                            ),
                            (
                                "Light",
                                Appearance::Light,
                                small_window(light, &["Code"], None),
                            ),
                        ],
                        settings.appearance,
                        cx,
                        move |appearance, cx| {
                            hub.update(cx, |hub, cx| {
                                hub.change_settings(|now| now.appearance = appearance, cx);
                            });
                        },
                    )))
                    .child(setting("Zoom").child(self.sizes(
                        "zoom",
                        format!("{}%", settings.zoom),
                        Settings::zoom_by,
                        cx,
                    ))),
            )
            .child(
                settings_section("Terminal", cx)
                    .child(
                        setting("Text size")
                            .child(self.sizes(
                                "terminal-text",
                                settings.terminal_font_size.to_string(),
                                |now, by| {
                                    now.terminal_font_size =
                                        (now.terminal_font_size + by as f32).clamp(8., 28.);
                                },
                                cx,
                            ))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .font_family(MONO_FONT)
                                    .text_size(px(settings.terminal_font_size))
                                    .text_color(ink(cx).muted)
                                    .child("git commit -m \"Ready\""),
                            ),
                    )
                    .child(setting("Row spacing").child(self.sizes(
                        "terminal-rows",
                        format!("{:.1}", settings.terminal_line_spacing),
                        Settings::terminal_lines_by,
                        cx,
                    )))
                    .child(
                        setting("Program")
                            .child(div().flex_1().child(Input::new(&self.shell).small())),
                    ),
            )
            .child(
                settings_section("Conversations", cx)
                    .child(
                        self.switch(
                            "Show conversations first",
                            settings.conversation_first,
                            |now, on| now.conversation_first = on,
                            cx,
                        )
                        .child("After your first message, a session shows the conversation"),
                    )
                    .child(setting("Size of messages").child(self.sizes(
                        "message-text",
                        settings.conversation_text_size.to_string(),
                        Settings::conversation_text_by,
                        cx,
                    )))
                    .child(setting("Space between lines").child(self.sizes(
                        "message-lines",
                        format!("{:.1}", settings.conversation_line_spacing),
                        Settings::conversation_lines_by,
                        cx,
                    )))
                    .child(
                        div()
                            .max_w(px(settings.conversation_text_size * 48.))
                            .p_3()
                            .rounded(px(8.))
                            .bg(ink(cx).surface)
                            .text_size(px(settings.conversation_text_size))
                            .line_height(relative(settings.conversation_line_spacing))
                            .child(
                                "The gate opens again. The hinge was bent, so I replaced it and \
                                 painted both posts to match.",
                            ),
                    ),
            )
            .child(self.starting(&settings, cx))
            .child(self.file(cx))
    }

    fn starting(&self, settings: &Settings, cx: &mut Context<Self>) -> Div {
        let this = cx.weak_entity();
        let section = settings_section("Starting and closing", cx).when(
            self.hub.read(cx).on("beacon"),
            |section| {
                section
                    .child(setting("Start Lattice").child(segments(
                        &[
                            ("When I open it", Start::ByHand),
                            (system::AT_SIGN_IN, Start::AtSignIn),
                            ("With an agent's session", Start::WithSession),
                        ],
                        self.start,
                        cx,
                        move |start, cx| {
                            this.update(cx, |this, cx| this.choose_start(start, cx))
                                .ok();
                        },
                    )))
                    .child(
                        self.switch(
                            "When I close Lattice",
                            settings.keep_running,
                            |now, on| now.keep_running = on,
                            cx,
                        )
                        .child("Keep it running in the tray"),
                    )
            },
        );
        #[cfg(windows)]
        let section = section.child(self.explorer(cx));
        section
    }

    fn choose_start(&mut self, start: Start, cx: &mut Context<Self>) {
        let home = self.hub.read(cx).paths.beacon.clone();
        if let Err(problem) = autostart::set(&home, start) {
            self.hub.update(cx, |hub, cx| hub.fail(problem, cx));
        }
        self.start = autostart::now(&home);
        cx.notify();
    }

    fn file(&self, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        settings_section("Settings file", cx)
            .child(div().text_size(px(12.5)).text_color(ink.muted).child(
                "What few people change is in a file. Lattice uses it as soon as you save it.",
            ))
            .children(
                wanted::found_in_the_file(cx)
                    .into_iter()
                    .map(|(name, key)| {
                        setting(name)
                            .child(div().font_family(MONO_FONT).text_size(px(12.)).child(key))
                    }),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("settings-file")
                            .small()
                            .label("Open the settings file")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.hub.update(cx, |hub, cx| hub.open_settings_file(cx));
                            })),
                    )
                    .child(
                        Button::new("settings-guide")
                            .ghost()
                            .small()
                            .label("What each line does")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.hub.update(cx, |hub, cx| {
                                    let guide = format!("{REPOSITORY}/blob/main/docs/settings.md");
                                    hub.open(Open::Web(guide), cx);
                                });
                            })),
                    ),
            )
    }

    #[cfg(windows)]
    fn explorer(&self, cx: &mut Context<Self>) -> Setting {
        setting("Open with Lattice")
                .child(
                    Switch::new("in-explorer")
                        .small()
                        .checked(self.in_explorer)
                        .on_click(cx.listener(|this, on: &bool, _, cx| {
                            let program = crate::versions::program();
                            let changed = match program {
                                Ok(_) if !crate::versions::is_installed() => {
                                    Err("Only an installed Lattice can be added to Explorer".to_owned())
                                }
                                Ok(program) => {
                                    crate::explorer_menu::set(on.then_some(program.as_path()))
                                        .map_err(|error| error.to_string())
                                }
                                Err(error) => Err(error.to_string()),
                            };
                            if let Err(problem) = changed {
                                this.hub.update(cx, |hub, cx| hub.fail(problem, cx));
                            }
                            this.in_explorer = crate::explorer_menu::is_on();
                            cx.notify();
                        })),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(12.))
                        .text_color(ink(cx).muted)
                        .child("Adds it to the menu you get when you right-click a file or folder. On Windows 11 it is under Show more options."),
                )
    }

    fn agents(&self, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let hub = self.hub.read(cx);
        let agents = Agent::ALL.map(|agent| hub.on(agent.key()));
        let (beacon, config) = (hub.on("beacon"), hub.live.config);
        let arguments = settings_section("Extra arguments", cx).children(
            Agent::ALL
                .iter()
                .enumerate()
                .filter(|(at, _)| agents[*at])
                .map(|(at, agent)| {
                    setting(agent.name())
                        .child(div().w(px(220.)).child(Input::new(&self.args[at]).small()))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(12.))
                                .text_color(ink.muted)
                                .child(
                                    self.found[at]
                                        .clone()
                                        .unwrap_or_else(|| "Not installed".to_owned()),
                                ),
                        )
                }),
        );
        if !beacon {
            return arguments;
        }
        v_flex().gap_8().child(self.beacon.clone()).child(fold(
            "More for agents",
            "Extra arguments, sessions without a window",
            v_flex()
                .gap_8()
                .child(arguments)
                .children(config.map(|config| {
                    settings_section("Without a window", cx)
                        .child(self.headless(config.answer_unattended, cx))
                })),
        ))
    }

    fn headless(&self, answers: bool, cx: &mut Context<Self>) -> Setting {
        setting("Headless sessions").child(
            Switch::new("headless")
                .small()
                .label("Hold their requests for you to answer")
                .checked(answers)
                .on_click(cx.listener(|this, on: &bool, _, cx| {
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
                })),
        )
    }

    fn home_page(&self, cx: &mut Context<Self>) -> Div {
        settings_section("Web tabs", cx).child(
            setting("Home page").child(div().flex_1().child(Input::new(&self.home_page).small())),
        )
    }

    fn strata(&self, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let connected = self.notes.read(cx).connected();
        settings_section("Strata", cx)
            .child(setting("Address").child(div().flex_1().child(Input::new(&self.strata).small())))
            .child(setting("Notes").child(if connected {
                Button::new("disconnect")
                    .small()
                    .label("Disconnect")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.notes.update(cx, |notes, cx| notes.disconnect(cx));
                    }))
                    .into_any_element()
            } else {
                div()
                    .text_color(ink.muted)
                    .child("Not connected. Open notes with Ctrl+J to connect.")
                    .into_any_element()
            }))
    }

    fn workspaces(&self, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let rules = self.hub.read(cx).settings.workspaces.clone();
        let hub = self.hub.clone();
        settings_section("Workspaces", cx)
            .child(self.switch(
                "Keep them apart",
                rules.keep_apart,
                |now, on| now.workspaces.keep_apart = on,
                cx,
            ))
            .when(rules.keep_apart || wanted::searching(cx), |section| {
                section.child(self.boards(&rules.shared, cx))
            })
            .child(setting("Strip at the top").items_start().child(pictured(
                [
                    (
                        "Layouts",
                        TopStrip::Layouts,
                        small_window(ink, &["Code", "Review"], Some("Shop")),
                    ),
                    (
                        "Every workspace",
                        TopStrip::Workspaces,
                        small_window(ink, &["Shop", "Blog", "App"], Some("Shop")),
                    ),
                    (
                        "Hidden",
                        TopStrip::Hidden,
                        small_window(ink, &[], Some("Shop")),
                    ),
                ],
                rules.strip,
                cx,
                move |picked, cx| {
                    hub.update(cx, |hub, cx| {
                        hub.change_settings(|now| now.workspaces.strip = picked, cx);
                    });
                },
            )))
            .child(fold(
                "More for workspaces",
                "Closed workspaces, sessions of no workspace, the dot",
                v_flex()
                    .gap_3()
                    .child(self.switch(
                        "Closed ones keep their sessions",
                        rules.closed_keep_theirs,
                        |now, on| now.workspaces.closed_keep_theirs = on,
                        cx,
                    ))
                    .child(self.switch(
                        "Show sessions of no workspace",
                        rules.show_unclaimed,
                        |now, on| now.workspaces.show_unclaimed = on,
                        cx,
                    ))
                    .child(self.switch(
                        "Dot when another needs me",
                        rules.mark_waiting,
                        |now, on| now.workspaces.mark_waiting = on,
                        cx,
                    )),
            ))
    }

    fn share(&self, part: Shared, everywhere: bool, cx: &mut Context<Self>) {
        self.hub.update(cx, |hub, cx| {
            hub.change_settings(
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
        });
    }

    fn boards(&self, shared: &BTreeSet<Shared>, cx: &mut Context<Self>) -> Div {
        let hub = self.hub.read(cx);
        let parts = Shared::ALL
            .into_iter()
            .filter(|(_, part)| part.feature().is_none_or(|feature| hub.on(feature)))
            .collect::<Vec<_>>();
        let is_wanted = parts.iter().any(|(name, _)| wanted::setting(name, cx));
        h_flex()
            .items_stretch()
            .gap_3()
            .when(!is_wanted, |this| this.hidden())
            .child(self.board("Only in its own workspace", false, &parts, shared, cx))
            .child(self.board("Shown in every workspace", true, &parts, shared, cx))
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
                    .rounded(px(7.))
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
            .rounded(px(10.))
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
                                .text_color(ink.muted)
                                .child("Nothing. Click or drag something here to share it."),
                        )
                    })
                    .children(here),
            )
    }
    fn folders(&self, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let settings = self.hub.read(cx).settings.clone();
        settings_section("Folders", cx)
                        .children(settings.folders.iter().enumerate().map(|(at, folder)| {
                            h_flex()
                                .h(px(28.))
                                .gap_2()
                                .text_size(px(13.))
                                .child(icon(IconName::Folder, 13.).text_color(ink.muted))
                                .child(
                                    div()
                                        .flex_1()
                                        .truncate()
                                        .child(self.hub.read(cx).short(folder)),
                                )
                                .child(
                                    tool(("forget", at), IconName::Close, "Remove from this list")
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.hub.update(cx, |hub, cx| {
                                                hub.change_settings(
                                                    |now| {
                                                        now.folders.remove(at);
                                                    },
                                                    cx,
                                                );
                                            });
                                        })),
                                )
                        }))
                        .child(
                            div()
                                .text_size(px(12.5))
                                .text_color(ink.muted)
                                .child("Folders you work in are found on their own. Add one here to keep it first in the list."),
                        )
                        .child(
                            h_flex().child(
                                Button::new("add-folder")
                                    .small()
                                    .label("Add a folder")
                                    .on_click(cx.listener(|this, _, _, cx| this.add_folder(cx))),
                            ),
                        )
    }

    fn customise(&self, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        settings_section("Customise", cx)
                        .child(
                            div()
                                .text_size(px(12.5))
                                .text_color(ink.muted)
                                .child("Turn features on and off, change shortcuts and the side rail, add your own, or ask an agent to change Lattice."),
                        )
                        .child(
                            h_flex().child(
                                Button::new("customise")
                                    .small()
                                    .label("Customise Lattice")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.hub
                                            .update(cx, |hub, cx| hub.open(Open::Customise, cx));
                                    })),
                            ),
                        )
    }

    fn side(
        &self,
        pages: &[Page],
        searching: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let ink = ink(cx);
        let narrow = self.is_narrow();
        let at = pages
            .iter()
            .position(|page| *page == self.page)
            .unwrap_or(0);
        let entry = |page: Page, on: bool| {
            let (name, glyph) = page.shown();
            h_flex()
                .id(name)
                .h(px(PAGE - 2.))
                .px_2p5()
                .gap_2p5()
                .rounded(px(7.))
                .cursor_pointer()
                .text_size(px(13.))
                .text_color(if on { ink.text } else { ink.muted })
                .hover(|style| style.text_color(ink.text))
                .child(icon(glyph, 14.))
                .map(|this| {
                    if narrow {
                        this.tooltip(move |window, cx| Tooltip::new(name).build(window, cx))
                    } else {
                        this.child(name)
                    }
                })
        };
        v_flex()
            .h_full()
            .flex_shrink_0()
            .w(px(if narrow { 52. } else { 196. }))
            .border_r_1()
            .border_color(ink.outline)
            .p_2()
            .when(!narrow, |this| {
                this.child(
                    div()
                        .px_2()
                        .pt_2()
                        .pb_3()
                        .font_family(DISPLAY_FONT)
                        .font_semibold()
                        .text_size(px(18.))
                        .child("Settings"),
                )
            })
            .child(
                div()
                    .relative()
                    .h(px(PAGE * pages.len() as f32))
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .h(px(PAGE - 2.))
                            .top(glide("page", at as f32 * PAGE, true, window, cx))
                            .rounded(px(7.))
                            .when(!searching, |this| this.bg(ink.overlay)),
                    )
                    .children(pages.iter().enumerate().map(|(at, &page)| {
                        entry(page, page == self.page && !searching)
                            .absolute()
                            .top(px(at as f32 * PAGE))
                            .left_0()
                            .right_0()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.go(page, window, cx);
                            }))
                    })),
            )
            .child(
                div()
                    .mt_2()
                    .pt_2()
                    .border_t_1()
                    .border_color(ink.outline)
                    .child(
                        entry(Page::Customise, false)
                            .when(!narrow, |this| {
                                this.child(div().flex_1())
                                    .child(icon(IconName::ExternalLink, 12.))
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.hub.update(cx, |hub, cx| hub.open(Open::Customise, cx));
                            })),
                    ),
            )
    }

    fn is_narrow(&self) -> bool {
        self.width > 0. && self.width < NARROW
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
        let body = if shown.is_empty() {
            empty(
                IconName::Search,
                "No setting matches",
                "Try another word for it.",
                None,
                cx,
            )
        } else {
            v_flex()
                .gap_8()
                .children(shown.into_iter().map(|page| self.body(page, cx)))
        };
        let this = cx.weak_entity();
        let known = self.width;
        h_flex()
            .relative()
            .size_full()
            .items_start()
            .capture_key_down(cx.listener(Self::key))
            .child(
                canvas(
                    move |bounds, window, cx| {
                        let width = f32::from(bounds.size.width);
                        if width != known {
                            let this = this.clone();
                            window.defer(cx, move |_, cx| {
                                this.update(cx, |this, cx| {
                                    this.width = width;
                                    cx.notify();
                                })
                                .ok();
                            });
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .child(self.side(&pages, searching, window, cx))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(
                        div().flex_shrink_0().max_w(px(760.)).px_8().pt_6().child(
                            Input::new(&self.search)
                                .cleanable(true)
                                .prefix(icon(IconName::Search, 14.).text_color(ink(cx).muted)),
                        ),
                    )
                    .child(
                        div()
                            .id(("preferences", at))
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .child(fade(
                                ("page-in", at),
                                div().max_w(px(760.)).px_8().py_6().child(body),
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
        view.update_in(cx, |view, window, cx| {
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
        drop(view);
        cx.update(|window, _| window.remove_window());
        cx.run_until_parked();
        fs::remove_dir_all(folder).ok();
    }
}
