use super::{Hub, Open, empty, icon, tool};
use crate::mailbox::Mailbox;
use crate::theme::ink;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Disableable, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use gpui_webview::WebView;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use wry::{
    MemoryUsageLevel, NewWindowResponse, PageLoadEvent, WebContext, WebViewBuilder,
    WebViewBuilderExtWindows, WebViewExtWindows,
};

const BETWEEN_WINDOWS: Duration = Duration::from_millis(400);
const KEYS: &str = include_str!("web_keys.js");

struct Browser(WebContext);

impl Global for Browser {}

enum Said {
    Title(String),
    Started(String),
    Finished(String),
    Window(String),
    Downloaded(Option<PathBuf>, bool),
    Key(String),
}

pub enum WebEvent {
    Changed,
    Key(String),
}

pub struct WebTab {
    hub: Entity<Hub>,
    view: Option<Entity<WebView>>,
    address: Entity<InputState>,
    pub url: String,
    pub browsed: bool,
    loaded: bool,
    title: Option<String>,
    loading: bool,
    problem: Option<String>,
    zoom: f64,
    last_window: Option<Instant>,
    said: Mailbox<Said>,
    _listening: Task<()>,
    _subscription: Subscription,
}

impl EventEmitter<WebEvent> for WebTab {}

impl WebTab {
    pub fn new(hub: Entity<Hub>, url: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let address = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Search or type an address")
                .default_value(url.clone())
        });
        let said = Mailbox::new();
        let inbox: Mailbox<Said> = said.clone();
        Self {
            _subscription: cx.subscribe_in(&address, window, |this, _, event, window, cx| {
                match event {
                    InputEvent::PressEnter { .. } => {
                        let url = destination(&this.address.read(cx).value());
                        this.browsed = true;
                        this.go(url, window, cx);
                        cx.emit(WebEvent::Changed);
                    }
                    InputEvent::Focus => {
                        this.address
                            .update(cx, |state, cx| state.select_all(window, cx));
                    }
                    _ => {}
                }
            }),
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
            view: None,
            address,
            url,
            browsed: false,
            loaded: false,
            title: None,
            loading: false,
            problem: None,
            zoom: 1.,
            last_window: None,
            said,
        }
    }

    pub fn title(&self) -> String {
        self.title
            .clone()
            .filter(|title| !title.is_empty())
            .unwrap_or_else(|| host(&self.url).to_owned())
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
            }
            Said::Window(url) => {
                if self
                    .last_window
                    .is_none_or(|last| last.elapsed() > BETWEEN_WINDOWS)
                {
                    self.last_window = Some(Instant::now());
                    self.browsed = true;
                    self.hub.update(cx, |hub, cx| hub.open(Open::Web(url), cx));
                }
            }
            Said::Downloaded(path, true) => {
                let name = path
                    .as_deref()
                    .map_or("the file".to_owned(), crate::files::name);
                self.hub
                    .update(cx, |hub, cx| hub.say(format!("Downloaded {name}"), cx));
            }
            Said::Downloaded(_, false) => self
                .hub
                .update(cx, |hub, cx| hub.fail("The download did not finish", cx)),
            Said::Key(key) if key == "address" => self.ask(window, cx),
            Said::Key(key) => cx.emit(WebEvent::Key(key)),
        }
        cx.emit(WebEvent::Changed);
        cx.notify();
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
        self.url = url.clone();
        self.address
            .update(cx, |state, cx| state.set_value(url.clone(), window, cx));
        if self.view.is_none() {
            self.build(window, cx);
        } else {
            self.with_view(cx, |view| {
                view.load_url(&url);
                view.focus().map_err(|error| error.to_string())
            });
        }
        cx.notify();
    }

    pub fn show(&mut self, shown: bool, window: &mut Window, cx: &mut Context<Self>) {
        if shown && self.view.is_none() && self.problem.is_none() {
            self.build(window, cx);
        }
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
        if !cx.has_global::<Browser>() {
            let folder = self.hub.read(cx).paths.data.join("web");
            cx.set_global(Browser(WebContext::new(Some(folder))));
        }
        let dark = cx.theme().is_dark();
        let (titles, loads, windows, downloads, keys) = (
            self.said.clone(),
            self.said.clone(),
            self.said.clone(),
            self.said.clone(),
            self.said.clone(),
        );
        let url = self.url.clone();
        let built = cx.update_global::<Browser, _>(|browser, cx| {
            WebView::build(
                WebViewBuilder::new_with_web_context(&mut browser.0)
                    .with_url(url)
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
                    .with_initialization_script(KEYS)
                    .with_document_title_changed_handler(move |title| {
                        titles.send(Said::Title(title));
                    })
                    .with_on_page_load_handler(move |event, url| {
                        loads.send(match event {
                            PageLoadEvent::Started => Said::Started(url),
                            PageLoadEvent::Finished => Said::Finished(url),
                        });
                    })
                    .with_new_window_req_handler(move |url, _| {
                        windows.send(Said::Window(url));
                        NewWindowResponse::Deny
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
}

fn host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    rest.split(['/', '?', '#']).next().unwrap_or(rest)
}

fn destination(text: &str) -> String {
    let text = text.trim();
    let host = host(text);
    let name = host.split(':').next().unwrap_or(host);
    let local = name == "localhost" || name.parse::<std::net::Ipv4Addr>().is_ok();
    if text.contains("://") || text.starts_with("about:") {
        text.to_owned()
    } else if local {
        format!("http://{text}")
    } else if !text.contains(char::is_whitespace)
        && name.contains('.')
        && !name.starts_with('.')
        && !name.ends_with('.')
    {
        format!("https://{text}")
    } else {
        let query = text
            .bytes()
            .map(|byte| match byte {
                b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                    (byte as char).to_string()
                }
                b' ' => "+".to_owned(),
                _ => format!("%{byte:02X}"),
            })
            .collect::<String>();
        format!("https://www.google.com/search?q={query}")
    }
}

impl Render for WebTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let here = self.url.clone();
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
                            if self.loading {
                                IconName::Ellipsis
                            } else {
                                IconName::RotateCw
                            },
                            "Reload",
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.with_view(cx, |view| {
                                view.raw().reload().map_err(|error| error.to_string())
                            });
                        })),
                    )
                    .child(
                        div().flex_1().px_1().child(
                            Input::new(&self.address).small().text_size(px(13.)).prefix(
                                icon(
                                    if self.url.starts_with("https://") {
                                        IconName::Lock
                                    } else {
                                        IconName::Globe
                                    },
                                    12.,
                                )
                                .text_color(ink.muted),
                            ),
                        ),
                    )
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
                        tool("web-smaller", IconName::Minus, "Zoom out").on_click(
                            cx.listener(|this, _, _, cx| this.set_zoom(this.zoom - 0.1, cx)),
                        ),
                    )
                    .child(
                        tool("web-larger", IconName::Plus, "Zoom in").on_click(
                            cx.listener(|this, _, _, cx| this.set_zoom(this.zoom + 0.1, cx)),
                        ),
                    )
                    .child(
                        tool("web-out", IconName::ExternalLink, "Open in your browser")
                            .disabled(!here.starts_with("http"))
                            .on_click(move |_, _, cx| cx.open_url(&here)),
                    ),
            )
            .map(|this| match (&self.problem, &self.view) {
                (Some(problem), _) => this.child(empty(
                    IconName::Globe,
                    "The page could not open",
                    problem.clone(),
                    None,
                    cx,
                )),
                (None, Some(view)) => this.child(div().flex_1().min_h_0().child(view.clone())),
                (None, None) => this,
            })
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
