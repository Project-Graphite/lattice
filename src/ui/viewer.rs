mod brackets;
mod commands;
mod crumbs;
mod edit;
mod find;
mod format;
mod grow;
mod history;
mod html;
pub mod language;
pub mod lines;
pub mod media;
mod minimap;
mod office;
mod paged;
mod preview;
mod recall;
mod remarks;
mod review;
pub mod safety;
pub mod sample;
mod saving;
mod status;
mod text;

use super::asker::About;
use super::composer::{Adding, Beside};
use super::desk::Desk;
use super::parts::{HubExt, after, after_in, follow_width, spawn_then};
use super::remarks::Remarks;
use super::saying::Piece;
use super::{Hub, HubEvent, Open, empty, icon, tool};
use crate::direct::Until;
use crate::files;
use crate::local_history::{self, Why};
use crate::lsp;
use crate::mailbox::locked;
use crate::menus::Listed;
use crate::office::{Office, ending, is_office};
use crate::settings::{Autosave, EditorSettings};
use crate::system::{REVEAL, folded};
use crate::theme::ink;
use crate::ui::floating::DropdownMenu;
use crate::ui::web::finding::Finder;
use crate::ui::workspace::linking::{Destination, Linking};
use crate::wsl;
pub use commands::{GoToLine, WriteNote, palette_commands};
use find::Bar;
use format::{Encoding, Rules};
pub use format::{Shape, language as language_of};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::diff::{DiffFile, DiffMode, DiffState};
use gpui_kit::component::input::{EditorState, Escape, Position, Rope, RopeExt};
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::component::{Selectable, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use html::{Html, HtmlEvent};
use media::Picture;
use paged::Paged;
use preview::{Preview, Rich};
use safety::{Draft, Drafts, Stamp};
use status::item;
use std::cell::Cell;
use std::fs;
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;
use text::Code;
pub use text::centre_cursor;

const EDIT_LIMIT: u64 = 16 * 1024 * 1024;
const PICTURES: [&str; 7] = ["png", "jpg", "jpeg", "gif", "webp", "bmp", "ico"];
const LOOK_EVERY: Duration = Duration::from_secs(1);
const LONGEST_QUOTE: usize = 4_000;
const WORDS_FIT: Pixels = px(480.);
const CHANGED: &str = "the file changed on disk";

#[derive(Clone, Copy, PartialEq)]
enum Shown {
    Source,
    Preview,
    Both,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum By {
    Pause,
    Leaving,
    Decision,
    Hand,
}

struct Outgoing {
    before: SharedString,
    tidied: String,
    shape: Shape,
    bytes: Vec<u8>,
}

struct Loaded {
    text: String,
    shape: Shape,
    stamp: Stamp,
    rules: Rules,
    draft: Option<Draft>,
}

enum Read {
    Text(Box<Loaded>),
    Picture,
    Paged { bytes: bool },
    Office(Result<Arc<Office>, String>, Stamp),
}

enum Body {
    Waiting,
    Text(Box<Code>),
    Picture(Entity<Picture>),
    Paged(Entity<Paged>),
    Office(Entity<office::Page>, #[expect(dead_code)] Subscription),
    Other(&'static str, String),
}

struct Conflict {
    compare: Entity<DiffState>,
    theirs: String,
    shape: Shape,
    stamp: Stamp,
}

pub struct FileTab {
    hub: Entity<Hub>,
    desk: Entity<Desk>,
    pub path: PathBuf,
    focus: FocusHandle,
    drafts: Drafts,
    body: Body,
    pub unsaved: bool,
    is_saved_by_hand: bool,
    gone: bool,
    shown: Shown,
    conflict: Option<Conflict>,
    putting_back: Option<String>,
    bar: Option<Bar>,
    going_to: Option<(u32, u32)>,
    hidden: bool,
    pub covered: bool,
    is_wide: Rc<Cell<bool>>,
    autosave: Autosave,
    pub saves: usize,
    _working: Option<Task<()>>,
    _formatting: Option<Task<()>>,
    _watching: Option<Task<()>>,
    remarks: Remarks,
    pointed: Option<usize>,
    _subscriptions: [Subscription; 7],
}

pub enum FileEvent {
    Changed,
    Moved,
    Key(String),
    Link(Open, Destination),
    Shown,
}

impl EventEmitter<FileEvent> for FileTab {}

impl Focusable for FileTab {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

fn read(path: &Path, draft: Option<Draft>) -> io::Result<Read> {
    let metadata = match fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(error) => {
            let Some(draft) = draft else {
                return Err(error);
            };
            return Ok(Read::Text(Box::new(Loaded {
                text: String::new(),
                shape: draft.shape(),
                stamp: Stamp::default(),
                rules: Rules::of(path),
                draft: Some(draft),
            })));
        }
    };
    if PICTURES.contains(&ending(path).as_str()) {
        return Ok(Read::Picture);
    }
    if is_office(path) {
        return Ok(Read::Office(
            Office::open(path).map(Arc::new),
            Stamp::of(&metadata),
        ));
    }
    if metadata.len() > EDIT_LIMIT {
        let mut head = [0; 8192];
        let read = fs::File::open(path)?.read(&mut head)?;
        return Ok(Read::Paged {
            bytes: head[..read].contains(&0),
        });
    }
    let stamp = Stamp::of(&metadata);
    Ok(match Shape::read(&fs::read(path)?) {
        Some((text, shape)) => Read::Text(Box::new(Loaded {
            text,
            shape,
            stamp,
            rules: Rules::of(path),
            draft,
        })),
        None => Read::Paged { bytes: true },
    })
}

impl FileTab {
    pub fn new(
        desk: Entity<Desk>,
        path: PathBuf,
        drafted: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let hub = desk.read(cx).hub.clone();
        let drafts = Drafts::new(&hub.read(cx).paths.data, &path);
        let subscriptions = [
            cx.subscribe_in(&hub, window, |this, _, event, window, cx| match event {
                HubEvent::SettingsChanged => this.follow_settings(window, cx),
                HubEvent::Save(path, until) if this.path.starts_with(path) => {
                    this.save_before(until, cx);
                }
                HubEvent::Reviewed(_) => this.look_for_changes(cx),
                HubEvent::NotesKept => cx.notify(),
                _ => {}
            }),
            cx.observe(&hub, |this, _, cx| this.notice_sessions(cx)),
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this.watch(window, cx);
                } else {
                    this.leave(cx);
                }
            }),
            cx.observe_window_visibility(window, |this, visibility, window, cx| {
                if visibility.is_visible() {
                    this.watch(window, cx);
                } else {
                    this._watching = None;
                }
            }),
            cx.on_app_quit(|this, cx| {
                this.keep_draft_now(cx);
                async {}
            }),
            cx.observe_self(|this, cx| {
                let (file, is_unsaved) = (cx.entity_id(), this.can_save());
                this.hub
                    .update(cx, |hub, cx| hub.note_unsaved(file, is_unsaved, cx));
            }),
            cx.on_release({
                let file = cx.entity_id();
                move |this, cx| {
                    this.hub
                        .update(cx, |hub, cx| hub.note_unsaved(file, false, cx));
                }
            }),
        ];
        let mut this = Self {
            autosave: hub.read(cx).settings.editor.autosave,
            saves: 0,
            hub,
            desk,
            focus: cx.focus_handle(),
            drafts,
            body: Body::Waiting,
            unsaved: false,
            is_saved_by_hand: false,
            gone: false,
            shown: match Rich::of(&path) {
                Some(_) => Shown::Preview,
                None => Shown::Source,
            },
            conflict: None,
            putting_back: None,
            bar: None,
            going_to: None,
            hidden: false,
            covered: false,
            is_wide: Rc::new(Cell::new(true)),
            path,
            _working: None,
            _formatting: None,
            _watching: None,
            remarks: Remarks::default(),
            pointed: None,
            _subscriptions: subscriptions,
        };
        this.load(drafted, window, cx);
        this
    }

    fn settings<'a>(&self, cx: &'a App) -> &'a EditorSettings {
        &self.hub.read(cx).settings.editor
    }

    fn by_hand_only(&self, cx: &App) -> impl FnOnce() -> bool + Send + use<> {
        let hub = self.hub.read(cx);
        let path = self.path.clone();
        let (settings, mods) = (hub.paths.settings.clone(), hub.mods_folder());
        move || {
            let real = |path: &Path| PathBuf::from(folded(&files::real(path).to_string_lossy()));
            let path = real(&path);
            path == real(&settings) || path.starts_with(real(&mods))
        }
    }

    fn autosave_here(&self, cx: &App) -> Autosave {
        if self.is_saved_by_hand {
            Autosave::Off
        } else {
            self.settings(cx).autosave
        }
    }

    fn code(&self) -> Option<&Code> {
        match &self.body {
            Body::Text(code) => Some(code),
            _ => None,
        }
    }

    fn code_mut(&mut self) -> Option<&mut Code> {
        match &mut self.body {
            Body::Text(code) => Some(code),
            _ => None,
        }
    }

    fn editor(&self) -> Option<Entity<EditorState>> {
        self.code().map(|code| code.editor.clone())
    }

    fn help(&self) -> Option<Entity<language::Language>> {
        self.code().map(|code| code.help.clone())
    }

    fn page(&self) -> Option<&Entity<office::Page>> {
        match &self.body {
            Body::Office(page, _) => Some(page),
            _ => None,
        }
    }

    fn html(&self) -> Option<&Entity<Html>> {
        match self.code()?.preview.as_ref()? {
            Preview::Page(page) => Some(page),
            _ => None,
        }
    }

    fn shows_html(&self) -> bool {
        self.shown != Shown::Source
            && self.conflict.is_none()
            && self.html().is_some()
            && self.code().is_some_and(|code| code.comparing.is_none())
    }

    fn only_html(&self) -> Option<Entity<Html>> {
        let is_alone = self.shown == Shown::Preview && self.shows_html();
        self.html().filter(|_| is_alone).cloned()
    }

    pub fn is_page(&self) -> bool {
        self.page().is_some() || self.shows_html()
    }

    pub fn release(&self, cx: &App) {
        if let Some(page) = self.page() {
            page.read(cx).release(cx);
        } else if let Some(page) = self.html() {
            page.read(cx).release(cx);
        }
    }

    pub fn offer(&self, places: Vec<Listed<Linking>>, cx: &App) {
        if let Some(page) = self.html() {
            page.read(cx).offer(places, cx);
        }
    }

    fn hear_html(
        &mut self,
        _: &Entity<Html>,
        event: &HtmlEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            HtmlEvent::Link(open, to) => cx.emit(FileEvent::Link(open.clone(), *to)),
            HtmlEvent::Key(key) => match key.as_str() {
                "find" => {
                    if let Some(page) = self.html().cloned() {
                        page.update(cx, |page, cx| page.find(Finder::open, window, cx));
                    }
                }
                "save" => self.save(cx),
                "preview" => self.toggle_preview(window, cx),
                _ => cx.emit(FileEvent::Key(key.clone())),
            },
        }
    }

    pub fn selection(&self, cx: &App) -> Option<String> {
        if let Some(page) = self.page() {
            return page.read(cx).selection();
        }
        let editor = self.editor()?;
        let editor = editor.read(cx);
        Some(editor.selected_text().to_string())
    }

    #[cfg(test)]
    pub fn cursor(&self, cx: &App) -> Option<(u32, u32)> {
        let at = self.editor()?.read(cx).cursor_position();
        Some((at.line + 1, at.character + 1))
    }

    pub fn moved_to(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.has_kept(self.drafts.put_now(None), cx);
        let reads_the_same = self.unsaved || ending(&path) == ending(&self.path);
        self.drafts = Drafts::new(&self.hub.read(cx).paths.data, &path);
        self.hub
            .update(cx, |hub, cx| hub.follow_moved_file(&self.path, &path, cx));
        self.path = path;
        if reads_the_same {
            if let Some(help) = self.help() {
                let path = self.path.clone();
                help.update(cx, |help, cx| help.moved(path, cx));
            }
            if let Some(page) = self.html().cloned() {
                let project = language::project_of(self.desk.read(cx), &self.path, cx);
                let path = self.path.clone();
                page.update(cx, |page, cx| page.moved(path, project, window, cx));
            }
            let path = self.path.clone();
            let by_hand_only = self.by_hand_only(cx);
            let reading = async move { (Rules::of(&path), by_hand_only(), path) };
            spawn_then(cx, reading, |this, (rules, is_saved_by_hand, path), _| {
                if this.path != path {
                    return;
                }
                this.is_saved_by_hand = is_saved_by_hand;
                if let Some(code) = this.code_mut() {
                    code.rules = rules;
                }
            })
            .detach();
            self.keep_draft(cx);
            self.load_history(cx);
            self.watch(window, cx);
            cx.notify();
        } else {
            self.load(true, window, cx);
        }
    }

    pub fn lines(&self, cx: &App) -> Option<(usize, usize)> {
        let editor = self.editor()?.read(cx);
        let range = editor.selected_range();
        let text = editor.text();
        let line = |at| text.offset_to_point(at).row;
        let first = line(range.start);
        let last = match text.offset_to_point(range.end) {
            end if end.column == 0 && end.row > first => end.row - 1,
            end => end.row,
        };
        (!range.is_empty()).then_some((first + 1, last + 1))
    }

    pub fn beside(&self, cx: &App) -> Beside {
        let chosen = self.editor().filter(|_| self.unsaved).map(|editor| {
            let whole = editor.read(cx).selected_text();
            let mut chosen = whole.chars().take(LONGEST_QUOTE).collect::<String>();
            if chosen.len() < whole.len() {
                chosen += "\n\n[The rest is left out]";
            }
            chosen
        });
        let about = match self.lines(cx) {
            Some(lines) => About::lines(&self.path, lines, chosen.as_deref()),
            None => About::file(&self.path, None),
        };
        Beside {
            path: self.path.clone(),
            about,
        }
    }

    pub fn adding(&self, cx: &App) -> Adding {
        let path = self.path.clone();
        let lines = self.lines(cx);
        match self.selection(cx).filter(|text| !text.trim().is_empty()) {
            Some(text) if self.unsaved || lines.is_none() => Adding::Piece(Piece {
                label: About::file(&path, lines).label,
                text,
                is_own: false,
            }),
            Some(_) => Adding::Place(path, lines),
            None => Adding::Place(path, None),
        }
    }

    pub fn about(&self, cx: &App) -> About {
        if let Some(page) = self.page() {
            let mut about = About::file(&self.path, None);
            about.text += &page.read(cx).told();
            return about;
        }
        let Some(editor) = self.editor() else {
            return About::file(&self.path, None);
        };
        let editor = editor.read(cx);
        let text = editor.value();
        if let Some(conflict) = &self.conflict {
            let mut about = About::file(&self.path, None);
            about.text += &format!(
                " Something else changed it while I had unsaved edits. From the file on disk (-) to mine (+):\n\n{}",
                similar::TextDiff::from_lines(conflict.theirs.as_str(), &text).unified_diff()
            );
            return about;
        }
        if let Some((lines, change)) = self.code().and_then(|code| code.open_change(&text)) {
            let mut about = About::file(&self.path, Some(lines));
            about.text += &format!(" This changed there since the last commit:\n\n{change}");
            return about;
        }
        About::selected(&self.path, &text, editor.selected_range(), self.unsaved)
    }

    fn ask(&self, cx: &mut Context<Self>) {
        let about = self.about(cx);
        self.hub.open(Open::About(about), cx);
    }

    fn load(&mut self, drafted: bool, window: &mut Window, cx: &mut Context<Self>) {
        let (path, drafts) = (self.path.clone(), self.drafts.clone());
        let data = self.hub.read(cx).paths.data.clone();
        let by_hand_only = self.by_hand_only(cx);
        let reading = cx.background_spawn(async move {
            let found = read(&path, drafted.then(|| drafts.read()).flatten());
            let kept = match &found {
                Ok(Read::Text(_)) => local_history::keep(&data, &path, Why::Opened),
                _ => Ok(()),
            };
            (found, kept, by_hand_only())
        });
        let opening = after_in(reading, window, cx, |this, read, window, cx| {
            let (read, kept, is_saved_by_hand) = read;
            this.is_saved_by_hand = is_saved_by_hand;
            this.not_copied(kept, cx);
            this.conflict = None;
            this.bar = None;
            this.unsaved = false;
            this.gone = false;
            let path = this.path.clone();
            this.body = match read {
                Ok(Read::Text(loaded)) => this.open_text(*loaded, window, cx),
                Ok(Read::Picture) => Body::Picture(cx.new(|cx| Picture::new(path, cx))),
                Ok(Read::Paged { bytes }) => Body::Paged(cx.new(|cx| Paged::new(path, bytes, cx))),
                Ok(Read::Office(Ok(office), stamp)) => this.open_office(office, stamp, window, cx),
                Ok(Read::Office(Err(problem), _)) => {
                    Body::Other("This document could not be opened", problem)
                }
                Err(error) => Body::Other("This file could not be read", error.to_string()),
            };
            if this.focus.is_focused(window) {
                this.focus(window, cx);
            }
            this.watch(window, cx);
            if this.unsaved && this.conflict.is_none() {
                this.wait_for_pause(cx);
            }
            this.find_remarks(cx);
            this.put_back_waiting(window, cx);
            cx.emit(FileEvent::Changed);
            cx.notify();
        });
        self._working = Some(opening);
    }

    fn open_office(
        &self,
        office: Arc<Office>,
        stamp: Stamp,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Body {
        let (hub, path) = (self.hub.clone(), self.path.clone());
        let shown = !self.hidden && !self.covered;
        let page = cx.new(|cx| {
            let mut page = office::Page::new(hub, path, office, stamp, window, cx);
            page.show(shown, window, cx);
            page
        });
        let keys = cx.subscribe(&page, |_, _, office::KeyPressed(key), cx| {
            cx.emit(FileEvent::Key(key.clone()));
        });
        Body::Office(page, keys)
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.body {
            Body::Text(code) if self.shown != Shown::Preview && self.conflict.is_none() => {
                self.release(cx);
                code.editor
                    .update(cx, |editor, cx| editor.focus(window, cx));
            }
            _ => window.focus(&self.focus, cx),
        }
    }

    pub fn at(&self, cx: &App) -> Option<(u32, u32)> {
        self.going_to.or_else(|| {
            let editor = self.editor().filter(|_| self.shown != Shown::Preview)?;
            let at = editor.read(cx).cursor_position();
            Some((at.line + 1, at.character + 1))
        })
    }

    pub fn place(&self, cx: &App) -> Open {
        let path = self.path.clone();
        match self.at(cx) {
            Some((line, column)) => Open::FileAt { path, line, column },
            None => Open::File(path),
        }
    }

    pub fn go_to(&mut self, line: u32, column: u32, window: &mut Window, cx: &mut Context<Self>) {
        self.going_to = Some((line, column));
        if self.shown == Shown::Preview {
            self.shown = Shown::Source;
        }
        self.focus(window, cx);
        cx.notify();
    }

    fn arrive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Body::Paged(paged) = &self.body {
            if let Some((line, _)) = self.going_to.take() {
                paged.update(cx, |paged, cx| paged.go_to(line, cx));
            }
            return;
        }
        let Some(editor) = self.editor() else {
            return;
        };
        let Some((line, column)) = self.going_to.take() else {
            return;
        };
        editor.update(cx, |editor, cx| {
            let position = Position::new(line.saturating_sub(1), column.saturating_sub(1));
            editor.unfold_at(position, cx);
            let offset = editor.text().position_to_offset(&position);
            editor.set_selected_range(offset..offset, cx);
        });
        window.on_next_frame(move |window, _| {
            window.on_next_frame(move |_, cx| editor.update(cx, text::centre_cursor));
        });
    }

    pub fn show(&mut self, shown: bool, window: &mut Window, cx: &mut Context<Self>) {
        if shown == self.hidden {
            self.hidden = !shown;
            if shown {
                self.watch(window, cx);
                self.load_history(cx);
                self.look_for_changes(cx);
            } else {
                self._watching = None;
                self.leave(cx);
            }
        }
        self.show_page(window, cx);
    }

    fn shows_html_now(&self) -> bool {
        self.shows_html() && !self.hidden && !self.covered
    }

    fn show_page(&self, window: &mut Window, cx: &mut Context<Self>) {
        let is_open = !self.hidden && !self.covered;
        if let Some(page) = self.page().cloned() {
            page.update(cx, |page, cx| page.show(is_open, window, cx));
        } else if let Some(page) = self.html().cloned() {
            let is_shown = self.shows_html_now();
            page.update(cx, |page, cx| page.show(is_shown, window, cx));
        }
    }

    fn leave(&mut self, cx: &mut Context<Self>) {
        if self.autosave_here(cx) == Autosave::OnLeave {
            self.write(By::Leaving, cx);
        }
    }

    fn watch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if (self.code().is_none() && self.page().is_none()) || self.hidden {
            return;
        }
        let path = self.path.clone();
        self._watching = Some(cx.spawn_in(window, async move |this, cx| {
            let mut seen = None;
            let mut misses = 0;
            loop {
                let share = wsl::generation(&path);
                if share.is_some() && share == seen && misses != 1 {
                    cx.background_executor().timer(LOOK_EVERY).await;
                    continue;
                }
                seen = share;
                let looked = path.clone();
                let found = cx
                    .background_spawn(async move {
                        fs::metadata(looked).map(|metadata| Stamp::of(&metadata))
                    })
                    .await;
                let alive = this.update_in(cx, |this, window, cx| {
                    misses = match &found {
                        Err(error) if error.kind() == io::ErrorKind::NotFound => misses + 1,
                        _ => 0,
                    };
                    if let Ok(found) = found {
                        this.seen(found, window, cx);
                    } else if misses > 1 {
                        this.set_gone(true, cx);
                    }
                });
                if alive.is_err() {
                    break;
                }
                cx.background_executor().timer(LOOK_EVERY).await;
            }
        }));
    }

    fn set_gone(&mut self, gone: bool, cx: &mut Context<Self>) {
        let writing = self.code().is_none_or(|code| code.writing);
        if gone != self.gone && !writing {
            self.gone = gone;
            cx.emit(FileEvent::Changed);
            cx.notify();
        }
    }

    fn seen(&mut self, found: Stamp, window: &mut Window, cx: &mut Context<Self>) {
        self.set_gone(false, cx);
        if let Some(page) = self.page().cloned() {
            page.update(cx, |page, cx| page.seen(found, cx));
        }
        let Some(code) = self.code() else {
            return;
        };
        let known = self
            .conflict
            .as_ref()
            .map_or(code.stamp, |conflict| conflict.stamp);
        if found == known || code.writing {
            return;
        }
        let (path, encoding) = (self.path.clone(), code.shape.encoding);
        let data = self.hub.read(cx).paths.data.clone();
        let reading = cx.background_spawn(async move {
            let bytes = fs::read(&path).ok()?;
            let (theirs, shape) =
                Shape::read_as(&bytes, encoding).or_else(|| Shape::read(&bytes))?;
            let kept = local_history::keep_bytes(&data, &path, &bytes, Why::Outside);
            Some((theirs, shape, kept))
        });
        after_in(reading, window, cx, move |this, read, window, cx| {
            if let Some((theirs, shape, kept)) = read {
                this.not_copied(kept, cx);
                this.changed_on_disk(theirs, shape, found, window, cx);
            }
        })
        .detach();
    }

    fn compared(&self, old: &str, new: &str, cx: &mut Context<Self>) -> Entity<DiffState> {
        let name = files::name(&self.path);
        let patch = lines::patch(&name, &name, old, new);
        let files = DiffFile::parse(&patch).unwrap_or_default();
        cx.new(|cx| DiffState::new(files, cx).with_mode(DiffMode::Split))
    }

    fn adopt(
        &mut self,
        theirs: &str,
        shape: Shape,
        stamp: Stamp,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(code) = self.code_mut() {
            code.stamp = stamp;
            code.shape = shape;
            code.converted = false;
            code.saved = Rope::from(theirs);
            code.tidied = None;
            let editor = code.editor.clone();
            text::replace_text(&editor, theirs, window, cx);
            self.settle(cx);
        }
    }

    fn changed_on_disk(
        &mut self,
        theirs: String,
        shape: Shape,
        stamp: Stamp,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (unsaved, had_conflict) = (self.unsaved, self.conflict.is_some());
        let Some(code) = self.code_mut() else {
            return;
        };
        let mine = code.editor.read(cx).value();
        let untouched = code.saved == theirs.as_str();
        if unsaved && untouched && (code.converted || code.shape == shape) {
            code.stamp = stamp;
            self.conflict = None;
        } else if !unsaved || mine.as_ref() == theirs {
            let is_committed = code.history.base.is_some();
            self.conflict = None;
            self.adopt(&theirs, shape, stamp, window, cx);
            if is_committed {
                self.load_history(cx);
            }
        } else {
            self.conflict = Some(Conflict {
                compare: self.compared(&theirs, &mine, cx),
                theirs,
                shape,
                stamp,
            });
        }
        if had_conflict != self.conflict.is_some() && self.focus.contains_focused(window, cx) {
            self.focus(window, cx);
        }
        cx.notify();
    }

    fn take_theirs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(conflict) = self.conflict.take() {
            self.adopt(&conflict.theirs, conflict.shape, conflict.stamp, window, cx);
            self.focus(window, cx);
            cx.notify();
        }
    }

    fn keep_mine(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(conflict) = self.conflict.take() else {
            return;
        };
        if let Some(code) = self.code_mut() {
            code.stamp = conflict.stamp;
        }
        self.save(cx);
        self.focus(window, cx);
        cx.notify();
    }

    fn settle(&mut self, cx: &mut Context<Self>) {
        let Some(code) = self.code() else {
            return;
        };
        let unsaved = code.converted
            || code.writing
            || code.tidied.is_none() && *code.editor.read(cx).text() != code.saved;
        if unsaved != self.unsaved {
            self.unsaved = unsaved;
            cx.emit(FileEvent::Changed);
            cx.notify();
        }
    }

    fn edited(&mut self, cx: &mut Context<Self>) {
        if let Some(code) = self.code_mut() {
            code.tidied = None;
        }
        self.settle(cx);
        self.find_again(cx);
        self.mark_changes(cx);
        self.follow_changes(cx);
        self.update_preview(cx);
        self.colour_brackets(cx);
        self.draw_minimap(cx);
        let Some(code) = self.code_mut() else {
            return;
        };
        if code.cannot_save.take().is_some() {
            cx.notify();
        }
        self.wait_for_pause(cx);
    }

    fn wait_for_pause(&mut self, cx: &mut Context<Self>) {
        let Some(code) = self.code_mut() else {
            return;
        };
        code.drafting = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(400))
                .await;
            this.update(cx, |this, cx| this.keep_draft(cx)).ok();
            cx.background_executor()
                .timer(Duration::from_millis(600))
                .await;
            this.update(cx, |this, cx| {
                if this.autosave_here(cx) == Autosave::AfterPause {
                    this.write(By::Pause, cx);
                }
            })
            .ok();
        }));
    }

    fn draft(&self, cx: &App) -> Option<Draft> {
        let code = self.code().filter(|_| self.unsaved)?;
        let text = code.editor.read(cx).value().to_string();
        Some(Draft::new(
            &self.path,
            text,
            code.shape,
            code.chosen,
            code.stamp,
        ))
    }

    pub fn is_saved(&self) -> bool {
        !self.unsaved && !matches!(self.body, Body::Waiting)
    }

    pub fn comes_back(&self, cx: &App) -> bool {
        let is_on_disk = self.code().is_none() || self.path.exists();
        (!self.unsaved && is_on_disk)
            || matches!(read(&self.path, self.draft(cx)), Ok(Read::Text(_)))
    }

    fn keep_draft(&self, cx: &mut Context<Self>) {
        if self.code().is_none() {
            return;
        }
        after(self.drafts.put(self.draft(cx), cx), cx, |this, kept, cx| {
            this.has_kept(kept, cx);
        })
        .detach();
    }

    pub fn keep_draft_now(&self, cx: &mut Context<Self>) -> bool {
        self.code().is_none() || self.has_kept(self.drafts.put_now(self.draft(cx).as_ref()), cx)
    }

    pub fn clashes_with(&self, twin: &Self, cx: &App) -> bool {
        self.drafts.file == twin.drafts.file
            && self
                .draft(cx)
                .zip(twin.draft(cx))
                .is_some_and(|(mine, theirs)| mine.differs_from(&theirs))
    }

    pub fn hand_over(&mut self) {
        if self.code().is_some() {
            self.body = Body::Waiting;
        }
    }

    fn fail(&self, message: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.hub.fail(message, cx);
    }

    fn has_kept(&self, kept: io::Result<()>, cx: &mut Context<Self>) -> bool {
        if let Err(error) = &kept {
            self.fail(
                format!("Couldn't save a copy of your unsaved edits: {error}"),
                cx,
            );
        }
        kept.is_ok()
    }

    pub fn loses_text(&self, cx: &App) -> bool {
        self.unsaved
            && (self.gone || self.conflict.is_some() || self.autosave_here(cx) == Autosave::Off)
    }

    pub fn close(&mut self, cx: &mut Context<Self>) -> bool {
        if self._formatting.take().is_some()
            && let Some(help) = self.help()
        {
            help.update(cx, |help, _| help.stop_formatting());
        }
        let autosaved = self.unsaved && !self.loses_text(cx);
        let Some(code) = self.code_mut() else {
            return true;
        };
        code.drafting = None;
        if autosaved && let Err(problem) = self.write_now(false, cx) {
            let is_kept = self.keep_draft_now(cx);
            let name = files::name(&self.path);
            let then = if is_kept {
                "your text is kept"
            } else {
                "so it stays open"
            };
            self.fail(format!("Couldn't save {name}, {then}: {problem}"), cx);
            return is_kept;
        }
        self.unsaved = false;
        self.has_kept(self.drafts.put_now(None), cx);
        true
    }

    fn write_now(&mut self, brings_back: bool, cx: &mut Context<Self>) -> Result<(), String> {
        let Some(code) = self.code() else {
            return Ok(());
        };
        let mut outgoing = code.outgoing(By::Leaving, cx)?;
        let (disk, bytes) = (&code.disk, std::mem::take(&mut outgoing.bytes));
        let stamp = safety::save(
            disk,
            &self.path,
            &bytes,
            code.stamp,
            None,
            true,
            brings_back,
        )
        .map_err(|error| error.to_string())?
        .ok_or(CHANGED)?;
        self.keep_saved(bytes, cx);
        self.has_saved(outgoing, stamp, cx);
        Ok(())
    }

    fn has_saved(&mut self, outgoing: Outgoing, stamp: Stamp, cx: &mut Context<Self>) {
        let Some(code) = self.code_mut() else {
            return;
        };
        code.stamp = stamp;
        code.shape = outgoing.shape;
        code.converted = false;
        code.saved = Rope::from(outgoing.tidied.as_str());
        code.help.update(cx, |help, _| help.saved());
        if outgoing.tidied != outgoing.before.as_ref()
            && code.editor.read(cx).value() == outgoing.before
        {
            code.tidied = Some(outgoing.tidied);
        }
        self.gone = false;
        self.saves += 1;
        cx.emit(FileEvent::Changed);
    }

    pub fn save(&mut self, cx: &mut Context<Self>) {
        self.format_and_write(By::Hand, cx);
    }

    fn format_and_write(&mut self, by: By, cx: &mut Context<Self>) {
        match self
            .code()
            .filter(|code| self.unsaved || by == By::Hand && code.autosaved)
            .filter(|_| self.conflict.is_none())
            .map(|code| (code.help.clone(), code.indent))
            .and_then(|(help, indent)| help.update(cx, |help, cx| help.before_save(indent, cx)))
        {
            Some(formatting) => {
                self._formatting = Some(after(formatting, cx, move |this, (), cx| {
                    this._formatting = None;
                    this.write(by, cx);
                    cx.notify();
                }));
                cx.notify();
            }
            None => self.write(by, cx),
        }
    }

    fn is_left_untidy(&self, cx: &App) -> bool {
        self.code()
            .filter(|code| code.autosaved)
            .is_some_and(|code| {
                code.outgoing(By::Hand, cx)
                    .is_ok_and(|outgoing| code.saved != outgoing.tidied.as_str())
            })
    }

    fn can_save(&self) -> bool {
        let code = self
            .code()
            .filter(|_| self.unsaved && !self.gone && self.conflict.is_none());
        code.is_some_and(|code| code.tidied.is_none() && code.cannot_save.is_none())
    }

    fn save_before(&mut self, until: &Until, cx: &mut Context<Self>) {
        if self.can_save()
            && !*locked(&until.is_over)
            && let Some(code) = self.code_mut()
        {
            code.holds.push(until.clone());
            self.write(By::Pause, cx);
        }
    }

    fn write(&mut self, by: By, cx: &mut Context<Self>) {
        if let Some(code) = self.code_mut().filter(|code| code.writing) {
            code.save_again = code.save_again.max(Some(by));
            return;
        }
        let wanted = if self.gone {
            by == By::Hand
        } else {
            self.unsaved || by == By::Hand && self.is_left_untidy(cx)
        };
        if !wanted || self.conflict.is_some() {
            return;
        }
        let Some(code) = self.code_mut() else {
            return;
        };
        let mut outgoing = match code.outgoing(by, cx) {
            Ok(outgoing) => outgoing,
            Err(problem) => {
                code.cannot_save = Some(problem.clone().into());
                code.holds.clear();
                let is_told = std::mem::replace(&mut code.told_failure, true);
                cx.notify();
                if by != By::Pause || !is_told {
                    self.fail(format!("Not saved: {problem}"), cx);
                }
                return;
            }
        };
        code.writing = true;
        cx.notify();
        let is_over = code.holds.first().map(|until| until.is_over.clone());
        let why = if by == By::Pause && is_over.is_none() {
            Why::Autosaved
        } else {
            Why::Saved
        };
        let (known, disk, path) = (code.stamp, code.disk.clone(), self.path.clone());
        let data = self.hub.read(cx).paths.data.clone();
        let bytes = std::mem::take(&mut outgoing.bytes);
        let writing = cx.background_spawn(async move {
            let is_over = is_over.as_deref();
            let written = safety::save(&disk, &path, &bytes, known, is_over, false, by == By::Hand);
            let kept = match written {
                Ok(Some(_)) => local_history::keep_bytes(&data, &path, &bytes, why),
                _ => Ok(()),
            };
            (written, kept)
        });
        self._working = Some(after(writing, cx, move |this, (written, kept), cx| {
            this.not_copied(kept, cx);
            let name = files::name(&this.path);
            let Some(code) = this.code_mut() else {
                return;
            };
            code.writing = false;
            code.cannot_save = written.as_ref().err().map(|error| error.to_string().into());
            let is_told = std::mem::replace(&mut code.told_failure, written.is_err());
            if matches!(written, Ok(Some(_))) {
                code.autosaved = by != By::Hand;
            }
            let holds = std::mem::take(&mut code.holds);
            let again = code.save_again.take();
            let latest = *locked(&code.disk);
            match written {
                Ok(Some(stamp)) if latest == Some(stamp) => {
                    this.has_saved(outgoing, stamp, cx);
                    this.hub.update(cx, |hub, cx| {
                        if by == By::Hand {
                            hub.say(format!("Saved {name}"), cx);
                        }
                        hub.reread_settings(cx);
                    });
                    this.tell_of_changes(cx);
                }
                Ok(None) if by == By::Hand && again != Some(By::Hand) => {
                    this.fail(format!("Not saved: {name} changed on disk"), cx);
                }
                Ok(_) => {}
                Err(_) if by == By::Pause && is_told => {}
                Err(error) => this.fail(format!("Not saved: {error}"), cx),
            }
            this.settle(cx);
            this.keep_draft(cx);
            if let Some(by) = again {
                this.write(by, cx);
                if let Some(code) = this.code_mut().filter(|code| code.writing) {
                    code.holds = holds;
                }
            }
            cx.notify();
        }));
    }

    fn reopen_as(&mut self, encoding: Encoding, window: &mut Window, cx: &mut Context<Self>) {
        if self.unsaved {
            return self.fail(
                "Save or undo your changes before reopening with another encoding",
                cx,
            );
        }
        let Some(stamp) = self.code().map(|code| code.stamp) else {
            return;
        };
        match fs::read(&self.path)
            .ok()
            .and_then(|bytes| Shape::read_as(&bytes, encoding))
        {
            Some((theirs, shape)) => self.adopt(&theirs, shape, stamp, window, cx),
            None => {
                let name = encoding.name();
                self.fail(format!("This file cannot be read as {name}"), cx);
            }
        }
        cx.notify();
    }

    fn convert(&mut self, shape: Shape, cx: &mut Context<Self>) {
        if let Some(code) = self.code_mut()
            && code.shape != shape
        {
            code.shape = shape;
            code.chosen = true;
            code.converted = true;
            self.unsaved = true;
            cx.emit(FileEvent::Changed);
            self.keep_draft(cx);
            cx.notify();
        }
    }

    fn change_editor(
        &mut self,
        change: impl FnOnce(&mut EditorSettings) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.hub
            .change_settings(|settings| change(&mut settings.editor), cx);
    }

    fn follow_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let settings = self.settings(cx).clone();
        if let Some(editor) = self.editor() {
            text::apply(&editor, &settings, window, cx);
        }
        if settings.autosave != self.autosave {
            self.autosave = settings.autosave;
            self.follow_autosave(window, cx);
        }
        self.mark_changes(cx);
        cx.notify();
        self.colour_brackets(cx);
        self.draw_minimap(cx);
    }

    fn follow_autosave(&mut self, window: &Window, cx: &mut Context<Self>) {
        let is_here = window.is_window_active() && self.focus.contains_focused(window, cx);
        match self.autosave {
            Autosave::AfterPause if self.unsaved => self.wait_for_pause(cx),
            Autosave::OnLeave if !is_here => self.leave(cx),
            _ => {}
        }
    }

    fn update_preview(&mut self, cx: &mut Context<Self>) {
        if self.shown == Shown::Source {
            return;
        }
        if let Some(code) = self.code()
            && let Some(preview) = &code.preview
        {
            let value = code.editor.read(cx).value();
            preview.update(&value, cx);
        }
    }

    fn show_as(&mut self, shown: Shown, window: &mut Window, cx: &mut Context<Self>) {
        self.shown = shown;
        self.update_preview(cx);
        self.focus(window, cx);
        cx.notify();
    }

    fn toggle_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = if self.shown == Shown::Source {
            Shown::Preview
        } else {
            Shown::Source
        };
        self.show_as(next, window, cx);
    }

    fn options(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        let settings = self.settings(cx).clone();
        Button::new("editor-options")
            .ghost()
            .xsmall()
            .icon(icon(IconName::Ellipsis, 14.))
            .tooltip("Editor options")
            .accessibility_label("Editor options")
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                options_menu(menu, &this, &settings)
            })
    }

    fn header(&self, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let (reveal, usual) = (self.path.clone(), self.path.clone());
        let rich = Rich::of(&self.path).filter(|_| self.code().is_some());
        follow_width(h_flex(), WORDS_FIT, &self.is_wide, cx)
            .h(px(38.))
            .flex_shrink_0()
            .px_3()
            .gap_1()
            .border_b_1()
            .border_color(ink.outline)
            .text_size(px(12.))
            .child(self.crumbs(cx))
            .when(self.code().is_some() || self.gone, |this| {
                this.child(self.saving_view(cx))
            })
            .child(
                tool("ask", IconName::BotMessageSquare, "Ask an agent")
                    .on_click(cx.listener(|this, _, _, cx| this.ask(cx))),
            )
            .child(
                tool("file-history", IconName::RotateCcwClock, "File history")
                    .on_click(cx.listener(|this, _, _, cx| this.show_history(cx))),
            )
            .children(
                self.page()
                    .cloned()
                    .map(|page| page.update(cx, |page, cx| page.tools(cx)))
                    .unwrap_or_default(),
            )
            .when_some(rich, |this, rich| {
                this.children(rich.views().iter().map(|&(shown, name, symbol)| {
                    tool(name, symbol, name)
                        .selected(self.shown == shown)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.show_as(shown, window, cx);
                        }))
                }))
            })
            .when(
                self.html().is_some() && self.hub.read(cx).on("web"),
                |this| {
                    this.child(
                        tool("in-browser", IconName::Globe, "Open in browser").on_click(
                            cx.listener(|this, _, _, cx| {
                                let (url, private) = (lsp::text::uri(&this.path), false);
                                this.hub.open(Open::Tab { url, private }, cx);
                            }),
                        ),
                    )
                },
            )
            .when(self.code().is_some_and(Code::in_git), |this| {
                this.child(
                    tool(
                        "compare",
                        IconName::GitCompare,
                        "Compare with the last commit",
                    )
                    .selected(self.code().is_some_and(|code| code.comparing.is_some()))
                    .on_click(cx.listener(|this, _, window, cx| this.compare(window, cx))),
                )
            })
            .child(
                tool("reveal", IconName::FolderOpen, REVEAL)
                    .on_click(move |_, _, cx| cx.reveal_path(&reveal)),
            )
            .child(
                tool("usual-app", IconName::ExternalLink, "Open in default app")
                    .on_click(move |_, _, cx| cx.open_with_system(&usual)),
            )
            .when(self.code().is_some(), |this| this.child(self.options(cx)))
    }

    fn conflict_view(&self, conflict: &Conflict, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let button = |id: &'static str, label: &'static str| Button::new(id).xsmall().label(label);
        v_flex()
            .flex_1()
            .min_h_0()
            .child(
                h_flex()
                    .px_4()
                    .py_2()
                    .gap_2()
                    .bg(ink.raised)
                    .text_size(px(12.5))
                    .child(icon(IconName::TriangleAlert, 13.).text_color(ink.warning))
                    .child(div().flex_1().child(
                        "This file changed on disk. The disk version is on the left, yours on the right.",
                    ))
                    .child(
                        button("ask-about-both", "Ask an agent")
                            .on_click(cx.listener(|this, _, _, cx| this.ask(cx))),
                    )
                    .child(
                        button("theirs", "Load from disk")
                            .on_click(cx.listener(|this, _, window, cx| this.take_theirs(window, cx))),
                    )
                    .child(
                        button("mine", "Overwrite with mine")
                            .danger()
                            .on_click(cx.listener(|this, _, window, cx| this.keep_mine(window, cx))),
                    ),
            )
            .child(
                div().flex_1().min_h_0().child(
                    gpui_kit::component::diff::Diff::new(&conflict.compare).header_visible(false),
                ),
            )
    }
}

fn options_menu(
    menu: PopupMenu,
    this: &WeakEntity<FileTab>,
    settings: &EditorSettings,
) -> PopupMenu {
    let mut now = settings.clone();
    let mut menu = menu.min_w(px(230.));
    for (label, flag) in EditorSettings::FLAGS {
        let on = *flag(&mut now);
        menu = menu.item(item(this, label, on, move |this, _, cx| {
            this.change_editor(move |settings| *flag(settings) = !on, cx);
        }));
    }
    menu = menu
        .separator()
        .item(item(this, "File history", false, |this, _, cx| {
            this.show_history(cx);
        }))
        .separator();
    for (label, step) in [
        ("Bigger text", 1.),
        ("Smaller text", -1.),
        (
            "Standard text size",
            EditorSettings::default().text_size - settings.text_size,
        ),
    ] {
        menu = menu.item(item(this, label, false, move |this, _, cx| {
            this.change_editor(move |settings| settings.text_size_by(step), cx);
        }));
    }
    menu
}

impl Code {
    fn outgoing(&self, by: By, cx: &App) -> Result<Outgoing, String> {
        let editor = self.editor.read(cx);
        let before = editor.value();
        let tidied = match by {
            By::Pause => {
                let row = |(range, _): (std::ops::Range<usize>, bool)| {
                    editor.text().offset_to_position(range.end).line as usize
                };
                let being_typed = editor.selections().into_iter().map(row).collect::<Vec<_>>();
                self.rules.tidy_around(&before, &being_typed)
            }
            By::Decision => before.to_string(),
            By::Hand | By::Leaving => self.rules.tidy(&before),
        };
        let mut shape = self.shape;
        if !self.chosen && by != By::Decision {
            shape.encoding = self.rules.encoding.unwrap_or(shape.encoding);
            shape.windows_lines = self.rules.windows_lines.unwrap_or(shape.windows_lines);
        }
        let bytes = shape.write(&tidied)?;
        Ok(Outgoing {
            before,
            tidied,
            shape,
            bytes,
        })
    }
}

impl Render for FileTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.going_to.is_some() {
            match &self.body {
                Body::Text(code) if code.editor.read(cx).line_height().is_some() => {
                    cx.defer_in(window, Self::arrive);
                }
                Body::Paged(_) => cx.defer_in(window, Self::arrive),
                Body::Text(_) => window.request_animation_frame(),
                _ => {}
            }
        }
        let is_shown = self.html().map(|page| page.read(cx).is_shown());
        if is_shown.is_some_and(|is_shown| is_shown != self.shows_html_now()) {
            cx.defer_in(window, |this, window, cx| {
                this.show_page(window, cx);
                cx.emit(FileEvent::Shown);
            });
        }
        let header = self.header(cx);
        if let Some(tidied) = self.code_mut().and_then(|code| code.tidied.take()) {
            cx.defer_in(window, move |this, window, cx| {
                if let Some(editor) = this.editor() {
                    text::replace_text(&editor, &tidied, window, cx);
                    this.settle(cx);
                }
            });
        }
        let body = match &self.body {
            Body::Waiting => div().flex_1(),
            Body::Picture(picture) => div().flex_1().min_h_0().child(picture.clone()),
            Body::Paged(paged) => div().flex_1().min_h_0().child(paged.clone()),
            Body::Office(page, _) => div().flex_1().min_h_0().child(page.clone()),
            Body::Other(title, detail) => {
                div()
                    .flex_1()
                    .child(empty(IconName::File, *title, detail.clone(), None, cx))
            }
            Body::Text(_) => match &self.conflict {
                Some(conflict) => self.conflict_view(conflict, cx),
                None => self.text_view(window, cx),
            },
        };
        let is_in_code = self.conflict.is_none()
            && self.code().is_some_and(|code| {
                code.comparing.is_none() && (self.shown != Shown::Preview || code.preview.is_none())
            });
        let bar = (!is_in_code).then(|| self.bar_view(px(0.), cx)).flatten();
        let status = (self.shown != Shown::Preview)
            .then(|| self.status(cx))
            .flatten();
        v_flex()
            .key_context("FileTab")
            .track_focus(&self.focus)
            .size_full()
            .capture_action(cx.listener(|this, _: &Escape, _, cx| {
                if this
                    .code_mut()
                    .is_some_and(|code| code.history.open.take().is_some())
                {
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .capture_action(cx.listener(Self::take_back_decision))
            .capture_action(cx.listener(Self::decide_again))
            .map(|this| self.bind_commands(this, cx))
            .child(header)
            .child(body.relative().children(bar))
            .children(status)
    }
}

impl FileTab {
    fn text_view(&self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let whole = div().flex_1().min_h_0();
        let Some(code) = self.code() else {
            return whole;
        };
        if let Some(compare) = &code.comparing {
            return whole
                .child(gpui_kit::component::diff::Diff::new(compare).header_visible(false));
        }
        let preview = code.preview.as_ref().map(|preview| preview.element(cx));
        match (self.shown, preview) {
            (Shown::Preview, Some(preview)) => whole.child(preview),
            (Shown::Both, Some(preview)) => {
                let outline = ink(cx).outline;
                whole.child(
                    h_flex()
                        .size_full()
                        .items_stretch()
                        .child(div().w_1_2().child(language::around(
                            &code.help,
                            self.code_area(code, window, cx),
                        )))
                        .child(
                            div()
                                .w_1_2()
                                .border_l_1()
                                .border_color(outline)
                                .child(preview),
                        ),
                )
            }
            _ => whole.child(language::around(
                &code.help,
                self.code_area(code, window, cx),
            )),
        }
    }
}

#[cfg(test)]
mod tests;
