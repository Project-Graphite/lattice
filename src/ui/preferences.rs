use super::alert_settings::AlertSettings;
use super::beacon_settings::BeaconSettings;
use super::browser_settings::BrowserSettings;
use super::motion::{fade, glide};
use super::notes::NotesPanel;
use super::{Hub, Open, icon, segments, setting, settings_section, tool, updater};
use crate::agents::{Agent, launch};
use crate::settings::{Appearance, Settings};
use crate::system;
use crate::theme::{self, DISPLAY_FONT, MONO_FONT, ink};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Sizable, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

const PAGE: f32 = 34.;
const NARROW: f32 = 640.;

#[derive(Clone, Copy, PartialEq)]
enum Page {
    General,
    Agents,
    Beacon,
    Alerts,
    Browser,
    Strata,
    Folders,
    Customise,
    About,
}

impl Page {
    const ALL: [Self; 9] = [
        Self::General,
        Self::Agents,
        Self::Beacon,
        Self::Alerts,
        Self::Browser,
        Self::Strata,
        Self::Folders,
        Self::Customise,
        Self::About,
    ];

    fn shown(self) -> (&'static str, IconName) {
        match self {
            Self::General => ("General", IconName::Settings),
            Self::Agents => ("Agents", IconName::Bot),
            Self::Beacon => ("Beacon", IconName::RadioTower),
            Self::Alerts => ("Alerts", IconName::Bell),
            Self::Browser => ("Browser", IconName::Globe),
            Self::Strata => ("Strata", IconName::Layers),
            Self::Folders => ("Folders", IconName::Folder),
            Self::Customise => ("Customise", IconName::Blocks),
            Self::About => ("About", IconName::Info),
        }
    }

    fn feature(self) -> Option<&'static str> {
        match self {
            Self::Beacon | Self::Alerts => Some("beacon"),
            Self::Browser => Some("web"),
            Self::Strata => Some("strata"),
            _ => None,
        }
    }
}

pub struct Preferences {
    page: Page,
    width: f32,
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
    #[cfg(windows)]
    in_explorer: bool,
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
        let shell = field(system::USUAL_SHELL, settings.shell.unwrap_or_default());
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
            page: Page::General,
            width: 0.,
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
            #[cfg(windows)]
            in_explorer: crate::explorer_menu::is_on(),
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

impl Preferences {
    fn go(&mut self, page: Page, cx: &mut Context<Self>) {
        self.page = page;
        cx.notify();
    }

    fn general(&self, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let settings = self.hub.read(cx).settings.clone();
        let page = v_flex()
            .gap_8()
            .child(settings_section("Look", cx)
                        .child(
                            setting("Appearance").child(segments(
                                &[
                                    (system::LIKE_IT, Appearance::System),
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
                        ))
            .child(settings_section("Tabs", cx).child(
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
                    ),)
            .child(settings_section("Terminal", cx)
                .child(
                    setting("Program")
                        .child(div().flex_1().child(Input::new(&self.shell).small())),
                )
                .child(
                            setting("Text size").child(self.sizes(
                                "terminal-text",
                                settings.terminal_font_size.to_string(),
                                |now, by| {
                                    now.terminal_font_size =
                                        (now.terminal_font_size + by as f32).clamp(8., 28.);
                                },
                                cx,
                            )),
                        ),);
        #[cfg(windows)]
        let page = page.child(self.explorer(cx));
        page
    }

    #[cfg(windows)]
    fn explorer(&self, cx: &mut Context<Self>) -> Div {
        settings_section("Windows Explorer", cx).child(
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
                ),
        )
    }

    fn agents(&self, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let hub = self.hub.read(cx);
        let agents = Agent::ALL.map(|agent| hub.on(agent.key()));
        settings_section("Agents", cx).children(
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

    fn side(&self, pages: &[Page], window: &mut Window, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let narrow = self.is_narrow();
        let at = pages
            .iter()
            .position(|page| *page == self.page)
            .unwrap_or(0);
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
                            .bg(ink.overlay),
                    )
                    .children(pages.iter().enumerate().map(|(at, &page)| {
                        let (name, glyph) = page.shown();
                        let on = page == self.page;
                        h_flex()
                            .id(name)
                            .absolute()
                            .top(px(at as f32 * PAGE))
                            .left_0()
                            .right_0()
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
                                    this.tooltip(move |window, cx| {
                                        Tooltip::new(name).build(window, cx)
                                    })
                                } else {
                                    this.child(name)
                                }
                            })
                            .on_click(cx.listener(move |this, _, _, cx| this.go(page, cx)))
                    })),
            )
    }

    fn is_narrow(&self) -> bool {
        self.width > 0. && self.width < NARROW
    }
}

impl Render for Preferences {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let hub = self.hub.read(cx);
        let pages = Page::ALL
            .into_iter()
            .filter(|page| page.feature().is_none_or(|feature| hub.on(feature)))
            .collect::<Vec<_>>();
        if !pages.contains(&self.page) {
            self.page = Page::General;
        }
        let body = match self.page {
            Page::General => self.general(cx),
            Page::Agents => self.agents(cx),
            Page::Beacon => div().child(self.beacon.clone()),
            Page::Alerts => div().child(self.alerts.clone()),
            Page::Browser => v_flex()
                .gap_8()
                .child(self.browser.clone())
                .child(self.home_page(cx)),
            Page::Strata => self.strata(cx),
            Page::Folders => self.folders(cx),
            Page::Customise => self.customise(cx),
            Page::About => updater::about(&self.hub, cx),
        };
        let this = cx.weak_entity();
        let known = self.width;
        h_flex()
            .relative()
            .size_full()
            .items_start()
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
            .child(self.side(&pages, window, cx))
            .child(
                div()
                    .id(("preferences", self.page as usize))
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_y_scroll()
                    .child(fade(
                        ("page-in", self.page as usize),
                        div().max_w(px(760.)).p_8().child(body),
                    )),
            )
    }
}
