use super::{Hub, Open, agent_icon, ago, icon};
use crate::agents::{Agent, Origin};
use crate::files;
use crate::theme::ink;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, h_flex, kbd::Kbd, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::ops::Range;
use std::path::PathBuf;

const ROW: Pixels = px(36.);
const SHOWN: usize = 60;
const FILE_LIMIT: usize = 20_000;

#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Everything,
    NewSession,
    Folders,
}

pub enum Act {
    Dispatch(Box<dyn Action>),
    Open(Open),
    Folder(PathBuf),
    ChooseFolder,
}

impl Clone for Act {
    fn clone(&self) -> Self {
        match self {
            Self::Dispatch(action) => Self::Dispatch(action.boxed_clone()),
            Self::Open(open) => Self::Open(open.clone()),
            Self::Folder(folder) => Self::Folder(folder.clone()),
            Self::ChooseFolder => Self::ChooseFolder,
        }
    }
}

#[derive(Clone)]
enum Glyph {
    Named(IconName),
    Agent(Agent),
}

#[derive(Clone)]
pub struct Choice {
    glyph: Glyph,
    text: String,
    detail: String,
    when: String,
    act: Act,
    weight: i32,
}

pub struct Palette {
    hub: Entity<Hub>,
    mode: Mode,
    input: Entity<InputState>,
    choices: Vec<Choice>,
    shown: Vec<usize>,
    selected: usize,
    scroll: UniformListScrollHandle,
    _reading: Option<Task<()>>,
    _subscription: Subscription,
}

pub enum PaletteEvent {
    Chosen(Act),
    Closed,
}

impl EventEmitter<PaletteEvent> for Palette {}

impl Palette {
    pub fn new(
        hub: Entity<Hub>,
        mode: Mode,
        commands: Vec<(IconName, &'static str, Box<dyn Action>)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(match mode {
                Mode::Everything => "Search sessions, files, folders and commands",
                Mode::NewSession => "Start which agent, and where?",
                Mode::Folders => "Work in which folder?",
            })
        });
        input.update(cx, |state, cx| state.focus(window, cx));
        let mut this = Self {
            _subscription: cx.subscribe(&input, |this, _, event, cx| match event {
                InputEvent::Change => this.search(cx),
                InputEvent::PressEnter { .. } => this.choose(this.selected, cx),
                InputEvent::Blur => cx.emit(PaletteEvent::Closed),
                InputEvent::Focus => {}
            }),
            hub,
            mode,
            input,
            choices: Vec::new(),
            shown: Vec::new(),
            selected: 0,
            scroll: UniformListScrollHandle::new(),
            _reading: None,
        };
        this.collect(commands, cx);
        this.search(cx);
        this
    }

    fn collect(
        &mut self,
        commands: Vec<(IconName, &'static str, Box<dyn Action>)>,
        cx: &mut Context<Self>,
    ) {
        let hub = self.hub.read(cx);
        let folders = hub.folders();
        let current = hub.state.folder.clone();
        let folder_choices = |weight| {
            folders.iter().map(move |folder| Choice {
                glyph: Glyph::Named(IconName::Folder),
                text: files::name(folder),
                detail: hub.short(folder),
                when: String::new(),
                act: Act::Folder(folder.clone()),
                weight,
            })
        };
        match self.mode {
            Mode::Folders => {
                self.choices.extend(folder_choices(0));
                self.choices.push(Choice {
                    glyph: Glyph::Named(IconName::FolderPlus),
                    text: "Choose another folder…".to_owned(),
                    detail: String::new(),
                    when: String::new(),
                    act: Act::ChooseFolder,
                    weight: -5,
                });
            }
            Mode::NewSession => {
                let accounts = crate::agents::limits::claude_accounts(&hub.paths.home);
                let ordered = current.iter().chain(
                    folders
                        .iter()
                        .filter(|folder| Some(*folder) != current.as_ref()),
                );
                for (at, folder) in ordered.enumerate() {
                    for agent in Agent::ALL {
                        let start = |account: Option<PathBuf>| {
                            Act::Open(Open::NewSession {
                                agent,
                                cwd: folder.clone(),
                                account,
                            })
                        };
                        self.choices.push(Choice {
                            glyph: Glyph::Agent(agent),
                            text: format!("{} in {}", agent.name(), files::name(folder)),
                            detail: hub.short(folder),
                            when: String::new(),
                            act: start(None),
                            weight: -(at as i32),
                        });
                        if agent == Agent::Claude {
                            for account in accounts.iter().filter(|account| account.name.is_some())
                            {
                                self.choices.push(Choice {
                                    glyph: Glyph::Agent(agent),
                                    text: format!(
                                        "Claude Code as {} in {}",
                                        account.name.clone().unwrap_or_default(),
                                        files::name(folder)
                                    ),
                                    detail: hub.short(folder),
                                    when: String::new(),
                                    act: start(account.config.parent().map(PathBuf::from)),
                                    weight: -(at as i32) - 60,
                                });
                            }
                        }
                    }
                }
            }
            Mode::Everything => {
                self.choices
                    .extend(commands.into_iter().map(|(glyph, text, action)| Choice {
                        glyph: Glyph::Named(glyph),
                        text: text.to_owned(),
                        detail: String::new(),
                        when: String::new(),
                        act: Act::Dispatch(action),
                        weight: 6,
                    }));
                let sessions = hub
                    .index
                    .sessions
                    .iter()
                    .filter(|session| session.origin != Origin::Headless);
                self.choices.extend(sessions.map(|session| Choice {
                    glyph: Glyph::Agent(session.agent),
                    text: session.title.clone(),
                    detail: session.cwd.as_deref().map(files::name).unwrap_or_default(),
                    when: ago(session.updated_ms),
                    act: Act::Open(Open::Session(session.id.clone())),
                    weight: 2,
                }));
                self.choices.extend(folder_choices(1));
                if let Some(folder) = current {
                    self.read_files(folder, cx);
                }
            }
        }
    }

    fn read_files(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        let reading = cx.background_spawn(async move {
            let mut found = Vec::new();
            let mut waiting = std::collections::VecDeque::from([folder.clone()]);
            while let Some(next) = waiting.pop_front() {
                for item in files::list(&next).unwrap_or_default() {
                    if item.folder {
                        if !item.quiet {
                            waiting.push_back(item.path);
                        }
                    } else if let Ok(inside) = item.path.strip_prefix(&folder) {
                        found.push(Choice {
                            glyph: Glyph::Named(IconName::File),
                            detail: inside
                                .parent()
                                .map(|parent| parent.display().to_string())
                                .unwrap_or_default(),
                            text: item.name,
                            when: String::new(),
                            act: Act::Open(Open::File(item.path)),
                            weight: 0,
                        });
                    }
                }
                if found.len() >= FILE_LIMIT {
                    break;
                }
            }
            found
        });
        self._reading = Some(cx.spawn(async move |this, cx| {
            let found = reading.await;
            this.update(cx, |this, cx| {
                this.choices.extend(found);
                this.search(cx);
            })
            .ok();
        }));
    }

    fn search(&mut self, cx: &mut Context<Self>) {
        let query = self.input.read(cx).value().to_lowercase();
        let mut scored = self
            .choices
            .iter()
            .enumerate()
            .filter_map(|(index, choice)| {
                Some((
                    score(&query, &choice.text, &choice.detail)? + choice.weight,
                    index,
                ))
            })
            .collect::<Vec<_>>();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        self.shown = scored
            .into_iter()
            .take(SHOWN)
            .map(|(_, index)| index)
            .collect();
        self.selected = 0;
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    fn choose(&mut self, at: usize, cx: &mut Context<Self>) {
        if let Some(choice) = self
            .shown
            .get(at)
            .and_then(|&index| self.choices.get(index))
        {
            cx.emit(PaletteEvent::Chosen(choice.act.clone()));
        }
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        if !self.shown.is_empty() {
            self.selected =
                (self.selected as isize + by).rem_euclid(self.shown.len() as isize) as usize;
            self.scroll
                .scroll_to_item(self.selected, ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    fn row(&self, at: usize, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        let Some(choice) = self
            .shown
            .get(at)
            .and_then(|&index| self.choices.get(index))
        else {
            return div().into_any_element();
        };
        let keys = match &choice.act {
            Act::Dispatch(action) => {
                Kbd::binding_for_action(action.as_ref(), Some("Workspace"), window)
            }
            _ => None,
        };
        let choice = h_flex()
            .id(at)
            .size_full()
            .px_2()
            .gap_2p5()
            .rounded(px(6.))
            .cursor_pointer()
            .text_size(px(13.))
            .when(at == self.selected, |this| this.bg(ink.overlay))
            .child(match choice.glyph.clone() {
                Glyph::Named(name) => icon(name, 14.).text_color(ink.muted),
                Glyph::Agent(agent) => agent_icon(Some(agent), 14.).text_color(ink.muted),
            })
            .child(div().min_w_0().truncate().child(choice.text.clone()))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.))
                    .text_color(ink.muted)
                    .child(choice.detail.clone()),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(ink.muted)
                    .child(choice.when.clone()),
            )
            .children(keys)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    window.prevent_default();
                    this.choose(at, cx);
                }),
            );
        div()
            .w_full()
            .h(ROW)
            .px_2()
            .child(choice)
            .into_any_element()
    }
}

fn score(query: &str, text: &str, detail: &str) -> Option<i32> {
    query
        .split_whitespace()
        .map(|word| {
            word_score(word, text).or_else(|| word_score(word, detail).map(|score| score / 3))
        })
        .sum()
}

fn word_score(word: &str, text: &str) -> Option<i32> {
    let lower = text.to_lowercase();
    if let Some(at) = lower.find(word) {
        let starts = at == 0
            || lower[..at]
                .chars()
                .next_back()
                .is_some_and(|before| !before.is_alphanumeric());
        return Some(100 + if starts { 40 } else { 0 } - (lower.len() as i32 / 8).min(30));
    }
    let mut letters = lower.char_indices();
    let mut gaps = 0;
    let mut last = None;
    for wanted in word.chars() {
        let (at, _) = letters.find(|(_, letter)| *letter == wanted)?;
        gaps += last.map_or(0, |last: usize| (at - last) as i32 - 1);
        last = Some(at);
    }
    (gaps <= word.len() as i32 * 4).then_some(50 - gaps.min(45))
}

impl Render for Palette {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        v_flex()
            .w(px(640.))
            .bg(cx.theme().popover)
            .border_1()
            .border_color(ink.outline_strong)
            .rounded(px(12.))
            .shadow_lg()
            .overflow_hidden()
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                match event.keystroke.key.as_str() {
                    "up" => this.step(-1, cx),
                    "down" => this.step(1, cx),
                    "pageup" => this.step(-8, cx),
                    "pagedown" => this.step(8, cx),
                    "escape" => cx.emit(PaletteEvent::Closed),
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .child(
                div()
                    .px_2()
                    .py_2()
                    .border_b_1()
                    .border_color(ink.outline)
                    .child(
                        Input::new(&self.input)
                            .appearance(false)
                            .text_size(px(15.))
                            .prefix(icon(IconName::Search, 15.).text_color(ink.muted)),
                    ),
            )
            .child(if self.shown.is_empty() {
                div()
                    .p_4()
                    .text_size(px(13.))
                    .text_color(ink.muted)
                    .child("Nothing matches")
                    .into_any_element()
            } else {
                uniform_list(
                    "choices",
                    self.shown.len(),
                    cx.processor(|this, range: Range<usize>, window, cx| {
                        range.map(|at| this.row(at, window, cx)).collect()
                    }),
                )
                .track_scroll(&self.scroll)
                .h(ROW * self.shown.len().min(11) as f32 + px(12.))
                .py(px(6.))
                .into_any_element()
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn whole_words_beat_scattered_letters_and_the_folder_counts_less() {
        let exact = score("login", "Fix the login page", "").unwrap();
        let loose = score("fxlg", "Fix the login page", "").unwrap();
        let folder = score("login", "index.tsx", r"src\login").unwrap();
        assert!(exact > loose && exact > folder && folder > 0);
        assert!(score("login page", "Fix the login page", "").unwrap() > exact);
        assert_eq!(score("zebra", "Fix the login page", ""), None);
        assert_eq!(score("", "anything", ""), Some(0));
    }
}
