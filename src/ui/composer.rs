use super::asker::About;
use super::drag::Dragged;
use super::find_box::Placed;
use super::floating::GAP;
use super::handover::mentioned;
use super::kinds::file_icon;
use super::motion::comes;
use super::nearby::{Nearby, What as Near, mixed, rules};
use super::palette::Glyph;
use super::parts::{HubExt, Pressed, after, tip};
use super::picker::{self, Files, Found, Item, List, Spot, mention, named, shut};
use super::remarks::Remark;
use super::saying::{Message, Piece};
use super::session::{PROMPT, with_own};
use super::{Hub, icon, tool};
use crate::agents::Agent;
use crate::agents::options::{Choice, What};
use crate::direct::{Model, Offers};
use crate::files::{self, forget_older};
use crate::setup::Place;
use crate::theme::{corner, ink};
use crate::wsl;
use gpui_kit::assets::IconName;
use gpui_kit::base::Placement;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{
    IndentInline, InputEvent, MoveDown, MoveUp, OutdentInline, Textarea, TextareaState,
};
use gpui_kit::component::{Disableable, ElementExt, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

const PICTURES: [&str; 5] = ["png", "jpg", "jpeg", "gif", "webp"];
const LARGEST_MEDIA: u64 = 20 * 1024 * 1024;
const PICTURES_KEPT: Duration = Duration::from_secs(7 * 24 * 60 * 60);
pub const ULTRACODE: &str = "ultracode";
const SPEED: &str = "speed ";
const THUMBNAIL: f32 = 56.;
const MOST_COMMANDS: usize = 40;
const LONG_PASTE: usize = 3_000;
const LONG_PASTE_LINES: usize = 30;

pub enum ComposerEvent {
    Changed,
    Beside,
    LooksAround,
    Send { now: bool },
    Call,
    Stop,
    Recall(isize),
    Model(String),
    Effort(String),
    Speed(String),
    Mode(String),
    NextMode,
    Act(Act),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Act {
    Resume,
    SignIn(Agent),
    Show,
    Bring,
    Stay,
    Terminal,
}

impl Act {
    pub fn label(self) -> &'static str {
        match self {
            Self::Resume => "Resume",
            Self::SignIn(_) => "Sign in",
            Self::Show => "Show it",
            Self::Bring => "Bring it here",
            Self::Stay => "Cancel",
            Self::Terminal => "Terminal",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            Self::Resume => "The agent finishes what it was doing. Ctrl+Enter",
            Self::SignIn(_) => "Sign in to resume",
            Self::Show => "Show the window it is open in",
            Self::Bring => "Opens here once it is closed there",
            Self::Stay => "Leave it where it is",
            Self::Terminal => "Open the session in its terminal without sending anything",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Situation {
    pub agent: Option<Agent>,
    pub folder: Option<PathBuf>,
    pub account: Option<PathBuf>,
    pub label: &'static str,
    pub says: Option<&'static str>,
    pub acts: Vec<Act>,
    pub is_shut: bool,
    pub hint: Option<&'static str>,
    pub is_sending: bool,
    pub can_call: bool,
    pub on_call: bool,
    pub can_stop: bool,
    pub takes_pictures: bool,
    pub takes_media: bool,
    pub hears_what_is_open: bool,
    pub has_settings: bool,
    pub has_modes: bool,
    pub model: Option<String>,
    pub model_name: Option<String>,
    pub effort: Option<String>,
    pub ultracode: bool,
    pub speed: Option<String>,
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

#[derive(Clone, PartialEq)]
pub struct Beside {
    pub path: PathBuf,
    pub about: About,
}

pub enum Adding {
    Place(PathBuf, Option<(usize, usize)>),
    Piece(Piece),
    Remark(Entity<Remark>),
    Quote(String),
    Words(String),
}

pub struct Composer {
    hub: Entity<Hub>,
    input: Entity<TextareaState>,
    pictures: Vec<Attached>,
    pieces: Vec<Piece>,
    writing: usize,
    sends: Option<bool>,
    remarks: Vec<(Entity<Remark>, Subscription)>,
    beside: Option<Beside>,
    left_out: Option<PathBuf>,
    bounds: Placed,
    pills: [Placed; 3],
    list: Option<List<Listing>>,
    gone: Option<List<Listing>>,
    files: Entity<Files>,
    query: String,
    named: Option<Vec<Item>>,
    around: Vec<Nearby>,
    listed: Vec<Option<Nearby>>,
    situation: Situation,
    offers: Offers,
    recalled: Option<usize>,
    proposed: Option<SharedString>,
    prepared: Option<(SharedString, bool)>,
    _subscriptions: [Subscription; 3],
}

impl EventEmitter<ComposerEvent> for Composer {}

fn has_ending(path: &Path, endings: &[&str]) -> bool {
    path.extension().is_some_and(|end| {
        let end = end.to_string_lossy().to_lowercase();
        endings.contains(&end.as_str())
    })
}

fn is_picture(path: &Path) -> bool {
    has_ending(path, &PICTURES)
}

fn is_media(path: &Path) -> bool {
    has_ending(
        path,
        &[
            "aac", "flac", "m4a", "mov", "mp3", "mp4", "mpeg", "mpg", "ogg", "pdf", "wav", "webm",
        ],
    ) && fs::metadata(path).is_ok_and(|file| file.len() <= LARGEST_MEDIA)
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

pub fn ending(format: ImageFormat) -> &'static str {
    match format {
        ImageFormat::Jpeg => "jpg",
        ImageFormat::Gif => "gif",
        ImageFormat::Webp => "webp",
        ImageFormat::Svg => "svg",
        _ => "png",
    }
}

pub fn keep(folder: &Path, image: &Image) -> std::io::Result<PathBuf> {
    fs::create_dir_all(folder)?;
    let path = folder.join(format!("{:016x}.{}", image.id(), ending(image.format)));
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
            glyph: Glyph::Named(if command.opens_terminal {
                IconName::SquareTerminal
            } else {
                IconName::Slash
            }),
            text: format!("/{}", command.key),
            detail: command.about.lines().next().unwrap_or_default().to_owned(),
            unchecked: false,
            value: format!("/{} ", command.key),
        })
        .collect()
}

fn offered(of: Listing, agent: Agent, [key, name, about]: [&String; 3]) -> Item {
    let unchecked = of == Listing::Modes && key == "skip";
    Item {
        glyph: Glyph::Named(match of {
            Listing::Models => agent.icon(),
            _ if unchecked => IconName::ShieldAlert,
            _ => IconName::Shield,
        }),
        text: name.clone(),
        detail: about.clone(),
        unchecked,
        value: key.clone(),
    }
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

fn is_on(on: bool) -> String {
    if on { "On" } else { "" }.to_owned()
}

pub fn place(agent: Option<Agent>, path: &Path, lines: Option<(usize, usize)>) -> String {
    let path = path.to_string_lossy().replace('\\', "/");
    let lines = lines.map(|(first, last)| match first == last {
        true => first.to_string(),
        false => format!("{first}-{last}"),
    });
    match lines {
        None => picker::named(&path),
        Some(lines) if agent == Some(Agent::Claude) => picker::named(&format!("{path}#{lines}")),
        Some(lines) => format!("{path}:{lines} "),
    }
}

pub fn quoted(words: &str) -> String {
    let lines = words.trim().lines();
    let lines = lines.map(|line| format!("> {line}").trim_end().to_owned());
    lines.collect::<Vec<_>>().join("\n") + "\n\n"
}

impl Composer {
    pub fn new(hub: Entity<Hub>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 12)
                .submit_on_enter(true)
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
            this.named = Some(items.clone());
            this.list_names(cx);
        });
        Self {
            hub,
            input,
            pictures: Vec::new(),
            pieces: Vec::new(),
            writing: 0,
            sends: None,
            remarks: Vec::new(),
            beside: None,
            left_out: None,
            bounds: Rc::default(),
            pills: Default::default(),
            list: None,
            gone: None,
            files,
            query: String::new(),
            named: None,
            around: Vec::new(),
            listed: Vec::new(),
            situation: Situation::default(),
            offers: Offers::default(),
            recalled: None,
            proposed: None,
            prepared: None,
            _subscriptions: [writing, finding, cx.on_release(Self::return_notes)],
        }
    }

    pub fn text(&self, cx: &App) -> String {
        self.input.read(cx).value().to_string()
    }

    pub fn is_empty(&self, cx: &App) -> bool {
        self.pictures.is_empty()
            && self.pieces.is_empty()
            && self.remarks.is_empty()
            && self.input.read(cx).value().trim().is_empty()
    }

    pub fn has_notes(&self) -> bool {
        !self.remarks.is_empty()
    }

    pub fn notes(&self) -> Vec<Entity<Remark>> {
        let remarks = self.remarks.iter();
        remarks.map(|(remark, _)| remark.clone()).collect()
    }

    pub fn loses_notes(&self, cx: &App) -> bool {
        let hub = self.hub.read(cx);
        let mut remarks = self.remarks.iter();
        remarks.any(|(remark, _)| !hub.keeps_note(remark))
    }

    pub fn pictures(&self) -> Vec<PathBuf> {
        let paths = self.pictures.iter().map(|picture| picture.path.clone());
        paths.collect()
    }

    pub fn message(&self, cx: &App) -> Message {
        let mut message = Message::new(self.text(cx).trim().to_owned(), self.pictures());
        let folder = self.situation.folder.as_deref();
        let remarks = self.remarks.iter();
        let remarks = remarks.map(|(remark, _)| remark.read(cx).piece(folder));
        message.pieces = self.pieces.iter().cloned().chain(remarks).collect();
        if !message.is_command() && self.situation.hears_what_is_open {
            message.beside = self.tells();
        }
        message
    }

    pub fn tells(&self) -> Option<String> {
        let beside = self.beside.as_ref().filter(|_| !self.is_left_out());
        beside.map(|beside| beside.about.beside())
    }

    pub fn draft(&self, cx: &App) -> String {
        if self.pieces.is_empty() && self.remarks.is_empty() {
            self.text(cx)
        } else {
            self.message(cx).shown()
        }
    }

    pub fn sit_beside(&mut self, beside: Option<Beside>, cx: &mut Context<Self>) {
        if self.beside != beside {
            self.beside = beside;
            cx.emit(ComposerEvent::Beside);
            cx.notify();
        }
    }

    pub fn is_at(&self, at: Point<Pixels>) -> bool {
        self.bounds.get().contains(&at)
    }

    fn is_left_out(&self) -> bool {
        self.left_out.is_some() && self.left_out.as_ref() == self.beside.as_ref().map(|at| &at.path)
    }

    pub fn add(&mut self, adding: Adding, window: &mut Window, cx: &mut Context<Self>) {
        match adding {
            Adding::Place(path, lines) => {
                let place = place(self.situation.agent, self.short(&path), lines);
                self.put_in(&place, window, cx);
            }
            Adding::Words(words) => self.put_in(&(words + " "), window, cx),
            Adding::Piece(piece) => self.pieces.push(piece),
            Adding::Remark(remark) => {
                let changed = cx.observe(&remark, |this, remark, cx| {
                    if remark.read(cx).is_dropped {
                        this.remarks.retain(|(known, _)| *known != remark);
                    }
                    this.changed(cx);
                });
                self.remarks.push((remark, changed));
            }
            Adding::Quote(words) => {
                let written = self.text(cx);
                let written = written.trim_end();
                let between = if written.is_empty() { "" } else { "\n\n" };
                let text = format!("{written}{between}{}", quoted(&words));
                self.write(&text, window, cx);
            }
        }
        self.changed(cx);
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.sends = None;
        cx.emit(ComposerEvent::Changed);
        cx.notify();
    }

    fn put_in(&mut self, words: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| {
            let before = input.value()[..input.cursor()].chars().next_back();
            let space = before.is_some_and(|letter| !letter.is_whitespace());
            let space = if space { " " } else { "" };
            input.insert(format!("{space}{words}"), window, cx);
        });
    }

    fn short<'a>(&self, path: &'a Path) -> &'a Path {
        let folder = self.situation.folder.as_deref();
        folder
            .and_then(|folder| path.strip_prefix(folder).ok())
            .unwrap_or(path)
    }

    pub fn write(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| {
            input.set_value(text.to_owned(), window, cx);
            let end = input.value().len();
            input.set_selected_range(end..end, cx);
        });
        self.shut();
        (self.sends, self.recalled) = (None, None);
        cx.notify();
    }

    pub fn type_in(&self, typed: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| {
            let end = input.value().len();
            input.set_selected_range(end..end, cx);
            input.insert(typed.to_owned(), window, cx);
        });
    }

    fn return_notes(&mut self, cx: &mut App) {
        for (remark, _) in self.remarks.drain(..) {
            self.hub.update(cx, |hub, cx| {
                if hub.keeps_note(&remark) {
                    remark.update(cx, |remark, _| remark.is_unfinished = true);
                    hub.keep_note(&remark, cx);
                }
            });
        }
    }

    pub fn take_remarks(&mut self) -> Vec<Entity<Remark>> {
        let remarks = std::mem::take(&mut self.remarks).into_iter();
        remarks.map(|(remark, _)| remark).collect()
    }

    pub fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pictures.clear();
        self.pieces.clear();
        for (remark, _) in self.remarks.drain(..) {
            remark.update(cx, Remark::drop_it);
        }
        self.write("", window, cx);
    }

    pub fn give_back(
        &mut self,
        messages: Vec<Message>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let messages = messages.into_iter().flat_map(Message::apart);
        let messages = messages.collect::<Vec<_>>();
        let written = self.text(cx);
        let texts = messages
            .iter()
            .map(|message| message.text.clone())
            .chain([written])
            .filter(|text| !text.trim().is_empty())
            .collect::<Vec<_>>();
        self.write(&texts.join("\n\n"), window, cx);
        let later = std::mem::take(&mut self.pieces);
        for message in messages {
            self.pieces.extend(message.pieces);
            self.attach(&message.pictures, cx);
        }
        self.pieces.extend(later);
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
        self.offers.take(offers);
        cx.notify();
    }

    pub fn open_list(
        &mut self,
        command: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let of = match command {
            "model" => Listing::Models,
            "effort" => Listing::Efforts,
            _ => return false,
        };
        if self.situation.has_settings {
            cx.defer_in(window, move |this, _, cx| this.offer(of, cx));
        }
        self.situation.has_settings
    }

    pub fn is_choosing(&self) -> bool {
        self.list.is_some()
    }

    pub fn picked(&self) -> Vec<(&'static str, String)> {
        let picked = [
            ("Model", self.model_words()),
            ("Effort", self.effort_words()),
            ("Permissions", self.mode_name()),
        ];
        let picked = picked.into_iter();
        picked
            .filter_map(|(name, value)| Some((name, value?)))
            .collect()
    }

    fn model_words(&self) -> Option<String> {
        let model = self.situation.model_name.clone()?;
        let speeds = self.speeds();
        let speed = speeds
            .filter(|(key, _)| self.situation.speed.as_ref() == Some(key))
            .map(|(_, name)| name.clone());
        Some(
            [model]
                .into_iter()
                .chain(speed)
                .collect::<Vec<_>>()
                .join(" · "),
        )
    }

    fn effort_words(&self) -> Option<String> {
        let effort = self.situation.effort.as_deref();
        let effort = effort.filter(|effort| !effort.is_empty()).map(spoken);
        let ultracode = self.situation.ultracode.then(|| spoken(ULTRACODE));
        let words = effort.into_iter().chain(ultracode).collect::<Vec<_>>();
        Some(words.join(" · ")).filter(|words| !words.is_empty())
    }

    pub fn propose(&mut self, words: Option<&str>, cx: &mut Context<Self>) {
        self.proposed = words.map(|words| words.trim().to_owned().into());
        cx.notify();
    }

    fn proposal(&self, cx: &App) -> Option<&SharedString> {
        let proposed = self.proposed.as_ref();
        proposed.filter(|_| self.situation.acts.is_empty() && self.is_empty(cx))
    }

    fn needs_ctrl(&self, cx: &App) -> bool {
        self.hub.read(cx).settings.ctrl_enter_sends
    }

    fn prepare(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let needs_ctrl = self.needs_ctrl(cx);
        let says = self.situation.says.map(SharedString::from);
        let words = self.proposal(cx).cloned().or(says);
        let words = words.unwrap_or_else(|| {
            match needs_ctrl {
                true => "Message… (Ctrl+Enter to send)",
                false => "Message… (Shift+Enter for new line)",
            }
            .into()
        });
        let list = self.list.as_ref();
        let chooses = list.is_some_and(|list| !list.items.is_empty());
        let prepared = Some((words, chooses || !needs_ctrl));
        if self.prepared != prepared {
            self.prepared.clone_from(&prepared);
            if let Some((words, sends)) = prepared {
                self.input.update(cx, |input, cx| {
                    input.set_placeholder(words, window, cx);
                    input.set_submit_on_enter(sends, cx);
                });
            }
        }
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
        self.recalled = None;
        self.proposed = self.proposed.take().filter(|_| text.is_empty());
        if let Some(range) = mention(&text, cursor) {
            self.find(text[range.start + 1..range.end].to_owned(), cx);
        } else if let Some(name) = command(&text, cursor)
            && let Some(known) = with_own(
                self.situation.agent,
                self.offers.commands.as_ref(),
                self.situation.has_settings,
            )
        {
            let mut list = List::new(Listing::Commands, String::new());
            let offers = Offers {
                commands: Some(known),
                ..Offers::default()
            };
            let found = commands(&offers, name);
            list.fill(found, "No matching command", 0);
            self.list = Some(list);
        } else {
            self.shut();
        }
        self.changed(cx);
    }

    fn find(&mut self, query: String, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        let folder = self.situation.folder.clone();
        let folder = folder.filter(|_| hub.on("files"));
        let recent = hub.state.recent_files.clone();
        let list = self.list.as_ref();
        if list.is_none_or(|list| list.of != Listing::Files) {
            let home = hub.paths.home.clone();
            let place = self.situation.agent.zip(self.situation.folder.clone());
            let mut list = List::new(Listing::Files, String::new());
            list.finding = place.map(|(agent, folder)| {
                let looking = cx.background_spawn(async move { rules(agent, &folder, &home) });
                after(looking, cx, |this, rules, cx| {
                    this.around.extend(rules);
                    this.list_names(cx);
                })
            });
            self.list = Some(list);
            self.around.clear();
            self.named = folder.is_none().then(Vec::new);
            cx.emit(ComposerEvent::LooksAround);
        }
        self.query.clone_from(&query);
        match folder {
            Some(folder) => self.files.update(cx, |files, cx| {
                files.find(query, || vec![folder], recent, cx);
            }),
            None => self.list_names(cx),
        }
    }

    pub fn look_around(&mut self, around: Vec<Nearby>, cx: &mut Context<Self>) {
        self.around.extend(around);
        self.list_names(cx);
    }

    fn list_names(&mut self, cx: &mut Context<Self>) {
        let list = self.list.as_mut();
        let Some(list) = list.filter(|list| list.of == Listing::Files) else {
            return;
        };
        let files = self.named.as_deref();
        let found = mixed(files.unwrap_or_default(), &self.around, &self.query);
        let (items, listed) = found.into_iter().unzip();
        self.listed = listed;
        let note = match files {
            Some(_) => "No matches",
            None => "Reading the files",
        };
        list.fill(items, note, 0);
        cx.notify();
    }

    fn mention(&mut self, near: &Nearby, window: &mut Window, cx: &mut Context<Self>) {
        match &near.what {
            Near::Page(url) => return self.put_in(&format!("{url} "), window, cx),
            Near::Rules(path) => {
                let path = wsl::shown(path).replace('\\', "/");
                return self.put_in(&named(&path), window, cx);
            }
            _ => {}
        }
        self.pieces.extend(near.piece(cx));
        let hub = self.hub.read(cx);
        let session = match &near.what {
            Near::Session(id, _) => hub.session(id).cloned(),
            _ => None,
        };
        if let Some(session) = session {
            let data = hub.paths.data.clone();
            let reader = self.situation.folder.clone();
            let writing =
                cx.background_spawn(async move { mentioned(&session, &data, reader.as_deref()) });
            self.writing += 1;
            after(writing, cx, |this, written, cx| {
                this.writing -= 1;
                match written {
                    Ok(piece) => this.pieces.push(piece),
                    Err(problem) => {
                        this.sends = None;
                        this.hub.fail(problem, cx);
                    }
                }
                if this.writing == 0
                    && let Some(now) = this.sends.take()
                {
                    this.send(now, cx);
                }
                cx.emit(ComposerEvent::Changed);
                cx.notify();
            })
            .detach();
        }
    }

    fn offer(&mut self, of: Listing, cx: &mut Context<Self>) {
        cx.notify();
        if self.list.as_ref().is_some_and(|list| list.of == of) {
            self.shut();
            return;
        }
        self.list = None;
        let Some(agent) = self.situation.agent else {
            return;
        };
        self.list = Some(List::new(of, format!("Asking {}", agent.name())));
        if of != Listing::Modes && self.can_ask_for_models() {
            return self.ask_for_models(agent, of, cx);
        }
        let known = match of {
            Listing::Models => self.offers.models.is_some().then(|| self.models(agent)),
            Listing::Modes => self.offers.modes.as_ref().map(|modes| {
                let modes = modes.iter();
                modes
                    .map(|mode| offered(of, agent, [&mode.key, &mode.name, &mode.about]))
                    .collect()
            }),
            _ => Some(self.efforts()),
        };
        if let Some(items) = known {
            return self.show(items);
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
            Ok(known) => return self.show_choices(agent, of, &known),
            Err(asking) => asking,
        };
        let finding = after(asking, cx, move |this, offered, cx| {
            match (offered, &mut this.list) {
                (Ok(choices), _) => this.show_choices(agent, of, &choices),
                (Err(problem), Some(list)) => list.fill(Vec::new(), &problem, 0),
                _ => {}
            }
            cx.notify();
        });
        if let Some(list) = &mut self.list {
            list.finding = Some(finding);
        }
    }

    fn can_ask_for_models(&self) -> bool {
        let says_them = [Some(Agent::Claude), Some(Agent::Codex)].contains(&self.situation.agent);
        says_them && self.offers.models.is_none()
    }

    fn ask_for_models(&mut self, agent: Agent, of: Listing, cx: &mut Context<Self>) {
        let home = self.hub.read(cx).paths.home.clone();
        let place = Place {
            agent,
            folder: self.situation.folder.clone().unwrap_or(home.clone()),
            account: self.situation.account.clone(),
            home,
        };
        let asking = match picker::models(place, cx) {
            Ok(models) => return self.show_models(agent, of, models),
            Err(asking) => asking,
        };
        let finding = after(asking, cx, move |this, models, cx| {
            match (models, &mut this.list) {
                (Ok(models), _) => this.show_models(agent, of, models),
                (Err(problem), Some(list)) => list.fill(Vec::new(), &problem, 0),
                _ => {}
            }
            cx.notify();
        });
        if let Some(list) = &mut self.list {
            list.finding = Some(finding);
        }
    }

    fn show_models(&mut self, agent: Agent, of: Listing, models: Vec<Model>) {
        self.offers.models = Some(models);
        let items = match of {
            Listing::Models => self.models(agent),
            _ => self.efforts(),
        };
        self.show(items);
    }

    fn speeds(&self) -> impl Iterator<Item = &(String, String)> {
        let running = self.running().filter(|_| self.situation.has_modes);
        running.into_iter().flat_map(|model| &model.speeds)
    }

    fn running(&self) -> Option<&Model> {
        let models = self.offers.models.as_ref()?;
        let now = self.situation.model.as_deref()?;
        let now = now.split('[').next().unwrap_or(now);
        let mut known = models.iter();
        known.find(|known| [&known.key, &known.id, &known.name].contains(&&now.to_owned()))
    }

    fn models(&self, agent: Agent) -> Vec<Item> {
        let models = self.offers.models.iter().flatten();
        let models = models.map(|model| {
            offered(
                Listing::Models,
                agent,
                [&model.key, &model.name, &model.about],
            )
        });
        let speeds = self.speeds().map(|(key, name)| Item {
            glyph: IconName::Zap.into(),
            text: name.clone(),
            detail: is_on(self.situation.speed.as_ref() == Some(key)),
            unchecked: false,
            value: format!("{SPEED}{key}"),
        });
        models.chain(speeds).collect()
    }

    fn show_choices(&mut self, agent: Agent, of: Listing, choices: &[Choice]) {
        let running = self.situation.mode.as_deref() == Some("skip");
        let choices = choices
            .iter()
            .filter(|choice| choice.key != "dontAsk" && (!choice.unchecked || running))
            .map(|choice| offered(of, agent, [&choice.key, &choice.name, &choice.about]));
        self.show(choices.collect());
    }

    fn show(&mut self, items: Vec<Item>) {
        let known = self.running().map(|known| known.key.clone());
        let Some(list) = &mut self.list else {
            return;
        };
        let now = &self.situation;
        let (running, none) = match list.of {
            Listing::Models => (&now.model, "No models available"),
            Listing::Efforts if known.is_none() => (&now.effort, "Choose a model first"),
            Listing::Efforts => (&now.effort, "Only one effort level available"),
            _ => (&now.mode, "No modes available"),
        };
        let running = running.as_deref().unwrap_or_default();
        let is_model = list.of == Listing::Models;
        let is_named = |item: &Item| item.value == running || is_model && item.text == running;
        let is_kin = |item: &Item| is_model && running.split('-').any(|part| part == item.value);
        let known = known.filter(|_| is_model);
        let at = known.and_then(|known| items.iter().position(|item| item.value == known));
        let at = at.or_else(|| items.iter().position(is_named));
        let at = at.or_else(|| items.iter().position(is_kin));
        list.fill(items, none, at.unwrap_or(0));
        list.chosen = at;
    }

    fn efforts(&self) -> Vec<Item> {
        let first = || self.offers.models.as_ref()?.first();
        let is_claude = self.situation.agent == Some(Agent::Claude);
        let known = self.running().or_else(|| first().filter(|_| is_claude));
        let item = |glyph: IconName, text: String, detail: String, value: &str| Item {
            glyph: glyph.into(),
            text,
            detail,
            unchecked: false,
            value: value.to_owned(),
        };
        let efforts = known.into_iter().flat_map(|known| &known.efforts);
        let efforts =
            efforts.map(|effort| item(IconName::Gauge, spoken(effort), String::new(), effort));
        let can_tell = self.situation.has_modes;
        let ultracode = known.filter(|known| known.has_ultracode && can_tell);
        let ultracode = ultracode.map(|_| {
            let state = is_on(self.situation.ultracode);
            item(IconName::Zap, spoken(ULTRACODE), state, ULTRACODE)
        });
        efforts.chain(ultracode).collect()
    }

    fn shut(&mut self) -> bool {
        shut(&mut self.list, &mut self.gone)
    }

    fn pill_of(&self, of: Listing) -> Option<&Placed> {
        Some(match of {
            Listing::Modes => &self.pills[0],
            Listing::Models => &self.pills[1],
            Listing::Efforts => &self.pills[2],
            Listing::Files | Listing::Commands => return None,
        })
    }

    fn click_past(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let own = self.list.as_ref().map(|list| match self.pill_of(list.of) {
            Some(pill) => pill.get(),
            None => self.bounds.get(),
        });
        if own.is_some_and(|own| !own.contains(&at)) && self.shut() {
            cx.notify();
        }
    }

    fn floating(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Deferred> {
        let of = self.list.as_ref().or(self.gone.as_ref())?.of;
        let pill = self.pill_of(of).map(|pill| pill.get());
        let spot = match pill.filter(|pill| !pill.size.is_zero()) {
            Some(pill) => {
                let width = if of == Listing::Efforts { 240. } else { 620. };
                Spot::at_button(of as usize, pill, Placement::Top, width, window)
            }
            None => Spot::along(of as usize, self.bounds.get(), Placement::Top, window),
        };
        let (chooses, leaves) = (cx.weak_entity(), cx.weak_entity());
        picker::floats(
            self.list.as_ref(),
            &mut self.gone,
            spot,
            move |at, window, cx| {
                chooses
                    .update(cx, |this, cx| {
                        if let Some(list) = &mut this.list {
                            list.at = at;
                            this.choose(window, cx);
                        }
                    })
                    .ok();
            },
            move |at, cx| {
                leaves.update(cx, |this, cx| this.click_past(at, cx)).ok();
            },
            window,
            cx,
        )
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
        let picked = self.list.as_ref().and_then(|list| {
            let item = list.items.get(list.at)?;
            Some((list.of, list.at, item.value.clone()))
        });
        self.shut();
        let Some((of, at, value)) = picked else {
            return;
        };
        match of {
            Listing::Files => {
                self.input.update(cx, |input, cx| {
                    if let Some(range) = mention(&input.value(), input.cursor()) {
                        input.set_selected_range(range, cx);
                        input.replace(value, window, cx);
                    }
                });
                if let Some(near) = self.listed.swap_remove(at) {
                    self.mention(&near, window, cx);
                }
            }
            Listing::Commands => self.input.update(cx, |input, cx| {
                input.set_selected_range(0..input.cursor(), cx);
                input.replace(value, window, cx);
            }),
            Listing::Models => cx.emit(match value.strip_prefix(SPEED) {
                Some(speed) if self.situation.speed.as_deref() == Some(speed) => {
                    ComposerEvent::Speed(String::new())
                }
                Some(speed) => ComposerEvent::Speed(speed.to_owned()),
                None => ComposerEvent::Model(value),
            }),
            Listing::Efforts => cx.emit(ComposerEvent::Effort(value)),
            Listing::Modes => cx.emit(ComposerEvent::Mode(value)),
        }
        cx.notify();
    }

    fn enter(&mut self, with_ctrl: bool, window: &mut Window, cx: &mut Context<Self>) {
        let needs_ctrl = self.needs_ctrl(cx);
        let sends = with_ctrl || !needs_ctrl;
        let now = with_ctrl && (!needs_ctrl || self.is_empty(cx));
        match &self.list {
            Some(list) if sends && is_whole(list, &self.input.read(cx).value()) => {
                self.shut();
                self.send(now, cx);
            }
            Some(list) if !list.items.is_empty() => self.choose(window, cx),
            Some(list) if !matches!(list.of, Listing::Files | Listing::Commands) => {}
            _ if sends => self.send(now, cx),
            _ => {}
        }
    }

    fn tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let list = self.list.as_ref();
        if list.is_some_and(|list| !list.items.is_empty()) {
            self.choose(window, cx);
        } else if let Some(words) = self.proposal(cx).cloned() {
            self.proposed = None;
            self.write(&words, window, cx);
            cx.emit(ComposerEvent::Changed);
        }
    }

    fn send(&mut self, now: bool, cx: &mut Context<Self>) {
        if self.writing > 0 {
            self.sends = Some(now);
        } else if (now || !self.is_empty(cx)) && !self.situation.is_sending {
            cx.emit(match self.acts(cx).first() {
                Some(act) => ComposerEvent::Act(*act),
                None => ComposerEvent::Send { now },
            });
        }
    }

    fn acts(&self, cx: &App) -> &[Act] {
        if self.situation.is_shut || self.is_empty(cx) {
            &self.situation.acts
        } else {
            &[]
        }
    }

    pub fn attach(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        for path in paths {
            if self.pictures.iter().any(|known| known.path == *path) {
                continue;
            }
            self.pictures.push(Attached {
                path: path.clone(),
                image: None,
            });
            if !is_picture(path) {
                continue;
            }
            let read = path.clone();
            let loading = cx.background_spawn(async move { loaded(&read) });
            let path = path.clone();
            after(loading, cx, move |this, image, cx| {
                this.show_picture(&path, image, cx);
            })
            .detach();
        }
        self.changed(cx);
    }

    fn show_picture(&mut self, path: &Path, image: Option<Arc<Image>>, cx: &mut Context<Self>) {
        let Some(at) = self.pictures.iter().position(|known| known.path == path) else {
            return;
        };
        if image.is_some() {
            self.pictures[at].image = image;
        } else {
            self.pictures.remove(at);
            self.changed(cx);
            self.hub
                .fail(format!("Couldn't read {}", path.display()), cx);
        }
        cx.notify();
    }

    pub fn drop_files(&mut self, paths: &[PathBuf], window: &mut Window, cx: &mut Context<Self>) {
        let (pictures, others) = paths.iter().cloned().partition::<Vec<_>, _>(|path| {
            self.situation.takes_pictures && is_picture(path)
                || self.situation.takes_media && is_media(path)
        });
        self.attach(&pictures, cx);
        let named = others
            .iter()
            .map(|path| place(self.situation.agent, self.short(path), None));
        let named = named.collect::<String>();
        if !named.is_empty() {
            self.input
                .update(cx, |input, cx| input.insert(named, window, cx));
        }
    }

    pub fn paste(
        &mut self,
        item: &ClipboardItem,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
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
                        Err(error) => self.hub.fail(format!("Couldn't save image: {error}"), cx),
                    }
                    return true;
                }
                _ => {}
            }
        }
        let is_long = |text: &String| {
            text.chars().nth(LONG_PASTE).is_some() || text.lines().nth(LONG_PASTE_LINES).is_some()
        };
        let Some(text) = item.text().filter(is_long) else {
            return false;
        };
        let label = format!("Pasted text, {} lines", text.lines().count());
        self.add(
            Adding::Piece(Piece {
                label,
                text,
                is_own: false,
            }),
            window,
            cx,
        );
        true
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
                    keys: &'static str| {
            let placed = self.pill_of(of).cloned().unwrap_or_default();
            let (is_open, this) = (open == Some(of), cx.weak_entity());
            h_flex()
                .id(id)
                .pressable(format!("{id}: {value}"), ink)
                .h(px(32.))
                .min_w_0()
                .px_2()
                .gap_1p5()
                .rounded(corner(7.))
                .cursor_pointer()
                .text_size(px(13.))
                .text_color(if danger { ink.danger } else { ink.muted })
                .relative()
                .on_prepaint(move |place, _, cx| {
                    if placed.replace(place) != place && is_open {
                        cx.defer(move |cx| {
                            this.update(cx, |_, cx| cx.notify()).ok();
                        });
                    }
                })
                .when(is_open, |this| this.bg(ink.overlay))
                .hover(|style| style.bg(ink.raised).text_color(ink.text))
                .children(glyph.map(|glyph| icon(glyph, 14.)))
                .child(div().min_w_0().truncate().child(value))
                .child(icon(IconName::ChevronDown, 12.))
                .tooltip(tip(keys))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.offer(of, cx);
                    this.focus(window, cx);
                }))
        };
        let skips = self.situation.mode.as_deref() == Some("skip");
        let effort = self.effort_words();
        let has_efforts =
            effort.is_some() || self.can_ask_for_models() || !self.efforts().is_empty();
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
                    "Permissions. Alt+P to choose, Shift+Tab to cycle",
                ))
            })
            .child(pill(
                "model",
                Listing::Models,
                None,
                self.model_words().unwrap_or_else(|| "Model".to_owned()),
                false,
                "Model. Alt+M",
            ))
            .when(has_efforts, |this| {
                this.child(pill(
                    "effort",
                    Listing::Efforts,
                    None,
                    effort.unwrap_or_else(|| "Effort".to_owned()),
                    false,
                    "Reasoning effort. Alt+E",
                ))
            })
    }

    fn put_in_text(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let piece = self.pieces.remove(at);
        self.input
            .update(cx, |input, cx| input.insert(piece.text, window, cx));
        self.changed(cx);
    }

    fn piece(&self, at: usize, piece: &Piece, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        h_flex()
            .h(px(32.))
            .pl_2p5()
            .pr_1()
            .gap_1p5()
            .rounded(corner(8.))
            .bg(ink.raised)
            .text_size(px(13.))
            .child(
                h_flex()
                    .id(("piece", at))
                    .pressable(piece.label.clone(), ink)
                    .gap_1p5()
                    .cursor_pointer()
                    .hover(|style| style.text_color(ink.text))
                    .child(icon(IconName::ScrollText, 14.))
                    .child(piece.label.clone())
                    .tooltip(tip("Insert as text"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.put_in_text(at, window, cx);
                    })),
            )
            .child(
                tool(("drop-piece", at), IconName::Close, "Exclude").on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.pieces.remove(at);
                        this.changed(cx);
                    },
                )),
            )
    }

    fn remark(&self, at: usize, remark: &Entity<Remark>, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let (label, words) = (remark.read(cx).label(), remark.read(cx).words.clone());
        let dropped = remark.downgrade();
        h_flex()
            .h(px(32.))
            .min_w_0()
            .pl_2p5()
            .pr_1()
            .gap_1p5()
            .rounded(corner(8.))
            .bg(ink.raised)
            .text_size(px(13.))
            .child(
                h_flex()
                    .id(("remark", at))
                    .pressable(format!("Note on {label}: {words}"), ink)
                    .min_w_0()
                    .gap_1p5()
                    .cursor_pointer()
                    .child(icon(IconName::MessageSquareText, 14.))
                    .child(div().flex_shrink_0().child(label))
                    .child(
                        div()
                            .min_w_0()
                            .max_w(px(220.))
                            .truncate()
                            .text_color(ink.muted)
                            .child(words.replace('\n', " ")),
                    )
                    .tooltip(tip("Insert as text"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let (remark, _) = this.remarks.remove(at);
                        let folder = this.situation.folder.clone();
                        let text = remark.read(cx).told(folder.as_deref());
                        remark.update(cx, Remark::drop_it);
                        this.put_in(&text, window, cx);
                        this.changed(cx);
                    })),
            )
            .child(
                tool(("drop-remark", at), IconName::Close, "Exclude").on_click(move |_, _, cx| {
                    dropped.update(cx, Remark::drop_it).ok();
                }),
            )
    }

    pub fn goes_along(&self, in_box: bool, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let ink = ink(cx);
        let beside = self.beside.as_ref()?;
        let is_left_out = self.is_left_out();
        let label = &beside.about.label;
        let (glyph, words) = match is_left_out {
            true => (
                IconName::EyeOff,
                format!("{label} excluded. Click to tell the agent it's open"),
            ),
            false => (
                IconName::Eye,
                format!("Agent sees {label} is open. Click to exclude"),
            ),
        };
        Some(
            h_flex()
                .id("beside")
                .pressable(format!("Open beside: {label}"), ink)
                .h(px(if in_box { 32. } else { 24. }))
                .min_w_0()
                .px_2()
                .gap_1p5()
                .rounded(corner(7.))
                .cursor_pointer()
                .text_size(px(13.))
                .text_color(if is_left_out { ink.faint } else { ink.muted })
                .hover(|style| style.bg(ink.raised).text_color(ink.text))
                .child(icon(glyph, 14.))
                .when(in_box, |this| {
                    let mark = file_icon(&beside.path).only_coloured(14.);
                    this.children(mark.map(|mark| mark.dimmed(is_left_out)))
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .when(is_left_out, |this| this.line_through())
                                .child(label.clone()),
                        )
                })
                .tooltip(tip(words))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.left_out = match this.is_left_out() {
                        true => None,
                        false => this.beside.as_ref().map(|beside| beside.path.clone()),
                    };
                    if in_box {
                        this.focus(window, cx);
                    }
                    this.sends = None;
                    cx.emit(ComposerEvent::Beside);
                    cx.notify();
                })),
        )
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
                let name = files::name(&path);
                let shown = div()
                    .relative()
                    .child(
                        h_flex()
                            .h(px(THUMBNAIL))
                            .rounded(corner(8.))
                            .bg(ink.raised)
                            .map(|this| match is_picture(&path) {
                                true => this.w(px(THUMBNAIL)).children(picture.image.clone().map(
                                    |image| {
                                        img(image)
                                            .size_full()
                                            .object_fit(ObjectFit::Cover)
                                            .rounded(corner(8.))
                                    },
                                )),
                                false => this
                                    .px_3()
                                    .gap_2()
                                    .text_size(px(13.))
                                    .child(file_icon(&path).mark(16., None))
                                    .child(name),
                            }),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(px(-6.))
                            .right(px(-6.))
                            .rounded_full()
                            .bg(ink.overlay)
                            .child(tool(("detach", at), IconName::Close, "Exclude").on_click(
                                cx.listener(move |this, _, _, cx| {
                                    this.pictures.retain(|picture| picture.path != path);
                                    this.changed(cx);
                                }),
                            )),
                    );
                comes(("picture-in", at), GAP, shown)
            }))
    }

    fn buttons(&self, cx: &mut Context<Self>) -> Div {
        let is_empty = self.is_empty(cx);
        let acts = self.acts(cx);
        if !acts.is_empty() {
            let acts = acts.iter().enumerate().map(|(at, act)| {
                let act = *act;
                Button::new(("act", at))
                    .when(at == 0, ButtonVariants::primary)
                    .label(act.label())
                    .tooltip(act.about())
                    .loading(self.situation.is_sending && act == Act::Resume)
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(ComposerEvent::Act(act))))
            });
            return h_flex().flex_shrink_0().gap_2().children(acts);
        }
        let stop = || {
            Button::new("interrupt")
                .icon(icon(IconName::CircleStop, 16.))
                .tooltip("Stop turn. Esc")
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
        self.prepare(window, cx);
        let ink = ink(cx);
        let hint = match self.is_empty(cx) {
            true => self.proposal(cx).map(|_| "Tab accepts"),
            false => self.situation.hint,
        };
        let floating = self.floating(window, cx);
        let pasted = cx.weak_entity();
        let bounds = self.bounds.clone();
        v_flex()
            .key_context(PROMPT)
            .w_full()
            .gap_1p5()
            .capture_action(cx.listener(|this, _: &IndentInline, window, cx| {
                this.tab(window, cx);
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
                    "escape" if this.shut() => cx.notify(),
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
            .child(
                v_flex()
                    .rounded(corner(12.))
                    .border_1()
                    .border_color(if self.is_focused(window, cx) {
                        ink.muted
                    } else {
                        ink.outline_strong
                    })
                    .bg(ink.background)
                    .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(ink.overlay))
                    .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                        this.drop_files(paths.paths(), window, cx);
                        this.focus(window, cx);
                    }))
                    .relative()
                    .child(
                        canvas(move |place, _, _| bounds.set(place), |_, (), _, _| {})
                            .absolute()
                            .size_full(),
                    )
                    .drag_over::<Dragged>(move |style, dragged, _, _| {
                        if dragged.path().is_some() {
                            style.bg(ink.overlay)
                        } else {
                            style
                        }
                    })
                    .can_drop(|dragged, _, _| {
                        let dragged = dragged.downcast_ref::<Dragged>();
                        dragged.is_none_or(|dragged| dragged.path().is_some())
                    })
                    .on_drop(cx.listener(|this, dragged: &Dragged, window, cx| {
                        if let Some(path) = dragged.path() {
                            this.drop_files(&[path.to_owned()], window, cx);
                            this.focus(window, cx);
                        }
                    }))
                    .when(!self.pictures.is_empty(), |this| {
                        this.child(self.attached(cx))
                    })
                    .when(
                        !self.pieces.is_empty() || !self.remarks.is_empty(),
                        |this| {
                            let pieces = self.pieces.iter().enumerate();
                            let pieces = pieces.map(|(at, piece)| self.piece(at, piece, cx));
                            let mut pieces = pieces.collect::<Vec<_>>();
                            let remarks = self.remarks.iter().enumerate();
                            pieces
                                .extend(remarks.map(|(at, (known, _))| self.remark(at, known, cx)));
                            let pieces = pieces.into_iter().enumerate();
                            let pieces =
                                pieces.map(|(at, piece)| comes(("piece-in", at), GAP, piece));
                            this.child(h_flex().flex_wrap().gap_2().px_3().pt_3().children(pieces))
                        },
                    )
                    .child(
                        div().px_1().pt_1().child(
                            Textarea::new(&self.input)
                                .appearance(false)
                                .bordered(false)
                                .text_size(px(self.situation.size))
                                .disabled(self.situation.is_sending || self.situation.is_shut)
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
                            .when(self.situation.can_call || self.situation.on_call, |this| {
                                this.child(
                                    tool("call", IconName::Phone, "Call")
                                        .small()
                                        .disabled(self.situation.on_call)
                                        .on_click(cx.listener(|_, _, _, cx| {
                                            cx.emit(ComposerEvent::Call);
                                        })),
                                )
                            })
                            .when(self.situation.has_settings, |this| {
                                this.child(self.settings(cx))
                            })
                            .when(self.situation.hears_what_is_open, |this| {
                                this.children(self.goes_along(true, cx))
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
                                    .children(hint),
                            )
                            .child(self.buttons(cx).ml_auto()),
                    )
                    .children(floating),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::direct::Offer;
    use crate::settings::{Motion, WorkingMark};
    use crate::ui::motion;
    use crate::ui::session::tests::Told;
    use gpui_kit::TestAppContext;
    use std::cell::{Cell, RefCell};
    use std::prelude::v1::test;
    use std::rc::Rc;

    #[gpui_kit::test]
    fn a_message_waits_until_the_conversation_it_names_is_written(cx: &mut TestAppContext) {
        let mut told = Told::new("names-another", cx);
        let hub = told.hub.clone();
        let composer = told
            .cx
            .update(|window, cx| cx.new(|cx| Composer::new(hub.clone(), window, cx)));
        let sent = Rc::new(RefCell::new(Vec::new()));
        let hears = sent.clone();
        let hearing = told.cx.update(|_, cx| {
            cx.subscribe(&composer, move |composer, event, cx| {
                if let ComposerEvent::Send { now } = event {
                    let pieces = composer.read(cx).message(cx).pieces.len();
                    hears.borrow_mut().push((*now, pieces));
                }
            })
        });
        told.cx.update(|window, cx| {
            composer.update(cx, |composer, cx| {
                composer.write("Go on from there", window, cx);
                let near = Nearby {
                    what: Near::Session("gate".to_owned(), Agent::Claude),
                    title: "Mend the gate".to_owned(),
                    detail: String::new(),
                };
                composer.mention(&near, window, cx);
                composer.send(true, cx);
            });
        });
        assert!(sent.borrow().is_empty());
        told.until(|_| !sent.borrow().is_empty());
        assert_eq!(*sent.borrow(), [(true, 1)]);
        drop((composer, hearing, hub));
        told.end();
    }

    #[gpui_kit::test]
    fn a_recalled_message_that_you_edit_is_yours_to_move_in(cx: &mut TestAppContext) {
        let mut told = Told::new("recalled", cx);
        let hub = told.hub.clone();
        let composer = told
            .cx
            .update(|window, cx| cx.new(|cx| Composer::new(hub.clone(), window, cx)));
        let hearing = told.cx.update(|window, cx| {
            window.subscribe(&composer, cx, |composer, event, window, cx| {
                if let ComposerEvent::Recall(by) = event {
                    let said = ["Mend the gate", "Oil the hinge"].map(str::to_owned);
                    composer.update(cx, |composer, cx| composer.recall(&said, *by, window, cx));
                }
            })
        });
        told.show(&composer);
        told.cx
            .update(|window, cx| composer.update(cx, |composer, cx| composer.focus(window, cx)));
        let text = |told: &mut Told, keys: &str| {
            told.cx.simulate_keystrokes(keys);
            told.cx.run_until_parked();
            composer.read_with(told.cx, |composer, cx| composer.text(cx))
        };
        assert_eq!(text(&mut told, "up"), "Oil the hinge");
        assert_eq!(text(&mut told, "up"), "Mend the gate");
        assert_eq!(text(&mut told, "down"), "Oil the hinge");
        assert_eq!(text(&mut told, "s"), "Oil the hinges");
        assert_eq!(text(&mut told, "up x"), "xOil the hinges");
        assert_eq!(text(&mut told, "down"), "xOil the hinges");
        drop((composer, hearing, hub));
        told.end();
    }

    #[gpui_kit::test]
    fn a_message_that_changed_while_it_waited_is_not_sent(cx: &mut TestAppContext) {
        type Change = fn(&mut Composer, &mut Window, &mut Context<Composer>);
        let changes: [Change; 5] = [
            |composer, window, cx| composer.put_in("not yet", window, cx),
            |composer, window, cx| composer.write("Another draft", window, cx),
            |composer, _, cx| composer.attach(&[PathBuf::from("gate.pdf")], cx),
            |composer, window, cx| composer.put_in_text(0, window, cx),
            |composer, window, cx| composer.clear(window, cx),
        ];
        let mut told = Told::new("changed-while-waiting", cx);
        let hub = told.hub.clone();
        let composer = told
            .cx
            .update(|window, cx| cx.new(|cx| Composer::new(hub.clone(), window, cx)));
        let sent = Rc::new(Cell::new(false));
        let hears = sent.clone();
        let hearing = told.cx.update(|_, cx| {
            cx.subscribe(&composer, move |_, event, _| {
                if matches!(event, ComposerEvent::Send { .. }) {
                    hears.set(true);
                }
            })
        });
        for change in changes {
            told.cx.update(|window, cx| {
                composer.update(cx, |composer, cx| {
                    composer.clear(window, cx);
                    let (label, text) = ("Pasted".to_owned(), "Oil".to_owned());
                    let is_own = false;
                    let piece = Piece {
                        label,
                        text,
                        is_own,
                    };
                    composer.add(Adding::Piece(piece), window, cx);
                    let near = Nearby {
                        what: Near::Session("gate".to_owned(), Agent::Claude),
                        title: "Mend the gate".to_owned(),
                        detail: String::new(),
                    };
                    composer.mention(&near, window, cx);
                    composer.send(false, cx);
                    assert!(composer.sends.is_some());
                    change(composer, window, cx);
                });
            });
            told.until(|cx| composer.read_with(cx, |composer, _| composer.writing == 0));
            assert!(!sent.get());
        }
        drop((composer, hearing, hub));
        told.end();
    }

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

    #[gpui_kit::test]
    fn the_lists_offer_what_the_running_model_has_and_nothing_else(cx: &mut TestAppContext) {
        let told = Told::new("composer", cx);
        let hub = told.hub.clone();
        let composer = told
            .cx
            .update(|window, cx| cx.new(|cx| Composer::new(hub, window, cx)));
        let picked = Rc::<RefCell<Vec<_>>>::default();
        let heard = picked.clone();
        let _hearing = told.cx.update(|_, cx| {
            cx.subscribe(&composer, move |_, event, _| match event {
                ComposerEvent::Speed(speed) => heard.borrow_mut().push(format!("speed {speed}")),
                ComposerEvent::Effort(effort) => heard.borrow_mut().push(effort.clone()),
                _ => {}
            })
        });
        let model = |key: &str| Model {
            key: key.to_owned(),
            id: format!("claude-{key}-9"),
            name: format!("{} 9", spoken(key)),
            ..Model::default()
        };
        let opus = Model {
            efforts: vec!["low".to_owned(), "high".to_owned()],
            has_ultracode: true,
            speeds: vec![("on".to_owned(), "Fast".to_owned())],
            ..model("opus")
        };
        let running = |model: &str, speed: &str, ultracode: bool| Situation {
            agent: Some(Agent::Claude),
            has_settings: true,
            has_modes: true,
            model: Some(model.to_owned()),
            model_name: Some("Opus 9".to_owned()),
            effort: Some("high".to_owned()),
            speed: Some(speed.to_owned()),
            ultracode,
            ..Situation::default()
        };
        told.cx.update(|window, cx| {
            composer.update(cx, |composer, cx| {
                let models = Some(vec![opus, model("haiku")]);
                let offers = Offers {
                    models,
                    ..Offers::default()
                };
                composer.know(offers, cx);
                composer.meet(running("claude-opus-9[1m]", "", false), cx);
                let shown = |composer: &mut Composer, of, cx: &mut Context<Composer>| {
                    composer.offer(of, cx);
                    let items = &composer.list.as_ref().unwrap().items;
                    let items = items.iter().map(|item| match item.detail.as_str() {
                        "" => item.text.clone(),
                        detail => format!("{}: {detail}", item.text),
                    });
                    items.collect::<Vec<_>>()
                };
                assert_eq!(
                    shown(composer, Listing::Models, cx),
                    ["Opus 9", "Haiku 9", "Fast"]
                );
                composer.list.as_mut().unwrap().at = 2;
                composer.choose(window, cx);
                assert_eq!(
                    shown(composer, Listing::Efforts, cx),
                    ["Low", "High", "Ultracode"]
                );
                composer.list.as_mut().unwrap().at = 2;
                composer.choose(window, cx);
                assert_eq!(composer.model_words().unwrap(), "Opus 9");
                assert_eq!(composer.effort_words().unwrap(), "High");

                composer.meet(running("opus", "on", true), cx);
                assert_eq!(
                    shown(composer, Listing::Models, cx),
                    ["Opus 9", "Haiku 9", "Fast: On"]
                );
                composer.list.as_mut().unwrap().at = 2;
                composer.choose(window, cx);
                assert_eq!(composer.model_words().unwrap(), "Opus 9 · Fast");
                assert_eq!(composer.effort_words().unwrap(), "High · Ultracode");
                let unheard = Situation {
                    has_modes: false,
                    ..running("opus", "on", true)
                };
                composer.meet(unheard, cx);
                assert_eq!(shown(composer, Listing::Models, cx), ["Opus 9", "Haiku 9"]);
                assert_eq!(shown(composer, Listing::Efforts, cx), ["Low", "High"]);

                composer.meet(running("haiku", "", false), cx);
                assert_eq!(shown(composer, Listing::Models, cx), ["Opus 9", "Haiku 9"]);
                assert!(shown(composer, Listing::Efforts, cx).is_empty());

                composer.offers = Offers::default();
                composer.write("/st", window, cx);
                composer.typed(cx);
                assert!(composer.list.is_none());
                let codex = Situation {
                    agent: Some(Agent::Codex),
                    ..Situation::default()
                };
                composer.meet(codex, cx);
                composer.typed(cx);
                let items = &composer.list.as_ref().unwrap().items;
                assert_eq!((items.len(), &*items[0].text), (1, "/status"));
            });
        });
        told.cx.run_until_parked();
        assert_eq!(*picked.borrow(), ["speed on", ULTRACODE, "speed "]);
        drop(composer);
        told.end();
    }

    #[test]
    fn a_place_is_written_the_way_its_agent_reads_it() {
        let (path, claude) = (Path::new("src\\gate.rs"), Some(Agent::Claude));
        assert_eq!(place(claude, path, Some((4, 9))), "@src/gate.rs#4-9 ");
        assert_eq!(place(claude, path, Some((4, 4))), "@src/gate.rs#4 ");
        assert_eq!(
            place(Some(Agent::Codex), path, Some((4, 9))),
            "src/gate.rs:4-9 "
        );
        assert_eq!(
            place(claude, Path::new("my gate.rs"), Some((4, 9))),
            "@\"my gate.rs#4-9\" "
        );
        assert_eq!(quoted(" One\n\nTwo "), "> One\n>\n> Two\n\n");
    }

    #[test]
    fn only_pictures_are_attached_as_pictures() {
        assert!(is_picture(Path::new("a/Shot.PNG")));
        assert!(!is_picture(Path::new("a/shot.svg")));
        assert!(!is_picture(Path::new("notes")));
    }

    #[test]
    fn a_recording_goes_along_only_when_it_is_small_enough() {
        let folder = std::env::temp_dir().join(format!("lattice-media-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let weighing = |name: &str, bytes: u64| {
            let path = folder.join(name);
            fs::File::create(&path).unwrap().set_len(bytes).unwrap();
            is_media(&path)
        };
        assert!(weighing("Gate.PDF", LARGEST_MEDIA));
        assert!(weighing("creak.mp3", 10));
        assert!(!weighing("walk.mp4", LARGEST_MEDIA + 1));
        assert!(!weighing("notes.md", 10));
        assert!(!is_media(&folder.join("missing.wav")));
        fs::remove_dir_all(folder).unwrap();
    }

    struct Talk {
        composer: Entity<Composer>,
        chat: Placed,
    }

    impl Render for Talk {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let chat = self.chat.clone();
            let chat = div()
                .relative()
                .flex_1()
                .on_prepaint(move |place, _, _| chat.set(place));
            let composer = self.composer.clone();
            v_flex().size_full().child(chat).child(composer)
        }
    }

    fn talk(told: &mut Told) -> (Entity<Composer>, Placed) {
        let (hub, chat) = (told.hub.clone(), Placed::default());
        let composer = told.cx.update(|window, cx| {
            cx.new(|cx| {
                let mut composer = Composer::new(hub, window, cx);
                let model = |key: &str| Model {
                    key: key.to_owned(),
                    id: format!("claude-{key}-9"),
                    name: format!("{} 9", spoken(key)),
                    efforts: vec!["low".to_owned(), "high".to_owned()],
                    ..Model::default()
                };
                let models = Some(vec![model("opus"), model("haiku")]);
                let offers = Offers {
                    models,
                    ..Offers::default()
                };
                composer.know(offers, cx);
                let situation = Situation {
                    agent: Some(Agent::Claude),
                    has_settings: true,
                    has_modes: true,
                    model: Some("claude-opus-9".to_owned()),
                    model_name: Some("Opus 9".to_owned()),
                    effort: Some("high".to_owned()),
                    ..Situation::default()
                };
                composer.meet(situation, cx);
                composer
            })
        });
        let shown = told.cx.update(|_, cx| {
            cx.new(|_| Talk {
                composer: composer.clone(),
                chat: chat.clone(),
            })
        });
        told.show(&shown);
        told.cx
            .update(|window, cx| composer.update(cx, |composer, cx| composer.focus(window, cx)));
        told.cx.run_until_parked();
        (composer, chat)
    }

    #[gpui_kit::test]
    fn an_option_opens_over_the_chat_and_moves_nothing(cx: &mut TestAppContext) {
        let mut told = Told::new("options-float", cx);
        let (composer, chat) = talk(&mut told);
        let places = |told: &mut Told| {
            told.cx.run_until_parked();
            let own = composer.read_with(told.cx, |composer, _| composer.bounds.get());
            (chat.get(), own)
        };
        let before = places(&mut told);
        assert!(before.0.size.height > px(0.) && before.1.size.height > px(0.));
        for keys in ["alt-m", "alt-e", "alt-p"] {
            told.cx.simulate_keystrokes(keys);
            assert_eq!(places(&mut told), before, "{keys}");
            let is_open = composer.read_with(told.cx, |composer, _| composer.list.is_some());
            assert!(is_open, "{keys}");
            told.cx.simulate_keystrokes("escape");
            assert_eq!(places(&mut told), before, "{keys}");
        }
        told.cx.simulate_input("/");
        assert_eq!(places(&mut told), before);
        drop(composer);
        told.end();
    }

    #[gpui_kit::test]
    fn an_open_option_follows_the_keys_and_the_mouse(cx: &mut TestAppContext) {
        let mut told = Told::new("options-keys", cx);
        let (composer, chat) = talk(&mut told);
        let picked = Rc::<RefCell<Vec<_>>>::default();
        let heard = picked.clone();
        let hearing = told.cx.update(|_, cx| {
            cx.subscribe(&composer, move |_, event, _| {
                if let ComposerEvent::Effort(effort) = event {
                    heard.borrow_mut().push(effort.clone());
                }
            })
        });
        let open = |told: &mut Told| {
            told.cx.run_until_parked();
            composer.read_with(told.cx, |composer, _| {
                let list = composer.list.as_ref();
                list.map(|list| (list.of, list.at, list.chosen))
            })
        };
        let efforts = |at| Some((Listing::Efforts, at, Some(1)));

        told.cx.simulate_keystrokes("alt-e");
        assert_eq!(open(&mut told), efforts(1));
        told.cx.simulate_keystrokes("up");
        assert_eq!(open(&mut told), efforts(0));
        told.cx.simulate_keystrokes("escape");
        assert_eq!(open(&mut told), None);
        told.cx.simulate_keystrokes("alt-e alt-e");
        assert_eq!(open(&mut told), None);

        let pill = composer.read_with(told.cx, |composer, _| composer.pills[2].get().center());
        told.cx.simulate_click(pill, Modifiers::none());
        assert!(open(&mut told).is_some());
        told.cx.simulate_click(pill, Modifiers::none());
        assert_eq!(open(&mut told), None);
        told.cx.simulate_click(pill, Modifiers::none());
        assert!(open(&mut told).is_some());
        told.cx
            .simulate_click(chat.get().origin + point(px(4.), px(4.)), Modifiers::none());
        assert_eq!(open(&mut told), None);

        told.cx
            .update(|window, cx| composer.update(cx, |composer, cx| composer.focus(window, cx)));
        told.cx.simulate_click(pill, Modifiers::none());
        told.cx.simulate_input("Oil");
        let text = composer.read_with(told.cx, |composer, cx| composer.text(cx));
        assert_eq!(text, "Oil");
        assert!(picked.borrow().is_empty());

        assert_eq!(open(&mut told), None);
        told.cx.simulate_keystrokes("alt-e");
        assert_eq!(open(&mut told), efforts(1));
        told.cx.simulate_keystrokes("up enter");
        assert_eq!(open(&mut told), None);
        assert_eq!(*picked.borrow(), ["low"]);
        drop((composer, hearing));
        told.end();
    }

    #[gpui_kit::test]
    fn without_motion_an_option_is_there_at_once_and_asks_for_no_frames(cx: &mut TestAppContext) {
        let mut told = Told::new("options-still", cx);
        let (composer, _) = talk(&mut told);
        let frames = |told: &mut Told, keys: &str| {
            told.cx.simulate_keystrokes(keys);
            told.cx.run_until_parked();
            told.cx.update(|window, cx| window.simulate_next_frame(cx))
        };
        assert!(frames(&mut told, "alt-e") > 0);
        told.cx
            .update(|_, cx| motion::set(Motion::Off, WorkingMark::Lap, cx));
        told.cx.simulate_keystrokes("escape");
        for _ in 0..3 {
            told.cx.run_until_parked();
            told.cx.update(|window, cx| window.simulate_next_frame(cx));
        }
        for keys in ["alt-e", "up", "escape", "alt-m", "alt-m"] {
            assert_eq!(frames(&mut told, keys), 0, "{keys}");
        }
        assert!(composer.read_with(told.cx, |composer, _| composer.gone.is_none()));
        drop(composer);
        told.end();
    }
}
