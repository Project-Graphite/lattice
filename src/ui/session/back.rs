use super::entries::plus_minus;
use super::{Notice, SessionEvent, SessionTab};
use crate::agents::Agent;
use crate::agents::back::{self, Cut, Files, Point};
use crate::agents::edits::Record;
use crate::agents::review::Undone;
use crate::agents::transcript::Entry;
use crate::system::BIN;
use crate::theme::{corner, ink};
use crate::ui::parts::{HubExt, plural, spawn_then, spawn_then_in};
use crate::ui::saying::Message;
use crate::ui::scroll::Scrolls;
use crate::ui::{Open, motion, tool};
use crate::wsl;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Sizable, WindowExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;

type Asked = Rc<(Point, Files)>;
type Copying = Task<Result<String, String>>;

#[derive(Default)]
pub struct Back {
    is_going: bool,
    is_bringing: bool,
    from: Option<String>,
    undone: Vec<Undone>,
    left: Vec<String>,
    _working: Option<Task<()>>,
}

impl Back {
    fn is_busy(&self) -> bool {
        self.is_going || self.is_bringing
    }

    fn files(&self) -> usize {
        let paths = self.undone.iter().map(|undone| &undone.path);
        paths.collect::<BTreeSet<_>>().len()
    }
}

fn looked(index: usize, tab: &SessionTab, cx: &App) -> Option<(Agent, PathBuf, u64)> {
    let (agent, path, _) = tab.transcript(cx)?;
    Some((agent, path, tab.said().place(index)?))
}

fn look(
    (agent, path, place): (Agent, PathBuf, u64),
    earlier: &[(PathBuf, u64)],
    root: &Path,
) -> io::Result<Option<(Point, Files)>> {
    let Some(point) = back::point(agent, &path, place)? else {
        return Ok(None);
    };
    let mut record = Record::default();
    record.read_all(agent, &path, earlier)?;
    let files = back::files(agent, &record, point.at_ms, root);
    Ok(Some((point, files)))
}

type Goes = fn(&mut SessionTab, usize, &mut Window, &mut Context<SessionTab>);
type WayBack = (&'static str, IconName, &'static str, Goes);

impl SessionTab {
    fn can_branch(&self, index: usize, cx: &App) -> bool {
        self.said().place(index).is_some()
            && self.helper_said().is_none()
            && !self.back.is_busy()
            && !self.direct.is_moving()
            && self
                .id
                .as_ref()
                .is_some_and(|id| self.hub.read(cx).can_copy(id))
    }

    fn is_first(&self, index: usize) -> bool {
        let said = self.said();
        let mut earlier = said.entries[..index].iter();
        !said.truncated
            && !earlier.any(|entry| entry.begins_an_answer() || matches!(entry, Entry::Summary(_)))
    }

    pub(super) fn ways_back(&self, index: usize, cx: &App) -> Vec<WayBack> {
        let is_yours = match self.said().entries.get(index) {
            Some(Entry::User(_)) => true,
            Some(Entry::Reply(_)) => false,
            _ => return Vec::new(),
        };
        if !self.can_branch(index, cx) {
            return Vec::new();
        }
        let back = (is_yours && !self.is_mid_turn(cx)).then(|| {
            let goes: Goes = Self::look_back;
            let tip = "Rewind before the message";
            ("back", IconName::CornerUpLeft, tip, goes)
        });
        let copy = (!is_yours || !self.is_first(index)).then(|| {
            let tip = if is_yours {
                "Copy session up to here, excluding the message"
            } else {
                "Copy session up to the answer"
            };
            let goes: Goes = |this, index, _, cx| this.branch(index, cx);
            ("branch", IconName::GitFork, tip, goes)
        });
        back.into_iter().chain(copy).collect()
    }

    pub(super) fn branches(&self, index: usize, cx: &mut Context<Self>) -> Vec<Button> {
        let ways = self.ways_back(index, cx).into_iter();
        ways.map(|(id, glyph, tip, goes)| {
            tool((id, index), glyph, tip)
                .on_click(cx.listener(move |this, _, window, cx| goes(this, index, window, cx)))
        })
        .collect()
    }

    fn branch(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some((id, (agent, path, place))) = self.id.clone().zip(looked(index, self, cx)) else {
            return;
        };
        let is_yours = matches!(self.said().entries[index], Entry::User(_));
        let looking = async move {
            if is_yours {
                back::point(agent, &path, place).map(Some)
            } else {
                back::next(agent, &path, place)
            }
        };
        self.back._working = Some(spawn_then(cx, looking, move |this, end, cx| match end {
            Ok(Some(Some(mut point))) => {
                if !is_yours {
                    (point.text, point.pictures) = (String::new(), Vec::new());
                }
                this.hub
                    .update(cx, |hub, cx| hub.copy_until(&id, point, cx));
            }
            Ok(None) => this.hub.update(cx, |hub, cx| hub.copy_session(&id, cx)),
            _ => this.not_found(cx),
        }));
    }

    fn not_found(&self, cx: &mut App) {
        self.hub
            .fail("Can't return to this point in the saved conversation", cx);
    }

    fn look_back(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = looked(index, self, cx) else {
            return;
        };
        let root = self.cwd.clone().unwrap_or_default();
        let id = self.id.as_deref().unwrap_or_default();
        let earlier = self.hub.read(cx).copied_from(id);
        let looking = async move { look(at, &earlier, &root) };
        self.back._working = Some(spawn_then_in(
            window,
            cx,
            looking,
            |this, looked, window, cx| match looked {
                Ok(Some(asked)) => this.ask_to_go_back(Rc::new(asked), window, cx),
                Ok(None) => this.not_found(cx),
                Err(error) => this.hub.fail(format!("Couldn't read session: {error}"), cx),
            },
        ));
    }

    fn ask_to_go_back(&mut self, asked: Asked, window: &mut Window, cx: &mut Context<Self>) {
        let tab = cx.weak_entity();
        self.is_clear(true, cx);
        let is_lost = self.direct.notice == Some(Notice::Lost);
        let works_on = self.still_runs(cx) && self.is_running(cx);
        let stops = works_on || self.direct.notice == Some(Notice::Background);
        self.direct.notice = None;
        window.open_dialog(cx, move |dialog, _, cx| {
            let (point, files) = &*asked;
            let go = |undoes: bool| {
                let (asked, tab) = (asked.clone(), tab.clone());
                move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                    window.close_dialog(cx);
                    tab.update(cx, |tab, cx| tab.go_to(asked.clone(), undoes, cx))
                        .ok();
                }
            };
            let has_files = !files.back.is_empty();
            dialog
                .title("Rewind before the message?")
                .width(px(560.))
                .child(body(point, files, (is_lost, stops), cx))
                .footer(
                    h_flex()
                        .w_full()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("cancel")
                                .small()
                                .label("Cancel")
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("keep-files")
                                .small()
                                .map(|button| if has_files { button } else { button.primary() })
                                .label(if has_files { "Keep edits" } else { "Go back" })
                                .on_click(go(false)),
                        )
                        .when(has_files, |this| {
                            this.child(
                                Button::new("undo-files")
                                    .small()
                                    .primary()
                                    .label("Undo edits")
                                    .on_click(go(true)),
                            )
                        }),
                )
        });
    }

    fn go_to(&mut self, asked: Asked, undoes: bool, cx: &mut Context<Self>) {
        let Some(id) = self.id.clone().filter(|_| !self.back.is_busy()) else {
            return;
        };
        if self.is_mid_turn(cx) {
            return self.hub.fail(
                "Agent resumed work. Nothing changed. Try again when finished",
                cx,
            );
        }
        let point = &asked.0;
        let copying = (point.cut != Cut::Nothing).then(|| {
            let cut = Some(point.cut.clone());
            let hub = self.hub.clone();
            hub.update(cx, |hub, cx| hub.copy(&id, cut, point.at_ms, cx))
        });
        self.go_with(copying, asked, undoes, cx);
    }

    fn go_with(
        &mut self,
        copying: Option<Copying>,
        asked: Asked,
        undoes: bool,
        cx: &mut Context<Self>,
    ) {
        self.back.is_going = true;
        let files = asked.1.back.iter().filter(|_| undoes);
        let files = files.map(|(file, _)| file.clone()).collect::<Vec<_>>();
        let data = self.hub.read(cx).paths.data.clone();
        self.back._working = Some(cx.spawn(async move |this, cx| {
            let copied = match copying {
                Some(copying) => copying.await.map(Some),
                None => Ok(None),
            };
            let undoing = async move {
                let done = files.iter().map(|file| file.undo(None, &data));
                done.partition::<Vec<_>, _>(Result::is_ok)
            };
            let (undone, left) = match copied {
                Ok(_) => cx.background_spawn(undoing).await,
                Err(_) => Default::default(),
            };
            cx.update(|cx| {
                Self::in_its_window(&this, cx, |this, window, cx| {
                    this.back.is_going = false;
                    match copied {
                        Ok(copy) => {
                            this.back.from = this.back.from.take().or(this.id.clone());
                            this.back.undone.extend(undone.into_iter().flatten());
                            this.back.left = left.into_iter().filter_map(Result::err).collect();
                            this.arrive(copy, &asked.0, window, cx);
                        }
                        Err(problem) => {
                            this.hub.fail(format!("Nothing was changed. {problem}"), cx);
                        }
                    }
                    cx.notify();
                });
            });
        }));
        cx.notify();
    }

    fn arrive(
        &mut self,
        copy: Option<String>,
        point: &Point,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.unqueue(window, cx);
        self.learn_from_terminal(cx);
        self.keep_settings(cx);
        self.take_draft(window, cx);
        self.stop(cx);
        (self.terminal, self._terminal) = (None, None);
        self.disconnect(cx);
        let old = self.id.take();
        self.hub.update(cx, |hub, cx| {
            if let Some(old) = &old {
                hub.wake_up(old, cx);
                hub.terminals.remove(old);
                hub.tabs.remove(old);
                hub.keep_draft(old, String::new(), cx);
                hub.keep_draft_pictures(old, Vec::new(), cx);
            }
        });
        self.direct.move_on();
        (self.problem, self.details, self.aside) = (None, None, None);
        (self.prompt, self.name) = (None, None);
        self.start_over(cx);
        self.is_working = false;
        let is_new = copy.is_none();
        self.id = copy;
        self.fetch_board(cx);
        if is_new {
            self.start_new(cx);
            self.launch(window, cx);
        }
        (self.reading, self.awaits) = (true, None);
        let pictures = self.hub.read(cx).pictures_of(point);
        self.put_in_box(vec![Message::new(point.text.clone(), pictures)], window, cx);
        self.follow(window, cx);
        self.focus(window, cx);
        cx.emit(SessionEvent::Changed);
    }

    pub(super) fn is_done_going_back(&mut self) -> bool {
        if self.back.undone.is_empty() {
            self.back.from = None;
        }
        !self.back.is_busy()
    }

    fn put_files_back(&mut self, cx: &mut Context<Self>) {
        if self.back.is_busy() {
            return;
        }
        self.back.is_bringing = true;
        let mut undone = self.back.undone.clone();
        let data = self.hub.read(cx).paths.data.clone();
        let putting = async move {
            let mut problems = BTreeSet::new();
            undone.reverse();
            undone.retain(|undone| {
                let problem = undone.put_back(&data).err();
                let is_left = problem.is_some();
                problems.extend(problem);
                is_left
            });
            undone.reverse();
            (undone, problems.into_iter().collect())
        };
        self.back._working = Some(spawn_then(cx, putting, |this, (undone, left), cx| {
            this.back.is_bringing = false;
            (this.back.undone, this.back.left) = (undone, left);
            this.recount(cx);
            if this.back.undone.is_empty() {
                this.back.from = None;
            }
            cx.notify();
        }));
        cx.notify();
    }

    pub(super) fn back_rows(&self, cx: &mut Context<Self>) -> Vec<Div> {
        let ink = ink(cx);
        if self.back.is_going {
            let words = "Rewinding…".to_owned();
            return vec![
                self.bar("going-back", IconName::CornerUpLeft, ink.muted, words)
                    .child(motion::working(ink.muted)),
            ];
        }
        let Some(from) = self.back.from.clone() else {
            return Vec::new();
        };
        let undone = self.back.files();
        let words = match undone {
            0 => "You went back to before your message".to_owned(),
            _ => format!(
                "Conversation rewound. Changes to {} were undone",
                plural(undone, "file")
            ),
        };
        let row = self
            .bar("went-back", IconName::CornerUpLeft, ink.muted, words)
            .when(undone > 0, |this| {
                this.child(
                    Button::new("files-again")
                        .ghost()
                        .label("Redo file changes")
                        .loading(self.back.is_bringing)
                        .on_click(cx.listener(|this, _, _, cx| this.put_files_back(cx))),
                )
            })
            .child(
                Button::new("whole-session")
                    .ghost()
                    .label("Open the whole session")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.hub.open(Open::Session(from.clone()), cx);
                    })),
            )
            .child(
                tool("went-back-seen", IconName::Close, "Hide").on_click(cx.listener(
                    |this, _, _, cx| {
                        if !this.back.is_busy() {
                            this.back = Back::default();
                            cx.notify();
                        }
                    },
                )),
            );
        let left = (!self.back.left.is_empty()).then(|| {
            let words = self.back.left.join(". ");
            self.bar("files-left", IconName::TriangleAlert, ink.danger, words)
        });
        std::iter::once(row).chain(left).collect()
    }
}

fn body(point: &Point, files: &Files, (is_lost, stops): (bool, bool), cx: &App) -> Div {
    let ink = ink(cx);
    let line = |name: String, told: Div| {
        h_flex()
            .gap_3()
            .py_1()
            .child(div().flex_1().min_w_0().truncate().child(name))
            .child(told.flex_shrink_0())
    };
    let muted = |words: String| div().text_color(ink.muted).child(words);
    let back = files.back.iter().map(|(file, lost)| {
        let (added, removed) = file.lines();
        let told = match file.fate() {
            back::Fate::Leaves if wsl::split(&file.path).is_some() => {
                muted("created since then, will be deleted".to_owned())
            }
            back::Fate::Leaves => muted(format!("created since then, will move to the {BIN}")),
            back::Fate::Returns => muted("deleted since then, will be restored".to_owned()),
            back::Fate::Changes => plus_minus(added, removed, ink),
        };
        let stays =
            (*lost > 0).then(|| muted(format!("{} can't be undone", plural(*lost, "edit"))));
        line(
            file.name.clone(),
            h_flex().gap_3().children(stays).child(told),
        )
    });
    let left = files
        .left
        .iter()
        .map(|left| line(left.name.clone(), muted(left.why.to_owned())));
    let list = |id: &'static str, title: String, rows: Vec<Div>| {
        (!rows.is_empty()).then(|| {
            v_flex().gap_1().child(title).child(
                v_flex()
                    .id(id)
                    .max_h(px(190.))
                    .scrolls()
                    .px_3()
                    .py_1()
                    .rounded(corner(8.))
                    .bg(ink.raised)
                    .children(rows),
            )
        })
    };
    let undone = plural(files.back.len(), "file");
    let title = format!("{undone} changed since then");
    v_flex()
        .gap_3()
        .text_size(px(13.))
        .child(muted(if point.cut == Cut::Nothing {
            "A new session opens here with your message ready to edit. The original stays in the session list.".to_owned()
        } else {
            "A copy opens here with your message ready to edit. The full conversation stays in the session list.".to_owned()
        }))
        .children(list("files-back", title, back.collect()))
        .children(list(
            "files-stay",
            match files.left.len() {
                1 => "1 file stays as it is".to_owned(),
                count => format!("{count} files stay as they are"),
            },
            left.collect(),
        ))
        .map(|this| {
            if files.back.is_empty() {
                let words = if files.left.is_empty() {
                    "No file edits recorded since then. Changes made by commands will remain."
                } else {
                    "Changes made by commands will also remain."
                };
                return this.child(muted(words.to_owned()));
            }
            let choice = |name: &'static str, does: &str| {
                h_flex()
                    .items_start()
                    .gap_3()
                    .child(div().w(px(96.)).flex_shrink_0().child(name))
                    .child(muted(does.to_owned()).flex_1().min_w_0())
            };
            this.child(
                v_flex()
                    .gap_1()
                    .child(choice("Keep edits", "Only the conversation is rewound."))
                    .child(choice(
                        "Undo edits",
                        "Undo the agent's file edits too. Other edits and changes made by commands will remain.",
                    )),
            )
        })
        .when(stops, |this| {
            this.child(muted("The agent's background tasks will stop.".to_owned()))
        })
        .when(is_lost, |this| {
            let words = "You'll lose the unsent terminal message containing an image or a long paste.";
            this.child(muted(words.to_owned()))
        })
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::agents::back::Copied;
    use crate::alerts::tests::session;
    use crate::live::{Activity, LiveSession};
    use crate::ui::HubEvent;
    use crate::ui::saying::tests::live;
    use crate::ui::session::answers;
    use crate::ui::session::tests::Told;
    use gpui_kit::TestAppContext;
    use serde_json::{Value, json};
    use std::cell::RefCell;
    use std::fs;
    use std::prelude::v1::test;
    use std::time::Instant;

    pub struct Yard {
        root: PathBuf,
        talks: PathBuf,
        lines: Vec<Value>,
    }

    impl Yard {
        pub fn new(name: &str, told: &mut Told) -> Self {
            let root = std::env::current_dir()
                .unwrap()
                .join("target")
                .join(format!("lattice-{name}-{}", std::process::id()));
            fs::remove_dir_all(&root).ok();
            fs::create_dir_all(&root).unwrap();
            let home = told.hub.read_with(told.cx, |hub, _| hub.paths.home.clone());
            let programs = home.join(".local").join("bin");
            fs::create_dir_all(&programs).unwrap();
            let program = format!("claude{}", std::env::consts::EXE_SUFFIX);
            fs::write(programs.join(program), "").unwrap();
            told.hub.update(told.cx, |hub, cx| hub.look_for_agents(cx));
            let yard = Self {
                talks: home.join(".claude").join("projects").join("orchard"),
                lines: vec![
                    json!({"type":"user","uuid":"a","parentUuid":null,"cwd":root,
                        "timestamp":"2026-12-22T10:00:00Z","message":{"content":"Plan the fence"}}),
                    json!({"type":"assistant","uuid":"b","parentUuid":"a","cwd":root,
                        "timestamp":"2026-12-22T10:00:05Z","message":{"id":"m1",
                            "model":"claude-opus-5-6","usage":{"input_tokens":1,"output_tokens":1},
                            "content":[{"type":"text","text":"Oak, waist high"}]}}),
                    json!({"type":"user","uuid":"c","parentUuid":"b","cwd":root,
                        "timestamp":"2026-12-22T10:01:00Z","message":{"content":"Now paint it"}}),
                    json!({"type":"user","uuid":"d","parentUuid":"c","cwd":root,
                        "timestamp":"2026-12-22T10:02:00Z",
                        "message":{"content":[{"type":"tool_result","content":"ok"}]},
                        "toolUseResult":{"filePath":root.join("a.txt"),"structuredPatch":[
                            {"oldStart":1,"newStart":1,"lines":[" top","-plain","+painted"]}]}}),
                    json!({"type":"user","uuid":"e","parentUuid":"d","cwd":root,
                        "timestamp":"2026-12-22T10:02:01Z",
                        "message":{"content":[{"type":"tool_result","content":"ok"}]},
                        "toolUseResult":{"type":"create","filePath":root.join("b.txt"),
                            "content":"tin\n","structuredPatch":[]}}),
                    json!({"type":"user","uuid":"f","parentUuid":"e","cwd":root,
                        "timestamp":"2026-12-22T10:02:02Z",
                        "message":{"content":[{"type":"tool_result","content":"ok"}]},
                        "toolUseResult":{"type":"create","filePath":root.join("c.txt"),
                            "content":"brush\n","structuredPatch":[]}}),
                    json!({"type":"assistant","uuid":"g","parentUuid":"f","cwd":root,
                        "timestamp":"2026-12-22T10:02:05Z","message":{"id":"m2",
                            "model":"claude-opus-5-6","usage":{"input_tokens":1,"output_tokens":1},
                            "content":[{"type":"text","text":"Painted"}]}}),
                ],
                root,
            };
            yard.holds("a.txt", "top\npainted\nmine\n");
            yard.holds("b.txt", "tin\n");
            yard.holds("c.txt", "brush\nand mine\n");
            yard.saves("fence", yard.lines.len(), told);
            yard.saves("copy", 2, told);
            told.hub.read_with(told.cx, |hub, _| {
                assert!(hub.can_copy("fence") && !hub.can_copy("nobody"));
            });
            yard
        }

        fn holds(&self, name: &str, text: &str) {
            fs::write(self.root.join(name), text).unwrap();
        }

        fn files(&self) -> [Option<String>; 3] {
            ["a.txt", "b.txt", "c.txt"].map(|name| fs::read_to_string(self.root.join(name)).ok())
        }

        fn saves(&self, id: &str, lines: usize, told: &mut Told) {
            self.keeps(id, &self.lines[..lines], told);
        }

        fn keeps(&self, id: &str, lines: &[Value], told: &mut Told) {
            let lines = lines.iter().map(|line| format!("{line}\n"));
            let lines = lines.collect::<String>();
            fs::write(self.talks.join(format!("{id}.jsonl")), lines).unwrap();
            let hub = told.hub.clone();
            hub.read_with(told.cx, |hub, _| hub.indexer.refresh());
            told.until(|cx| {
                hub.read_with(cx, |hub, _| hub.can_copy(id) && hub.session(id).is_some())
            });
        }

        pub fn opens(&self, told: &mut Told) -> Entity<SessionTab> {
            let hub = told.hub.clone();
            let tab = told.cx.update(|window, cx| {
                cx.new(|cx| {
                    let mut tab = SessionTab::past(hub, "fence".to_owned(), window, cx);
                    tab.show(true, window, cx);
                    tab
                })
            });
            told.show(&tab);
            told.until(|cx| tab.read_with(cx, |tab, _| place_of(tab, "Now paint it").is_some()));
            tab
        }

        fn asked(&self, said: &str, tab: &Entity<SessionTab>, told: &mut Told) -> Asked {
            let at = tab.read_with(told.cx, |tab, cx| {
                looked(place_of(tab, said).unwrap(), tab, cx).unwrap()
            });
            Rc::new(look(at, &[], &self.root).unwrap().unwrap())
        }

        pub fn end(self, told: Told) {
            told.end();
            fs::remove_dir_all(self.root).unwrap();
        }
    }

    fn failures(told: &mut Told) -> Rc<RefCell<Vec<String>>> {
        let failures = Rc::new(RefCell::new(Vec::new()));
        let (hub, heard) = (told.hub.clone(), failures.clone());
        told.cx.update(|_, cx| {
            cx.subscribe(&hub, move |_, event, _| {
                if let HubEvent::Said(text, true) = event {
                    heard.borrow_mut().push(text.to_string());
                }
            })
            .detach();
        });
        failures
    }

    fn copied(answer: Result<&str, &str>) -> Option<Copying> {
        let answer = answer.map(str::to_owned);
        Some(Task::ready(answer.map_err(str::to_owned)))
    }

    fn place_of(tab: &SessionTab, said: &str) -> Option<usize> {
        let mut entries = tab.said().entries.iter();
        entries.position(
            |entry| matches!(entry, Entry::User(text) | Entry::Reply(text) if text == said),
        )
    }

    pub fn written(tab: &Entity<SessionTab>, told: &mut Told) -> String {
        tab.read_with(told.cx, |tab, cx| tab.composer.read(cx).text(cx))
    }

    fn owned(texts: [&str; 3]) -> [Option<String>; 3] {
        texts.map(|text| Some(text.to_owned()))
    }

    #[gpui_kit::test]
    fn going_back_moves_to_a_copy_and_takes_back_only_what_the_agent_wrote(
        cx: &mut TestAppContext,
    ) {
        let mut told = Told::new("went-back", cx);
        let yard = Yard::new("went-back", &mut told);
        let tab = yard.opens(&mut told);
        let before = yard.files();
        let whole = fs::read(yard.talks.join("fence.jsonl")).unwrap();
        let asked = yard.asked("Now paint it", &tab, &mut told);
        let (point, files) = &*asked;
        assert_eq!(point.cut, Cut::Row("b".to_owned()));
        let names = files.back.iter().map(|(file, _)| file.name.as_str());
        assert_eq!(names.collect::<Vec<_>>(), ["a.txt", "b.txt"]);
        assert_eq!(files.left[0].name, "c.txt");

        let failures = failures(&mut told);
        told.cx.update(|window, cx| {
            tab.update(cx, |tab, cx| {
                tab.composer.update(cx, |composer, cx| {
                    composer.write("Half a thought", window, cx)
                });
                tab.go_with(copied(Err("No room")), asked.clone(), true, cx);
                assert!(tab.back.is_going && tab.branches(0, cx).is_empty());
                assert!(!tab.is_done_going_back());
            });
        });
        told.until(|cx| tab.read_with(cx, |tab, _| !tab.back.is_going));
        assert_eq!(*failures.borrow(), ["Nothing was changed. No room"]);
        tab.read_with(told.cx, |tab, _| {
            assert_eq!(tab.id.as_deref(), Some("fence"));
        });
        assert_eq!(yard.files(), before);

        tab.update(told.cx, |tab, cx| {
            tab.go_with(copied(Ok("copy")), asked, true, cx);
        });
        told.until(|cx| {
            tab.read_with(cx, |tab, _| {
                tab.id.as_deref() == Some("copy") && place_of(tab, "Oak, waist high").is_some()
            })
        });
        tab.read_with(told.cx, |tab, _| {
            assert_eq!(place_of(tab, "Now paint it"), None);
            assert_eq!(tab.back.undone.len(), 2);
            assert!(tab.back.left.is_empty());
        });
        assert_eq!(written(&tab, &mut told), "Now paint it\n\nHalf a thought");
        tab.update(told.cx, |tab, cx| {
            assert!(tab.is_done_going_back() && tab.back_rows(cx).len() == 1);
        });
        let mut undone = owned(["top\nplain\nmine\n", "", "brush\nand mine\n"]);
        undone[1] = None;
        assert_eq!(yard.files(), undone);
        assert_eq!(fs::read(yard.talks.join("fence.jsonl")).unwrap(), whole);

        yard.holds("a.txt", "somebody else\n");
        let bring = |told: &mut Told, left: usize| {
            tab.update(told.cx, |tab, cx| tab.put_files_back(cx));
            told.until(|cx| {
                tab.read_with(cx, |tab, _| {
                    tab.back.undone.len() == left && tab.back.left.len() == left
                })
            });
        };
        bring(&mut told, 1);
        assert_eq!(
            yard.files(),
            owned(["somebody else\n", "tin\n", "brush\nand mine\n"])
        );
        yard.holds("a.txt", "top\nplain\nmine\n");
        bring(&mut told, 0);
        tab.update(told.cx, |tab, cx| assert!(tab.back_rows(cx).is_empty()));
        assert_eq!(yard.files(), before);
        drop(tab);
        yard.end(told);
    }

    #[gpui_kit::test]
    fn going_back_leaves_what_the_agent_proposed_behind(cx: &mut TestAppContext) {
        let mut told = Told::new("back-proposed", cx);
        let yard = Yard::new("back-proposed", &mut told);
        let tab = yard.opens(&mut told);
        let asked = yard.asked("Now paint it", &tab, &mut told);
        let after_tab = |told: &mut Told| {
            told.cx.update(|window, cx| {
                tab.read(cx).composer.clone().update(cx, |composer, cx| {
                    composer.clear(window, cx);
                    composer.focus(window, cx);
                });
            });
            told.cx.simulate_keystrokes("tab");
            written(&tab, told)
        };
        let propose = |told: &mut Told| {
            tab.update(told.cx, |tab, cx| {
                tab.composer.update(cx, |composer, cx| {
                    composer.propose(Some("Paint the gate too"), cx)
                });
            });
        };
        propose(&mut told);
        assert_eq!(after_tab(&mut told), "Paint the gate too");
        propose(&mut told);
        tab.update(told.cx, |tab, cx| {
            tab.rested = Some(Instant::now());
            assert_eq!(tab.read_out(cx), "Painted");
            tab.go_with(copied(Ok("copy")), asked, false, cx);
        });
        told.until(|cx| {
            tab.read_with(cx, |tab, _| {
                tab.id.as_deref() == Some("copy") && place_of(tab, "Oak, waist high").is_some()
            })
        });
        assert_eq!(tab.read_with(told.cx, |tab, cx| tab.read_out(cx)), "");
        assert_eq!(after_tab(&mut told), "");
        drop(tab);
        yard.end(told);
    }

    #[gpui_kit::test]
    fn what_runs_beside_stays_with_the_session_it_began_in(cx: &mut TestAppContext) {
        let mut told = Told::new("left-behind", cx);
        let yard = Yard::new("left-behind", &mut told);
        let step = |id: &str, name: &str, answer: Value| {
            let at = "2026-12-22T10:00:01Z";
            [
                json!({"type":"assistant","timestamp":at,"message":{"content":[
                    {"type":"tool_use","id":id,"name":name,"input":{"command":"npm run dev"}}]}}),
                json!({"type":"user","timestamp":at,"toolUseResult":answer,"message":{"content":[
                    {"type":"tool_result","tool_use_id":id,"content":"Started"}]}}),
            ]
        };
        let command = step("t1", "Bash", json!({"backgroundTaskId":"b1"}));
        let helper = step("t2", "Agent", json!({"isAsync":true,"agentId":"h1"}));
        let kept = [&yard.lines[..1], &command, &helper, &yard.lines[1..2]].concat();
        yard.keeps("copy", &kept, &mut told);
        yard.keeps("fence", &[&kept, &yard.lines[2..]].concat(), &mut told);
        let helpers = yard.talks.join("fence").join("subagents");
        fs::create_dir_all(&helpers).unwrap();
        let about = json!({"agentType":"Explore","description":"Find the posts"}).to_string();
        fs::write(helpers.join("agent-h1.meta.json"), about).unwrap();
        fs::write(helpers.join("agent-h1.jsonl"), "").unwrap();
        told.hub.update(told.cx, |hub, _| {
            hub.live.sessions = ["fence", "copy"]
                .map(|id| live(id, Activity::Idle, 1))
                .into();
        });

        let tab = yard.opens(&mut told);
        told.until(|cx| tab.update(cx, |tab, cx| tab.what_runs(cx).len() == 2));
        told.cx.update(|window, cx| {
            tab.update(cx, |tab, cx| {
                tab.was_blocked("t1", "By force");
                assert!(tab.still_runs(cx));
                let at = place_of(tab, "Now paint it").unwrap();
                assert!(!tab.branches(at, cx).is_empty());
                tab.open_helper("h1".to_owned(), window, cx);
                assert!(!tab.can_branch(0, cx));
                tab.begin_aside(window, cx);
                assert!(tab.helper_said().is_none() && tab.aside.is_some());
            });
        });
        let asked = yard.asked("Now paint it", &tab, &mut told);
        tab.update(told.cx, |tab, cx| {
            tab.go_with(copied(Ok("copy")), asked, false, cx);
        });
        told.until(|cx| {
            tab.read_with(cx, |tab, _| {
                tab.id.as_deref() == Some("copy") && place_of(tab, "Oak, waist high").is_some()
            })
        });
        tab.update(told.cx, |tab, cx| {
            assert!(tab.what_runs(cx).is_empty() && !tab.still_runs(cx));
            assert!(tab.work.blocked.is_empty());
        });
        drop(tab);
        yard.end(told);
    }

    #[gpui_kit::test]
    fn going_back_twice_keeps_the_way_back_to_the_first(cx: &mut TestAppContext) {
        let mut told = Told::new("back-twice", cx);
        let yard = Yard::new("back-twice", &mut told);
        let tab = yard.opens(&mut told);
        let before = yard.files();
        let first = yard.asked("Now paint it", &tab, &mut told);
        let mut lines = yard.lines[2..4].to_vec();
        lines[0]["parentUuid"] = "b".into();
        lines[1]["toolUseResult"]["structuredPatch"][0]["lines"] =
            json!([" top", "-raw", "+plain"]);
        yard.keeps(
            "earlier",
            &[&yard.lines[..2], &lines[..]].concat(),
            &mut told,
        );
        let place = yard.lines[..2]
            .iter()
            .map(|line| format!("{line}\n").len() as u64);
        let path = yard.talks.join("earlier.jsonl");
        let at = (Agent::Claude, path, place.sum());
        let gone = |id: &str, told: &mut Told| {
            told.until(|cx| {
                tab.read_with(cx, |tab, _| {
                    !tab.back.is_going && tab.id.as_deref() == Some(id)
                })
            });
        };
        tab.update(told.cx, |tab, cx| {
            tab.go_with(copied(Ok("copy")), first, true, cx);
        });
        gone("copy", &mut told);
        let second = Rc::new(look(at, &[], &yard.root).unwrap().unwrap());
        tab.update(told.cx, |tab, cx| {
            tab.go_with(copied(Ok("earlier")), second, true, cx);
        });
        gone("earlier", &mut told);
        assert_eq!(yard.files()[0].as_deref(), Some("top\nraw\nmine\n"));
        tab.update(told.cx, |tab, cx| {
            assert_eq!(tab.back.from.as_deref(), Some("fence"));
            assert_eq!((tab.back.undone.len(), tab.back.files()), (3, 2));
            tab.put_files_back(cx);
            tab.put_files_back(cx);
            assert!(tab.back.is_bringing && !tab.is_done_going_back());
        });
        told.until(|cx| tab.read_with(cx, |tab, _| !tab.back.is_bringing));
        assert_eq!(yard.files(), before);
        tab.update(told.cx, |tab, cx| assert!(tab.back_rows(cx).is_empty()));
        drop(tab);
        yard.end(told);
    }

    #[gpui_kit::test]
    fn the_answers_of_a_copy_follow_what_goes_back_and_what_is_brought_back(
        cx: &mut TestAppContext,
    ) {
        let mut told = Told::new("copied-answers", cx);
        let mut yard = Yard::new("yard-of-copied-answers", &mut told);
        let mut more = [yard.lines[2].clone(), yard.lines[3].clone()];
        for (line, [id, parent, at]) in more.iter_mut().zip([["h", "g", "03"], ["i", "h", "04"]]) {
            line["uuid"] = id.into();
            line["parentUuid"] = parent.into();
            line["timestamp"] = format!("2026-12-22T10:{at}:00Z").into();
        }
        more[0]["message"]["content"] = "Now oil it".into();
        more[1]["toolUseResult"]["structuredPatch"][0]["lines"] =
            json!([" top", "-painted", "+oiled"]);
        yard.lines.extend(more);
        yard.holds("a.txt", "top\noiled\nmine\n");
        let helpers = yard.talks.join("fence").join("subagents");
        fs::create_dir_all(&helpers).unwrap();
        let mut helped = yard.lines[4].clone();
        helped["toolUseResult"]["filePath"] = yard.root.join("d.txt").to_str().into();
        fs::write(helpers.join("agent-a.jsonl"), format!("{helped}\n")).unwrap();
        yard.holds("d.txt", "tin\n");
        yard.saves("fence", yard.lines.len(), &mut told);
        yard.saves("copy", 7, &mut told);

        let tab = yard.opens(&mut told);
        let shows = |told: &mut Told, id: &str, wanted: &[&[&str]]| {
            told.until(|cx| {
                tab.read_with(cx, |tab, _| {
                    tab.id.as_deref() == Some(id) && answers::tests::left(tab) == wanted
                })
            });
        };
        shows(
            &mut told,
            "fence",
            &[&["b.txt", "c.txt", "d.txt"], &["a.txt"]],
        );
        let asked = yard.asked("Now oil it", &tab, &mut told);
        let kept = told.hub.update(told.cx, |hub, cx| {
            hub.keep_changes("fence", |kept| kept.file(&asked.1.back[0].0), cx);
            let copied = Copied {
                title: "Copy of the fence".to_owned(),
                from: "fence".to_owned(),
                until_ms: asked.0.at_ms,
            };
            hub.know_copy("copy".to_owned(), copied);
            ["fence", "copy"].map(|id| hub.state.kept.get(id).cloned())
        });
        assert!(kept[0].is_some() && kept[0] == kept[1]);
        tab.update(told.cx, |tab, cx| {
            tab.go_with(copied(Ok("copy")), asked, true, cx);
        });
        let all: &[&str] = &["a.txt", "b.txt", "c.txt", "d.txt"];
        shows(&mut told, "copy", &[all]);

        tab.update(told.cx, |tab, cx| answers::tests::turns(tab, 0, true, cx));
        shows(&mut told, "copy", &[&["c.txt"]]);
        let undone = [Some("top\nplain\nmine\n"), None, Some("brush\nand mine\n")];
        assert_eq!(yard.files(), undone.map(|text| text.map(str::to_owned)));
        let bring = |told: &mut Told, left: usize| {
            tab.update(told.cx, |tab, cx| tab.put_files_back(cx));
            told.until(|cx| {
                tab.read_with(cx, |tab, _| {
                    !tab.back.is_bringing && tab.back.undone.len() == left
                })
            });
        };
        bring(&mut told, 1);
        tab.update(told.cx, |tab, cx| answers::tests::turns(tab, 0, false, cx));
        shows(&mut told, "copy", &[all]);
        bring(&mut told, 0);
        shows(&mut told, "copy", &[&["b.txt", "c.txt", "d.txt"]]);
        assert_eq!(yard.files()[0].as_deref(), Some("top\noiled\nmine\n"));
        drop(tab);
        yard.end(told);
    }

    #[gpui_kit::test]
    fn a_copy_leaves_the_earlier_boards_with_the_session_that_drew_them(cx: &mut TestAppContext) {
        let mut told = Told::new("copied-boards", cx);
        let yard = Yard::new("yard-of-copied-boards", &mut told);
        yard.saves("fence", yard.lines.len(), &mut told);
        yard.saves("copy", 4, &mut told);
        let data = told.hub.read_with(told.cx, |hub, _| hub.paths.data.clone());
        for title in ["Posts", "Boards"] {
            let text = format!("{title} are left");
            let said = json!({"action": "show", "title": title, "parts": [{"text": text}]});
            crate::board::answer(&said, &data, "fence", 1).unwrap();
        }
        crate::board::answer(&json!({"action": "remove"}), &data, "fence", 2).unwrap();
        let tab = yard.opens(&mut told);
        let asked = yard.asked("Now paint it", &tab, &mut told);
        tab.update(told.cx, |tab, cx| tab.turn_board(cx));
        let looks = |tab: &SessionTab, _: &App| (tab.past.is_some(), tab.earlier.len());
        assert_eq!(tab.read_with(told.cx, looks), (true, 2));
        tab.update(told.cx, |tab, cx| {
            tab.go_with(copied(Ok("copy")), asked, false, cx);
        });
        told.until(|cx| tab.read_with(cx, |tab, _| tab.id.as_deref() == Some("copy")));
        assert_eq!(tab.read_with(told.cx, looks), (false, 0));
        drop(tab);
        yard.end(told);
    }

    #[gpui_kit::test]
    fn going_back_shows_the_files_first_and_a_copy_that_fails_changes_nothing(
        cx: &mut TestAppContext,
    ) {
        let mut told = Told::new("asked-back", cx);
        let yard = Yard::new("asked-back", &mut told);
        let tab = yard.opens(&mut told);
        let before = yard.files();
        let buttons = |said: &str, told: &mut Told| {
            tab.update(told.cx, |tab, cx| {
                tab.branches(place_of(tab, said).unwrap(), cx).len()
            })
        };
        assert_eq!(buttons("Plan the fence", &mut told), 1);
        assert_eq!(buttons("Oak, waist high", &mut told), 1);
        assert_eq!(buttons("Now paint it", &mut told), 2);
        tab.update(told.cx, |tab, _| tab.is_working = true);
        assert_eq!(buttons("Plan the fence", &mut told), 0);
        assert_eq!(buttons("Now paint it", &mut told), 1);

        let asked = yard.asked("Now paint it", &tab, &mut told);
        let failures = failures(&mut told);
        let goes = |told: &mut Told| {
            tab.update(told.cx, |tab, cx| {
                tab.go_to(asked.clone(), true, cx);
                tab.back.is_going
            })
        };
        assert!(!goes(&mut told));
        tab.update(told.cx, |tab, _| tab.is_working = false);
        told.hub.update(told.cx, |hub, _| {
            hub.live.sessions.push(LiveSession {
                activity: Activity::NeedsYou,
                ..session("fence", None)
            });
        });
        assert_eq!(buttons("Plan the fence", &mut told), 0);
        assert!(!goes(&mut told));
        assert_eq!(failures.borrow_mut().drain(..).count(), 2);
        told.hub.update(told.cx, |hub, _| hub.live.sessions.clear());
        told.cx.update(|window, cx| {
            tab.update(cx, |tab, cx| {
                tab.look_back(place_of(tab, "Now paint it").unwrap(), window, cx);
            });
        });
        told.until(|cx| cx.update(|window, cx| window.has_active_dialog(cx)));
        assert_eq!(yard.files(), before);
        told.cx.simulate_keystrokes("escape");
        assert!(!told.cx.update(|window, cx| window.has_active_dialog(cx)));
        assert!(!tab.read_with(told.cx, |tab, _| tab.back.is_going));
        assert_eq!(yard.files(), before);

        assert!(goes(&mut told));
        told.until(|cx| tab.read_with(cx, |tab, _| !tab.back.is_going));
        assert!(failures.borrow()[0].starts_with("Nothing was changed. "));
        tab.read_with(told.cx, |tab, _| {
            assert_eq!(tab.id.as_deref(), Some("fence"));
        });
        assert_eq!(yard.files(), before);
        assert_eq!(written(&tab, &mut told), "");
        drop(tab);
        yard.end(told);
    }

    #[gpui_kit::test]
    fn the_keyboard_reaches_a_message_and_its_buttons(cx: &mut TestAppContext) {
        let mut told = Told::new("reached", cx);
        let yard = Yard::new("reached", &mut told);
        let tab = yard.opens(&mut told);
        told.cx
            .update(|window, cx| tab.read(cx).focus.clone().focus(window, cx));
        told.cx.simulate_keystrokes("escape");
        let goes = |down: bool, told: &mut Told| {
            tab.update(told.cx, |tab, cx| match down {
                true => tab.go_down(cx),
                false => tab.go_up(cx),
            });
            told.cx.run_until_parked();
            tab.read_with(told.cx, |tab, _| tab.reached)
        };
        let place =
            |said: &str, told: &mut Told| tab.read_with(told.cx, |tab, _| place_of(tab, said));
        assert_eq!(goes(false, &mut told), place("Plan the fence", &mut told));
        assert_eq!(goes(true, &mut told), place("Now paint it", &mut told));
        told.cx.simulate_keystrokes("tab");
        told.cx.update(|window, cx| {
            assert!(tab.read(cx).tools.contains_focused(window, cx));
        });
        told.cx.simulate_keystrokes("enter");
        told.cx.simulate_event(KeyUpEvent {
            keystroke: Keystroke::parse("enter").unwrap(),
        });
        told.until(|cx| cx.update(|window, cx| window.has_active_dialog(cx)));
        told.cx.simulate_keystrokes("escape");
        assert_eq!(goes(false, &mut told), place("Plan the fence", &mut told));
        told.cx
            .simulate_mouse_move(point(px(200.), px(200.)), None, Modifiers::default());
        told.cx.run_until_parked();
        assert_eq!(tab.read_with(told.cx, |tab, _| tab.reached), None);
        told.cx
            .update(|window, cx| tab.read(cx).focus.clone().focus(window, cx));
        told.cx.simulate_keystrokes("ctrl-up");
        told.cx.run_until_parked();
        assert!(!told.cx.update(|window, _| window.last_input_was_keyboard()));
        assert_eq!(goes(true, &mut told), place("Now paint it", &mut told));
        told.cx.simulate_event(ScrollEvent {
            position: point(px(200.), px(200.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(20.))),
            ..Default::default()
        });
        told.cx.run_until_parked();
        assert_eq!(tab.read_with(told.cx, |tab, _| tab.reached), None);
        assert_eq!(goes(true, &mut told), place("Now paint it", &mut told));
        told.cx.simulate_keystrokes("tab");
        for _ in 0..3 {
            assert!(
                told.cx
                    .update(|window, cx| tab.read(cx).tools.contains_focused(window, cx))
            );
            told.cx.simulate_keystrokes("tab");
        }
        assert_eq!(tab.read_with(told.cx, |tab, _| tab.reached), None);
        drop(tab);
        yard.end(told);
    }

    #[gpui_kit::test]
    fn going_back_before_the_first_message_starts_a_new_session(cx: &mut TestAppContext) {
        let mut told = Told::new("first-back", cx);
        let yard = Yard::new("first-back", &mut told);
        let tab = yard.opens(&mut told);
        let asked = yard.asked("Plan the fence", &tab, &mut told);
        assert_eq!(asked.0.cut, Cut::Nothing);
        let before = yard.files();
        tab.update(told.cx, |tab, cx| {
            (tab.prompt, tab.name) = (Some("Plan the fence".to_owned()), Some("Fence".to_owned()));
            tab.go_to(asked, false, cx);
        });
        told.until(|cx| tab.read_with(cx, |tab, _| tab.id.is_none() && tab.back.from.is_some()));
        tab.read_with(told.cx, |tab, _| {
            assert!(tab.prompt.is_none() && tab.name.is_none());
            assert!(tab.started && tab.known.contains("fence") && tab.known.contains("gate"));
            assert_eq!(tab.cwd.as_ref(), Some(&yard.root));
            assert!(tab.said().entries.is_empty());
        });
        assert_eq!(written(&tab, &mut told), "Plan the fence");
        assert_eq!(yard.files(), before);
        drop(tab);
        yard.end(told);
    }
}
