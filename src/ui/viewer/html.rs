use super::{Hub, Open, empty};
use crate::browsers::is_web;
use crate::engine::{self, Seal};
use crate::mailbox::{Mailbox, locked};
use crate::menus::Listed;
use crate::pages::{Heard, Pages};
use crate::ui::links::open_from_page;
use crate::ui::parts::{HubExt, on_mail_in, spawn_then};
use crate::ui::web::finding::Finder;
use crate::ui::web::{self, PAPER, offers, sought, theme, with_engine};
use crate::ui::web_state::{Browsing, browsing};
use crate::ui::workspace::linking::{Destination, Linking};
use gpui_kit::assets::IconName;
use gpui_kit::component::Theme;
use gpui_kit::*;
use gpui_webview::WebView;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use wry::{PageLoadEvent, PermissionResponse};

const PAUSE: Duration = Duration::from_millis(400);
const PATIENCE: Duration = Duration::from_secs(3);
const BETWEEN_LINKS: Duration = Duration::from_secs(1);
const RETURN: &str = "(([x, y]) => {
  const go = () => {
    scrollTo({ left: x, top: y, behavior: 'instant' });
    if (Math.abs(scrollY - y) > 1 && document.readyState !== 'complete') requestAnimationFrame(go);
  };
  go();
})(PLACE)";

static OPENED: AtomicUsize = AtomicUsize::new(0);

enum Said {
    Key(String),
    Link(String),
    Picked(String, Linking),
    Place(String),
    Stuck,
    Loading,
    Loaded,
}

pub enum HtmlEvent {
    Key(String),
    Link(Open, Destination),
}

pub struct Html {
    hub: Entity<Hub>,
    browsing: Entity<Browsing>,
    pages: Arc<Pages>,
    text: Arc<Mutex<SharedString>>,
    view: Option<Entity<WebView>>,
    finder: Option<Entity<Finder>>,
    problem: Option<String>,
    shown: bool,
    typing: Option<Task<()>>,
    asking: Option<Task<()>>,
    place: Option<[f64; 2]>,
    linked: Option<Instant>,
    offers: Rc<RefCell<Vec<Listed<Linking>>>>,
    said: Mailbox<Said>,
    _listening: Task<()>,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<HtmlEvent> for Html {}

fn named(key: &str, shift: bool, alt: bool) -> Option<String> {
    let own = match (key, shift, alt) {
        ("f", false, false) => "find",
        ("s", false, false) => "save",
        ("v", true, false) => "preview",
        _ => return web::shortcut(key, shift, alt),
    };
    Some(own.to_owned())
}

impl Html {
    pub fn new(
        hub: Entity<Hub>,
        path: PathBuf,
        project: Option<PathBuf>,
        text: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let said = Mailbox::new();
        Self {
            _listening: on_mail_in(said.clone(), window, cx, |this, mail, window, cx| {
                for message in mail {
                    this.hear(message, window, cx);
                }
            }),
            _subscriptions: [
                cx.observe_global::<Theme>(Self::restyle),
                cx.on_release(Self::close),
            ],
            browsing: browsing(&hub, cx),
            hub,
            pages: Arc::new(Pages::new(path, project)),
            text: Arc::new(Mutex::new(text)),
            view: None,
            finder: None,
            problem: None,
            shown: false,
            typing: None,
            asking: None,
            place: None,
            linked: None,
            offers: Rc::new(RefCell::new(vec![Destination::Tab.listed()])),
            said,
        }
    }

    fn hear(&mut self, message: Said, window: &mut Window, cx: &mut Context<Self>) {
        match message {
            Said::Key(key) if self.shown => cx.emit(HtmlEvent::Key(key)),
            Said::Key(_) => {}
            Said::Link(url) => {
                let is_early = self.linked.is_some_and(|at| at.elapsed() < BETWEEN_LINKS);
                if let Some(link) = self.pages.link(&url).filter(|_| !is_early) {
                    self.linked = Some(Instant::now());
                    let looking = async move { open_from_page(&link) };
                    spawn_then(cx, looking, |this, open, cx| this.hub.open(open, cx)).detach();
                }
            }
            Said::Picked(url, linking) => {
                if let Some(link) = self.pages.link(&url) {
                    self.follow(link, linking, cx);
                }
            }
            Said::Place(place) => {
                if self.asking.take().is_some() {
                    self.place = serde_json::from_str(&place).ok();
                    self.act(wry::WebView::reload, cx);
                }
            }
            Said::Stuck => {
                self.asking = None;
                self.close(cx);
                self.show(self.shown, window, cx);
            }
            Said::Loading => {
                if let Some(place) = self.place.take() {
                    let script = RETURN.replace("PLACE", &format!("{place:?}"));
                    self.act(|page| page.evaluate_script(&script), cx);
                }
            }
            Said::Loaded => {
                if let Some(finder) = &self.finder {
                    finder.update(cx, Finder::look);
                }
            }
        }
    }

    fn close(&mut self, cx: &mut App) {
        self.finder = None;
        if let Some(view) = self.view.take()
            && let Err(error) = engine::forget(view.read(cx).raw())
        {
            eprintln!("The profile of a page stays: {error}");
        }
    }

    fn follow(&mut self, link: String, linking: Linking, cx: &mut Context<Self>) {
        match linking {
            Linking::To(to) => {
                let looking = async move { open_from_page(&link) };
                spawn_then(cx, looking, move |this, open, cx| match open {
                    Open::Web(url) if is_web(&url) => {
                        let private = false;
                        cx.emit(HtmlEvent::Link(Open::Tab { url, private }, to));
                    }
                    Open::Web(_) => this.hub.open(open, cx),
                    open => cx.emit(HtmlEvent::Link(open, to)),
                })
                .detach();
            }
            Linking::Privately => {
                let (url, private) = (link, true);
                let open = Open::Tab { url, private };
                cx.emit(HtmlEvent::Link(open, Destination::Tab));
            }
            Linking::In(links) => self
                .hub
                .update(cx, |hub, cx| hub.open_in(&links, &link, cx)),
        }
    }

    pub fn offer(&self, places: Vec<Listed<Linking>>, cx: &App) {
        let browsers = &self.browsing.read(cx).browsers;
        self.offers.replace(offers(places, Some(browsers)));
    }

    #[cfg(test)]
    pub fn address(&self) -> String {
        self.pages.address()
    }

    pub fn is_shown(&self) -> bool {
        self.shown
    }

    pub fn show(&mut self, shown: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.shown = shown;
        if shown && self.view.is_none() && self.problem.is_none() {
            self.build(window, cx);
        }
        if let Some(view) = &self.view
            && let Err(error) = web::set_shown(view, shown, cx)
        {
            self.problem = Some(error.to_string());
        }
        cx.notify();
    }

    pub fn release(&self, cx: &App) {
        if let Some(view) = &self.view {
            let _ = web::release(view, cx);
        }
    }

    pub fn moved(
        &mut self,
        path: PathBuf,
        project: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pages = Arc::new(Pages::new(path, project));
        self.close(cx);
        self.show(self.shown, window, cx);
    }

    pub fn write(&mut self, text: &SharedString, cx: &mut Context<Self>) {
        self.typing = None;
        if *locked(&self.text) == *text {
            return;
        }
        let text = text.clone();
        if !self.shown {
            return self.turn_to(text, cx);
        }
        self.typing = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PAUSE).await;
            this.update(cx, |this, cx| this.turn_to(text, cx)).ok();
        }));
    }

    fn turn_to(&mut self, text: SharedString, cx: &mut Context<Self>) {
        *locked(&self.text) = text;
        if self.view.is_none() {
            return;
        }
        let places = self.said.clone();
        self.act(
            |page| {
                page.evaluate_script_with_callback("[scrollX, scrollY]", move |place| {
                    places.send(Said::Place(place));
                })
            },
            cx,
        );
        let (stuck, patience) = (self.said.clone(), cx.background_executor().timer(PATIENCE));
        self.asking = Some(cx.background_spawn(async move {
            patience.await;
            stuck.send(Said::Stuck);
        }));
    }

    fn act(&self, act: impl FnOnce(&wry::WebView) -> wry::Result<()>, cx: &mut Context<Self>) {
        if let Some(view) = &self.view
            && let Err(error) = act(view.read(cx).raw())
        {
            self.hub.fail(error.to_string(), cx);
        }
    }

    fn restyle(&mut self, cx: &mut Context<Self>) {
        if let Some(view) = &self.view
            && let Err(error) = view.read(cx).set_theme(theme(cx))
        {
            self.hub.fail(error.to_string(), cx);
        }
    }

    pub fn find(
        &self,
        act: impl FnOnce(&mut Finder, &mut Window, &mut Context<Finder>),
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(finder) = &self.finder {
            finder.update(cx, |finder, cx| act(finder, window, cx));
        }
    }

    fn build(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.built(window, cx) {
            Ok(view) => {
                let view = cx.new(|_| view);
                let (hub, page) = (self.hub.clone(), view.clone());
                self.finder = Some(cx.new(|cx| Finder::new(hub, page, window, cx)));
                self.view = Some(view);
                self.restyle(cx);
            }
            Err(problem) => self.problem = Some(problem),
        }
    }

    fn built(&self, window: &mut Window, cx: &mut Context<Self>) -> Result<WebView, String> {
        if cfg!(test) {
            return Err("Tests open no pages".to_owned());
        }
        let [heard, picked, loads] = std::array::from_fn(|_| self.said.clone());
        let (pages, text) = (self.pages.clone(), self.text.clone());
        let answering = cx.background_executor().clone();
        let seal = Seal::new(self.pages.address(), move |told| {
            let said = match told {
                Heard::Focus => Said::Key("focus".to_owned()),
                Heard::Release => Said::Key("released".to_owned()),
                Heard::Link(url) => Said::Link(url),
                Heard::Press { key, shift, alt } => match named(&key, shift, alt) {
                    Some(name) => Said::Key(name),
                    None => return false,
                },
            };
            heard.send(said);
            true
        });
        let theme = theme(cx);
        let view = with_engine(&self.hub, cx, |builder, cx| {
            let name = format!("page-{}", OPENED.fetch_add(1, Ordering::Relaxed));
            let builder = seal.prepare(engine::prepared(builder, theme), name);
            WebView::build(
                builder
                    .with_incognito(true)
                    .with_background_color(PAPER)
                    .with_hotkeys_zoom(true)
                    .with_focused(false)
                    .with_initialization_script(include_str!("html.js"))
                    .with_asynchronous_custom_protocol(
                        "lattice-page".to_owned(),
                        move |_, request, responder| {
                            let (pages, text) = (pages.clone(), locked(&text).clone());
                            answering
                                .spawn(async move {
                                    responder.respond(pages.answer(request.uri(), &text));
                                })
                                .detach();
                        },
                    )
                    .with_permission_handler(|_| PermissionResponse::Deny)
                    .with_download_started_handler(|_, _| false)
                    .with_on_page_load_handler(move |event, _| {
                        loads.send(match event {
                            PageLoadEvent::Started => Said::Loading,
                            PageLoadEvent::Finished => Said::Loaded,
                        });
                    }),
                window,
                cx,
            )
        });
        let view = view.map_err(|error| match wry::webview_version() {
            Ok(_) => error.to_string(),
            Err(_) if cfg!(windows) => {
                "This PC has no WebView2, which draws the page. The source still works.".to_owned()
            }
            Err(_) => error.to_string(),
        })?;
        seal.shut(view.raw())?;
        engine::on_menu(
            view.raw(),
            |_| {},
            self.offers.clone(),
            sought,
            move |url, linking| picked.send(Said::Picked(url, linking)),
        )?;
        let address = self.pages.address();
        view.raw()
            .load_url(&address)
            .map_err(|error| error.to_string())?;
        Ok(view)
    }
}

impl Render for Html {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let whole = div().size_full().flex().flex_col();
        match (&self.problem, &self.finder) {
            (Some(problem), _) => whole.child(empty(
                IconName::Globe,
                "Page unavailable",
                problem.clone(),
                None,
                cx,
            )),
            (None, Some(finder)) => whole.child(finder.clone()),
            _ => whole,
        }
    }
}
