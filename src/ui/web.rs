mod bars;
mod pages;

use super::web_state::{Browsing, browsing};
use super::{Hub, Open, empty, icon, tool};
use crate::browsers::{Saved, encoded, host, is_local};
use crate::mailbox::Mailbox;
use crate::theme::ink;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Selectable, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use gpui_webview::WebView;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use wry::{
    MemoryUsageLevel, NewWindowResponse, PageLoadEvent, WebContext, WebViewBuilder,
    WebViewBuilderExtWindows, WebViewExtWindows,
};

const BETWEEN_WINDOWS: Duration = Duration::from_millis(400);
const KEYS: &str = include_str!("web_keys.js");
const ICON: &str = "(document.querySelector('link[rel~=\"icon\"]') || {}).href || new URL('/favicon.ico', location.href).href";
pub const START: &str = "about:blank";

struct Engine(WebContext);

impl Global for Engine {}

enum Said {
    Title(String),
    Started(String),
    Finished(String),
    Window(String),
    Downloading(PathBuf),
    Downloaded(Option<PathBuf>, bool),
    Icon(String),
    Key(String),
}

pub enum WebEvent {
    Changed,
    Key(String),
}

#[derive(Clone, Copy, PartialEq)]
enum Strip {
    OpenIn,
    More,
}

enum Download {
    Running(PathBuf),
    Done(PathBuf),
}

pub struct WebTab {
    hub: Entity<Hub>,
    browsing: Entity<Browsing>,
    view: Option<Entity<WebView>>,
    address: Entity<InputState>,
    find: Entity<InputState>,
    pub url: String,
    pub browsed: bool,
    loaded: bool,
    pub private: bool,
    title: Option<String>,
    loading: bool,
    problem: Option<String>,
    zoom: f64,
    shown: bool,
    strip: Option<Strip>,
    suggestions: Option<(Vec<Saved>, Option<usize>)>,
    local: Vec<Saved>,
    download: Option<Download>,
    last_window: Option<Instant>,
    said: Mailbox<Said>,
    _looking: Option<Task<()>>,
    _listening: Task<()>,
    _subscriptions: [Subscription; 3],
}

impl EventEmitter<WebEvent> for WebTab {}

impl WebTab {
    pub fn new(
        hub: Entity<Hub>,
        url: String,
        private: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let address = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Search or type an address")
                .default_value(if url == START {
                    String::new()
                } else {
                    url.clone()
                })
        });
        let find = cx.new(|cx| InputState::new(window, cx).placeholder("Find in page"));
        let browsing = browsing(&hub, cx);
        let said = Mailbox::new();
        let inbox: Mailbox<Said> = said.clone();
        Self {
            _subscriptions: [
                cx.subscribe_in(&address, window, |this, _, event, window, cx| match event {
                    InputEvent::PressEnter { .. } => this.enter(window, cx),
                    InputEvent::Focus => {
                        this.address
                            .update(cx, |state, cx| state.select_all(window, cx));
                    }
                    InputEvent::Change => this.suggest(window, cx),
                    InputEvent::Blur => this.stop_suggesting(cx),
                }),
                cx.subscribe_in(&find, window, |this, _, event, _, cx| {
                    if let InputEvent::PressEnter { .. } = event {
                        this.find(false, cx);
                    }
                }),
                cx.observe(&browsing, |_, _, cx| {
                    cx.emit(WebEvent::Changed);
                    cx.notify();
                }),
            ],
            _listening: cx.spawn_in(window, async move |this, cx| {
                loop {
                    let messages = inbox.receive().await;
                    let heard = this.update_in(cx, |this, window, cx| {
                        for message in messages {
                            this.hear(message, window, cx);
                        }
                    });
                    if heard.is_err() {
                        break;
                    }
                }
            }),
            hub,
            browsing,
            view: None,
            address,
            find,
            url,
            browsed: false,
            loaded: false,
            private,
            title: None,
            loading: false,
            problem: None,
            zoom: 1.,
            shown: false,
            strip: None,
            suggestions: None,
            local: Vec::new(),
            download: None,
            last_window: None,
            said,
            _looking: None,
        }
    }

    pub fn title(&self) -> String {
        if self.url == START {
            return "New tab".to_owned();
        }
        self.title
            .clone()
            .filter(|title| !title.is_empty())
            .unwrap_or_else(|| host(&self.url).to_owned())
    }

    pub fn icon(&self, cx: &App) -> Option<Arc<Image>> {
        self.browsing.read(cx).icon(&self.url)
    }

    fn hear(&mut self, message: Said, window: &mut Window, cx: &mut Context<Self>) {
        match message {
            Said::Title(title) => self.title = Some(title),
            Said::Started(url) => {
                self.browsed |= self.loaded && url != self.url;
                self.loading = true;
                self.arrive(url, window, cx);
            }
            Said::Finished(url) => {
                self.loaded = true;
                self.loading = false;
                self.arrive(url, window, cx);
                if !self.private {
                    let (url, title) = (self.url.clone(), self.title());
                    self.browsing
                        .update(cx, |browsing, cx| browsing.visit(&url, &title, cx));
                    self.ask_for_icon(cx);
                }
            }
            Said::Window(url) => {
                if self
                    .last_window
                    .is_none_or(|last| last.elapsed() > BETWEEN_WINDOWS)
                {
                    self.last_window = Some(Instant::now());
                    self.browsed = true;
                    let private = self.private;
                    self.hub
                        .update(cx, |hub, cx| hub.open(Open::Tab { url, private }, cx));
                }
            }
            Said::Downloading(path) => self.download = Some(Download::Running(path)),
            Said::Downloaded(path, true) => self.download = path.map(Download::Done),
            Said::Downloaded(_, false) => {
                self.download = None;
                self.hub
                    .update(cx, |hub, cx| hub.fail("The download did not finish", cx));
            }
            Said::Icon(found) => {
                if let Ok(address) = serde_json::from_str::<String>(&found) {
                    let page = self.url.clone();
                    self.browsing
                        .update(cx, |browsing, cx| browsing.want_icon(&page, address, cx));
                }
            }
            Said::Key(key) if key == "address" => self.ask(window, cx),
            Said::Key(key) => cx.emit(WebEvent::Key(key)),
        }
        cx.emit(WebEvent::Changed);
        cx.notify();
    }

    fn ask_for_icon(&mut self, cx: &mut Context<Self>) {
        let icons = self.said.clone();
        self.with_view(cx, |view| {
            view.raw()
                .evaluate_script_with_callback(ICON, move |found| {
                    icons.send(Said::Icon(found));
                })
                .map_err(|error| error.to_string())
        });
    }

    pub fn ask(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.address.update(cx, |state, cx| {
            state.focus(window, cx);
            state.select_all(window, cx);
        });
    }

    fn arrive(&mut self, url: String, window: &mut Window, cx: &mut Context<Self>) {
        self.address.update(cx, |state, cx| {
            if !state.focus_handle(cx).is_focused(window) {
                state.set_value(url.clone(), window, cx);
            }
        });
        self.url = url;
    }

    pub fn go(&mut self, url: String, window: &mut Window, cx: &mut Context<Self>) {
        self.browsed = true;
        self.url = url.clone();
        self.title = None;
        self.address
            .update(cx, |state, cx| state.set_value(url.clone(), window, cx));
        self.stop_suggesting(cx);
        if self.view.is_none() {
            self.build(window, cx);
        } else {
            self.with_view(cx, |view| {
                view.load_url(&url);
                view.focus().map_err(|error| error.to_string())
            });
        }
        cx.emit(WebEvent::Changed);
        cx.notify();
    }

    pub fn show(&mut self, shown: bool, window: &mut Window, cx: &mut Context<Self>) {
        let appeared = shown && !self.shown;
        self.shown = shown;
        if shown && self.view.is_none() && self.problem.is_none() {
            if self.url == START {
                if appeared {
                    self.look_around(cx);
                }
            } else {
                self.build(window, cx);
            }
        }
        self.cover(cx);
    }

    fn cover(&mut self, cx: &mut Context<Self>) {
        let shown = self.shown && self.suggestions.is_none();
        if let Some(view) = &self.view {
            let view = view.read(cx);
            if view.visible() != shown {
                let level = if shown {
                    MemoryUsageLevel::Normal
                } else {
                    MemoryUsageLevel::Low
                };
                if let Err(error) = view
                    .set_visible(shown)
                    .and_then(|()| view.raw().set_memory_usage_level(level))
                {
                    self.problem = Some(error.to_string());
                }
                cx.notify();
            }
        }
    }

    pub fn release(&mut self, cx: &mut Context<Self>) {
        if self
            .view
            .as_ref()
            .is_some_and(|view| view.read(cx).visible())
        {
            self.with_view(cx, |view| {
                view.raw().focus_parent().map_err(|error| error.to_string())
            });
        }
    }

    pub fn restyle(&mut self, cx: &mut Context<Self>) {
        let theme = if cx.theme().is_dark() {
            wry::Theme::Dark
        } else {
            wry::Theme::Light
        };
        self.with_view(cx, |view| {
            view.set_theme(theme).map_err(|error| error.to_string())
        });
    }

    fn build(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !cx.has_global::<Engine>() {
            let folder = self.hub.read(cx).paths.data.join("web");
            cx.set_global(Engine(WebContext::new(Some(folder))));
        }
        let dark = cx.theme().is_dark();
        let (titles, loads, windows, starts, downloads, keys) = (
            self.said.clone(),
            self.said.clone(),
            self.said.clone(),
            self.said.clone(),
            self.said.clone(),
            self.said.clone(),
        );
        let url = self.url.clone();
        let private = self.private;
        let strata = &self.hub.read(cx).settings.strata_url;
        let keys_here = KEYS.replace(
            "PAGE_KEEPS",
            &serde_json::Value::String(strata.trim_end_matches('/').to_lowercase()).to_string(),
        );
        let built = cx.update_global::<Engine, _>(|engine, cx| {
            WebView::build(
                WebViewBuilder::new_with_web_context(&mut engine.0)
                    .with_url(url)
                    .with_incognito(private)
                    .with_theme(if dark {
                        wry::Theme::Dark
                    } else {
                        wry::Theme::Light
                    })
                    .with_background_color(if dark {
                        (12, 12, 14, 255)
                    } else {
                        (255, 255, 255, 255)
                    })
                    .with_hotkeys_zoom(true)
                    .with_devtools(true)
                    .with_focused(false)
                    .with_browser_accelerator_keys(true)
                    .with_initialization_script(keys_here)
                    .with_document_title_changed_handler(move |title| {
                        titles.send(Said::Title(title));
                    })
                    .with_on_page_load_handler(move |event, url| {
                        loads.send(match event {
                            PageLoadEvent::Started => Said::Started(url),
                            PageLoadEvent::Finished => Said::Finished(url),
                        });
                    })
                    .with_new_window_req_handler(move |url, features| {
                        if features.size.is_some() {
                            return NewWindowResponse::Allow;
                        }
                        windows.send(Said::Window(url));
                        NewWindowResponse::Deny
                    })
                    .with_download_started_handler(move |_, path| {
                        starts.send(Said::Downloading(path.clone()));
                        true
                    })
                    .with_download_completed_handler(move |_, path, finished| {
                        downloads.send(Said::Downloaded(path, finished));
                    })
                    .with_ipc_handler(move |request| {
                        if let Some(key) = request.body().strip_prefix("lattice:") {
                            keys.send(Said::Key(key.to_owned()));
                        }
                    }),
                window,
                cx,
            )
        });
        match built {
            Ok(view) => {
                self.view = Some(cx.new(|_| view));
                self.loading = true;
            }
            Err(error) => self.problem = Some(error.to_string()),
        }
        cx.notify();
    }

    fn with_view(
        &mut self,
        cx: &mut Context<Self>,
        act: impl FnOnce(&mut WebView) -> Result<(), String>,
    ) {
        if let Some(view) = &self.view
            && let Err(error) = view.update(cx, |view, _| act(view))
        {
            self.hub.update(cx, |hub, cx| hub.fail(error, cx));
        }
    }

    fn set_zoom(&mut self, zoom: f64, cx: &mut Context<Self>) {
        self.zoom = zoom.clamp(0.3, 3.);
        let zoom = self.zoom;
        self.with_view(cx, |view| {
            view.set_zoom(zoom).map_err(|error| error.to_string())
        });
        cx.notify();
    }

    fn show_strip(&mut self, strip: Strip, cx: &mut Context<Self>) {
        self.strip = (self.strip != Some(strip)).then_some(strip);
        cx.notify();
    }
}

fn destination(text: &str) -> String {
    let text = text.trim();
    let host = host(text);
    let name = host.split(':').next().unwrap_or(host);
    if text.contains("://") || text.starts_with("about:") {
        text.to_owned()
    } else if is_local(text) {
        format!("http://{text}")
    } else if !text.contains(char::is_whitespace)
        && name.contains('.')
        && !name.starts_with('.')
        && !name.ends_with('.')
    {
        format!("https://{text}")
    } else {
        format!("https://www.google.com/search?q={}", encoded(text))
    }
}

impl Render for WebTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let loading = self.loading;
        v_flex()
            .size_full()
            .child(
                h_flex()
                    .h(px(38.))
                    .flex_shrink_0()
                    .px_2()
                    .gap_1()
                    .border_b_1()
                    .border_color(ink.outline)
                    .child(
                        tool("web-back", IconName::ArrowLeft, "Back").on_click(cx.listener(
                            |this, _, _, cx| {
                                this.with_view(cx, |view| {
                                    view.back().map_err(|error| error.to_string())
                                });
                            },
                        )),
                    )
                    .child(
                        tool("web-forward", IconName::ArrowRight, "Forward").on_click(cx.listener(
                            |this, _, _, cx| {
                                this.with_view(cx, |view| {
                                    view.forward().map_err(|error| error.to_string())
                                });
                            },
                        )),
                    )
                    .child(
                        tool(
                            "web-reload",
                            if loading {
                                IconName::X
                            } else {
                                IconName::RotateCw
                            },
                            if loading { "Stop" } else { "Reload" },
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.reload_or_stop(cx))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .px_1()
                            .capture_key_down(cx.listener(Self::step))
                            .child(
                                Input::new(&self.address).small().text_size(px(13.)).prefix(
                                    match self.icon(cx) {
                                        Some(picture) => {
                                            img(picture).size(px(12.)).into_any_element()
                                        }
                                        None => icon(
                                            if self.private {
                                                IconName::EyeOff
                                            } else if self.url.starts_with("https://") {
                                                IconName::Lock
                                            } else {
                                                IconName::Globe
                                            },
                                            12.,
                                        )
                                        .text_color(ink.muted)
                                        .into_any_element(),
                                    },
                                ),
                            ),
                    )
                    .when(self.private, |this| {
                        this.child(
                            h_flex()
                                .gap_1()
                                .px_1()
                                .text_size(px(12.))
                                .text_color(ink.muted)
                                .child(icon(IconName::EyeOff, 12.))
                                .child("Private"),
                        )
                    })
                    .when(self.zoom != 1., |this| {
                        this.child(
                            Button::new("web-zoom")
                                .xsmall()
                                .label(format!("{}%", (self.zoom * 100.).round()))
                                .tooltip("Back to 100%")
                                .on_click(cx.listener(|this, _, _, cx| this.set_zoom(1., cx))),
                        )
                    })
                    .child(
                        tool("web-out", IconName::ExternalLink, "Open in another browser")
                            .selected(self.strip == Some(Strip::OpenIn))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.show_strip(Strip::OpenIn, cx);
                            })),
                    )
                    .child(
                        tool("web-more", IconName::EllipsisVertical, "Page tools")
                            .selected(self.strip == Some(Strip::More))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.show_strip(Strip::More, cx);
                            })),
                    ),
            )
            .children(self.strip.map(|strip| match strip {
                Strip::OpenIn => self.open_in_strip(cx),
                Strip::More => self.tools_strip(cx),
            }))
            .map(|this| {
                if let Some(problem) = &self.problem {
                    this.child(empty(
                        IconName::Globe,
                        "The page could not open",
                        problem.clone(),
                        None,
                        cx,
                    ))
                } else if self.suggestions.is_some() {
                    this.child(self.suggestion_list(cx))
                } else if let Some(view) = &self.view {
                    this.child(div().flex_1().min_h_0().child(view.clone()))
                } else if self.url == START {
                    this.child(self.start_page(cx))
                } else {
                    this
                }
            })
            .children(self.download_bar(cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn the_address_bar_tells_addresses_from_searches() {
        for (typed, wanted) in [
            ("github.com/x", "https://github.com/x"),
            ("localhost:3000/a b", "http://localhost:3000/a b"),
            ("127.0.0.1:8080", "http://127.0.0.1:8080"),
            ("http://plain.test", "http://plain.test"),
            ("about:blank", "about:blank"),
            (
                "rust & gpui",
                "https://www.google.com/search?q=rust+%26+gpui",
            ),
            (
                "what is 1.5?",
                "https://www.google.com/search?q=what+is+1.5%3F",
            ),
            ("lattice", "https://www.google.com/search?q=lattice"),
        ] {
            assert_eq!(destination(typed), wanted);
        }
        assert_eq!(host("https://a.test/b?c"), "a.test");
    }
}
