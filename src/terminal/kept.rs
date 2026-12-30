use super::element::indexed_color;
use super::{
    Back, FIRST_SIZE, Launch, Listener, TabNote, Terminal, TerminalEvent, listener, screen, tags,
};
use crate::agents::launch::image_paste;
use crate::keeper::{Held, Keeper, Line, Listed, Look, News, Size, Start};
use crate::mailbox::{Mailbox, locked};
use crate::screen::resize;
use crate::scripts::Script;
use crate::settings::Settings;
use crate::system;
use crate::theme::{Ink, ink};
use crate::trusting::Answers;
use alacritty_terminal::Term;
use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::vte::ansi::{NamedColor, Processor};
use gpui_kit::*;
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const NOTE_VERSION: u32 = 1;
const MOST_NOTED: usize = 60 * 1024;
const MOST_DRAFTED: usize = 128 * 1024;
const ARRIVES_WITHIN: Duration = Duration::from_secs(3);
const LOADED_AFTER: Duration = Duration::from_secs(3);

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Note {
    version: u32,
    script: Option<Script>,
    program: String,
    args: Vec<String>,
    cwd: Option<PathBuf>,
    tag: Option<String>,
    typed: bool,
    by_hand: bool,
    sent: bool,
    drafted: bool,
    wrote: bool,
    commands: VecDeque<String>,
    folder: Option<PathBuf>,
    tab: TabNote,
}

impl Note {
    fn text(&self) -> String {
        let mut note = self.clone();
        let draft = std::mem::take(&mut note.tab.draft);
        let text = |note: &Self| serde_json::to_string(note).unwrap_or_default();
        while text(&note).len() > MOST_NOTED && note.commands.pop_front().is_some() {}
        note.tab.draft = draft.chars().take(MOST_DRAFTED).collect();
        text(&note)
    }

    fn launch(&self) -> Launch {
        let tag = self.tag.clone();
        Launch {
            program: self.program.clone(),
            args: self.args.clone(),
            cwd: self.cwd.clone(),
            env: HashMap::from_iter(tag.map(|tag| (tags::NAME.to_owned(), tag))),
            image_paste: match (&self.script, self.tab.agent) {
                (Some(_), _) => b"",
                (None, Some(agent)) => image_paste(agent),
                (None, None) => b"\x16",
            },
        }
    }
}

enum Told {
    Screen {
        pid: u32,
        ran: Duration,
        code: Option<i32>,
        note: String,
    },
    Ended {
        code: i32,
        ran: Duration,
    },
    Silent(bool),
    Withheld,
    NotStarted,
    Gone,
}

pub(super) struct Keeping {
    line: Line,
    id: String,
    listener: Listener,
    noted: Note,
    looks: Look,
    early: RefCell<Vec<u8>>,
    is_new: bool,
    has_screen: bool,
    is_silent: bool,
    is_withheld: bool,
    ended_away: bool,
    is_lost: bool,
    _loaded: Option<Task<()>>,
    _told: Task<()>,
}

impl Keeping {
    pub fn write(&self, bytes: &[u8]) {
        if self.is_withheld {
            return;
        }
        if !self.has_screen {
            self.early.borrow_mut().extend(bytes);
        }
        self.line.input(bytes);
    }

    pub fn resize(&self, size: WindowSize) {
        self.line.resize(size.into());
    }

    pub fn is_returning(&self) -> bool {
        !self.is_new && !self.has_screen
    }

    pub fn follow(&mut self, settings: &Settings, ink: &Ink) {
        let looks = look(settings, ink);
        if self.looks != looks {
            self.line.look(&looks);
            self.looks = looks;
        }
    }

    pub fn clear(&self, whole: bool) {
        self.line.clear(whole);
    }

    pub fn stop(&self) {
        self.line.stop();
    }

    pub fn end(&self) {
        self.line.end();
    }

    pub fn let_go(&self) {
        self.line.let_go();
    }
}

fn look(settings: &Settings, ink: &Ink) -> Look {
    let channel = |value: f32| (value * 255.).round() as u8;
    let colors = (0..=NamedColor::DimForeground as usize).map(|index| {
        let color = Rgba::from(indexed_color(index, ink));
        (channel(color.r), channel(color.g), channel(color.b))
    });
    Look {
        history: settings.terminal_history,
        cursor: settings.terminal_cursor,
        colors: colors.collect(),
    }
}

struct Feeding {
    term: Arc<FairMutex<Term<Listener>>>,
    parser: Mutex<Processor>,
    listener: Listener,
    told: Mailbox<Told>,
}

impl Feeding {
    fn hear(&self, news: News) {
        let ran = Duration::from_millis;
        match news {
            News::Screen(head, text) => {
                let mut parser = locked(&self.parser);
                let mut term = self.term.lock();
                resize(&mut term, head.size);
                *parser = Processor::new();
                parser.advance(&mut *term, &text);
                drop(term);
                self.told.send(Told::Screen {
                    pid: head.pid,
                    ran: ran(head.ran_ms),
                    code: head.ended.map(|ended| ended.code),
                    note: head.note,
                });
            }
            News::Output(bytes) => {
                locked(&self.parser).advance(&mut *self.term.lock(), &bytes);
            }
            News::Shown => locked(&self.parser).stop_sync(&mut *self.term.lock()),
            News::Size(size) => {
                let mut parser = locked(&self.parser);
                let mut term = self.term.lock();
                if (term.columns(), term.screen_lines()) != (size.columns(), size.screen_lines()) {
                    parser.stop_sync(&mut *term);
                    resize(&mut term, size);
                }
            }
            News::Ended(ended) => self.told.send(Told::Ended {
                code: ended.code,
                ran: ran(ended.ran_ms),
            }),
            News::Silent => self.told.send(Told::Silent(true)),
            News::Answers => self.told.send(Told::Silent(false)),
            News::Withheld => self.told.send(Told::Withheld),
            News::NotStarted => self.told.send(Told::NotStarted),
            News::Gone => self.told.send(Told::Gone),
        }
        self.listener.send_event(Event::Wakeup);
    }
}

fn found(program: &str) -> String {
    let known = crate::agents::launch::on_path(program)
        .or_else(|| crate::agents::launch::on_path(program.strip_suffix(".exe")?));
    known.map_or_else(
        || program.to_owned(),
        |path| format!("\"{}\"", path.display()),
    )
}

pub fn left_behind(keeper: &Keeper) -> Vec<impl FnOnce() -> Vec<Back> + Send + use<>> {
    let looks = keeper.looks().into_iter().map(|look| {
        move || {
            let backs = look().into_iter().map(|kept| {
                let note = note_of(&kept);
                Back {
                    id: kept.id,
                    launch: note.launch(),
                    cwd: note.folder.or(note.cwd),
                    script: note.script,
                    tab: note.tab,
                }
            });
            backs.collect::<Vec<_>>()
        }
    });
    looks.collect()
}

fn note_of(kept: &Listed) -> Note {
    serde_json::from_str(&kept.note).unwrap_or_default()
}

pub fn is_an_agents(kept: &Listed) -> bool {
    note_of(kept).tab.agent.is_some()
}

pub fn holds(keeper: &Keeper, session: &str) -> io::Result<bool> {
    match keeper.held() {
        Held::Nothing => Ok(false),
        Held::NoAnswer => Err(io::ErrorKind::TimedOut.into()),
        Held::Terminals(listed) => Ok(listed.iter().any(|kept| {
            kept.ended.is_none() && note_of(kept).tab.session.as_deref() == Some(session)
        })),
    }
}

pub fn has_arrived(keeper: &Keeper, id: &str, key: &str) -> bool {
    let asked = Instant::now();
    loop {
        let listed = keeper.list().unwrap_or_default();
        let kept = listed.iter().find(|kept| kept.id == id);
        if kept.is_some_and(|kept| kept.note.contains(key)) {
            return true;
        }
        if asked.elapsed() > ARRIVES_WITHIN {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

impl Terminal {
    pub fn open_kept(
        keeper: &Keeper,
        launch: Launch,
        script: Option<Script>,
        tab: TabNote,
        answers: Option<Answers>,
        settings: &Settings,
        cx: &mut App,
    ) -> io::Result<Entity<Self>> {
        launch.check_folder()?;
        let mut random = [0; 16];
        system::random(&mut random)?;
        let id = random.map(|byte| format!("{byte:02x}")).concat();
        let note = Note {
            version: NOTE_VERSION,
            script,
            program: launch.program.clone(),
            args: launch.args.clone(),
            cwd: launch.cwd.clone(),
            tag: launch.env.get(tags::NAME).cloned(),
            tab,
            ..Note::default()
        };
        let given = launch.environment();
        let own = std::env::vars_os()
            .filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)))
            .filter(|(name, _)| !given.keys().any(|known| known.eq_ignore_ascii_case(name)));
        let start = Start {
            id: id.clone(),
            program: found(&launch.program),
            args: launch.args.clone(),
            cwd: launch.cwd.clone(),
            env: own.chain(given.clone()).collect(),
            size: Size::from(FIRST_SIZE.window_size()),
            look: look(settings, ink(cx)),
            note: note.text(),
        };
        Ok(Self::follow_keeper(
            keeper,
            id,
            Some((start, answers)),
            (launch, note),
            settings,
            cx,
        ))
    }

    pub fn come_back(
        keeper: &Keeper,
        back: Back,
        settings: &Settings,
        cx: &mut App,
    ) -> Entity<Self> {
        let noted = Note {
            tab: back.tab,
            ..Note::default()
        };
        Self::follow_keeper(keeper, back.id, None, (back.launch, noted), settings, cx)
    }

    fn follow_keeper(
        keeper: &Keeper,
        id: String,
        start: Option<(Start, Option<Answers>)>,
        (launch, noted): (Launch, Note),
        settings: &Settings,
        cx: &mut App,
    ) -> Entity<Self> {
        let listener = listener();
        let term = screen(listener.clone(), settings);
        let told = Mailbox::new();
        let feeding = Feeding {
            term: term.clone(),
            parser: Mutex::new(Processor::new()),
            listener: listener.clone(),
            told: told.clone(),
        };
        let is_new = start.is_some();
        let looks = look(settings, ink(cx));
        let (start, answers) = start.unzip();
        let first = move || {
            if let Some(answers) = answers.flatten() {
                answers.save();
            }
        };
        let line = keeper.open_after(first, id.clone(), start, move |news| feeding.hear(news));
        if !is_new {
            line.look(&looks);
        }
        cx.new(|cx| {
            let mut this = Self::new(term, launch, settings, cx);
            this._events = Some(Self::listen(listener.clone(), cx));
            this.kept = Some(Keeping {
                line,
                id,
                listener,
                noted,
                looks,
                early: RefCell::default(),
                is_new,
                has_screen: false,
                is_silent: false,
                is_withheld: false,
                ended_away: false,
                is_lost: false,
                _loaded: None,
                _told: cx.spawn(async move |this, cx| {
                    loop {
                        let all = told.receive().await;
                        let heard = this.update(cx, |this, cx| {
                            for told in all {
                                this.hear(told, cx);
                            }
                            cx.notify();
                        });
                        if heard.is_err() {
                            break;
                        }
                    }
                }),
            });
            this
        })
    }

    fn hear(&mut self, told: Told, cx: &mut Context<Self>) {
        let Some(kept) = &mut self.kept else {
            return;
        };
        match told {
            Told::Screen {
                pid,
                ran,
                code,
                note,
            } => {
                let returns = !std::mem::replace(&mut kept.has_screen, true) && !kept.is_new;
                kept.early.take();
                kept.is_withheld = false;
                let shown = cx.background_executor().timer(LOADED_AFTER);
                kept._loaded = Some(cx.spawn(async move |this, cx| {
                    shown.await;
                    let loaded = |this: &mut Self, _: &mut Context<Self>| {
                        if let Some(kept) = &this.kept {
                            kept.line.loaded();
                        }
                    };
                    this.update(cx, loaded).ok();
                }));
                kept.ended_away = returns && code.is_some();
                self.pid = Some(pid).filter(|pid| *pid != 0);
                self.began = Instant::now().checked_sub(ran).unwrap_or(self.began);
                if returns {
                    self.remember(&note);
                }
                if returns {
                    cx.emit(TerminalEvent::Standing);
                }
                if let Some(code) = code {
                    self.ended_in_keeper(code, ran, cx);
                }
            }
            Told::Ended { code, ran } => self.ended_in_keeper(code, ran, cx),
            Told::Silent(is_silent) => {
                kept.is_silent = is_silent;
                cx.emit(TerminalEvent::Standing);
            }
            Told::Withheld => {
                kept.is_withheld = true;
                kept.early.take();
                cx.emit(TerminalEvent::Standing);
            }
            Told::NotStarted => {
                let (listener, early) = (kept.listener.clone(), kept.early.take());
                self.kept = None;
                if !self.stopped {
                    self.start_here(listener, early, cx);
                } else if self.exit_code.is_none() {
                    self.has_ended(1, cx);
                }
            }
            Told::Gone if kept.has_screen || kept.is_new => {
                kept.is_lost = true;
                kept.is_silent = false;
                if self.exit_code.is_none() {
                    self.has_ended(1, cx);
                }
            }
            Told::Gone => cx.emit(TerminalEvent::Missing),
        }
    }

    fn ended_in_keeper(&mut self, code: i32, ran: Duration, cx: &mut Context<Self>) {
        if self.exit_code.is_none() {
            self.ran = Some(ran);
            self.has_ended(code, cx);
        }
        if let Some(kept) = &self.kept {
            kept.line.seen();
        }
    }

    fn remember(&mut self, note: &str) {
        let note = serde_json::from_str::<Note>(note).unwrap_or_default();
        self.launch = note.launch();
        self.tags = tags::Tags::new(&self.launch);
        self.tags.notice(&self.term.lock());
        self.typed |= note.typed;
        self.by_hand |= note.by_hand;
        self.sent |= note.sent;
        self.drafted |= note.drafted;
        self.wrote |= note.wrote;
        self.commands.clone_from(&note.commands);
        self.folder.clone_from(&note.folder);
        if let Some(kept) = &mut self.kept {
            let known = std::mem::replace(&mut kept.noted, note).tab;
            if known != TabNote::default() {
                self.know(known);
            }
        }
    }

    pub fn know(&mut self, tab: TabNote) {
        if let Some(kept) = self.kept.as_mut().filter(|kept| kept.noted.tab != tab) {
            kept.noted.tab = tab;
            if kept.is_new || kept.has_screen {
                kept.line.note(kept.noted.text());
            }
        }
    }

    pub(super) fn note(&mut self) {
        let Some(kept) = self.kept.as_mut().filter(|kept| kept.has_screen) else {
            return;
        };
        let folder = self.tags.folder().or(self.folder.as_ref());
        let noted = &mut kept.noted;
        let is_same = (noted.typed, noted.by_hand, noted.sent)
            == (self.typed, self.by_hand, self.sent)
            && (noted.drafted, noted.wrote) == (self.drafted, self.wrote)
            && noted.commands == self.commands
            && noted.folder.as_ref() == folder;
        if is_same {
            return;
        }
        *noted = Note {
            typed: self.typed,
            by_hand: self.by_hand,
            sent: self.sent,
            drafted: self.drafted,
            wrote: self.wrote,
            commands: self.commands.clone(),
            folder: folder.cloned(),
            ..std::mem::take(noted)
        };
        kept.line.note(noted.text());
    }

    pub fn script(&self) -> Option<&Script> {
        self.kept.as_ref()?.noted.script.as_ref()
    }

    pub fn kept_id(&self) -> Option<&str> {
        self.kept.as_ref().map(|kept| kept.id.as_str())
    }

    pub fn ended_away(&self) -> bool {
        self.kept.as_ref().is_some_and(|kept| kept.ended_away)
    }

    pub fn is_lost(&self) -> bool {
        self.kept.as_ref().is_some_and(|kept| kept.is_lost)
    }

    pub fn is_silent(&self) -> bool {
        self.kept.as_ref().is_some_and(|kept| kept.is_silent)
    }

    pub fn is_withheld(&self) -> bool {
        self.kept.as_ref().is_some_and(|kept| kept.is_withheld)
    }

    pub fn load(&self) {
        if let Some(kept) = &self.kept {
            kept.line.load();
        }
    }

    pub fn ask_again(&self) {
        if let Some(kept) = &self.kept {
            kept.line.again();
        }
    }

    pub fn ask_to_stop(&mut self) {
        if let Some(kept) = &self.kept {
            kept.stop();
            self.stopped = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keeper::tests::{Home, typing};
    use gpui_kit::TestAppContext;
    use std::prelude::v1::test;

    fn shell(home: &Home) -> Launch {
        let start = typing("shell");
        Launch {
            program: start.program,
            args: start.args,
            cwd: Some(home.data.clone()),
            ..Launch::default()
        }
    }

    fn shows(terminal: &Entity<Terminal>, wanted: &str, cx: &mut TestAppContext) {
        let started = Instant::now();
        while !terminal.read_with(cx, |terminal, _| terminal.last_lines(99).contains(wanted)) {
            assert!(started.elapsed() < Duration::from_secs(20), "{wanted}");
            std::thread::sleep(Duration::from_millis(10));
            cx.run_until_parked();
        }
    }

    #[test]
    fn a_long_draft_costs_no_other_part_of_the_note() {
        let note = Note {
            commands: vec!["echo early".repeat(1000); 20].into(),
            tab: TabNote {
                session: Some("gate".to_owned()),
                draft: "\u{1}".repeat(3 * MOST_DRAFTED),
                ..TabNote::default()
            },
            ..Note::default()
        };
        let written = note.text();
        assert!(written.len() <= crate::keeper::MOST_NOTED);
        let read = serde_json::from_str::<Note>(&written).unwrap();
        assert_eq!(read.tab.session.as_deref(), Some("gate"));
        assert_eq!(read.tab.draft.len(), MOST_DRAFTED);
        assert!(!read.commands.is_empty() && read.commands.len() < 20);
    }

    #[gpui_kit::test]
    fn a_terminal_is_let_go_and_comes_back_with_what_was_known(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let home = Home::new("terminal-returns");
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(Default::default(), cx);
        });
        let settings = Settings::default();
        let first = cx.update(|cx| {
            Terminal::open_kept(
                &home.keeper,
                shell(&home),
                None,
                TabNote::default(),
                None,
                &settings,
                cx,
            )
            .unwrap()
        });
        first.read_with(cx, |first, _| first.write(b"echo ear^ly\r".as_slice()));
        shows(&first, "early", cx);
        let (id, pid) = first.update(cx, |first, _| {
            first.by_hand = true;
            first.commands.push_back("echo early".to_owned());
            first.note();
            (first.kept_id().unwrap().to_owned(), first.pid)
        });
        let known = |home: &Home| home.keeper.list().unwrap()[0].note.contains("echo early");
        home.until("the note", known);
        first
            .update(cx, |first, _| first.kept.take())
            .unwrap()
            .let_go();
        drop(first);
        let back = left_behind(&home.keeper).remove(0)().remove(0);
        assert_eq!(back.id, id);
        let second = cx.update(|cx| Terminal::come_back(&home.keeper, back, &settings, cx));
        assert!(second.read_with(cx, |second, _| second.is_busy()));
        shows(&second, "early", cx);
        home.until("its rest", |_| {
            cx.run_until_parked();
            !second.read_with(cx, |second, _| second.is_busy())
        });
        second.read_with(cx, |second, _| {
            assert_eq!(second.pid, pid);
            assert!(second.by_hand && !second.ended_away());
            assert_eq!(second.commands, ["echo early"]);
            assert_eq!(second.launch.cwd.as_ref(), Some(&home.data));
            second.write(b"echo la^te\r".as_slice());
        });
        shows(&second, "late", cx);
        second.update(cx, |second, cx| second.stop(cx));
        home.until("the end", |home| home.keeper.list().unwrap().is_empty());
        drop(second);
        home.leave();
    }

    #[gpui_kit::test]
    fn a_withheld_terminal_takes_nothing_until_it_is_loaded(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let home = Home::new("terminal-withheld");
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(Default::default(), cx);
        });
        home.begins(&typing("one"));
        home.crashes_while_loading("one", 1);
        home.crashes_while_loading("one", 2);
        let settings = Settings::default();
        let back = left_behind(&home.keeper).remove(0)().remove(0);
        let terminal = cx.update(|cx| Terminal::come_back(&home.keeper, back, &settings, cx));
        terminal.read_with(cx, |terminal, _| {
            terminal.write(b"echo too^soon\r".as_slice());
        });
        let started = Instant::now();
        while !terminal.read_with(cx, |terminal, _| terminal.is_withheld()) {
            assert!(started.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(10));
            cx.run_until_parked();
        }
        terminal.read_with(cx, |terminal, _| {
            assert!(!terminal.is_silent() && terminal.last_lines(99).is_empty());
            terminal.write(b"echo un^seen\r".as_slice());
            terminal.load();
        });
        shows(&terminal, ">", cx);
        home.until("its input", |_| {
            cx.run_until_parked();
            !terminal.read_with(cx, |terminal, _| terminal.is_withheld())
        });
        terminal.read_with(cx, |terminal, _| {
            terminal.write(b"echo se^en\r".as_slice());
        });
        shows(&terminal, "seen", cx);
        terminal.read_with(cx, |terminal, _| {
            assert!(!terminal.last_lines(99).contains("unseen"));
            assert!(!terminal.last_lines(99).contains("too^soon"));
        });
        terminal.update(cx, |terminal, cx| terminal.stop(cx));
        drop(terminal);
        home.leave();
    }

    #[gpui_kit::test]
    fn a_terminal_that_was_stopped_opens_nothing_without_a_keeper(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let mut home = Home::new("terminal-stopped-early");
        home.keeper = Keeper::started_by(&home.data, |_| Err(io::ErrorKind::NotFound.into()));
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(Default::default(), cx);
        });
        let terminal = cx.update(|cx| {
            let settings = Settings::default();
            let tab = TabNote::default();
            Terminal::open_kept(&home.keeper, shell(&home), None, tab, None, &settings, cx).unwrap()
        });
        terminal.update(cx, |terminal, cx| terminal.stop(cx));
        home.until("the refusal", |_| {
            cx.run_until_parked();
            terminal.read_with(cx, |terminal, _| terminal.kept_id().is_none())
        });
        assert_eq!(terminal.read_with(cx, |terminal, _| terminal.pid()), None);
        drop(terminal);
        home.leave();
    }

    #[gpui_kit::test]
    fn without_a_keeper_a_terminal_opens_here_with_what_was_typed(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let mut home = Home::new("terminal-stays-here");
        home.keeper = Keeper::started_by(&home.data, |_| Err(io::ErrorKind::NotFound.into()));
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(Default::default(), cx);
        });
        let terminal = cx.update(|cx| {
            let settings = Settings::default();
            let tab = TabNote::default();
            Terminal::open_kept(&home.keeper, shell(&home), None, tab, None, &settings, cx).unwrap()
        });
        terminal.read_with(cx, |terminal, _| {
            assert!(terminal.kept_id().is_some());
            terminal.write(b"echo ear^ly\r".as_slice());
        });
        shows(&terminal, "early", cx);
        terminal.read_with(cx, |terminal, _| assert!(terminal.kept_id().is_none()));
        terminal.update(cx, |terminal, cx| terminal.stop(cx));
        drop(terminal);
        home.leave();
    }
}
