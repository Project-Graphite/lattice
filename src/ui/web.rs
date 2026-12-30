mod agent;
mod bars;
mod bookmark_bar;
mod extensions;
pub mod finding;
mod input;
mod loading;
mod pages;
mod tools;

use super::browser_links::targets;
use super::parts::{HubExt, on_mail_in};
use super::session::SessionTab;
use super::web_state::{Browser, Browsing, browsing};
use super::workspace::linking::{Destination, ELSEWHERE, Linking, PRIVATELY};
use super::{Hub, Open, agent_icon, empty, icon, tool};
use crate::agents::Agent;
use crate::browsers::{Saved, encoded, host, is_local, is_web};
use crate::engine;
use crate::frame::Frame;
use crate::mailbox::Mailbox;
use crate::menus::Listed;
use crate::terminal::Find;
use crate::theme::ink;
use agent::Guests;
pub use agent::{Guest, Told, address};
use finding::Finder;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use gpui_webview::WebView;
use serde_json::Value;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::hash::{BuildHasher, RandomState};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};
use tools::Beside;
use wry::{NewWindowResponse, PageLoadEvent, WebContext, WebViewBuilder};

const BETWEEN_WINDOWS: Duration = Duration::from_millis(400);
const KEYS: &str = include_str!("web_keys.js");
const SHORTCUTS: &str = include_str!("web_keys.json");
const MOVES: &str = "window.navigation?.addEventListener('currententrychange', () => window.ipc.postMessage('lattice:moved'))";
const ICON: &str = "(document.querySelector('link[rel~=\"icon\"]') || {}).href || new URL('/favicon.ico', location.href).href";
pub const START: &str = "about:blank";
const LONGEST_SEARCH: usize = 300;
const ENDINGS: [&str; 12] = [
    "ai", "com", "de", "dev", "edu", "eu", "fr", "gov", "io", "net", "org", "uk",
];
pub const PAPER: wry::RGBA = (255, 255, 255, 255);

pub fn keys(kept: &Value) -> (String, String) {
    let token = format!("{:016x}:", RandomState::new().hash_one(0));
    (
        KEYS.replace("SHORTCUTS", SHORTCUTS.trim())
            .replace("TOKEN", &token)
            .replace("PAGE_KEEPS", &kept.to_string()),
        token,
    )
}

pub fn shortcut(key: &str, shift: bool, alt: bool) -> Option<String> {
    static NAMES: LazyLock<HashMap<String, String>> =
        LazyLock::new(|| serde_json::from_str(SHORTCUTS).expect("the shortcuts are valid"));
    let alt = if alt { "alt+" } else { "" };
    let name = NAMES.get(&format!("{alt}{}{key}", if shift { "shift+" } else { "" }));
    name.or_else(|| {
        NAMES
            .get(&format!("{alt}{key}"))
            .filter(|_| !alt.is_empty())
    })
    .cloned()
}

#[derive(Default)]
struct Engine(HashMap<PathBuf, WebContext>);

impl Global for Engine {}

pub fn with_engine<T>(
    hub: &Entity<Hub>,
    cx: &mut App,
    build: impl FnOnce(WebViewBuilder, &mut App) -> T,
) -> T {
    let folder = hub.read(cx).paths.data.join("web");
    with_engine_in(folder, cx, |builder, cx| {
        build(engine::extensible(builder), cx)
    })
}

fn with_engine_in<T>(
    folder: PathBuf,
    cx: &mut App,
    build: impl FnOnce(WebViewBuilder, &mut App) -> T,
) -> T {
    if !cx.has_global::<Engine>() {
        engine::begin();
        cx.set_global(Engine::default());
    }
    cx.update_global::<Engine, _>(|engine, cx| {
        let context = engine.0.entry(folder.clone());
        let context = context.or_insert_with(|| WebContext::new(Some(folder)));
        build(WebViewBuilder::new_with_web_context(context), cx)
    })
}

pub struct Driven {
    pub folder: PathBuf,
    pub session: WeakEntity<SessionTab>,
    pub agent: Option<Agent>,
    pub target: Option<String>,
}

enum Said {
    Title(String),
    Loading(bool),
    Started(String),
    Finished(String),
    Window(String),
    Downloading(PathBuf),
    Downloaded(Option<PathBuf>, bool),
    Icon(String),
    Key(String),
    Moved,
    Tools,
    Inspect((i32, i32)),
    Linked(String, Linking),
    ToolsReady,
    CloseExtension,
    Extended(Vec<String>, Result<bool, String>),
}

pub enum WebEvent {
    Changed,
    Key(String),
    Window(String),
    Link(Open, Destination),
    Duplicate,
    Offer(Option<u64>, Point<Pixels>),
}

enum Download {
    Running(PathBuf),
    Done(PathBuf),
}

pub struct WebTab {
    hub: Entity<Hub>,
    browsing: Entity<Browsing>,
    view: Option<Entity<WebView>>,
    beside: Option<Beside>,
    tools_share: f32,
    extension_share: f32,
    address: Entity<InputState>,
    finder: Option<Entity<Finder>>,
    pub url: String,
    pub browsed: bool,
    loaded: bool,
    pub private: bool,
    pub driven: Option<Driven>,
    title: Option<String>,
    load: Option<loading::Load>,
    problem: Option<String>,
    zoom: f64,
    shown: bool,
    suggestions: Option<(Vec<Saved>, Option<usize>)>,
    download: Option<Download>,
    downloads: usize,
    last_window: Option<Instant>,
    guests: Guests,
    bar_width: Rc<Cell<Pixels>>,
    bar_shows: usize,
    dropped: Option<bookmark_bar::Dropped>,
    was_dropped: Option<Option<u64>>,
    landing: Option<(u64, bookmark_bar::Landing)>,
    offers: Rc<RefCell<Vec<Listed<Linking>>>>,
    said: Mailbox<Said>,
    _listening: Task<()>,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<WebEvent> for WebTab {}

pub fn set_shown(view: &Entity<WebView>, shown: bool, cx: &App) -> wry::Result<bool> {
    let view = view.read(cx);
    if view.visible() == shown {
        return Ok(false);
    }
    view.set_visible(shown)?;
    engine::rest(view.raw(), !shown)?;
    Ok(true)
}

pub fn release(view: &Entity<WebView>, cx: &App) -> wry::Result<()> {
    let view = view.read(cx);
    match view.visible() {
        true => view.raw().focus_parent(),
        false => Ok(()),
    }
}

pub fn offers(
    mut places: Vec<Listed<Linking>>,
    elsewhere: Option<&[Browser]>,
) -> Vec<Listed<Linking>> {
    if elsewhere.is_some() {
        let privately = Listed::Item(PRIVATELY.to_owned(), Linking::Privately);
        places.extend([Listed::Line, privately]);
    }
    let here = Listed::Under("Open in Lattice".to_owned(), places);
    let found = elsewhere.map(|browsers| {
        let found = targets(browsers).into_iter();
        let found = found.map(|target| Listed::Item(target.label, Linking::In(target.links)));
        Listed::Under(ELSEWHERE.to_owned(), found.collect())
    });
    [Destination::Tab.listed(), here]
        .into_iter()
        .chain(found)
        .collect()
}

pub fn theme(cx: &App) -> wry::Theme {
    if cx.theme().is_dark() {
        wry::Theme::Dark
    } else {
        wry::Theme::Light
    }
}

fn unpainted(cx: &App) -> wry::RGBA {
    if cx.theme().is_dark() {
        (12, 12, 14, 255)
    } else {
        PAPER
    }
}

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
        let browsing = browsing(&hub, cx);
        let said = Mailbox::new();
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
                cx.observe(&browsing, |this, _, cx| {
                    this.extend(cx);
                    cx.emit(WebEvent::Changed);
                    cx.notify();
                }),
            ],
            _listening: on_mail_in(said.clone(), window, cx, |this, mail, window, cx| {
                for message in mail {
                    this.hear(message, window, cx);
                }
            }),
            hub,
            browsing,
            view: None,
            beside: None,
            tools_share: tools::SHARE,
            extension_share: extensions::SHARE,
            address,
            finder: None,
            url,
            browsed: false,
            loaded: false,
            private,
            driven: None,
            title: None,
            load: None,
            problem: None,
            zoom: 1.,
            shown: false,
            suggestions: None,
            download: None,
            downloads: 0,
            last_window: None,
            guests: Guests::default(),
            bar_width: Rc::default(),
            bar_shows: 0,
            dropped: None,
            was_dropped: None,
            landing: None,
            offers: Rc::new(RefCell::new(vec![Destination::Tab.listed()])),
            said,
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

    pub fn offer(&self, places: Vec<Listed<Linking>>, cx: &App) {
        self.offers.replace(match self.driven {
            Some(_) => vec![Destination::Tab.listed()],
            None => {
                let browsers = &self.browsing.read(cx).browsers;
                offers(places, (!self.private).then_some(browsers))
            }
        });
    }

    pub fn open_find(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(finder) = &self.finder {
            finder.update(cx, |finder, cx| finder.open(window, cx));
        }
    }

    fn follow(&mut self, url: String, linking: Linking, cx: &mut Context<Self>) {
        self.browsed = true;
        let tab = |private| Open::Tab {
            url: url.clone(),
            private,
        };
        match linking {
            Linking::To(_) if self.driven.is_some() => cx.emit(WebEvent::Window(url)),
            Linking::To(to) => cx.emit(WebEvent::Link(tab(self.private), to)),
            Linking::Privately => cx.emit(WebEvent::Link(tab(true), Destination::Tab)),
            Linking::In(links) => self.hub.update(cx, |hub, cx| hub.open_in(&links, &url, cx)),
        }
    }

    pub fn is_downloading(&self) -> bool {
        self.downloads > 0
    }

    fn hear(&mut self, message: Said, window: &mut Window, cx: &mut Context<Self>) {
        match message {
            Said::Title(title) => self.title = Some(title),
            Said::Loading(true) => return self.begin_load(cx),
            Said::Loading(false) => return self.end_load(cx),
            Said::Started(url) => {
                self.browsed |= self.loaded && url != self.url;
                let background = unpainted(cx);
                self.with_view(cx, |view| view.raw().set_background_color(background));
                self.arrive(url, window, cx);
            }
            Said::Finished(url) => {
                self.loaded = true;
                if url != START {
                    self.with_view(cx, |view| view.raw().set_background_color(PAPER));
                }
                self.arrive(url, window, cx);
                if let Some(finder) = &self.finder {
                    finder.update(cx, Finder::look);
                }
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
                    if self.driven.is_some() {
                        cx.emit(WebEvent::Window(url));
                        return;
                    }
                    let private = self.private;
                    self.hub.open(Open::Tab { url, private }, cx);
                }
            }
            Said::Downloading(path) => {
                self.browsed = true;
                self.downloads += 1;
                self.download = Some(Download::Running(path));
            }
            Said::Downloaded(path, finished) => {
                self.downloads = self.downloads.saturating_sub(1);
                self.download = path.filter(|_| finished).map(Download::Done);
                if !finished {
                    self.hub.fail("Download incomplete. Try again", cx);
                }
            }
            Said::Icon(found) => {
                if let Ok(address) = serde_json::from_str::<String>(&found) {
                    let page = self.url.clone();
                    self.browsing
                        .update(cx, |browsing, cx| browsing.want_icon(&page, address, cx));
                }
            }
            Said::Tools => self.toggle_tools(window, cx),
            Said::Inspect(at) => self.inspect(at, window, cx),
            Said::Linked(url, linking) => self.follow(url, linking, cx),
            Said::ToolsReady => {
                if let Some(tools) = &mut self.beside {
                    tools.starting = None;
                }
            }
            Said::CloseExtension => self.close_extension(cx),
            Said::Extended(off, result) => self.extended(off, result, cx),
            Said::Key(_) if !self.shown => return,
            Said::Key(key) if key == "focus" && self.guests.acts => return,
            Said::Key(key) => {
                if !self.guests.acts {
                    self.take_over();
                }
                if key == "address" {
                    self.release(cx);
                    self.ask(window, cx);
                } else if key == "find" {
                    self.open_find(window, cx);
                }
                cx.emit(WebEvent::Key(key));
            }
            Said::Moved => {
                let here = self
                    .view
                    .as_ref()
                    .and_then(|view| view.read(cx).raw().url().ok());
                if let Some(url) = here.filter(|url| *url != self.url) {
                    self.browsed |= self.loaded;
                    self.arrive(url, window, cx);
                }
            }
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
        self.tell_extension(cx);
    }

    pub fn go(&mut self, url: String, window: &mut Window, cx: &mut Context<Self>) {
        let was_open = self.view.is_some();
        self.take_over();
        self.leave_for(url, window, cx);
        if was_open {
            self.with_view(cx, |view| view.focus());
        }
    }

    fn leave_for(&mut self, url: String, window: &mut Window, cx: &mut Context<Self>) {
        self.browsed = true;
        self.url = url.clone();
        self.title = None;
        self.address
            .update(cx, |state, cx| state.set_value(url.clone(), window, cx));
        self.stop_suggesting(cx);
        if self.view.is_none() {
            self.build(window, cx);
            self.cover(cx);
        } else {
            self.with_view(cx, |view| view.raw().load_url(&url));
        }
        cx.emit(WebEvent::Changed);
        cx.notify();
    }

    pub fn show(&mut self, shown: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.shown = shown;
        if !shown {
            self.dropped = None;
        }
        if shown && self.view.is_none() && self.problem.is_none() && self.url != START {
            self.build(window, cx);
        }
        self.cover(cx);
    }

    fn cover(&mut self, cx: &mut Context<Self>) {
        let shown = self.shown && self.suggestions.is_none();
        let beside = self.beside.as_ref().map(|beside| &beside.view);
        for view in self.view.iter().chain(beside) {
            match set_shown(view, shown, cx) {
                Ok(false) => continue,
                Ok(true) => {}
                Err(error) => self.problem = Some(error.to_string()),
            }
            if self.driven.is_some() && !shown {
                engine::wake(view.read(cx).raw(), true).ok();
            }
            cx.notify();
        }
    }

    pub fn release(&mut self, cx: &mut Context<Self>) {
        if let Some(view) = &self.view
            && let Err(error) = release(view, cx)
        {
            self.hub.fail(error.to_string(), cx);
        }
    }

    pub fn restyle(&mut self, cx: &mut Context<Self>) {
        let theme = theme(cx);
        self.with_view(cx, |view| view.set_theme(theme));
        if let Some(beside) = &self.beside
            && let Err(error) = beside.view.read(cx).set_theme(theme)
        {
            self.hub.fail(error.to_string(), cx);
        }
    }

    fn build(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if cfg!(test) {
            self.problem = Some("Tests open no pages".to_owned());
            return cx.notify();
        }
        let (theme, background) = (theme(cx), unpainted(cx));
        let [titles, loads, windows, starts, downloads, keys] =
            std::array::from_fn(|_| self.said.clone());
        let url = self.url.clone();
        let private = self.private;
        let strata = &self.hub.read(cx).settings.strata_url;
        let (keys_here, token) = self::keys(&strata.trim_end_matches('/').to_lowercase().into());
        let driven = self.driven.as_ref().map(|driven| driven.folder.clone());
        let is_driven = driven.is_some();
        let folder = driven.unwrap_or_else(|| self.hub.read(cx).paths.data.join("web"));
        let built = with_engine_in(folder, cx, |builder, cx| {
            let builder = match is_driven {
                true => engine::driven(builder),
                false => engine::extensible(builder),
            };
            WebView::build(
                engine::prepared(builder, theme)
                    .with_url(url)
                    .with_incognito(private && !is_driven)
                    .with_background_color(background)
                    .with_hotkeys_zoom(true)
                    .with_devtools(true)
                    .with_focused(false)
                    .with_initialization_script(keys_here)
                    .with_initialization_script(MOVES)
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
                        if request.body() == "lattice:moved" {
                            keys.send(Said::Moved);
                        } else if let Some(key) = request.body().strip_prefix(&token) {
                            keys.send(Said::Key(key.to_owned()));
                        }
                    }),
                window,
                cx,
            )
        });
        match built {
            Ok(view) => {
                let [keys, menus, links] = std::array::from_fn(|_| self.said.clone());
                engine::on_tools_key(view.raw(), "IJC", move || keys.send(Said::Tools))
                    .and_then(|()| {
                        engine::on_menu(
                            view.raw(),
                            move |at| menus.send(Said::Inspect(at)),
                            self.offers.clone(),
                            sought,
                            move |url, linking| links.send(Said::Linked(url, linking)),
                        )
                    })
                    .unwrap_or_else(|error| eprintln!("Inspect opens a window: {error}"));
                let loading = self.said.clone();
                match engine::on_load(view.raw(), move |on| loading.send(Said::Loading(on))) {
                    Ok(()) => self.begin_load(cx),
                    Err(error) => eprintln!("Loading does not show: {error}"),
                }
                let view = cx.new(|_| view);
                let hub = self.hub.clone();
                self.finder = Some(cx.new(|cx| Finder::new(hub, view.clone(), window, cx)));
                self.view = Some(view);
                self.extend(cx);
                if cfg!(unix) {
                    self.restyle(cx);
                }
            }
            Err(error) => self.problem = Some(error.to_string()),
        }
        cx.notify();
    }

    fn with_view<E: ToString>(
        &mut self,
        cx: &mut Context<Self>,
        act: impl FnOnce(&mut WebView) -> Result<(), E>,
    ) {
        if let Some(view) = &self.view
            && let Err(error) = view.update(cx, |view, _| act(view))
        {
            self.hub.fail(error.to_string(), cx);
        }
    }

    fn set_zoom(&mut self, zoom: f64, cx: &mut Context<Self>) {
        self.zoom = zoom.clamp(0.3, 3.);
        let zoom = self.zoom;
        self.with_view(cx, |view| view.set_zoom(zoom));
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
        searched(text)
    }
}

fn searched(words: &str) -> String {
    format!("https://www.google.com/search?q={}", encoded(words))
}

pub fn sought(text: &str) -> Option<(&'static str, String)> {
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let link = words.trim_start_matches(|one| "([{<\"'`".contains(one));
    let has_bracket = link.contains('(');
    let link =
        link.trim_end_matches(|one| ".,;:!?]}>\"'`".contains(one) || one == ')' && !has_bracket);
    if words.is_empty() {
        return None;
    }
    if is_address(link) {
        return Some(("Open in browser", destination(link)));
    }
    let words = words.chars().take(LONGEST_SEARCH).collect::<String>();
    Some(("Search the web", searched(&words)))
}

pub fn as_address(text: &str) -> Option<String> {
    is_address(text.trim()).then(|| destination(text))
}

fn is_address(text: &str) -> bool {
    if text.contains(char::is_whitespace) {
        return false;
    }
    if text.contains("://") {
        return is_web(text);
    }
    let name = host(text).split(':').next().unwrap_or_default();
    let is_part = |part: &str| {
        !part.is_empty() && part.chars().all(|one| one.is_alphanumeric() || one == '-')
    };
    let ending = name.rsplit_once('.').map(|(_, ending)| ending);
    is_local(text)
        || name.split('.').all(is_part)
            && ending.is_some_and(|ending| {
                let has_path = text.contains('/') && !ending.contains(char::is_numeric);
                has_path || name.starts_with("www.") || ENDINGS.contains(&ending)
            })
}

impl Render for WebTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        v_flex()
            .key_context("WebTab")
            .on_action(cx.listener(|this, _: &Find, window, cx| this.open_find(window, cx)))
            .size_full()
            .child(
                h_flex()
                    .relative()
                    .h(px(38.))
                    .flex_shrink_0()
                    .px_2()
                    .gap_1()
                    .border_b_1()
                    .border_color(ink.outline)
                    .capture_any_mouse_down(cx.listener(|this, _, _, _| this.take_over()))
                    .child(
                        tool("web-back", IconName::ArrowLeft, "Back").on_click(
                            cx.listener(|this, _, _, cx| this.with_view(cx, WebView::back)),
                        ),
                    )
                    .child(
                        tool("web-forward", IconName::ArrowRight, "Forward").on_click(
                            cx.listener(|this, _, _, cx| this.with_view(cx, WebView::forward)),
                        ),
                    )
                    .child(self.reload_button(cx))
                    .child(
                        div()
                            .flex_1()
                            .px_1()
                            .capture_key_down(cx.listener(Self::step))
                            .child(
                                Input::new(&self.address)
                                    .small()
                                    .text_size(px(13.))
                                    .when_some(self.star(cx), Input::suffix)
                                    .prefix(match self.icon(cx) {
                                        Some(picture) => {
                                            img(picture).size(px(12.)).into_any_element()
                                        }
                                        None => icon(
                                            if self.private && self.driven.is_none() {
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
                                    }),
                            ),
                    )
                    .children(self.guest_chip(cx))
                    .when(self.private, |this| {
                        this.child(
                            h_flex()
                                .gap_1()
                                .px_1()
                                .text_size(px(12.))
                                .text_color(ink.muted)
                                .child(match &self.driven {
                                    Some(driven) => {
                                        agent_icon(driven.agent, 12.).into_any_element()
                                    }
                                    None => icon(IconName::EyeOff, 12.).into_any_element(),
                                })
                                .child(match self.driven {
                                    Some(_) => "Playwright",
                                    None => "Private",
                                }),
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
                    .child(self.open_in_menu(cx))
                    .children(self.extensions_menu(cx))
                    .child(self.page_menu(cx))
                    .children(self.loading_line(cx)),
            )
            .children(self.bookmark_bar(window, cx))
            .map(|this| {
                if let Some(problem) = &self.problem {
                    this.child(empty(
                        IconName::Globe,
                        "Couldn't open page",
                        problem.clone(),
                        None,
                        cx,
                    ))
                } else if let Some((found, picked)) = &self.suggestions {
                    let rows = found.iter().enumerate();
                    this.child(v_flex().flex_1().p_2().gap_0p5().children(rows.map(
                        |(at, saved)| self.row("suggestion", at, saved, *picked == Some(at), cx),
                    )))
                } else if let Some(finder) = &self.finder {
                    let found = v_flex().flex_1().min_h_0().child(finder.clone());
                    this.child(self.with_beside(found, window, cx))
                } else if self.url == START {
                    this.child(self.start_page(cx))
                } else {
                    this
                }
            })
            .children(self.download_bar(cx))
    }
}

pub fn page(view: &Entity<WebView>, cx: &App) -> Div {
    let (placed, left) = (view.clone(), view.clone());
    div()
        .track_focus(&view.focus_handle(cx))
        .flex_1()
        .min_h_0()
        .child(
            canvas(
                move |bounds, window, cx| {
                    let view = placed.read(cx);
                    if !view.visible() {
                        return;
                    }
                    window.note_native_view_placement();
                    let clip = window.surface_clip();
                    let zoom = Frame::zoom_of(window);
                    if let Err(error) = view.set_geometry(
                        bounds.map(|length| length * zoom),
                        clip.map(|length| length * zoom),
                    ) {
                        eprintln!("Page not placed: {error}");
                    }
                    window.insert_hitbox(bounds.intersect(&clip), HitboxBehavior::BlockMouse);
                },
                move |bounds, (), window, _| {
                    window.on_mouse_event(move |event: &MouseDownEvent, _, _, cx| {
                        if !bounds.contains(&event.position) {
                            let _ = left.read(cx).raw().focus_parent();
                        }
                    });
                },
            )
            .size_full(),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{Settings, State};
    use crate::theme;
    use crate::ui::Paths;
    use crate::ui::web_state::Shared;
    use gpui_kit::TestAppContext;
    use gpui_kit::component::Root;
    use std::prelude::v1::test;

    #[gpui_kit::test]
    fn a_download_keeps_its_tab_and_a_hidden_page_presses_no_keys(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let folder = std::env::temp_dir().join(format!("lattice-web-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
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
        let mut tab = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let hub = cx.new(|cx| {
                Hub::new(
                    paths,
                    Settings {
                        strata_url: "none".to_owned(),
                        ..Settings::default()
                    },
                    State::default(),
                    false,
                    false,
                    cx,
                )
            });
            let view = cx.new(|cx| WebTab::new(hub, START.to_owned(), false, window, cx));
            tab = Some(view.clone());
            Root::new(view, window, cx)
        });
        let tab = tab.unwrap();
        let pressed = std::rc::Rc::new(std::cell::Cell::new(0));
        let count = pressed.clone();
        let _keys = cx.update(|_, cx| {
            cx.subscribe(&tab, move |_, event: &WebEvent, _| {
                if matches!(event, WebEvent::Key(_)) {
                    count.set(count.get() + 1);
                }
            })
        });
        tab.update_in(cx, |tab, window, cx| {
            tab.hear(Said::Key("close".to_owned()), window, cx);
            tab.hear(Said::Downloading(folder.join("a.zip")), window, cx);
            assert!(tab.browsed && tab.is_downloading());
            tab.hear(Said::Downloaded(None, true), window, cx);
            assert!(!tab.is_downloading());
        });
        cx.run_until_parked();
        assert_eq!(pressed.get(), 0);
        let links = Rc::new(RefCell::new(Vec::new()));
        let told = links.clone();
        let _links = cx.update(|_, cx| {
            cx.subscribe(&tab, move |_, event: &WebEvent, _| {
                if let WebEvent::Link(Open::Tab { url, private }, to) = event {
                    told.borrow_mut().push((url.clone(), *private, *to));
                }
            })
        });
        tab.update_in(cx, |tab, window, cx| {
            let labels = |tab: &WebTab| {
                let named = |offer: &Listed<Linking>| match offer {
                    Listed::Item(label, _) => label.clone(),
                    Listed::Under(label, within) => format!("{label} {}", within.len()),
                    Listed::Line => "-".to_owned(),
                };
                tab.offers.borrow().iter().map(named).collect::<Vec<_>>()
            };
            tab.browsing
                .update(cx, |browsing, _| browsing.browsers.clear());
            let browsers = targets(&[]).len();
            tab.offer(vec![Destination::Behind.listed()], cx);
            let wanted = [
                "Open in a new tab".to_owned(),
                "Open in Lattice 3".to_owned(),
                format!("Open in another browser {browsers}"),
            ];
            assert_eq!(labels(tab), wanted);
            for private in [false, true] {
                tab.private = private;
                for linking in [Linking::To(Destination::Behind), Linking::Privately] {
                    tab.hear(
                        Said::Linked("https://a.test".to_owned(), linking),
                        window,
                        cx,
                    );
                }
            }
            tab.offer(vec![Destination::Behind.listed()], cx);
            assert_eq!(labels(tab), ["Open in a new tab", "Open in Lattice 1"]);
        });
        cx.run_until_parked();
        let told = links
            .borrow()
            .iter()
            .map(|(_, private, to)| (*private, *to))
            .collect::<Vec<_>>();
        assert_eq!(
            told,
            [
                (false, Destination::Behind),
                (true, Destination::Tab),
                (true, Destination::Behind),
                (true, Destination::Tab),
            ]
        );
        drop(tab);
        cx.update(|window, cx| {
            window.remove_window();
            cx.remove_global::<Shared>();
        });
        cx.run_until_parked();
        let started = Instant::now();
        while std::fs::remove_dir_all(&folder).is_err() {
            assert!(started.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    #[test]
    fn every_page_gets_its_own_token_for_shortcuts() {
        let (script, token) = keys(&"https://strata.test".into());
        assert!(script.contains(&format!("post(\"{token}\" + key)")));
        assert!(script.contains("location.origin === \"https://strata.test\""));
        assert_ne!(token, keys(&Value::Null).1);
    }

    #[test]
    fn a_page_without_a_script_presses_the_same_shortcuts() {
        assert!(keys(&Value::Null).0.contains(SHORTCUTS.trim()));
        for (key, shift, alt, name) in [
            ("k", false, false, Some("palette")),
            ("1", false, false, Some("tab1")),
            ("1", true, false, None),
            ("p", true, false, Some("commands")),
            ("`", true, false, Some("newbottom")),
            ("k", true, false, None),
            ("n", false, true, Some("newspace")),
            ("n", true, true, Some("newwindow")),
            ("arrowleft", true, true, Some("focusleft")),
            ("k", false, true, None),
            ("c", false, false, None),
        ] {
            let found = shortcut(key, shift, alt);
            assert_eq!(found.as_deref(), name, "{key} {shift} {alt}");
        }
    }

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

    #[test]
    fn selected_text_opens_as_an_address_or_is_searched_for() {
        for (selected, wanted) in [
            (" https://a.test/gate\n", "https://a.test/gate"),
            ("(https://a.test/gate).", "https://a.test/gate"),
            ("`http://a.test`,", "http://a.test"),
            ("https://a.test/Gate_(farm)", "https://a.test/Gate_(farm)"),
            ("github.com", "https://github.com"),
            ("docs.rs/regex", "https://docs.rs/regex"),
            ("www.a.test", "https://www.a.test"),
            ("localhost:3000/gate", "http://localhost:3000/gate"),
        ] {
            let found = Some(("Open in browser", wanted.to_owned()));
            assert_eq!(sought(selected), found, "{selected}");
        }
        for (selected, words) in [
            ("oak\n  gate", "oak+gate"),
            ("main.rs", "main.rs"),
            ("src/main.rs", "src%2Fmain.rs"),
            ("window.focus()", "window.focus%28%29"),
            ("fern@a.com", "fern%40a.com"),
            ("see https://a.test", "see+https%3A%2F%2Fa.test"),
            ("javascript:alert", "javascript%3Aalert"),
            ("v1.2/notes", "v1.2%2Fnotes"),
        ] {
            let url = format!("https://www.google.com/search?q={words}");
            assert_eq!(sought(selected), Some(("Search the web", url)));
        }
        assert_eq!(sought(" \n"), None);
        let (_, url) = sought(&"plum ".repeat(5_000)).unwrap();
        assert!(url.len() < 400);
    }
}
