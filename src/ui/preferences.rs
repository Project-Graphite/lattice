use super::alert_settings::AlertSettings;
use super::beacon_settings::BeaconSettings;
use super::browser_settings::BrowserSettings;
use super::notes::NotesPanel;
use super::{Hub, Open, icon, segments, setting, settings_section, tool, updater};
use crate::agents::{Agent, launch};
use crate::settings::{Appearance, Settings};
use crate::theme::{self, DISPLAY_FONT, MONO_FONT, ink};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Sizable, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

pub struct Preferences {
    hub: Entity<Hub>,
    notes: Entity<NotesPanel>,
    beacon: Entity<BeaconSettings>,
    alerts: Entity<AlertSettings>,
    browser: Entity<BrowserSettings>,
    shell: Entity<InputState>,
    home_page: Entity<InputState>,
    strata: Entity<InputState>,
    args: [Entity<InputState>; 3],
    found: [Option<String>; 3],
    _subscriptions: Vec<Subscription>,
}

impl Preferences {
    pub fn new(
        hub: Entity<Hub>,
        notes: Entity<NotesPanel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let settings = hub.read(cx).settings.clone();
        let home = hub.read(cx).paths.home.clone();
        let mut field = |placeholder: &'static str, value: String| {
            cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(placeholder)
                    .default_value(value)
            })
        };
        let shell = field("PowerShell", settings.shell.unwrap_or_default());
        let home_page = field("https://", settings.home_page);
        let strata = field("https://", settings.strata_url);
        let args = Agent::ALL.map(|agent| {
            field(
                "Extra arguments",
                settings
                    .agent_args
                    .get(agent.key())
                    .map(|args| args.join(" "))
                    .unwrap_or_default(),
            )
        });
        let mut subscriptions = vec![
            cx.observe(&hub, |_, _, cx| cx.notify()),
            cx.observe(&notes, |_, _, cx| cx.notify()),
        ];
        for input in [&shell, &home_page, &strata].into_iter().chain(&args) {
            subscriptions.push(cx.subscribe(input, |this, _, event, cx| {
                if matches!(event, InputEvent::Blur | InputEvent::PressEnter { .. }) {
                    this.keep(cx);
                }
            }));
        }
        Self {
            beacon: cx.new(|cx| BeaconSettings::new(hub.clone(), window, cx)),
            alerts: cx.new(|cx| AlertSettings::new(hub.clone(), window, cx)),
            browser: cx.new(|cx| BrowserSettings::new(hub.clone(), cx)),
            hub,
            notes,
            shell,
            home_page,
            strata,
            args,
            found: Agent::ALL
                .map(|agent| launch::binary(agent, &home).map(|path| path.display().to_string())),
            _subscriptions: subscriptions,
        }
    }

    fn keep(&mut self, cx: &mut Context<Self>) {
        let typed = |input: &Entity<InputState>| input.read(cx).value().trim().to_owned();
        let mut next = self.hub.read(cx).settings.clone();
        next.shell = Some(typed(&self.shell)).filter(|shell| !shell.is_empty());
        for (address, input) in [
            (&mut next.home_page, &self.home_page),
            (&mut next.strata_url, &self.strata),
        ] {
            let text = typed(input);
            if text.starts_with("https://") || text.starts_with("http://") {
                *address = text.trim_end_matches('/').to_owned();
            }
        }
        for (agent, input) in Agent::ALL.iter().zip(&self.args) {
            let args = typed(input)
                .split_whitespace()
                .map(str::to_owned)
                .collect::<Vec<_>>();
            if args.is_empty() {
                next.agent_args.remove(agent.key());
            } else {
                next.agent_args.insert(agent.key().to_owned(), args);
            }
        }
        if next != self.hub.read(cx).settings {
            self.hub
                .update(cx, |hub, cx| hub.change_settings(|now| *now = next, cx));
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

impl Render for Preferences {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let settings = self.hub.read(cx).settings.clone();
        let connected = self.notes.read(cx).connected();
        let hub = self.hub.read(cx);
        let [beacon, strata, web] = ["beacon", "strata", "web"].map(|feature| hub.on(feature));
        let agents = Agent::ALL.map(|agent| hub.on(agent.key()));
        div().id("preferences").size_full().overflow_y_scroll().child(
            v_flex()
                .max_w(px(760.))
                .mx_auto()
                .p_8()
                .gap_6()
                .child(
                    div()
                        .font_family(DISPLAY_FONT)
                        .font_semibold()
                        .text_size(px(22.))
                        .child("Settings"),
                )
                .child(
                    settings_section("Look", cx)
                        .child(
                            setting("Appearance").child(segments(
                                &[
                                    ("Like Windows", Appearance::System),
                                    ("Dark", Appearance::Dark),
                                    ("Light", Appearance::Light),
                                ],
                                settings.appearance,
                                cx,
                                {
                                    let hub = self.hub.clone();
                                    move |appearance, cx| {
                                        theme::set(appearance, cx);
                                        hub.update(cx, |hub, cx| {
                                            hub.change_settings(
                                                |now| now.appearance = appearance,
                                                cx,
                                            );
                                        });
                                    }
                                },
                            )),
                        )
                        .child(
                            setting("Zoom").child(self.sizes(
                                "zoom",
                                format!("{}%", settings.zoom),
                                Settings::zoom_by,
                                cx,
                            )),
                        )
                        .child(
                            setting("Terminal text size").child(self.sizes(
                                "terminal-text",
                                settings.terminal_font_size.to_string(),
                                |now, by| {
                                    now.terminal_font_size =
                                        (now.terminal_font_size + by as f32).clamp(8., 28.);
                                },
                                cx,
                            )),
                        ),
                )
                .child(
                    settings_section("Tabs", cx).child(
                        setting("Reuse preview tabs")
                            .child(
                                Switch::new("reuse-previews")
                                    .small()
                                    .checked(settings.reuse_preview_tabs)
                                    .on_click(cx.listener(|this, on: &bool, _, cx| {
                                        let on = *on;
                                        this.hub.update(cx, |hub, cx| {
                                            hub.change_settings(
                                                |now| now.reuse_preview_tabs = on,
                                                cx,
                                            );
                                        });
                                    })),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(px(12.))
                                    .text_color(ink.muted)
                                    .child("Files, diffs, past sessions and links you only look at share a tab."),
                            ),
                    ),
                )
                .child(
                    settings_section("Agents", cx).children(Agent::ALL.iter().enumerate().filter(|(at, _)| agents[*at]).map(
                        |(at, agent)| {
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
                        },
                    )),
                )
                .when(beacon, |this| {
                    this.child(self.beacon.clone())
                        .child(self.alerts.clone())
                })
                .when(web, |this| this.child(self.browser.clone()))
                .child(
                    settings_section("Programs and addresses", cx)
                        .child(
                            setting("Terminal program")
                                .child(div().flex_1().child(Input::new(&self.shell).small())),
                        )
                        .child(
                            setting("Home page")
                                .child(div().flex_1().child(Input::new(&self.home_page).small())),
                        )
                        .children(strata.then(|| {
                            setting("Strata address")
                                .child(div().flex_1().child(Input::new(&self.strata).small()))
                        }))
                        .children(strata.then(|| setting("Strata notes").child(if connected {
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
                        }))),
                )
                .child(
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
                        ),
                )
                .child(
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
                        ),
                )
                .child(updater::about(&self.hub, cx)),
        )
    }
}
