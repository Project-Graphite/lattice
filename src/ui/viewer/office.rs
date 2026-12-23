use super::safety::Stamp;
use super::{Hub, Open, empty, tool};
use crate::mailbox::Mailbox;
use crate::office::{Kind, Office};
use crate::theme::ink;
use crate::ui::web::{self, page, with_engine};
use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme, Selectable, Theme};
use gpui_kit::*;
use gpui_webview::WebView;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use wry::http::Response;
use wry::{MemoryUsageLevel, NewWindowResponse, PageLoadEvent, WebViewExtWindows};

const HOME: &str = "http://office.localhost/";

struct Held {
    office: Arc<Office>,
    looks: String,
}

enum Said {
    Key(String),
    Link(String),
    Selected(String),
    Cell(String),
    Slide(usize),
    Ready,
}

#[derive(Clone, Copy, PartialEq)]
enum Changes {
    Marked,
    After,
    Before,
}

pub struct KeyPressed(pub String);

pub struct Page {
    hub: Entity<Hub>,
    path: PathBuf,
    held: Arc<Mutex<Held>>,
    kind: Kind,
    has_changes: bool,
    count: usize,
    stamp: Stamp,
    view: Option<Entity<WebView>>,
    problem: Option<String>,
    shown: bool,
    original: bool,
    changes: Changes,
    selected: String,
    cell: Option<(String, String, String)>,
    slide: usize,
    said: Mailbox<Said>,
    _listening: Task<()>,
    _theme: Subscription,
}

impl EventEmitter<KeyPressed> for Page {}

fn looks(original: bool, cx: &App) -> String {
    let ink = ink(cx);
    let mut css = String::new();
    for (name, color) in [
        ("back", ink.background),
        ("surface", ink.surface),
        ("text", ink.text),
        ("muted", ink.muted),
        ("line", ink.outline),
        ("strong", ink.outline_strong),
        ("over", ink.overlay),
    ] {
        let color = u32::from(Rgba::from(color));
        css += &format!("--{name}:#{color:08x};");
    }
    let dim = cx.theme().is_dark() && !original;
    css + if dim { "--dim:1" } else { "--dim:0" }
}

impl Page {
    pub fn new(
        hub: Entity<Hub>,
        path: PathBuf,
        office: Arc<Office>,
        stamp: Stamp,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let said = Mailbox::new();
        let inbox: Mailbox<Said> = said.clone();
        Self {
            _listening: cx.spawn_in(window, async move |this, cx| {
                loop {
                    let messages = inbox.receive().await;
                    let heard = this.update(cx, |this, cx| {
                        for message in messages {
                            this.hear(message, cx);
                        }
                    });
                    if heard.is_err() {
                        break;
                    }
                }
            }),
            _theme: cx.observe_global::<Theme>(Self::restyle),
            kind: office.kind,
            has_changes: office.changes,
            count: office.count,
            held: Arc::new(Mutex::new(Held {
                office,
                looks: looks(false, cx),
            })),
            hub,
            path,
            stamp,
            view: None,
            problem: None,
            shown: false,
            original: false,
            changes: Changes::Marked,
            selected: String::new(),
            cell: None,
            slide: 1,
            said,
        }
    }

    fn hear(&mut self, message: Said, cx: &mut Context<Self>) {
        match message {
            Said::Key(key) => {
                if self.shown {
                    cx.emit(KeyPressed(key));
                }
            }
            Said::Link(url) => {
                if url.starts_with("mailto:") {
                    cx.open_url(&url);
                } else {
                    self.hub.update(cx, |hub, cx| {
                        hub.open(
                            Open::Tab {
                                url,
                                private: false,
                            },
                            cx,
                        );
                    });
                }
            }
            Said::Selected(text) => self.selected = text,
            Said::Cell(cell) => self.cell = serde_json::from_str(&cell).ok(),
            Said::Slide(slide) => {
                self.slide = slide;
                cx.notify();
            }
            Said::Ready => self.show_changes(self.changes, cx),
        }
    }

    pub fn selection(&self) -> Option<String> {
        (!self.selected.trim().is_empty())
            .then(|| self.selected.clone())
            .or_else(|| self.cell.as_ref().map(|(_, _, inside)| inside.clone()))
    }

    pub fn told(&self) -> String {
        if !self.selected.trim().is_empty() {
            return format!(" I selected this text in it:\n\n{}", self.selected);
        }
        match (&self.cell, self.kind) {
            (Some((sheet, at, inside)), _) if !inside.is_empty() => {
                format!(
                    " I am looking at cell {at} on the sheet \"{sheet}\", which holds: {inside}"
                )
            }
            (Some((sheet, at, _)), _) => {
                format!(" I am looking at cell {at} on the sheet \"{sheet}\".")
            }
            (None, Kind::Slides) => format!(" I am looking at slide {}.", self.slide),
            _ => String::new(),
        }
    }

    pub fn seen(&mut self, found: Stamp, cx: &mut Context<Self>) {
        if found == self.stamp {
            return;
        }
        self.stamp = found;
        let path = self.path.clone();
        let reading = cx.background_spawn(async move { Office::open(&path) });
        cx.spawn(async move |this, cx| {
            if let Ok(office) = reading.await {
                this.update(cx, |this, cx| {
                    this.has_changes = office.changes;
                    this.count = office.count;
                    this.held
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .office = Arc::new(office);
                    this.run("location.reload()", cx);
                    cx.notify();
                })
                .ok();
            }
        })
        .detach();
    }

    pub fn show(&mut self, shown: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.shown = shown;
        if shown && self.view.is_none() && self.problem.is_none() {
            self.build(window, cx);
        }
        let Some(view) = &self.view else {
            return;
        };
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

    pub fn release(&self, cx: &App) {
        if let Some(view) = &self.view {
            let view = view.read(cx);
            if view.visible() {
                let _ = view.raw().focus_parent();
            }
        }
    }

    fn run(&self, script: &str, cx: &mut Context<Self>) {
        if let Some(view) = &self.view
            && let Err(error) = view.read(cx).raw().evaluate_script(script)
        {
            self.hub
                .update(cx, |hub, cx| hub.fail(error.to_string(), cx));
        }
    }

    fn restyle(&mut self, cx: &mut Context<Self>) {
        let looks = looks(self.original, cx);
        let dim = looks.ends_with('1');
        self.run(&format!("window.office?.looks({looks:?}, {dim})"), cx);
        self.held
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .looks = looks;
        cx.notify();
    }

    fn show_changes(&mut self, changes: Changes, cx: &mut Context<Self>) {
        self.changes = changes;
        self.run(
            match changes {
                Changes::Marked => "window.office?.changes()",
                Changes::After => "window.office?.changes('after')",
                Changes::Before => "window.office?.changes('before')",
            },
            cx,
        );
        cx.notify();
    }

    fn build(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (keys, links, windows, loads) = (
            self.said.clone(),
            self.said.clone(),
            self.said.clone(),
            self.said.clone(),
        );
        let held = self.held.clone();
        let answering = cx.background_executor().clone();
        let back = Rgba::from(ink(cx).background);
        let part = |part: f32| (part * 255.) as u8;
        let back = (part(back.r), part(back.g), part(back.b), 255);
        let link = move |mailbox: &Mailbox<Said>, url: String| {
            if ["http://", "https://", "mailto:"]
                .iter()
                .any(|start| url.starts_with(start))
            {
                mailbox.send(Said::Link(url));
            }
        };
        let (script, token) = web::keys(&serde_json::Value::Null);
        let built = with_engine(&self.hub, cx, |builder, cx| {
            WebView::build(
                builder
                    .with_url("office://localhost/")
                    .with_background_color(back)
                    .with_hotkeys_zoom(true)
                    .with_focused(false)
                    .with_initialization_script(script)
                    .with_asynchronous_custom_protocol(
                        "office".to_owned(),
                        move |_, request, responder| {
                            let held = held.clone();
                            answering
                                .spawn(async move {
                                    let (office, looks) = {
                                        let held =
                                            held.lock().unwrap_or_else(PoisonError::into_inner);
                                        (held.office.clone(), held.looks.clone())
                                    };
                                    let answer = office.answer(request.uri().path(), &looks);
                                    let found = answer.is_some();
                                    let (kind, body) = answer
                                        .map(|answer| (answer.kind, answer.body))
                                        .unwrap_or(("text/plain", Vec::new()));
                                    let mut response = Response::new(body);
                                    if !found {
                                        *response.status_mut() = wry::http::StatusCode::NOT_FOUND;
                                    }
                                    for (name, value) in [
                                        ("content-type", kind),
                                        ("cache-control", "no-store"),
                                        ("x-content-type-options", "nosniff"),
                                    ] {
                                        response.headers_mut().insert(
                                            name,
                                            wry::http::HeaderValue::from_static(value),
                                        );
                                    }
                                    responder.respond(response);
                                })
                                .detach();
                        },
                    )
                    .with_navigation_handler(move |url| {
                        let stays = url.starts_with(HOME);
                        if !stays {
                            link(&links, url);
                        }
                        stays
                    })
                    .with_new_window_req_handler(move |url, _| {
                        link(&windows, url);
                        NewWindowResponse::Deny
                    })
                    .with_download_started_handler(|_, _| false)
                    .with_on_page_load_handler(move |event, _| {
                        if matches!(event, PageLoadEvent::Finished) {
                            loads.send(Said::Ready);
                        }
                    })
                    .with_ipc_handler(move |request| {
                        let body = request.body();
                        if let Some(key) = body.strip_prefix(&token) {
                            keys.send(Said::Key(key.to_owned()));
                        } else if let Some(text) = body.strip_prefix("office:selected:") {
                            keys.send(Said::Selected(text.to_owned()));
                        } else if let Some(cell) = body.strip_prefix("office:cell:") {
                            keys.send(Said::Cell(cell.to_owned()));
                        } else if let Some(slide) = body
                            .strip_prefix("office:slide:")
                            .and_then(|slide| slide.parse().ok())
                        {
                            keys.send(Said::Slide(slide));
                        }
                    }),
                window,
                cx,
            )
        });
        match built {
            Ok(view) => self.view = Some(cx.new(|_| view)),
            Err(error) => self.problem = Some(error.to_string()),
        }
        cx.notify();
    }

    pub fn tools(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut tools = Vec::new();
        let muted = ink(cx).muted;
        if self.kind == Kind::Slides {
            tools.push(
                div()
                    .px_1()
                    .text_color(muted)
                    .child(format!("{} of {}", self.slide, self.count))
                    .into_any_element(),
            );
        }
        if self.has_changes {
            for (changes, symbol, name) in [
                (
                    Changes::Marked,
                    IconName::FileDiff,
                    "Show the tracked changes",
                ),
                (
                    Changes::After,
                    IconName::FileCheck,
                    "As if every change was accepted",
                ),
                (Changes::Before, IconName::FileClock, "Before the changes"),
            ] {
                tools.push(
                    tool(name, symbol, name)
                        .selected(self.changes == changes)
                        .on_click(cx.listener(move |this, _, _, cx| this.show_changes(changes, cx)))
                        .into_any_element(),
                );
            }
        }
        if self.kind != Kind::Slides && cx.theme().is_dark() {
            tools.push(
                tool("paper", IconName::Sun, "Show it on white paper")
                    .selected(self.original)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.original = !this.original;
                        this.restyle(cx);
                    }))
                    .into_any_element(),
            );
        }
        tools.push(
            tool("find-in-document", IconName::Search, "Find (Ctrl+F)")
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(view) = &this.view {
                        let _ = view.read(cx).raw().focus();
                    }
                    this.run("window.office?.find()", cx);
                }))
                .into_any_element(),
        );
        tools
    }
}

impl Render for Page {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let whole = div().size_full().flex().flex_col();
        match (&self.problem, &self.view) {
            (Some(problem), _) => whole.child(empty(
                IconName::File,
                "The document could not be shown",
                problem.clone(),
                None,
                cx,
            )),
            (None, Some(view)) => whole.child(page(view, cx)),
            _ => whole,
        }
    }
}
