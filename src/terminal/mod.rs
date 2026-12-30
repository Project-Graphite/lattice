mod draft;
#[cfg(windows)]
mod early;
mod element;
mod find;
pub use find::{Find, NextCommand, PreviousCommand};
mod held;
mod history;
#[cfg_attr(target_os = "linux", path = "../linux/kept.rs")]
mod kept;
mod keys;
mod links;
mod marks;
mod noted;
mod problems;
mod question;
mod shells;
mod tags;

use crate::agents::Agent;
use crate::agents::launch::powershell_quoted;
use crate::agents::terminal_state::{Told, read};
use crate::keeper::Keeper;
use crate::live::Activity;
use crate::scripts::Script;
use crate::settings::{Settings, TerminalCursor};
use crate::system::{self, end_if_it_stays, has_children};
use crate::wsl;
pub use draft::Unsent;
pub use element::TerminalElement;
#[cfg(windows)]
pub use kept::is_an_agents;
pub use kept::{has_arrived, holds, left_behind};
pub use noted::{Reached, TabNote};
pub use question::Question;
pub use shells::tagged;

use crate::mailbox::Mailbox;
use crate::theme::ink;
use crate::trusting::Answers;
use crate::ui::asker::About;
use crate::ui::autoscroll::{self, Autoscroll, Autoscrolls, autoscrolled};
use crate::ui::list::List;
use alacritty_terminal::Term;
use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, EventLoopSender, Msg};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Boundary, Column, Line, Point as GridPoint, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::{Config, Osc52, TermMode};
use alacritty_terminal::tty::{self, Options, Shell};
#[cfg(test)]
use alacritty_terminal::vte::ansi::Processor;
use alacritty_terminal::vte::ansi::{self, CursorShape, Rgb};
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

pub static LIVES_ON: AtomicBool = AtomicBool::new(false);

#[derive(Clone, Default)]
pub struct Launch {
    pub program: String,
    pub args: Vec<String>,
    pub cwd: Option<PathBuf>,
    pub env: HashMap<String, String>,
    pub image_paste: &'static [u8],
}

#[derive(Clone, Default)]
pub struct Back {
    pub id: String,
    #[cfg_attr(target_os = "linux", allow(dead_code))]
    pub launch: Launch,
    pub cwd: Option<PathBuf>,
    pub script: Option<Script>,
    pub tab: TabNote,
}

pub fn look_behind(keeper: Keeper) -> Receiver<Vec<Back>> {
    let (told, behind) = channel();
    for look in left_behind(&keeper) {
        let told = told.clone();
        std::thread::spawn(move || told.send(look()));
    }
    behind
}

#[derive(Clone)]
struct Listener {
    events: Mailbox<Event>,
    woken: Arc<AtomicBool>,
}

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        if !matches!(event, Event::Wakeup) || !self.woken.swap(true, Ordering::AcqRel) {
            self.events.send(event);
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct GridSize {
    columns: usize,
    lines: usize,
    cell: Size<Pixels>,
}

impl GridSize {
    fn window_size(self) -> WindowSize {
        WindowSize {
            num_lines: self.lines as u16,
            num_cols: self.columns as u16,
            cell_width: f32::from(self.cell.width).round() as u16,
            cell_height: f32::from(self.cell.height).round() as u16,
        }
    }
}

impl Dimensions for GridSize {
    fn total_lines(&self) -> usize {
        self.lines
    }

    fn screen_lines(&self) -> usize {
        self.lines
    }

    fn columns(&self) -> usize {
        self.columns
    }
}

#[derive(Clone)]
pub enum TerminalEvent {
    TitleChanged,
    Bell,
    Exited,
    Held,
    Written,
    OpenUrl(String),
    OpenFile(PathBuf, Option<(u32, u32)>),
    Offered(Point<Pixels>, Box<TerminalEvent>),
    Asked(About),
    #[cfg(windows)]
    Standing,
    #[cfg(windows)]
    Missing,
    Failed(String),
}

#[derive(Clone, PartialEq)]
enum Target {
    Url(String),
    File(PathBuf, Option<(u32, u32)>),
}

type Link = (GridPoint, GridPoint, Target);

impl Target {
    fn opens(self) -> TerminalEvent {
        match self {
            Self::Url(url) => TerminalEvent::OpenUrl(url),
            Self::File(path, position) => TerminalEvent::OpenFile(path, position),
        }
    }
}

fn found(names: &links::Names) -> Option<Link> {
    let (start, end, path, position) = names.file()?;
    let target = if !links::is_out_of_reach(&path) && path.is_file() {
        Target::File(path, position)
    } else {
        Target::Url(path.display().to_string())
    };
    Some((start, end, target))
}

#[cfg(test)]
struct Replay {
    parser: Processor,
    columns: usize,
    lines: usize,
}

pub struct Terminal {
    term: Arc<FairMutex<Term<Listener>>>,
    sender: Option<EventLoopSender>,
    kept: Option<kept::Keeping>,
    began: Instant,
    ran: Option<Duration>,
    #[cfg(test)]
    replay: Option<Replay>,
    launch: Launch,
    size: GridSize,
    bounds: Bounds<Pixels>,
    focus: FocusHandle,
    title: Option<String>,
    exit_code: Option<i32>,
    stopped: bool,
    pid: Option<u32>,
    tells: Option<PathBuf>,
    marked: Option<String>,
    chosen: Option<draft::Chosen>,
    selecting: bool,
    scroll_pixels: Pixels,
    history: history::History,
    autoscroll: Option<Autoscroll>,
    pressed: Option<MouseButton>,
    pointed: Option<GridPoint>,
    in_front: bool,
    watching: Option<(AnyWindowHandle, [Subscription; 3])>,
    hovered_link: Option<(GridPoint, GridPoint, Target)>,
    looked_at: Option<(links::Names, Task<()>)>,
    font_size: Pixels,
    line_spacing: f32,
    _events: Option<Task<()>>,
    pub typed: bool,
    pub by_hand: bool,
    pub sent: bool,
    drafted: bool,
    wrote: bool,
    held: Option<held::Held>,
    finder: Option<find::Finder>,
    commands: VecDeque<String>,
    folder: Option<PathBuf>,
    tags: tags::Tags,
    problems: Option<(Entity<List>, Subscription)>,
    early: RefCell<Vec<u8>>,
    _listing: Option<Task<()>>,
    _starting: Option<Task<()>>,
}

impl EventEmitter<TerminalEvent> for Terminal {}

#[cfg(test)]
impl Terminal {
    pub fn replay(
        (columns, lines): (usize, usize),
        settings: &Settings,
        cx: &mut App,
    ) -> Entity<Self> {
        cx.new(|cx| {
            let term = screen(listener(), settings);
            let mut this = Self::new(term, Launch::default(), settings, cx);
            this.replay = Some(Replay {
                parser: Processor::new(),
                columns,
                lines,
            });
            this.exit_code = Some(0);
            this
        })
    }

    pub fn feed(&mut self, bytes: &[u8], cx: &mut Context<Self>) {
        let mut term = self.term.lock();
        if let Some(replay) = &mut self.replay {
            term.resize(GridSize {
                columns: replay.columns,
                lines: replay.lines,
                ..self.size
            });
            replay.parser.advance(&mut *term, bytes);
            term.resize(self.size);
        } else {
            <Processor>::new().advance(&mut *term, bytes);
        }
        cx.notify();
    }
}

impl Focusable for Terminal {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

fn listener() -> Listener {
    Listener {
        events: Mailbox::new(),
        woken: Arc::default(),
    }
}

pub fn config(history: usize, cursor: TerminalCursor) -> Config {
    Config {
        scrolling_history: history,
        osc52: Osc52::OnlyCopy,
        default_cursor_style: ansi::CursorStyle {
            shape: match cursor {
                TerminalCursor::Block => CursorShape::Block,
                TerminalCursor::Bar => CursorShape::Beam,
                TerminalCursor::Underline => CursorShape::Underline,
            },
            blinking: false,
        },
        ..Config::default()
    }
}

fn screen(listener: Listener, settings: &Settings) -> Arc<FairMutex<Term<Listener>>> {
    Arc::new(FairMutex::new(Term::new(
        config(settings.terminal_history, settings.terminal_cursor),
        &FIRST_SIZE,
        listener,
    )))
}

fn text_of<T>(term: &Term<T>, first: Line, last: Line) -> String {
    term.bounds_to_string(
        GridPoint::new(first, Column(0)),
        GridPoint::new(last, term.last_column()),
    )
}

fn code(button: MouseButton) -> u8 {
    match button {
        MouseButton::Right => 2,
        _ => 0,
    }
}

const FIRST_SIZE: GridSize = GridSize {
    columns: 120,
    lines: 32,
    cell: gpui_kit::size(px(8.), px(16.)),
};

const LINES_READ: i32 = 600;
const BOTTOM_LINES: usize = 12;

fn tail(text: &str, most: usize) -> String {
    let lines = text.trim_end().lines().collect::<Vec<_>>();
    lines[lines.len().saturating_sub(most)..].join("\n")
}

fn shell_name(program: &str) -> Option<String> {
    let name = Path::new(program).file_stem()?;
    Some(name.to_string_lossy().to_lowercase())
}

fn quoted(path: &Path, program: &str) -> String {
    match shell_name(program).as_deref() {
        Some("wsl") => format!("'{}'", wsl::inside(path).replace('\'', r"'\''")),
        Some("powershell" | "pwsh") => powershell_quoted(&path.to_string_lossy()),
        _ if cfg!(windows) => format!("\"{}\"", path.display()),
        _ => system::quoted(&path.to_string_lossy()),
    }
}

fn run(
    pty: tty::Pty,
    term: Arc<FairMutex<Term<Listener>>>,
    listener: Listener,
) -> std::io::Result<(EventLoopSender, Option<u32>)> {
    #[cfg(windows)]
    let pid = pty.child_watcher().pid().map(|pid| pid.get());
    #[cfg(unix)]
    let pid = Some(pty.child().id());
    #[cfg(windows)]
    let pty = early::Early(pty);
    let event_loop = EventLoop::new(term, listener, pty, true, false)?;
    let sender = event_loop.channel();
    event_loop.spawn();
    Ok((sender, pid))
}

impl Launch {
    fn check_folder(&self) -> std::io::Result<()> {
        match self.cwd.as_ref().filter(|cwd| !cwd.is_dir()) {
            Some(cwd) => Err(std::io::Error::other(format!(
                "{} no longer exists",
                cwd.display()
            ))),
            None => Ok(()),
        }
    }

    fn environment(&self) -> HashMap<String, String> {
        let mut env = self.env.clone();
        env.extend(
            [
                ("TERM", "xterm-256color"),
                ("COLORTERM", "truecolor"),
                ("TERM_PROGRAM", "Lattice"),
            ]
            .map(|(name, value)| (name.to_owned(), value.to_owned())),
        );
        env
    }

    fn start(&self) -> std::io::Result<tty::Pty> {
        self.check_folder()?;
        tty::new(
            &Options {
                shell: Some(Shell::new(self.program.clone(), self.args.clone())),
                working_directory: self.cwd.clone(),
                drain_on_exit: true,
                env: self.environment(),
                #[cfg(windows)]
                escape_args: true,
            },
            FIRST_SIZE.window_size(),
            0,
        )
    }
}

impl Terminal {
    pub fn open(
        launch: Launch,
        settings: &Settings,
        cx: &mut App,
    ) -> std::io::Result<Entity<Self>> {
        Self::attach(launch.start()?, launch, settings, cx)
    }

    pub fn open_after(
        answers: Option<Answers>,
        launch: Launch,
        settings: &Settings,
        cx: &mut App,
    ) -> std::io::Result<Entity<Self>> {
        let Some(answers) = answers else {
            return Self::open(launch, settings, cx);
        };
        launch.check_folder()?;
        let listener = listener();
        let term = screen(listener.clone(), settings);
        let saved = cx.background_spawn(async move { answers.save() });
        Ok(cx.new(|cx| {
            let mut this = Self::new(term, launch, settings, cx);
            this._events = Some(Self::listen(listener.clone(), cx));
            this._starting = Some(cx.spawn(async move |this, cx| {
                saved.await;
                this.update(cx, |this: &mut Self, cx| {
                    if !this.stopped {
                        let early = this.early.take();
                        this.start_here(listener, early, cx);
                    }
                })
                .ok();
            }));
            this
        }))
    }

    fn start_here(&mut self, listener: Listener, early: Vec<u8>, cx: &mut Context<Self>) {
        let started = self
            .launch
            .start()
            .and_then(|pty| run(pty, self.term.clone(), listener));
        match started {
            Ok((sender, pid)) => {
                self.sender = Some(sender);
                self.pid = pid;
                self.began = Instant::now();
                let size = std::mem::replace(&mut self.size, FIRST_SIZE);
                self.resize(size);
                if !early.is_empty() {
                    self.write(early);
                }
            }
            Err(problem) => cx.emit(TerminalEvent::Failed(problem.to_string())),
        }
    }

    fn attach(
        pty: tty::Pty,
        launch: Launch,
        settings: &Settings,
        cx: &mut App,
    ) -> std::io::Result<Entity<Self>> {
        let listener = listener();
        let term = screen(listener.clone(), settings);
        let (sender, pid) = run(pty, term.clone(), listener.clone())?;
        Ok(cx.new(|cx| {
            let mut this = Self::new(term, launch, settings, cx);
            this._events = Some(Self::listen(listener, cx));
            this.sender = Some(sender);
            this.pid = pid;
            this
        }))
    }

    fn new(
        term: Arc<FairMutex<Term<Listener>>>,
        launch: Launch,
        settings: &Settings,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            history: history::History::new(term.clone()),
            autoscroll: None,
            term,
            sender: None,
            kept: None,
            began: Instant::now(),
            ran: None,
            #[cfg(test)]
            replay: None,
            tags: tags::Tags::new(&launch),
            problems: None,
            early: RefCell::default(),
            _listing: None,
            _starting: None,
            launch,
            size: FIRST_SIZE,
            bounds: Bounds::default(),
            focus: cx.focus_handle().tab_stop(true),
            title: None,
            exit_code: None,
            stopped: false,
            pid: None,
            tells: None,
            marked: None,
            chosen: None,
            selecting: false,
            scroll_pixels: px(0.),
            pressed: None,
            pointed: None,
            in_front: false,
            watching: None,
            hovered_link: None,
            looked_at: None,
            font_size: px(settings.terminal_font_size),
            line_spacing: settings.terminal_line_spacing,
            _events: None,
            typed: false,
            by_hand: false,
            sent: false,
            drafted: false,
            wrote: false,
            held: None,
            finder: None,
            commands: VecDeque::new(),
            folder: None,
        }
    }

    fn listen(listener: Listener, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            loop {
                let events = listener.events.receive().await;
                listener.woken.store(false, Ordering::Release);
                let handled = this.update(cx, |this, cx| {
                    for event in events {
                        this.handle(event, cx);
                    }
                    this.tags.notice(&this.term.lock());
                    this.note();
                    this.find_in_new_output(cx);
                    cx.notify();
                });
                if handled.is_err() {
                    break;
                }
            }
        })
    }

    fn handle(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::Title(title) => {
                self.title = Some(title);
                cx.emit(TerminalEvent::TitleChanged);
            }
            Event::ResetTitle => {
                self.title = None;
                cx.emit(TerminalEvent::TitleChanged);
            }
            Event::ClipboardStore(_, text) => {
                cx.write_to_clipboard(ClipboardItem::new_string(text))
            }
            Event::ColorRequest(..) | Event::PtyWrite(_) | Event::TextAreaSizeRequest(_)
                if self.kept.is_some() => {}
            Event::ColorRequest(index, format) => {
                let color = Rgba::from(element::indexed_color(index, ink(cx)));
                let channel = |value: f32| (value * 255.).round() as u8;
                self.write(
                    format(Rgb {
                        r: channel(color.r),
                        g: channel(color.g),
                        b: channel(color.b),
                    })
                    .into_bytes(),
                );
            }
            Event::PtyWrite(text) => self.write(text.into_bytes()),
            Event::TextAreaSizeRequest(format) => {
                self.write(format(self.size.window_size()).into_bytes());
            }
            Event::Bell => cx.emit(TerminalEvent::Bell),
            Event::ChildExit(status) if !self.stopped => {
                self.has_ended(status.code().unwrap_or_default(), cx);
            }
            Event::Exit if self.exit_code.is_none() => self.has_ended(0, cx),
            _ => {}
        }
    }

    fn has_ended(&mut self, code: i32, cx: &mut Context<Self>) {
        self.exit_code = Some(code);
        self.ran.get_or_insert_with(|| self.began.elapsed());
        cx.emit(TerminalEvent::Exited);
    }

    pub fn ran(&self) -> Duration {
        self.ran.unwrap_or_else(|| self.began.elapsed())
    }

    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    pub fn exit_code(&self) -> Option<i32> {
        self.exit_code
    }

    pub fn was_stopped(&self) -> bool {
        self.stopped
    }

    pub fn stop(&mut self, cx: &mut Context<Self>) {
        if self.exit_code.is_none() {
            match &self.kept {
                Some(kept) => kept.stop(),
                None => self.end(),
            }
            self.stopped = true;
            self.has_ended(1, cx);
            cx.notify();
        }
    }

    pub fn last_lines(&self, most: usize) -> String {
        let term = self.term.lock();
        let last = term.bottommost_line();
        let first = term.topmost_line().max(last - LINES_READ);
        tail(&text_of(&term, first, last), most)
    }

    pub fn printed(&self, most: usize) -> String {
        let term = self.term.lock();
        let end = GridPoint::new(term.bottommost_line(), term.last_column());
        let draft = self.tags.draft(&term);
        let end = draft.map_or(end, |draft| draft.sub(&*term, Boundary::Grid, 1));
        let first = term.topmost_line().max(end.line - LINES_READ);
        tail(
            &term.bounds_to_string(GridPoint::new(first, Column(0)), end),
            most,
        )
    }

    pub fn is_in_wsl(&self) -> bool {
        self.launch.program == "wsl.exe"
    }

    pub fn is_busy(&self) -> bool {
        self.exit_code.is_none() && (self.is_returning() || self.pid.is_some_and(has_children))
    }

    pub fn is_returning(&self) -> bool {
        self.kept.as_ref().is_some_and(kept::Keeping::is_returning)
    }

    pub fn follow(&mut self, settings: &Settings, cx: &mut Context<Self>) {
        self.font_size = px(settings.terminal_font_size);
        self.line_spacing = settings.terminal_line_spacing;
        let config = config(settings.terminal_history, settings.terminal_cursor);
        self.term.lock().set_options(config);
        if let Some(kept) = &mut self.kept {
            kept.follow(settings, ink(cx));
        }
        self.find_again(cx);
        cx.notify();
    }

    pub fn write(&self, bytes: impl Into<Cow<'static, [u8]>>) {
        if self.exit_code.is_some() {
            return;
        }
        if let Some(kept) = &self.kept {
            kept.write(&bytes.into());
        } else if let Some(sender) = &self.sender {
            let _ = sender.send(Msg::Input(bytes.into()));
        } else {
            self.early.borrow_mut().extend_from_slice(&bytes.into());
        }
    }

    fn type_text(&mut self, bytes: impl Into<Cow<'static, [u8]>>, cx: &mut Context<Self>) {
        let mut term = self.term.lock();
        term.scroll_display(Scroll::Bottom);
        term.selection = None;
        drop(term);
        self.chosen = None;
        self.typed = true;
        self.by_hand = true;
        self.write(bytes);
        cx.notify();
    }

    pub fn send(&mut self) {
        self.send_with(b"\r".as_slice());
    }

    pub fn send_with(&mut self, keys: impl Into<Cow<'static, [u8]>>) {
        self.sent = true;
        (self.drafted, self.wrote) = (false, false);
        self.write(keys);
    }

    pub fn paste_text(&mut self, text: &str, cx: &mut Context<Self>) {
        if self.keep(&text.replace("\r\n", "\n").replace('\r', "\n"), cx) {
            return;
        }
        self.drafted = true;
        let text = text.replace("\r\n", "\r").replace('\n', "\r");
        let bytes = if self.takes_a_paste() {
            format!("\x1b[200~{}\x1b[201~", text.replace('\x1b', "")).into_bytes()
        } else {
            text.into_bytes()
        };
        self.type_text(bytes, cx);
    }

    pub fn insert(&mut self, code: &str, cx: &mut Context<Self>) -> bool {
        let code = code.trim_end().replace("\r\n", "\n");
        if self.takes_a_paste() {
            let is_kept = |letter: &char| !letter.is_control() || matches!(letter, '\n' | '\t');
            self.paste_text(&code.chars().filter(is_kept).collect::<String>(), cx);
            return true;
        }
        if code.contains('\n') && !(self.tags.adds_lines && self.can_run()) {
            return false;
        }
        let lines = code.lines().map(|line| line.replace(char::is_control, " "));
        let typed = lines
            .collect::<Vec<_>>()
            .join("\x1b[13;28;13;1;16;1_\x1b[13;28;13;0;16;1_");
        self.drafted = true;
        self.type_text(typed.into_bytes(), cx);
        true
    }

    fn paste(&mut self, cx: &mut Context<Self>) {
        let Some(item) = cx.read_from_clipboard() else {
            return;
        };
        self.wrote = true;
        let erased = self.erase_chosen();
        if !erased.is_empty() {
            self.type_text(erased.into_bytes(), cx);
        }
        match item.text() {
            Some(text) if !text.is_empty() => self.paste_text(&text, cx),
            _ if self.keep("", cx) => {}
            _ => self.type_text(self.launch.image_paste, cx),
        }
    }

    pub fn selection(&self) -> Option<String> {
        self.term.lock().selection_to_string()
    }

    fn copy(&mut self, cx: &mut Context<Self>) -> bool {
        let mut term = self.term.lock();
        let text = term.selection_to_string().filter(|text| !text.is_empty());
        term.selection = None;
        drop(term);
        cx.notify();
        text.map(|text| cx.write_to_clipboard(ClipboardItem::new_string(text)))
            .is_some()
    }

    #[cfg(all(test, windows))]
    pub fn leave_behind(&mut self) {
        self.kept.take().unwrap().let_go();
    }

    pub fn pid(&self) -> Option<u32> {
        self.pid
    }

    pub fn seen(&self, path: &Path) -> String {
        if self.launch.program == "wsl.exe" {
            wsl::inside(path)
        } else {
            path.to_string_lossy().replace('\\', "/")
        }
    }

    pub fn env(&self, name: &str) -> Option<&str> {
        self.launch.env.get(name).map(String::as_str)
    }

    pub fn args(&self) -> &[String] {
        &self.launch.args
    }

    pub fn tells_in(&mut self, file: PathBuf) {
        self.tells = Some(file);
    }

    pub fn told(&self) -> Option<Told> {
        read(self.tells.as_deref()?)
    }

    pub fn seems(&self, agent: Agent) -> Option<Activity> {
        if self.exit_code.is_some() {
            return None;
        }
        if let Some(activity) = self.told().and_then(|told| told.activity) {
            let asks = activity == Activity::Working
                && self.last_lines(BOTTOM_LINES).contains("↑/↓ Navigate");
            return Some(if asks { Activity::NeedsYou } else { activity });
        }
        let title = self.title().unwrap_or_default();
        let spins = |letter: char| ('\u{2800}'..='\u{28ff}').contains(&letter);
        match agent {
            Agent::Claude => {
                let bottom = self.last_lines(BOTTOM_LINES).to_lowercase();
                let waits = |line: &str| line.contains("esc to ") && !line.contains("interrupt");
                bottom.lines().any(waits).then_some(Activity::NeedsYou)
            }
            _ if title.starts_with("[ ! ]") || title.starts_with("[ . ]") => {
                Some(Activity::NeedsYou)
            }
            _ if title.starts_with(spins) || self.last_lines(BOTTOM_LINES).contains("esc to ") => {
                Some(Activity::Working)
            }
            _ => Some(Activity::Idle),
        }
    }

    pub fn takes_a_paste(&self) -> bool {
        self.mode().contains(TermMode::BRACKETED_PASTE)
    }

    fn mode(&self) -> TermMode {
        if self.exit_code.is_some() {
            TermMode::empty()
        } else {
            *self.term.lock().mode()
        }
    }

    fn resize(&mut self, size: GridSize) {
        if size != self.size {
            self.size = size;
            if let Some(kept) = self.kept.as_ref().filter(|_| !self.is_lost()) {
                return kept.resize(size.window_size());
            }
            self.term.lock().resize(size);
            if let Some(sender) = &self.sender {
                let _ = sender.send(Msg::Resize(size.window_size()));
            }
        }
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let modifiers = keystroke.modifiers;
        let shortcut = modifiers.control && !modifiers.alt && !modifiers.platform;
        match keystroke.key.as_str() {
            _ if self.exit_code.is_none() && self.edit_chosen(keystroke, cx) => {}
            "c" if shortcut && (modifiers.shift || self.has_selection()) => {
                self.copy(cx);
            }
            "v" if shortcut => self.paste(cx),
            "insert" if modifiers.shift => self.paste(cx),
            "pageup" | "pagedown" if modifiers.shift => {
                self.term
                    .lock()
                    .scroll_display(if keystroke.key == "pageup" {
                        Scroll::PageUp
                    } else {
                        Scroll::PageDown
                    });
                cx.notify();
            }
            _ if self.keep_key(keystroke, cx) => {}
            _ if self.exit_code.is_some() => return,
            _ => {
                let Some(bytes) = keys::escape_sequence(keystroke, self.mode()) else {
                    return;
                };
                if keystroke.key == "enter" && !self.in_full_screen() {
                    self.note_command();
                }
                if *bytes == *b"\r" {
                    let is_filled = self.unsent().is_some();
                    let drafted = std::mem::take(&mut self.drafted);
                    self.sent |= drafted || is_filled;
                    if std::mem::take(&mut self.wrote)
                        && (is_filled || drafted && !self.has_prompt())
                    {
                        cx.emit(TerminalEvent::Written);
                    }
                } else if self.has_prompt() {
                    self.drafted = false;
                }
                self.type_text(bytes, cx);
            }
        }
        cx.stop_propagation();
        window.prevent_default();
    }

    fn has_selection(&self) -> bool {
        self.term
            .lock()
            .selection
            .as_ref()
            .is_some_and(|selection| !selection.is_empty())
    }

    fn grid_point(
        &self,
        position: Point<Pixels>,
        term: &Term<Listener>,
        display_offset: usize,
    ) -> (GridPoint, Side) {
        let local = position - self.bounds.origin;
        let x = (local.x / self.size.cell.width).max(0.);
        let column = (x as usize).min(term.columns() - 1);
        let row = ((local.y / self.size.cell.height).max(0.) as usize).min(term.screen_lines() - 1);
        let side = if x.fract() > 0.5 || x as usize >= term.columns() {
            Side::Right
        } else {
            Side::Left
        };
        (
            GridPoint::new(Line(row as i32 - display_offset as i32), Column(column)),
            side,
        )
    }

    fn watch_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let handle = window.window_handle();
        if self
            .watching
            .as_ref()
            .is_none_or(|(watched, _)| *watched != handle)
        {
            self.watching = Some((
                handle,
                [
                    cx.on_focus(&self.focus, window, Self::tell_focus),
                    cx.on_blur(&self.focus, window, Self::tell_focus),
                    cx.observe_window_activation(window, Self::tell_focus),
                ],
            ));
            self.tell_focus(window, cx);
        }
    }

    fn tell_focus(&mut self, window: &mut Window, _: &mut Context<Self>) {
        let in_front = window.is_window_active() && self.focus.is_focused(window);
        if in_front != self.in_front {
            self.in_front = in_front;
            if self.mode().contains(TermMode::FOCUS_IN_OUT) {
                self.write(if in_front { b"\x1b[I" } else { b"\x1b[O" }.as_slice());
            }
        }
    }

    fn report_mouse(
        &mut self,
        button: u8,
        pressed: bool,
        position: Point<Pixels>,
        modifiers: Modifiers,
    ) {
        let mode = self.mode();
        let (point, _) = self.grid_point(position, &self.term.lock(), 0);
        self.pointed = Some(point);
        let button = button
            + if modifiers.shift { 4 } else { 0 }
            + if modifiers.alt { 8 } else { 0 }
            + if modifiers.control { 16 } else { 0 };
        let (column, row) = (point.column.0 + 1, point.line.0 + 1);
        if mode.contains(TermMode::SGR_MOUSE) {
            let suffix = if pressed { 'M' } else { 'm' };
            self.write(format!("\x1b[<{button};{column};{row}{suffix}").into_bytes());
        } else if column < 223 && row < 223 {
            let button = if pressed { button } else { 3 };
            self.write(vec![
                0x1b,
                b'[',
                b'M',
                32 + button,
                32 + column as u8,
                32 + row as u8,
            ]);
        }
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.chosen = None;
        if event.modifiers.control
            && let Some((_, _, target)) = self.hovered_link.clone()
        {
            cx.emit(match event.button {
                MouseButton::Right => {
                    TerminalEvent::Offered(event.position, Box::new(target.opens()))
                }
                _ => target.opens(),
            });
            return;
        }
        if event.button == MouseButton::Middle {
            let turns = TermMode::MOUSE_MODE | TermMode::ALT_SCREEN;
            if self.mode().intersects(turns) || !self.history.is_empty() {
                self.autoscroll = Some(Autoscroll::new(event.position, window, cx));
                cx.notify();
            }
            return;
        }
        if self.mode().intersects(TermMode::MOUSE_MODE) && !event.modifiers.shift {
            self.pressed = Some(event.button);
            self.report_mouse(code(event.button), true, event.position, event.modifiers);
            return;
        }
        match event.button {
            MouseButton::Left => {
                let mut term = self.term.lock();
                let offset = term.grid().display_offset();
                let (point, side) = self.grid_point(event.position, &term, offset);
                let kind = match event.click_count {
                    1 => SelectionType::Simple,
                    2 => SelectionType::Semantic,
                    _ => SelectionType::Lines,
                };
                term.selection = Some(Selection::new(kind, point, side));
                drop(term);
                self.selecting = true;
                cx.notify();
            }
            MouseButton::Right if !self.copy(cx) => self.offer_or_paste(event.position, cx),
            _ => {}
        }
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if self.selecting {
            let mut term = self.term.lock();
            if event.position.y < self.bounds.top() {
                term.scroll_display(Scroll::Delta(1));
            } else if event.position.y > self.bounds.bottom() {
                term.scroll_display(Scroll::Delta(-1));
            }
            let offset = term.grid().display_offset();
            let (point, side) = self.grid_point(event.position, &term, offset);
            if let Some(selection) = &mut term.selection {
                selection.update(point, side);
            }
            drop(term);
            cx.notify();
            return;
        }
        if !self.bounds.contains(&event.position) {
            return;
        }
        let mode = self.mode();
        let reported = match self.pressed {
            Some(button) if mode.intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION) => {
                Some(32 + code(button))
            }
            None if mode.contains(TermMode::MOUSE_MOTION) => Some(35),
            _ => None,
        };
        if let Some(code) = reported {
            let (point, _) = self.grid_point(event.position, &self.term.lock(), 0);
            if self.pointed != Some(point) {
                self.report_mouse(code, true, event.position, event.modifiers);
            }
        }
        let (link, names) = if event.modifiers.control {
            self.named_at(event.position)
        } else {
            (None, None)
        };
        match names {
            Some(names) => self.look_for_file(names, cx),
            None => {
                self.looked_at = None;
                self.hover(link, cx);
            }
        }
    }

    fn named_at(&self, position: Point<Pixels>) -> (Option<Link>, Option<links::Names>) {
        let term = self.term.lock();
        let (point, _) = self.grid_point(position, &term, term.grid().display_offset());
        match links::link_at(&term, point) {
            Some((start, end, url)) => (Some((start, end, Target::Url(url))), None),
            None => {
                let reported = self.tags.folder_above(&term, point.line);
                let folder = reported.as_ref().or(self.launch.cwd.as_ref());
                (
                    None,
                    links::names_at(&term, point, folder.map(PathBuf::as_path)),
                )
            }
        }
    }

    fn offer_or_paste(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let offer = move |(_, _, target): Link, cx: &mut Context<Self>| {
            cx.emit(TerminalEvent::Offered(at, Box::new(target.opens())));
        };
        match self.named_at(at) {
            (Some(link), _) => offer(link, cx),
            (None, None) => self.paste(cx),
            (None, Some(names)) => {
                let looking = cx.background_spawn(async move { found(&names) });
                cx.spawn(async move |this, cx| {
                    let found = looking.await;
                    this.update(cx, |this, cx| match found {
                        Some(link) => offer(link, cx),
                        None => this.paste(cx),
                    })
                    .ok();
                })
                .detach();
            }
        }
    }

    fn hover(&mut self, link: Option<Link>, cx: &mut Context<Self>) {
        if link != self.hovered_link {
            self.hovered_link = link;
            cx.notify();
        }
    }

    fn look_for_file(&mut self, names: links::Names, cx: &mut Context<Self>) {
        if self
            .looked_at
            .as_ref()
            .is_some_and(|(known, _)| *known == names)
        {
            return;
        }
        let looked = names.clone();
        let looking = cx.background_spawn(async move { found(&looked) });
        let telling = cx.spawn(async move |this, cx| {
            let found = looking.await;
            this.update(cx, |this, cx| this.hover(found, cx)).ok();
        });
        self.looked_at = Some((names, telling));
    }

    fn mouse_up(&mut self, event: &MouseUpEvent, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.selecting) && !self.has_selection() {
            self.keep("", cx);
        }
        if let Some(button) = self.pressed.take() {
            self.report_mouse(code(button), false, event.position, event.modifiers);
        }
        cx.notify();
    }

    fn scroll(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        let moved = event.delta.pixel_delta(self.size.cell.height);
        self.scroll_pixels += if event.modifiers.shift {
            moved.x
        } else {
            moved.y
        };
        let lines = (self.scroll_pixels / self.size.cell.height) as i32;
        if lines == 0 {
            return;
        }
        self.scroll_pixels -= self.size.cell.height * lines as f32;
        let mode = self.mode();
        if mode.intersects(TermMode::MOUSE_MODE) && !event.modifiers.shift {
            let button = if lines > 0 { 64 } else { 65 };
            self.report_mouse(button, true, event.position, event.modifiers);
        } else if mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL) {
            let arrow = match (lines > 0, mode.contains(TermMode::APP_CURSOR)) {
                (true, true) => "\x1bOA",
                (true, false) => "\x1b[A",
                (false, true) => "\x1bOB",
                (false, false) => "\x1b[B",
            };
            self.write(arrow.repeat(lines.unsigned_abs() as usize).into_bytes());
        } else {
            self.term.lock().scroll_display(Scroll::Delta(lines));
            cx.notify();
        }
    }

    fn autoscroll_by(&mut self, moved: Pixels, cx: &mut Context<Self>) {
        let Some(position) = self.autoscroll.as_ref().map(|autoscroll| autoscroll.from) else {
            return;
        };
        let lines_a_turn = if self.mode().intersects(TermMode::MOUSE_MODE) {
            3.
        } else {
            1.
        };
        let delta = ScrollDelta::Pixels(point(px(0.), -moved / lines_a_turn));
        self.scroll(
            &ScrollEvent {
                position,
                delta,
                ..Default::default()
            },
            cx,
        );
    }

    fn drop_files(&mut self, paths: &ExternalPaths, cx: &mut Context<Self>) {
        let text = paths
            .paths()
            .iter()
            .map(|path| quoted(path, &self.launch.program))
            .collect::<Vec<_>>()
            .join(" ");
        self.paste_text(&text, cx);
    }

    #[cfg(test)]
    pub fn screen_text(&self) -> String {
        let term = self.term.lock();
        text_of(&term, term.topmost_line(), term.bottommost_line())
    }
}

impl Terminal {
    fn end(&self) {
        if let Some(kept) = &self.kept {
            return kept.end();
        }
        if let Some(pid) = self.pid.filter(|_| self.exit_code.is_none()) {
            end_if_it_stays(pid);
        }
        if let Some(sender) = &self.sender {
            let _ = sender.send(Msg::Shutdown);
        }
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let lives_on = LIVES_ON.load(Ordering::Relaxed) || std::thread::panicking();
        match &self.kept {
            Some(kept) if lives_on => kept.let_go(),
            _ => self.end(),
        }
    }
}

impl EntityInputHandler for Terminal {
    fn text_for_range(
        &mut self,
        _: std::ops::Range<usize>,
        _: &mut Option<std::ops::Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        self.marked.clone()
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let end = self
            .marked
            .as_ref()
            .map_or(0, |text| text.encode_utf16().count());
        Some(UTF16Selection {
            range: end..end,
            reversed: false,
        })
    }

    fn marked_text_range(
        &self,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<std::ops::Range<usize>> {
        self.marked
            .as_ref()
            .map(|text| 0..text.encode_utf16().count())
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        _: Option<std::ops::Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked = None;
        if !text.is_empty() && !self.keep(text, cx) {
            self.drafted = true;
            self.wrote |= self.has_prompt();
            let typed = self.erase_chosen() + text;
            self.type_text(typed.into_bytes(), cx);
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<std::ops::Range<usize>>,
        text: &str,
        _: Option<std::ops::Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked = (!text.is_empty()).then(|| text.to_owned());
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _: std::ops::Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let term = self.term.lock();
        let cursor = term.grid().cursor.point;
        let row = cursor.line.0 + term.grid().display_offset() as i32;
        Some(Bounds::new(
            bounds.origin
                + point(
                    self.size.cell.width * cursor.column.0 as f32,
                    self.size.cell.height * row as f32,
                ),
            self.size.cell,
        ))
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}

impl Autoscrolls for Terminal {
    fn autoscroll(&mut self) -> &mut Option<Autoscroll> {
        &mut self.autoscroll
    }
}

impl Render for Terminal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.watch_focus(window, cx);
        let autoscroll = autoscrolled(self, window, cx).map(|(moved, mark)| {
            self.autoscroll_by(moved, cx);
            mark
        });
        let screen = div()
            .id("terminal")
            .key_context(if self.exit_code.is_none() {
                "Terminal Running"
            } else {
                "Terminal"
            })
            .track_focus(&self.focus)
            .size_full()
            .overflow_hidden()
            .px_3()
            .py_2()
            .bg(ink(cx).background)
            .cursor(if self.hovered_link.is_some() {
                CursorStyle::PointingHand
            } else {
                CursorStyle::IBeam
            })
            .capture_key_down(cx.listener(autoscroll::key_pressed))
            .on_key_down(cx.listener(Self::key_down))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::mouse_down))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::mouse_down))
            .on_scroll(cx.listener(|this, event, _, cx| this.scroll(event, cx)))
            .on_drop(cx.listener(|this, paths, _, cx| this.drop_files(paths, cx)))
            .child(TerminalElement::new(cx.entity()));
        div()
            .relative()
            .size_full()
            .when(!self.in_full_screen(), |this| {
                this.on_action(cx.listener(|this, _: &find::Find, window, cx| {
                    this.open_find(window, cx);
                }))
                .on_action(cx.listener(|this, _: &find::PreviousCommand, _, cx| {
                    this.go_to_command(true, cx);
                }))
                .on_action(cx.listener(|this, _: &find::NextCommand, _, cx| {
                    this.go_to_command(false, cx);
                }))
                .on_action(cx.listener(|this, _: &find::Clear, _, cx| this.clear(cx)))
            })
            .on_action(cx.listener(|this, _: &find::CopyOutput, _, cx| {
                if let Some(last) = this.tags.last() {
                    this.copy_output(last, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &find::RunAgain, _, cx| {
                if let Some(last) = this.tags.last() {
                    this.run_again(last, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &find::ShowProblems, window, cx| {
                this.show_problems(None, window, cx);
            }))
            .on_action(cx.listener(|this, _: &find::SelectAll, _, cx| this.select_all(cx)))
            .child(screen)
            .child(Scrollbar::vertical(&self.history))
            .children(self.command_marks(cx))
            .children(self.find_bar(cx))
            .children(self.problem_list())
            .children(autoscroll)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::system::SHELL_RUN;
    use gpui_kit::{TestAppContext, VisualTestContext};
    use std::cell::{Cell, RefCell};
    use std::path::Path;
    use std::prelude::v1::test;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    fn command(args: &[&str], cwd: Option<PathBuf>) -> Launch {
        Launch {
            program: SHELL_RUN[0].to_owned(),
            args: args.iter().map(|&arg| arg.to_owned()).collect(),
            cwd,
            env: HashMap::new(),
            image_paste: b"",
        }
    }

    fn wait_for(
        terminal: &Entity<Terminal>,
        cx: &mut TestAppContext,
        ready: impl Fn(&Terminal) -> bool,
    ) {
        let started = Instant::now();
        while !terminal.read_with(cx, |terminal, _| ready(terminal)) {
            assert!(
                started.elapsed() < Duration::from_secs(20),
                "the screen still shows {:?}",
                terminal.read_with(cx, |terminal, _| terminal.screen_text())
            );
            std::thread::sleep(Duration::from_millis(20));
            cx.run_until_parked();
        }
    }

    fn right_click(
        terminal: &Entity<Terminal>,
        position: Point<Pixels>,
        shift: bool,
        cx: &mut VisualTestContext,
    ) {
        let event = MouseDownEvent {
            button: MouseButton::Right,
            position,
            modifiers: Modifiers {
                shift,
                ..Modifiers::none()
            },
            ..MouseDownEvent::default()
        };
        cx.update(|window, cx| {
            terminal.update(cx, |terminal, cx| terminal.mouse_down(&event, window, cx));
        });
    }

    pub fn waiting(folder: &Path) -> Launch {
        let args: &[&str] = if cfg!(windows) {
            &["/k", "cd.>started"]
        } else {
            &["-c", "touch started; cat"]
        };
        command(args, Some(folder.to_owned()))
    }

    #[gpui_kit::test]
    fn a_program_starts_in_its_folder_and_reports_how_it_ended(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let folder = std::env::temp_dir().join(format!("lattice-terminal-{}", std::process::id()));
        let ends: &[&str] = if cfg!(windows) {
            &["/c", "cd & exit 3"]
        } else {
            &["-c", "pwd; exit 3"]
        };
        std::fs::create_dir_all(&folder).unwrap();
        let terminal = cx
            .update(|cx| {
                Terminal::open(
                    command(ends, Some(folder.clone())),
                    &Settings::default(),
                    cx,
                )
            })
            .unwrap();
        wait_for(&terminal, cx, |terminal| terminal.exit_code() == Some(3));
        terminal.read_with(cx, |terminal, _| {
            assert!(
                terminal
                    .screen_text()
                    .contains(&*folder.file_name().unwrap().to_string_lossy())
            );
        });
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[cfg(windows)]
    #[gpui_kit::test]
    fn a_program_that_ends_before_it_is_followed_reports_it_too(cx: &mut TestAppContext) {
        use alacritty_terminal::tty::{EventedReadWrite, PTY_CHILD_EVENT_TOKEN};
        use polling::{Event, Events, PollMode, Poller};
        use std::io::Write;

        cx.executor().allow_parking();
        let launch = command(&["/c", "echo last words& set /p go=& exit 3"], None);
        let options = Options {
            shell: Some(Shell::new(launch.program.clone(), launch.args.clone())),
            escape_args: true,
            ..Options::default()
        };
        let mut pty = tty::new(&options, FIRST_SIZE.window_size(), 0).unwrap();
        let before = Arc::new(Poller::new().unwrap());
        unsafe { pty.register(&before, Event::readable(0), PollMode::Level) }.unwrap();
        let asked = Instant::now();
        while pty.writer().write(b"\r").unwrap() == 0 {
            assert!(asked.elapsed() < Duration::from_secs(20), "no key taken");
        }
        let mut events = Events::new();
        while events
            .iter()
            .all(|event| event.key != PTY_CHILD_EVENT_TOKEN)
        {
            events.clear();
            let heard = before.wait(&mut events, Some(Duration::from_secs(20)));
            assert_ne!(heard.unwrap(), 0, "the program did not end");
        }
        events.clear();
        let ended = Instant::now();
        while events.is_empty() {
            assert!(ended.elapsed() < Duration::from_secs(20), "nothing came");
            let readable = pty.reregister(&before, Event::readable(0), PollMode::Level);
            readable.unwrap();
            let heard = before.wait(&mut events, Some(Duration::from_millis(20)));
            heard.unwrap();
        }
        pty.deregister(&before).unwrap();
        let terminal = cx
            .update(|cx| Terminal::attach(pty, launch, &Settings::default(), cx))
            .unwrap();
        let exits = Rc::new(Cell::new(0));
        let counted = exits.clone();
        let _counting = cx.update(|cx| {
            cx.subscribe(&terminal, move |_, event, _| {
                if matches!(event, TerminalEvent::Exited) {
                    counted.set(counted.get() + 1);
                }
            })
        });
        wait_for(&terminal, cx, |terminal| terminal.exit_code() == Some(3));
        cx.run_until_parked();
        assert_eq!(exits.get(), 1);
        terminal.read_with(cx, |terminal, _| {
            assert!(terminal.screen_text().contains("last words"));
        });
    }

    #[gpui_kit::test]
    fn typed_text_reaches_the_program(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let (args, prompt, sum): (&[&str], _, _) = if cfg!(windows) {
            (&["/q"], '>', "set /a 40+2\r")
        } else {
            (&["-c", "echo '>'; exec sh"], '>', "echo $((40+2))\r")
        };
        let terminal = cx
            .update(|cx| Terminal::open(command(args, None), &Settings::default(), cx))
            .unwrap();
        wait_for(&terminal, cx, |terminal| {
            terminal.screen_text().contains(prompt)
        });
        terminal.update(cx, |terminal, cx| {
            terminal.paste_text(sum, cx);
        });
        wait_for(&terminal, cx, |terminal| {
            terminal.screen_text().contains("42")
        });
    }

    #[gpui_kit::test]
    fn what_is_typed_before_the_program_starts_reaches_it(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let (args, typed, pasted): (&[&str], _, _) = if cfg!(windows) {
            (&["/q"], "set /a 40", "+2\r")
        } else {
            (&["-c", "echo '>'; exec sh"], "echo $((40", "+2))\r")
        };
        let home = std::env::temp_dir().join(format!("lattice-early-{}", std::process::id()));
        let folder = home.join("orchard");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(home.join(".claude.json"), r#"{"projects":{}}"#).unwrap();
        let settings = Settings {
            trust_folders: true,
            ..Settings::default()
        };
        let launch = command(args, None);
        let answers = Answers::missing(Agent::Claude, &folder, &launch, &settings, &home);
        assert!(answers.is_some());
        let terminal = cx
            .update(|cx| Terminal::open_after(answers, launch, &settings, cx))
            .unwrap();
        terminal.update(cx, |terminal, cx| {
            assert_eq!(terminal.pid(), None);
            terminal.write(typed.as_bytes());
            terminal.paste_text(pasted, cx);
        });
        wait_for(&terminal, cx, |terminal| {
            terminal.screen_text().contains("42")
        });
        std::fs::remove_dir_all(home).unwrap();
    }

    #[gpui_kit::test]
    fn code_is_put_in_a_terminal_without_running_it(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let (args, sum, more): (&[&str], _, _) = if cfg!(windows) {
            (&["/q"], "set /a 40+2", "+100\r")
        } else {
            (&["-c", "echo '>'; exec sh"], "echo $((40+2", "+100))\r")
        };
        let terminal = cx
            .update(|cx| Terminal::open(command(args, None), &Settings::default(), cx))
            .unwrap();
        let shows = |text: &str, terminal: &Terminal| terminal.screen_text().contains(text);
        wait_for(&terminal, cx, |terminal| shows(">", terminal));
        terminal.update(cx, |terminal, cx| {
            assert!(!terminal.insert("cd one\ncd two\n", cx));
            assert!(terminal.insert(&format!("{sum}\n"), cx));
        });
        wait_for(&terminal, cx, |terminal| shows(sum, terminal));
        terminal.update(cx, |terminal, cx| terminal.paste_text(more, cx));
        wait_for(&terminal, cx, |terminal| shows("142", terminal));
        terminal.update(cx, |terminal, cx| terminal.stop(cx));
    }

    #[cfg(windows)]
    #[gpui_kit::test]
    fn several_lines_wait_in_powershell_until_they_are_run(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let runs_at_once = "Set-PSReadLineKeyHandler -Chord Shift+Enter -Function AcceptLine";
        for (first, adds_lines) in [
            ("", true),
            ("Remove-Module PSReadLine", false),
            (runs_at_once, false),
        ] {
            let shell = Launch {
                program: "powershell.exe".to_owned(),
                ..command(&["-NoLogo", "-NoProfile"], None)
            };
            let mut shell = tagged(shell, Path::new(""));
            let script = shell.args.last_mut().unwrap();
            script.insert_str(0, &format!("{first}\n"));
            let terminal = cx
                .update(|cx| Terminal::open(shell, &Settings::default(), cx))
                .unwrap();
            let shows = |text: &str, terminal: &Terminal| terminal.screen_text().contains(text);
            wait_for(&terminal, cx, |terminal| terminal.can_run());
            let is_in = terminal.update(cx, |terminal, cx| terminal.insert("40+2\n500+55\n", cx));
            assert_eq!(is_in, adds_lines);
            if adds_lines {
                wait_for(&terminal, cx, |terminal| shows(">> 500+55", terminal));
                terminal.update(cx, |terminal, cx| {
                    assert!(!terminal.can_run());
                    terminal.type_text(b"\r".to_vec(), cx);
                });
                wait_for(&terminal, cx, |terminal| {
                    shows("42", terminal) && shows("555", terminal)
                });
                wait_for(&terminal, cx, |terminal| terminal.can_run());
                terminal.update(cx, |terminal, cx| {
                    terminal.type_text(format!("{runs_at_once}\r").into_bytes(), cx);
                });
                wait_for(&terminal, cx, |terminal| {
                    terminal.can_run() && terminal.tags.ended(2).is_some()
                });
                assert!(!terminal.update(cx, |terminal, cx| terminal.insert("40+2\n500+55\n", cx)));
            }
            terminal.update(cx, |terminal, cx| terminal.stop(cx));
        }
    }

    #[gpui_kit::test]
    fn a_shell_says_how_its_commands_ended_and_where_it_is(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let folder = std::env::temp_dir().join(format!("lattice-tagged-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (program, args, fails): (_, &[&str], _) = if cfg!(windows) {
            (
                "powershell.exe",
                &["-NoLogo", "-NoProfile"],
                "cmd /c exit 3",
            )
        } else {
            ("bash", &[], "(exit 3)")
        };
        let shell = Launch {
            program: program.to_owned(),
            ..command(args, None)
        };
        let terminal = cx
            .update(|cx| Terminal::open(tagged(shell, &folder), &Settings::default(), cx))
            .unwrap();
        for (number, command, code) in [
            (1, fails.to_owned(), 3),
            (2, format!("cd '{}'", std::env::temp_dir().display()), 0),
        ] {
            wait_for(&terminal, cx, |terminal| {
                terminal.tags.is_waiting(&terminal.term.lock())
            });
            terminal.update(cx, |terminal, cx| {
                terminal.paste_text(&command, cx);
                terminal.type_text(b"\r".as_slice(), cx);
            });
            wait_for(&terminal, cx, |terminal| {
                terminal.tags.ended(number).is_some()
            });
            terminal.read_with(cx, |terminal, _| {
                let ended = terminal.tags.ended(number).unwrap();
                assert_eq!((ended.code, &ended.command), (code, &command));
            });
        }
        terminal.read_with(cx, |terminal, _| {
            assert_eq!(
                terminal.folder().unwrap().canonicalize().unwrap(),
                std::env::temp_dir().canonicalize().unwrap()
            );
        });
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[gpui_kit::test]
    fn a_right_click_offers_a_link_and_pastes_everywhere_else(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let folder = std::env::temp_dir().join(format!("lattice-offers-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("gate.md"), "").unwrap();
        let args: &[&str] = if cfg!(windows) {
            &[
                "/q",
                "/k",
                "echo https://a.test/gate& echo gate.md& echo plain",
            ]
        } else {
            &[
                "-c",
                "echo https://a.test/gate; echo gate.md; echo plain; cat",
            ]
        };
        let launch = command(args, Some(folder.clone()));
        let terminal = cx
            .update(|cx| Terminal::open(launch, &Settings::default(), cx))
            .unwrap();
        wait_for(&terminal, cx, |terminal| {
            terminal.screen_text().contains("plain")
        });
        let offered = Rc::new(RefCell::new(Vec::new()));
        let heard = offered.clone();
        let _hearing = cx.update(|cx| {
            cx.subscribe(&terminal, move |_, event, _| match event {
                TerminalEvent::Offered(at, named) => {
                    let named = match &**named {
                        TerminalEvent::OpenUrl(url) => url.clone(),
                        TerminalEvent::OpenFile(path, _) => path.display().to_string(),
                        _ => panic!("nothing else is offered"),
                    };
                    heard.borrow_mut().push((*at, named));
                }
                TerminalEvent::OpenUrl(_) | TerminalEvent::OpenFile(..) => {
                    panic!("a right click followed the link");
                }
                _ => {}
            })
        });
        let place = |words: &str, terminal: &Terminal| {
            let term = terminal.term.lock();
            let row = (0..terminal.size.lines as i32)
                .position(|row| text_of(&term, Line(row), Line(row)).starts_with(words));
            let cell = terminal.size.cell;
            terminal.bounds.origin
                + point(cell.width * 1.5, cell.height * (row.unwrap() as f32 + 0.5))
        };
        let cx = cx.add_empty_window();
        let press = |words: &str, cx: &mut VisualTestContext| {
            let position = terminal.read_with(cx, |terminal, _| place(words, terminal));
            right_click(&terminal, position, false, cx);
            position
        };
        let until = |count: usize, cx: &mut VisualTestContext| {
            let started = Instant::now();
            while offered.borrow().len() < count {
                assert!(started.elapsed() < Duration::from_secs(20), "nothing came");
                std::thread::sleep(Duration::from_millis(20));
                cx.run_until_parked();
            }
            offered.borrow().last().unwrap().clone()
        };
        let link = press("https://a.test/gate", cx);
        let (at, named) = until(1, cx);
        assert_eq!(at, link);
        assert_eq!(named, "https://a.test/gate");
        let file = press("gate.md", cx);
        let (at, named) = until(2, cx);
        assert_eq!(at, file);
        assert_eq!(
            Path::new(&named).canonicalize().unwrap(),
            folder.join("gate.md").canonicalize().unwrap()
        );

        cx.update(|_, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string("pasted words".to_owned()));
        });
        press("plain", cx);
        wait_for(&terminal, cx, |terminal| {
            terminal.screen_text().contains("pasted words")
        });
        terminal.read_with(cx, |terminal, _| {
            terminal.term.lock().selection = Some(Selection::new(
                SelectionType::Lines,
                GridPoint::new(Line(0), Column(0)),
                Side::Left,
            ));
        });
        press("https://a.test/gate", cx);
        cx.run_until_parked();
        assert_eq!(offered.borrow().len(), 2);
        let copied = cx.update(|_, cx| cx.read_from_clipboard().and_then(|held| held.text()));
        assert_eq!(copied.unwrap().trim_end(), "https://a.test/gate");
        terminal.update(cx, |terminal, cx| terminal.stop(cx));
        let started = Instant::now();
        while std::fs::remove_dir_all(&folder).is_err() {
            assert!(started.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    #[gpui_kit::test]
    fn a_program_that_takes_the_mouse_keeps_its_right_click(cx: &mut TestAppContext) {
        let terminal = cx.update(|cx| Terminal::replay((60, 10), &Settings::default(), cx));
        terminal.update(cx, |terminal, _| terminal.exit_code = None);
        let offered = Rc::new(Cell::new(0));
        let heard = offered.clone();
        let _hearing = cx.update(|cx| {
            cx.subscribe(&terminal, move |_, event, _| {
                if matches!(event, TerminalEvent::Offered(..)) {
                    heard.set(heard.get() + 1);
                }
            })
        });
        let cx = cx.add_empty_window();
        for (mode, shift, wanted) in [("h", false, 0), ("h", true, 1), ("l", false, 2)] {
            terminal.update(cx, |terminal, cx| {
                let shown = format!("\x1b[?1000{mode}\x1b[Hhttps://a.test/gate");
                terminal.feed(shown.as_bytes(), cx);
            });
            right_click(&terminal, point(px(20.), px(8.)), shift, cx);
            cx.run_until_parked();
            assert_eq!(offered.get(), wanted, "{mode} {shift}");
        }
    }

    #[gpui_kit::test]
    fn a_folder_that_is_gone_is_an_error(cx: &mut TestAppContext) {
        let gone = PathBuf::from(r"C:\lattice-no-such-folder");
        let error = cx
            .update(|cx| {
                Terminal::open(command(&["/c", "cd"], Some(gone)), &Settings::default(), cx).err()
            })
            .unwrap();
        assert_eq!(
            error.to_string(),
            r"C:\lattice-no-such-folder no longer exists"
        );
    }

    #[gpui_kit::test]
    fn a_terminal_keeps_as_many_lines_as_settings_say_and_follows_a_change(
        cx: &mut TestAppContext,
    ) {
        let keeping = |lines| Settings {
            terminal_history: lines,
            ..Settings::default()
        };
        let terminal = cx.update(|cx| Terminal::replay((40, 32), &keeping(100), cx));
        let kept = |terminal: &mut Terminal, cx: &mut Context<Terminal>| {
            for line in 0..200 {
                terminal.feed(format!("line {line}\r\n").as_bytes(), cx);
            }
            terminal.term.lock().history_size()
        };
        terminal.update(cx, |terminal, cx| {
            assert_eq!(kept(terminal, cx), 100);
            terminal.follow(&keeping(20), cx);
            assert_eq!(terminal.term.lock().history_size(), 20);
            assert!(terminal.screen_text().contains("line 199"));
            terminal.follow(&keeping(150), cx);
            assert_eq!(kept(terminal, cx), 150);
        });
    }

    #[gpui_kit::test]
    fn recorded_output_is_shown_without_a_program(cx: &mut TestAppContext) {
        let terminal = cx.update(|cx| Terminal::replay((40, 5), &Settings::default(), cx));
        terminal.update(cx, |terminal, cx| {
            terminal.feed(b"first\r\n\x1b[31msecond\x1b[0m", cx);
        });
        terminal.read_with(cx, |terminal, _| {
            let shown = terminal.screen_text();
            assert!(shown.contains("first\nsecond"), "{shown:?}");
        });
    }

    #[gpui_kit::test]
    fn an_address_that_wraps_opens_whole(cx: &mut TestAppContext) {
        let terminal = cx.update(|cx| Terminal::replay((120, 32), &Settings::default(), cx));
        let address = format!("https://a.test/{}", "0123456789".repeat(20));
        let after = "\u{4f60}\u{597d} http://b.test/\u{4f60}\u{597d}/c next";
        terminal.update(cx, |terminal, cx| {
            terminal.feed(format!("go to {address}\r\n{after}").as_bytes(), cx);
        });
        terminal.read_with(cx, |terminal, _| {
            let term = terminal.term.lock();
            let link = |line: i32, column: usize| {
                links::link_at(&term, GridPoint::new(Line(line), Column(column)))
            };
            let start = GridPoint::new(Line(0), Column(6));
            let (first, last, whole) = link(1, 40).unwrap();
            assert_eq!((first, whole.as_str()), (start, address.as_str()));
            assert_eq!(last, GridPoint::new(Line(1), Column(100)));
            assert_eq!(link(0, 8).unwrap().2, address);
            assert_eq!(link(2, 8).unwrap().2, "http://b.test/\u{4f60}\u{597d}/c");
            assert_eq!(link(2, 20).unwrap().2, "http://b.test/\u{4f60}\u{597d}/c");
            assert_eq!(link(2, 2), None);
        });
    }

    #[gpui_kit::test]
    fn a_file_name_opens_from_the_folder_the_prompt_shows(cx: &mut TestAppContext) {
        let folder =
            std::env::temp_dir().join(format!("lattice-prompt-names-{}", std::process::id()));
        std::fs::create_dir_all(folder.join("src")).unwrap();
        std::fs::write(folder.join("src").join("main.rs"), "").unwrap();
        let terminal = cx.update(|cx| Terminal::replay((160, 32), &Settings::default(), cx));
        terminal.update(cx, |terminal, cx| {
            let printed = format!(
                "src/main.rs:1\r\nPS {}> cargo check\r\n --> src/main.rs:12:4\r\nsrc/gone.rs:1",
                folder.display()
            );
            terminal.feed(printed.as_bytes(), cx);
        });
        terminal.read_with(cx, |terminal, _| {
            let term = terminal.term.lock();
            let file = |line: i32, cwd: Option<&Path>| {
                let point = GridPoint::new(Line(line), Column(8));
                links::names_at(&term, point, cwd)?.file()
            };
            let (start, end, path, position) = file(2, None).unwrap();
            assert_eq!(path, folder.join("src/main.rs"));
            assert_eq!(position, Some((12, 4)));
            assert_eq!((start.column, end.column), (Column(5), Column(20)));
            assert_eq!(file(0, None), None);
            assert_eq!(file(0, Some(&folder)).unwrap().3, Some((1, 1)));
            assert_eq!(file(3, Some(&folder)), None);
        });
        terminal.update(cx, |terminal, cx| {
            let printed = format!(
                "\x1b[2J\x1b[Hsee src/main.rs/../ or\r\n \"{}\" ok\r\n\\\\orchard\\share\\gate ok",
                folder.display()
            );
            terminal.feed(printed.as_bytes(), cx);
        });
        terminal.read_with(cx, |terminal, _| {
            let term = terminal.term.lock();
            let place = |line: i32| {
                let point = GridPoint::new(Line(line), Column(8));
                let found = links::names_at(&term, point, Some(&folder))?.file()?;
                Some(found.2)
            };
            assert_eq!(place(0), Some(folder.join("src")));
            assert_eq!(place(1), Some(folder.clone()));
            let elsewhere = cfg!(windows).then(|| PathBuf::from(r"\\orchard\share\gate"));
            assert_eq!(place(2), elsewhere);
        });
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[gpui_kit::test]
    fn the_wheel_moves_the_lines_windows_asks_for_with_and_without_shift(cx: &mut TestAppContext) {
        let terminal = cx.update(|cx| Terminal::replay((120, 32), &Settings::default(), cx));
        terminal.update(cx, |terminal, cx| {
            terminal.feed("line\r\n".repeat(100).as_bytes(), cx);
            for (delta, modifiers, seen) in [
                (point(0., 3.), Modifiers::default(), 3),
                (point(3., 0.), Modifiers::shift(), 6),
                (point(0., -3.), Modifiers::default(), 3),
            ] {
                terminal.scroll(
                    &ScrollEvent {
                        delta: ScrollDelta::Lines(delta),
                        modifiers,
                        ..Default::default()
                    },
                    cx,
                );
                assert_eq!(terminal.term.lock().grid().display_offset(), seen);
            }
        });
    }

    #[cfg(windows)]
    #[test]
    fn a_dropped_path_reaches_each_shell_as_it_is() {
        let path = Path::new(r"C:\it's $home\a b.txt");
        let shell = r"C:\Program Files\PowerShell\7\pwsh.exe";
        assert_eq!(quoted(path, shell), r"'C:\it''s $home\a b.txt'");
        assert_eq!(quoted(path, "cmd.exe"), r#""C:\it's $home\a b.txt""#);
        assert_eq!(quoted(path, "wsl.exe"), r"'/mnt/c/it'\''s $home/a b.txt'");
    }
}
