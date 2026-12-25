use super::picker::{self, Files, Found, Item, List, NO_FILE, mention};
use super::session::PROMPT;
use super::{Hub, icon, tool};
use crate::agents::Agent;
use crate::agents::options::{Choice, What};
use crate::direct::{Model, Offer, Offers};
use crate::files::forget_older;
use crate::theme::ink;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{
    IndentInline, InputEvent, MoveDown, MoveUp, OutdentInline, Textarea, TextareaState,
};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Disableable, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

const PICTURES: [&str; 5] = ["png", "jpg", "jpeg", "gif", "webp"];
const PICTURES_KEPT: Duration = Duration::from_secs(7 * 24 * 60 * 60);
const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];
const THUMBNAIL: f32 = 56.;
const MOST_COMMANDS: usize = 40;

pub enum ComposerEvent {
    Changed,
    Send { now: bool },
    Stop,
    Recall(isize),
    Model(String),
    Effort(String),
    Mode(String),
    NextMode,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Situation {
    pub agent: Option<Agent>,
    pub folder: Option<PathBuf>,
    pub label: &'static str,
    pub hint: Option<&'static str>,
    pub is_sending: bool,
    pub can_stop: bool,
    pub can_send_now: bool,
    pub takes_pictures: bool,
    pub has_settings: bool,
    pub has_modes: bool,
    pub model: Option<String>,
    pub model_name: Option<String>,
    pub effort: Option<String>,
    pub mode: Option<String>,
    pub size: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Listing {
    Files,
    Commands,
    Models,
    Efforts,
    Modes,
}

struct Attached {
    path: PathBuf,
    image: Option<Arc<Image>>,
}

pub struct Composer {
    hub: Entity<Hub>,
    input: Entity<TextareaState>,
    pictures: Vec<Attached>,
    list: Option<List<Listing>>,
    files: Entity<Files>,
    situation: Situation,
    offers: Offers,
    recalled: Option<usize>,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<ComposerEvent> for Composer {}

fn is_picture(path: &Path) -> bool {
    path.extension().is_some_and(|end| {
        let end = end.to_string_lossy().to_lowercase();
        PICTURES.contains(&end.as_str())
    })
}

pub fn kept_in(data: &Path) -> PathBuf {
    data.join("pictures")
}

pub fn forget_pictures(data: &Path) {
    forget_older(&kept_in(data), PICTURES_KEPT);
}

fn loaded(path: &Path) -> Option<Arc<Image>> {
    let format = match path.extension()?.to_string_lossy().to_lowercase().as_str() {
        "jpg" | "jpeg" => ImageFormat::Jpeg,
        "gif" => ImageFormat::Gif,
        "webp" => ImageFormat::Webp,
        _ => ImageFormat::Png,
    };
    Some(Arc::new(Image::from_bytes(format, fs::read(path).ok()?)))
}

fn keep(folder: &Path, image: &Image) -> std::io::Result<PathBuf> {
    fs::create_dir_all(folder)?;
    let end = match image.format {
        ImageFormat::Jpeg => "jpg",
        ImageFormat::Gif => "gif",
        ImageFormat::Webp => "webp",
        _ => "png",
    };
    let path = folder.join(format!("{:016x}.{end}", image.id()));
    fs::write(&path, image.bytes())?;
    Ok(path)
}

fn commands(offers: &Offers, query: &str) -> Vec<Item> {
    let query = query.to_lowercase();
    let known = offers.commands.iter().flatten();
    let mut found = known
        .filter_map(|command| {
            let name = command.key.to_lowercase();
            let starts = name.starts_with(&query);
            (starts || name.contains(&query)).then_some((!starts, command))
        })
        .collect::<Vec<_>>();
    found.sort_by_key(|(later, command)| {
        if query.is_empty() {
            (command.opens_terminal, 0)
        } else {
            (*later, command.key.len().min(query.len() + 12))
        }
    });
    found
        .into_iter()
        .take(MOST_COMMANDS)
        .map(|(_, command)| Item {
            glyph: if command.opens_terminal {
                IconName::SquareTerminal
            } else {
                IconName::Slash
            },
            text: format!("/{}", command.key),
            detail: command.about.lines().next().unwrap_or_default().to_owned(),
            unchecked: false,
            value: format!("/{} ", command.key),
        })
        .collect()
}

fn command(text: &str, cursor: usize) -> Option<&str> {
    text[..cursor]
        .strip_prefix('/')
        .filter(|name| !name.contains(char::is_whitespace))
}

fn is_whole(list: &List<Listing>, text: &str) -> bool {
    let text = text.trim().to_lowercase();
    list.of == Listing::Commands
        && list.items.get(list.at).is_some_and(|item| {
            let command = item.value.trim().to_lowercase();
            command == text || list.at == 0 && !command.starts_with(&text)
        })
}

fn spoken(effort: &str) -> String {
    match effort {
        "xhigh" => "Extra high".to_owned(),
        other => {
            let mut letters = other.chars();
            let first = letters.next().map(|first| first.to_uppercase().to_string());
            first.unwrap_or_default() + letters.as_str()
        }
    }
}

impl Composer {
    pub fn new(hub: Entity<Hub>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 12)
                .submit_on_enter(true)
                .placeholder("Write a message. Shift+Enter starts a new line")
        });
        let writing = cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
            InputEvent::PressEnter {
                shift: false,
                secondary,
            } => this.enter(*secondary, window, cx),
            InputEvent::Change => this.typed(cx),
            _ => {}
        });
        let files = cx.new(|_| Files::default());
        let finding = cx.subscribe(&files, |this, _, Found(items), cx| {
            if let Some(list) = this.list.as_mut().filter(|list| list.of == Listing::Files) {
                list.fill(items.clone(), NO_FILE, 0);
                cx.notify();
            }
        });
        Self {
            hub,
            input,
            pictures: Vec::new(),
            list: None,
            files,
            situation: Situation::default(),
            offers: Offers::default(),
            recalled: None,
            _subscriptions: [writing, finding],
        }
    }

    pub fn text(&self, cx: &App) -> String {
        self.input.read(cx).value().to_string()
    }

    pub fn is_empty(&self, cx: &App) -> bool {
        self.pictures.is_empty() && self.input.read(cx).value().trim().is_empty()
    }

    pub fn pictures(&self) -> Vec<PathBuf> {
        let paths = self.pictures.iter().map(|picture| picture.path.clone());
        paths.collect()
    }

    pub fn write(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| {
            input.set_value(text.to_owned(), window, cx);
            let end = input.value().len();
            input.set_selected_range(end..end, cx);
        });
        self.list = None;
        cx.notify();
    }

    pub fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pictures.clear();
        self.recalled = None;
        self.write("", window, cx);
    }

    pub fn give_back(
        &mut self,
        texts: Vec<String>,
        pictures: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let written = self.text(cx);
        let texts = texts
            .into_iter()
            .chain([written])
            .filter(|text| !text.trim().is_empty())
            .collect::<Vec<_>>();
        self.write(&texts.join("\n\n"), window, cx);
        self.attach(&pictures, cx);
    }

    pub fn recall(
        &mut self,
        said: &[String],
        by: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let back = self.recalled.map_or(0, |back| back as isize) - by;
        if back > said.len() as isize {
            return;
        }
        let back = back.max(0) as usize;
        let text = back
            .checked_sub(1)
            .map_or("", |back| &said[said.len() - 1 - back]);
        self.write(text, window, cx);
        self.recalled = (back > 0).then_some(back);
    }

    pub fn meet(&mut self, situation: Situation, cx: &mut Context<Self>) {
        if self.situation != situation {
            self.situation = situation;
            cx.notify();
        }
    }

    pub fn know(&mut self, offers: Offers, cx: &mut Context<Self>) {
        self.offers = offers;
        cx.notify();
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.input.update(cx, |input, cx| input.focus(window, cx));
    }

    pub fn is_focused(&self, window: &Window, cx: &App) -> bool {
        self.input.read(cx).focus_handle(cx).is_focused(window)
    }

    fn typed(&mut self, cx: &mut Context<Self>) {
        let input = self.input.read(cx);
        let (text, cursor) = (input.value(), input.cursor());
        self.recalled = self.recalled.filter(|_| !text.is_empty());
        if let Some(range) = mention(&text, cursor) {
            self.find(text[range.start + 1..range.end].to_owned(), cx);
        } else if let Some(name) = command(&text, cursor)
            && self.offers.commands.is_some()
        {
            let mut list = List::new(Listing::Commands, String::new());
            let found = commands(&self.offers, name);
            list.fill(found, "No command has that name", 0);
            self.list = Some(list);
        } else {
            self.list = None;
        }
        cx.emit(ComposerEvent::Changed);
        cx.notify();
    }

    fn find(&mut self, query: String, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        let Some(folder) = self.situation.folder.clone().filter(|_| hub.on("files")) else {
            return;
        };
        if self
            .list
            .as_ref()
            .is_none_or(|list| list.of != Listing::Files)
        {
            self.list = Some(List::new(Listing::Files, "Reading the files".to_owned()));
        }
        let recent = hub.state.recent_files.clone();
        self.files.update(cx, |files, cx| {
            files.find(query, || vec![folder], recent, cx)
        });
    }

    fn offer(&mut self, of: Listing, cx: &mut Context<Self>) {
        cx.notify();
        if self.list.take().is_some_and(|list| list.of == of) {
            return;
        }
        let Some(agent) = self.situation.agent else {
            return;
        };
        self.list = Some(List::new(of, format!("Asking {}", agent.name())));
        let offers = &self.offers;
        match of {
            Listing::Models if let Some(models) = offers.models.clone() => {
                return self.show_models(agent, &models);
            }
            Listing::Modes if let Some(modes) = offers.modes.clone() => {
                return self.show_modes(modes);
            }
            Listing::Efforts => return self.show_efforts(),
            _ => {}
        }
        let what = if of == Listing::Models {
            What::Model
        } else {
            What::Permissions
        };
        let home = self.hub.read(cx).paths.home.clone();
        let folder = self.situation.folder.clone();
        let folder = folder.unwrap_or_else(|| home.clone());
        let asking = match picker::offered(agent, what, folder, home, cx) {
            Ok(known) => return self.show(agent, of, known),
            Err(asking) => asking,
        };
        let finding = cx.spawn(async move |this, cx| {
            let offered = asking.await;
            this.update(cx, |this, cx| {
                match (offered, &mut this.list) {
                    (Ok(choices), _) => this.show(agent, of, choices),
                    (Err(problem), Some(list)) => list.fill(Vec::new(), &problem, 0),
                    _ => {}
                }
                cx.notify();
            })
            .ok();
        });
        if let Some(list) = &mut self.list {
            list.finding = Some(finding);
        }
    }

    fn show(&mut self, agent: Agent, of: Listing, choices: Vec<Choice>) {
        if of == Listing::Models {
            let models = choices.into_iter().map(|choice| Model {
                key: choice.key,
                name: choice.name,
                about: choice.about,
                efforts: Vec::new(),
            });
            self.show_models(agent, &models.collect::<Vec<_>>());
        } else {
            let running = self.situation.mode.as_deref() == Some("skip");
            let modes = choices
                .into_iter()
                .filter(|choice| choice.key != "dontAsk" && (!choice.unchecked || running))
                .map(|choice| Offer {
                    key: choice.key,
                    name: choice.name,
                    about: choice.about,
                    opens_terminal: false,
                });
            self.show_modes(modes.collect());
        }
    }

    fn list_of(&mut self, items: Vec<Item>, picked: Option<&str>, none: &str) {
        let at = items
            .iter()
            .position(|item| Some(item.value.as_str()) == picked);
        if let Some(list) = &mut self.list {
            list.fill(items, none, at.unwrap_or(0));
        }
    }

    fn show_models(&mut self, agent: Agent, models: &[Model]) {
        let items = models.iter().map(|model| Item {
            glyph: agent.icon(),
            text: model.name.clone(),
            detail: model.about.clone(),
            unchecked: false,
            value: model.key.clone(),
        });
        let running = self.situation.model.clone().unwrap_or_default();
        let picked = models
            .iter()
            .find(|model| [&model.key, &model.name].contains(&&running))
            .or_else(|| {
                let family = |model: &&Model| running.split('-').any(|part| part == model.key);
                models.iter().find(family)
            })
            .map(|model| model.key.clone());
        self.list_of(items.collect(), picked.as_deref(), "No model was offered");
    }

    fn show_modes(&mut self, modes: Vec<Offer>) {
        let items = modes.into_iter().map(|mode| Item {
            glyph: if mode.key == "skip" {
                IconName::ShieldAlert
            } else {
                IconName::Shield
            },
            unchecked: mode.key == "skip",
            text: mode.name,
            detail: mode.about,
            value: mode.key,
        });
        let picked = self.situation.mode.clone();
        self.list_of(items.collect(), picked.as_deref(), "No mode was offered");
    }

    fn efforts(&self) -> Vec<String> {
        let offers = &self.offers;
        let models = offers.models.iter().flatten();
        let model = self.situation.model.as_ref();
        match models
            .filter(|known| Some(&known.key) == model || Some(&known.name) == model)
            .find(|known| !known.efforts.is_empty())
        {
            Some(known) => known.efforts.clone(),
            None if self.situation.agent == Some(Agent::Claude) => {
                EFFORTS.map(str::to_owned).to_vec()
            }
            None => Vec::new(),
        }
    }

    fn show_efforts(&mut self) {
        let items = self.efforts().into_iter().map(|effort| Item {
            glyph: IconName::Gauge,
            text: spoken(&effort),
            detail: String::new(),
            unchecked: false,
            value: effort,
        });
        let picked = self.situation.effort.clone();
        self.list_of(
            items.collect(),
            picked.as_deref(),
            "This model has one effort",
        );
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) -> bool {
        if self.list.as_mut().is_some_and(|list| list.step(by)) {
            cx.notify();
            return true;
        }
        let recalls = self.recalled.is_some() || by < 0 && self.is_empty(cx);
        if recalls {
            cx.emit(ComposerEvent::Recall(by));
        }
        recalls
    }

    fn choose(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let list = self.list.take();
        let Some(mut list) = list.filter(|list| list.at < list.items.len()) else {
            return;
        };
        let value = list.items.swap_remove(list.at).value;
        match list.of {
            Listing::Files => self.input.update(cx, |input, cx| {
                if let Some(range) = mention(&input.value(), input.cursor()) {
                    input.set_selected_range(range, cx);
                    input.replace(value, window, cx);
                }
            }),
            Listing::Commands => self.input.update(cx, |input, cx| {
                input.set_selected_range(0..input.cursor(), cx);
                input.replace(value, window, cx);
            }),
            Listing::Models => cx.emit(ComposerEvent::Model(value)),
            Listing::Efforts => cx.emit(ComposerEvent::Effort(value)),
            Listing::Modes => cx.emit(ComposerEvent::Mode(value)),
        }
        cx.notify();
    }

    fn enter(&mut self, now: bool, window: &mut Window, cx: &mut Context<Self>) {
        match &self.list {
            Some(list) if is_whole(list, &self.input.read(cx).value()) => {
                self.list = None;
                self.send(now, cx);
            }
            Some(list) if !list.items.is_empty() => self.choose(window, cx),
            Some(list) if !matches!(list.of, Listing::Files | Listing::Commands) => {}
            _ => self.send(now, cx),
        }
    }

    fn send(&mut self, now: bool, cx: &mut Context<Self>) {
        if !self.is_empty(cx) && !self.situation.is_sending {
            cx.emit(ComposerEvent::Send {
                now: now && self.situation.can_send_now,
            });
        }
    }

    pub fn attach(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        for path in paths.iter().filter(|path| is_picture(path)) {
            if self.pictures.iter().any(|known| known.path == *path) {
                continue;
            }
            self.pictures.push(Attached {
                path: path.clone(),
                image: None,
            });
            let read = path.clone();
            let loading = cx.background_spawn(async move { loaded(&read) });
            let path = path.clone();
            cx.spawn(async move |this, cx| {
                let image = loading.await;
                this.update(cx, |this, cx| this.show_picture(&path, image, cx))
                    .ok();
            })
            .detach();
        }
        cx.emit(ComposerEvent::Changed);
        cx.notify();
    }

    fn show_picture(&mut self, path: &Path, image: Option<Arc<Image>>, cx: &mut Context<Self>) {
        let Some(at) = self.pictures.iter().position(|known| known.path == path) else {
            return;
        };
        if image.is_some() {
            self.pictures[at].image = image;
        } else {
            self.pictures.remove(at);
            cx.emit(ComposerEvent::Changed);
            self.hub.update(cx, |hub, cx| {
                hub.fail(format!("{} could not be read", path.display()), cx);
            });
        }
        cx.notify();
    }

    pub fn drop_files(&mut self, paths: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        let (pictures, others) = paths
            .iter()
            .cloned()
            .partition::<Vec<_>, _>(|path| self.situation.takes_pictures && is_picture(path));
        self.attach(&pictures, cx);
        let named = others.iter().map(|path| {
            let folder = self.situation.folder.as_deref();
            let path = folder
                .and_then(|folder| path.strip_prefix(folder).ok())
                .unwrap_or(path);
            picker::named(&path.to_string_lossy().replace('\\', "/"))
        });
        let named = named.collect::<String>();
        if !named.is_empty() {
            self.input
                .update(cx, |input, cx| input.insert(named, window, cx));
        }
    }

    fn paste(&mut self, item: &ClipboardItem, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let entries = item.entries();
        for entry in entries {
            match entry {
                ClipboardEntry::ExternalPaths(paths) => {
                    self.drop_files(paths.paths(), window, cx);
                    return true;
                }
                ClipboardEntry::Image(image)
                    if self.situation.takes_pictures
                        && item.text().is_none_or(|text| text.is_empty()) =>
                {
                    let folder = kept_in(&self.hub.read(cx).paths.data);
                    match keep(&folder, image) {
                        Ok(path) => self.attach(&[path], cx),
                        Err(error) => self.hub.update(cx, |hub, cx| {
                            hub.fail(format!("The picture could not be kept: {error}"), cx);
                        }),
                    }
                    return true;
                }
                _ => {}
            }
        }
        false
    }

    fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = chosen.await {
                this.update_in(cx, |this, window, cx| {
                    this.drop_files(&paths, window, cx);
                    this.focus(window, cx);
                })
                .ok();
            }
        })
        .detach();
    }

    fn mode_name(&self) -> Option<String> {
        let mode = self.situation.mode.as_deref()?;
        let offered = self.offers.modes.iter().flatten();
        let offered = offered.filter(|known| known.key == mode);
        let named = offered.map(|known| known.name.clone()).next();
        named.or_else(|| {
            let agent = self.situation.agent?;
            crate::agents::options::mode_name(agent, mode).map(str::to_owned)
        })
    }

    fn settings(&self, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let open = self.list.as_ref().map(|list| list.of);
        let pill = |id: &'static str,
                    of: Listing,
                    glyph: Option<IconName>,
                    value: String,
                    danger: bool,
                    tip: &'static str| {
            h_flex()
                .id(id)
                .h(px(32.))
                .min_w_0()
                .px_2()
                .gap_1p5()
                .rounded(px(7.))
                .cursor_pointer()
                .text_size(px(13.))
                .text_color(if danger { ink.danger } else { ink.muted })
                .when(open == Some(of), |this| this.bg(ink.overlay))
                .hover(|style| style.bg(ink.raised).text_color(ink.text))
                .children(glyph.map(|glyph| icon(glyph, 14.)))
                .child(div().min_w_0().truncate().child(value))
                .child(icon(IconName::ChevronDown, 12.))
                .tooltip(move |window, cx| Tooltip::new(tip).build(window, cx))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.offer(of, cx);
                    this.focus(window, cx);
                }))
        };
        let skips = self.situation.mode.as_deref() == Some("skip");
        let effort = self.situation.effort.as_deref();
        let effort = effort.filter(|effort| !effort.is_empty());
        let has_efforts = effort.is_some() || !self.efforts().is_empty();
        h_flex()
            .min_w_0()
            .gap_0p5()
            .when(self.situation.has_modes, |this| {
                this.child(pill(
                    "mode",
                    Listing::Modes,
                    Some(if skips {
                        IconName::ShieldAlert
                    } else {
                        IconName::Shield
                    }),
                    self.mode_name().unwrap_or_else(|| "Permissions".to_owned()),
                    skips,
                    "What it may do without asking. Alt+P, or Shift+Tab for the next one",
                ))
            })
            .child(pill(
                "model",
                Listing::Models,
                None,
                self.situation
                    .model_name
                    .clone()
                    .unwrap_or_else(|| "Model".to_owned()),
                false,
                "Its model. Alt+M",
            ))
            .when(has_efforts, |this| {
                this.child(pill(
                    "effort",
                    Listing::Efforts,
                    None,
                    effort.map_or_else(|| "Effort".to_owned(), spoken),
                    false,
                    "How long it thinks. Alt+E",
                ))
            })
    }

    fn attached(&self, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        h_flex()
            .flex_wrap()
            .gap_2()
            .px_3()
            .pt_3()
            .children(self.pictures.iter().enumerate().map(|(at, picture)| {
                let path = picture.path.clone();
                div()
                    .relative()
                    .child(
                        div()
                            .size(px(THUMBNAIL))
                            .rounded(px(8.))
                            .bg(ink.raised)
                            .children(picture.image.clone().map(|image| {
                                img(image)
                                    .size_full()
                                    .object_fit(ObjectFit::Cover)
                                    .rounded(px(8.))
                            })),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(px(-6.))
                            .right(px(-6.))
                            .rounded_full()
                            .bg(ink.overlay)
                            .child(
                                tool(("detach", at), IconName::Close, "Leave this picture out")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.pictures.retain(|picture| picture.path != path);
                                        cx.emit(ComposerEvent::Changed);
                                        cx.notify();
                                    })),
                            ),
                    )
            }))
    }

    fn buttons(&self, cx: &mut Context<Self>) -> Div {
        let is_empty = self.is_empty(cx);
        let stop = || {
            Button::new("interrupt")
                .icon(icon(IconName::CircleStop, 16.))
                .tooltip("Stop this turn. Esc")
                .on_click(cx.listener(|_, _, _, cx| cx.emit(ComposerEvent::Stop)))
        };
        h_flex()
            .flex_shrink_0()
            .gap_2()
            .when(self.situation.can_stop && is_empty, |this| {
                this.child(stop().primary().label("Stop"))
            })
            .when(self.situation.can_stop && !is_empty, |this| {
                this.child(stop().ghost())
            })
            .when(!self.situation.can_stop || !is_empty, |this| {
                this.child(
                    Button::new("send")
                        .primary()
                        .icon(icon(IconName::ArrowUp, 14.))
                        .label(self.situation.label)
                        .loading(self.situation.is_sending)
                        .disabled(is_empty)
                        .on_click(cx.listener(|this, event: &ClickEvent, _, cx| {
                            this.send(event.modifiers().control, cx);
                        })),
                )
            })
    }
}

impl Render for Composer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let focused = self.is_focused(window, cx);
        let is_empty = self.is_empty(cx);
        let composer = cx.weak_entity();
        let pasted = cx.weak_entity();
        v_flex()
            .key_context(PROMPT)
            .w_full()
            .gap_1p5()
            .capture_action(cx.listener(|this, _: &IndentInline, window, cx| {
                if this
                    .list
                    .as_ref()
                    .is_some_and(|list| !list.items.is_empty())
                {
                    this.choose(window, cx);
                }
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|this, _: &OutdentInline, _, cx| {
                if this.situation.has_settings && this.situation.has_modes {
                    cx.emit(ComposerEvent::NextMode);
                }
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                if this.step(-1, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                if this.step(1, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                let alt = event.keystroke.modifiers == Modifiers::alt();
                let has_settings = alt && this.situation.has_settings;
                match event.keystroke.key.as_str() {
                    "escape" if this.list.take().is_some() => cx.notify(),
                    "escape" if this.situation.can_stop => cx.emit(ComposerEvent::Stop),
                    "m" if has_settings => this.offer(Listing::Models, cx),
                    "p" if has_settings && this.situation.has_modes => {
                        this.offer(Listing::Modes, cx);
                    }
                    "e" if has_settings => this.offer(Listing::Efforts, cx),
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .children(self.list.as_ref().map(|list| {
                div()
                    .p_1()
                    .rounded(px(10.))
                    .border_1()
                    .border_color(ink.outline_strong)
                    .bg(ink.surface)
                    .child(list.show(
                        move |at, window, cx| {
                            composer
                                .update(cx, |this, cx| {
                                    if let Some(list) = &mut this.list {
                                        list.at = at;
                                    }
                                    this.choose(window, cx);
                                })
                                .ok();
                        },
                        cx,
                    ))
            }))
            .child(
                v_flex()
                    .rounded(px(12.))
                    .border_1()
                    .border_color(if focused {
                        ink.mark
                    } else {
                        ink.outline_strong
                    })
                    .when(focused, |this| {
                        this.shadow(vec![BoxShadow {
                            color: ink.mark.opacity(0.45),
                            offset: Point::default(),
                            blur_radius: px(0.),
                            spread_radius: px(1.),
                            inset: false,
                        }])
                    })
                    .bg(ink.background)
                    .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(ink.overlay))
                    .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                        this.drop_files(paths.paths(), window, cx);
                        this.focus(window, cx);
                    }))
                    .when(!self.pictures.is_empty(), |this| {
                        this.child(self.attached(cx))
                    })
                    .child(
                        div().px_1().pt_1().child(
                            Textarea::new(&self.input)
                                .appearance(false)
                                .bordered(false)
                                .text_size(px(self.situation.size))
                                .disabled(self.situation.is_sending)
                                .on_paste(move |item, window, cx| {
                                    pasted
                                        .update(cx, |this, cx| this.paste(item, window, cx))
                                        .unwrap_or(false)
                                }),
                        ),
                    )
                    .child(
                        h_flex()
                            .flex_wrap()
                            .px_2()
                            .pb_2()
                            .gap_1()
                            .when(self.situation.takes_pictures, |this| {
                                this.child(
                                    tool("attach", IconName::Paperclip, "Add pictures or files")
                                        .small()
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.browse(window, cx);
                                        })),
                                )
                            })
                            .when(self.situation.has_settings, |this| {
                                this.child(self.settings(cx))
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_right()
                                    .px_1()
                                    .text_size(px(13.))
                                    .text_color(ink.muted)
                                    .children(self.situation.hint.filter(|_| !is_empty)),
                            )
                            .child(self.buttons(cx).ml_auto()),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn a_slash_at_the_start_looks_for_a_command() {
        let offers = Offers {
            commands: Some(
                ["review", "compact", "code-review"]
                    .map(|key| Offer {
                        key: key.to_owned(),
                        name: key.to_owned(),
                        about: "First line\nsecond".to_owned(),
                        opens_terminal: false,
                    })
                    .to_vec(),
            ),
            ..Offers::default()
        };
        let found = |query: &str| {
            let found = commands(&offers, query).into_iter();
            found.map(|item| item.value).collect::<Vec<_>>()
        };
        assert_eq!(found("rev"), ["/review ", "/code-review "]);
        assert_eq!(found("").len(), 3);
        assert!(found("nothing").is_empty());
        assert_eq!(commands(&offers, "com")[0].detail, "First line");
        let sent_as_typed = |text: &str, at: usize| {
            let mut list = List::new(Listing::Commands, String::new());
            list.fill(commands(&offers, &text[1..]), "", at);
            is_whole(&list, text)
        };
        assert!(sent_as_typed("/review", 0) && !sent_as_typed("/rev", 0));
        assert!(sent_as_typed("/view", 0) && !sent_as_typed("/view", 1));
        assert_eq!(command("/co", 3), Some("co"));
        assert_eq!(command("/compact now", 12), None);
        assert_eq!(command("see /co", 7), None);
        assert_eq!(spoken("xhigh"), "Extra high");
        assert_eq!(spoken("low"), "Low");
    }

    #[test]
    fn only_pictures_are_attached_as_pictures() {
        assert!(is_picture(Path::new("a/Shot.PNG")));
        assert!(!is_picture(Path::new("a/shot.svg")));
        assert!(!is_picture(Path::new("notes")));
    }
}
