use super::remarks::Draw;
use super::{ChangesTab, What};
use crate::agents::Agent;
use crate::agents::proposal::{self, Proposed};
use crate::theme::ink;
use crate::ui::parts::{HubExt, plural, small_button, spawn_then};
use crate::ui::requests::RequestCard;
use crate::ui::viewer::lines::{self, Hunk};
use crate::ui::viewer::{Shape, centre_cursor, language_of};
use crate::ui::{Open, tool};
use crate::{files, wsl};
use beacon_core::Decision;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::diff::{Diff, DiffAnnotation, DiffFile, DiffLinePosition, DiffSide};
use gpui_kit::component::input::{
    Editor, EditorState, InputEvent, LineDecoration, LineDecorationProvider, RopeExt,
};
use gpui_kit::component::{Disableable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::Value;
use std::cell::RefCell;
use std::fs;
use std::io::ErrorKind;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

const TYPED: Duration = Duration::from_millis(150);

struct Altered {
    input: Value,
    is_nothing: bool,
}

pub struct Changed;
pub struct Rewritten;

impl EventEmitter<Changed> for Proposal {}
impl EventEmitter<Rewritten> for Proposal {}

pub struct Proposal {
    agent: Agent,
    tool: String,
    input: Value,
    changes: Vec<Proposed>,
    folder: PathBuf,
    altered: Option<Altered>,
    altering: Option<Task<()>>,
    seen: Vec<(PathBuf, String)>,
    is_shown: bool,
    pub cards: Vec<WeakEntity<RequestCard>>,
    pub is_open: bool,
}

impl Proposal {
    pub fn new(
        agent: Agent,
        (tool, input): (&str, &Value),
        changes: Vec<Proposed>,
        folder: Option<PathBuf>,
    ) -> Self {
        Self {
            agent,
            tool: tool.to_owned(),
            input: input.clone(),
            changes,
            folder: folder.unwrap_or_default(),
            altered: None,
            altering: None,
            seen: Vec::new(),
            is_shown: false,
            cards: Vec::new(),
            is_open: false,
        }
    }

    pub fn altered(&self) -> Option<&Value> {
        self.altered.as_ref().map(|altered| &altered.input)
    }

    pub fn is_nothing(&self) -> bool {
        self.altered
            .as_ref()
            .is_some_and(|altered| altered.is_nothing)
    }

    pub fn can_allow(&self) -> bool {
        !self.is_nothing() && self.altering.is_none() && (self.is_shown || !self.is_open)
    }

    pub fn allowed(&mut self, cx: &mut Context<Self>) -> Result<Decision, &'static str> {
        if !self.can_allow() {
            return Err("Not allowed: look at the whole change first");
        }
        let mut seen = self.seen.iter();
        if !seen.all(|(path, now)| now_in(path).as_ref() == Ok(now)) {
            self.change(cx);
            return Err("Not allowed: the file has changed since, so look at the whole change");
        }
        Ok(match &self.altered {
            None => Decision::Allow,
            Some(altered) => Decision::AllowWithInput {
                input: altered.input.clone(),
            },
        })
    }

    fn change(&mut self, cx: &mut Context<Self>) {
        self.hide(cx);
        cx.emit(Changed);
    }

    fn hide(&mut self, cx: &mut Context<Self>) {
        self.is_shown = false;
        cx.notify();
    }

    fn show(&mut self, seen: Vec<(PathBuf, String)>, cx: &mut Context<Self>) {
        self.seen = seen;
        self.is_shown = true;
        cx.notify();
    }

    fn open(&mut self, is_open: bool, cx: &mut Context<Self>) {
        self.is_open = is_open;
        if self.altered.is_none() && self.altering.is_none() {
            self.seen.clear();
        }
        self.hide(cx);
    }

    fn takes_changes(&self) -> bool {
        self.agent == Agent::Claude
    }

    fn title(&self) -> String {
        let name = match self.changes.as_slice() {
            [only] => files::name(Path::new(&only.path)),
            several => plural(several.len(), "file"),
        };
        format!("Proposed: {name}")
    }

    fn places(&self) -> Vec<Placed> {
        let changes = match &self.altered {
            Some(altered) => proposal::claude(&self.tool, &altered.input),
            None => self.changes.clone(),
        };
        let is_far = wsl::split(&self.folder).is_some();
        let placed = |path: &str| {
            if is_far {
                self.folder.join(path.replace('/', "\\"))
            } else {
                self.folder.join(path)
            }
        };
        let changes = changes.into_iter();
        changes
            .map(|change| Placed {
                path: placed(&change.path),
                to: change.to.as_deref().map(placed),
                change,
            })
            .collect()
    }

    fn want(&mut self, now: String, wanted: String, pause: Duration, cx: &mut Context<Self>) {
        let (change, input) = (self.changes[0].clone(), self.input.clone());
        let pause = cx.background_executor().timer(pause);
        let altering = async move {
            pause.await;
            let is_its_own = change.on(&now).as_ref() == Some(&wanted);
            (!is_its_own).then(|| Altered {
                input: proposal::rewritten(&input, &now, &wanted),
                is_nothing: now == wanted,
            })
        };
        self.altering = Some(spawn_then(cx, altering, Self::alter));
        self.hide(cx);
    }

    fn alter(&mut self, altered: Option<Altered>, cx: &mut Context<Self>) {
        (self.altered, self.altering) = (altered, None);
        self.change(cx);
        cx.emit(Rewritten);
    }
}

pub fn open(proposal: &Entity<Proposal>, cx: &App) -> Open {
    Open::Proposal {
        root: proposal.read(cx).folder.clone(),
        proposal: proposal.downgrade(),
    }
}

pub struct Answered;

struct Placed {
    path: PathBuf,
    to: Option<PathBuf>,
    change: Proposed,
}

fn now_in(path: &Path) -> Result<String, String> {
    let name = files::name(path);
    match fs::read(path) {
        Ok(bytes) => {
            let read = Shape::read(&bytes);
            let read = read.ok_or_else(|| format!("{name} can't be shown as text"))?;
            Ok(read.0.replace("\r\n", "\n"))
        }
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(format!("{name}: {error}")),
    }
}

struct Side {
    path: PathBuf,
    name: String,
    to: String,
    now: String,
    wanted: String,
    parts: Vec<Hunk>,
}

impl Side {
    fn read(placed: Placed, root: &Path) -> Result<Self, String> {
        let short = |path: &Path| {
            let short = path.strip_prefix(root).unwrap_or(path);
            short.to_string_lossy().replace('\\', "/")
        };
        let name = short(&placed.path);
        let now = now_in(&placed.path)?;
        let wanted = placed.change.on(&now);
        let wanted = wanted
            .ok_or_else(|| format!("The lines it wants to change are not in {name} any more"))?;
        Ok(Self {
            to: placed.to.as_deref().map_or_else(|| name.clone(), short),
            parts: lines::hunks(&now, &wanted),
            path: placed.path,
            name,
            now,
            wanted,
        })
    }

    fn without(&self, part: &Hunk) -> String {
        let (now, mut wanted) = (lines::split(&self.now), lines::split(&self.wanted));
        wanted.splice(part.new.clone(), now[part.old.clone()].iter().copied());
        wanted.concat()
    }
}

struct Preview {
    sides: Vec<Side>,
    patch: String,
    files: Vec<DiffFile>,
}

impl Preview {
    fn of(places: Vec<Placed>, root: &Path) -> Result<Self, String> {
        let sides = places.into_iter().map(|placed| Side::read(placed, root));
        let sides = sides.collect::<Result<Vec<_>, _>>()?;
        let changed = sides.iter();
        let changed = changed.filter(|side| side.name != side.to || !side.parts.is_empty());
        let patch = changed
            .map(|side| lines::patch(&side.name, &side.to, &side.now, &side.wanted))
            .collect::<String>();
        Ok(Self {
            files: DiffFile::parse(&patch).map_err(|error| error.to_string())?,
            sides,
            patch,
        })
    }
}

struct Bands(Rc<RefCell<Vec<Hunk>>>);

impl LineDecorationProvider for Bands {
    fn line_decorations(&self, rows: Range<usize>, cx: &App) -> Vec<LineDecoration> {
        let band = ink(cx).positive.opacity(0.12);
        let parts = self.0.borrow();
        parts
            .iter()
            .flat_map(|part| part.new.start.max(rows.start)..part.new.end.min(rows.end))
            .map(|row| LineDecoration::new(row).with_background(band))
            .collect()
    }
}

struct Typing {
    editor: Entity<EditorState>,
    bands: Rc<RefCell<Vec<Hunk>>>,
    _typed: Subscription,
}

pub(super) struct Looked {
    title: String,
    sides: Vec<Side>,
    unseen: Option<Vec<(PathBuf, String)>>,
    patch: Option<String>,
    typing: Option<Typing>,
    _seen: Option<[Subscription; 3]>,
}

impl Looked {
    pub fn title(&self) -> String {
        self.title.clone()
    }

    pub fn paths(&self) -> impl Iterator<Item = PathBuf> {
        self.sides.iter().map(|side| side.path.clone())
    }

    pub fn is_typing(&self) -> bool {
        self.typing.is_some()
    }
}

impl EventEmitter<Answered> for ChangesTab {}

impl ChangesTab {
    fn asked(&self) -> Option<Entity<Proposal>> {
        match &self.what {
            What::Proposal(proposal) => proposal.upgrade(),
            _ => None,
        }
    }

    pub(super) fn follow_proposal(&mut self, cx: &mut Context<Self>) {
        if let What::Proposal(_) = &self.what {
            let asked = self.asked();
            if let Some(asked) = &asked {
                asked.update(cx, |asked, cx| asked.open(true, cx));
                cx.on_release(|this, cx| {
                    if let Some(asked) = this.asked() {
                        asked.update(cx, |asked, cx| asked.open(false, cx));
                    }
                })
                .detach();
            }
            self.proposed = Some(Looked {
                title: asked
                    .as_ref()
                    .map(|asked| asked.read(cx).title())
                    .unwrap_or_default(),
                sides: Vec::new(),
                unseen: None,
                patch: None,
                typing: None,
                _seen: asked.map(|asked| {
                    [
                        cx.observe(&asked, |_, _, cx| cx.notify()),
                        cx.subscribe(&asked, |this, _, _: &Changed, cx| this.refresh(cx)),
                        cx.observe_release(&asked, |_, _, cx| cx.emit(Answered)),
                    ]
                }),
            });
        }
    }

    pub(super) fn look_at_proposal(&mut self, cx: &mut Context<Self>) {
        let (Some(asked), Some(looked)) = (self.asked(), &mut self.proposed) else {
            return;
        };
        looked.unseen = None;
        if asked.read(cx).altering.is_some() {
            return;
        }
        let (places, root) = (asked.read(cx).places(), self.root.clone());
        let reading = async move { Preview::of(places, &root) };
        self._reading = Some(spawn_then(cx, reading, |this, preview, cx| {
            match preview {
                Ok(preview) => this.show_preview(preview, cx),
                Err(problem) => this.fail_preview(problem, cx),
            }
            cx.notify();
        }));
    }

    fn fail_preview(&mut self, problem: String, cx: &mut Context<Self>) {
        self.problem = Some(problem);
        if let Some(asked) = self.asked() {
            asked.update(cx, Proposal::hide);
        }
    }

    fn show_preview(&mut self, preview: Preview, cx: &mut Context<Self>) {
        let Some(looked) = &mut self.proposed else {
            return;
        };
        let is_same = |(one, other): (&Side, &Side)| one.now == other.now;
        if !looked.sides.iter().zip(&preview.sides).all(is_same) {
            looked.typing = None;
        }
        looked.sides = preview.sides;
        let seen = looked.sides.iter();
        let seen = seen.map(|side| (side.path.clone(), side.now.clone()));
        looked.unseen = Some(seen.collect());
        if let Some(typing) = &looked.typing {
            let parts = &looked.sides[0].parts;
            self.counts = parts.iter().fold((0, 0), |(added, removed), part| {
                (added + part.new.len(), removed + part.old.len())
            });
            typing.bands.replace(parts.clone());
            self.problem = None;
            return;
        }
        self.problem = preview
            .files
            .is_empty()
            .then(|| "Nothing is left of this edit".to_owned());
        if looked.patch.as_ref() != Some(&preview.patch) {
            looked.patch = Some(preview.patch);
            self.display(preview.files, cx);
        }
    }

    pub(super) fn show_proposal(&mut self, window: &Window, cx: &mut Context<Self>) {
        let looked = self.proposed.as_mut();
        let looked = looked.filter(|_| window.is_window_active());
        let unseen = looked.and_then(|looked| looked.unseen.take());
        if let Some((asked, seen)) = self.asked().zip(unseen) {
            cx.defer(move |cx| asked.update(cx, |asked, cx| asked.show(seen, cx)));
        }
    }

    fn want(&mut self, wanted: String, pause: Duration, cx: &mut Context<Self>) {
        let side = self.proposed.as_ref();
        let side = side.and_then(|looked| looked.sides.first());
        if let Some((asked, side)) = self.asked().zip(side) {
            let now = side.now.clone();
            self._reading = None;
            asked.update(cx, |asked, cx| asked.want(now, wanted, pause, cx));
        }
    }

    fn refuse(&mut self, at: usize, cx: &mut Context<Self>) {
        let is_shown = self.asked().is_some_and(|asked| asked.read(cx).is_shown);
        let looked = self.proposed.as_ref().filter(|_| is_shown);
        let side = looked.and_then(|looked| looked.sides.first());
        if let Some(wanted) = side.and_then(|side| Some(side.without(side.parts.get(at)?))) {
            self.want(wanted, Duration::ZERO, cx);
        }
    }

    fn type_over(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let seen = self.shown.as_ref().and_then(|shown| {
            let shown = shown.read(cx);
            Some(shown.top_visible_line(DiffSide::Modified)?.line())
        });
        let Some(looked) = &mut self.proposed else {
            return;
        };
        if looked.typing.take().is_some() {
            if let Some(asked) = self.asked() {
                asked.update(cx, Proposal::change);
            }
            return;
        }
        let Some(side) = looked.sides.first() else {
            return;
        };
        let near = |part: &&Hunk| part.new.end >= seen.unwrap_or(0);
        let part = side.parts.iter().find(near).or(side.parts.last());
        let line = part.map_or(0, |part| part.new.start);
        let (language, text) = (language_of(&side.path, &side.wanted), side.wanted.clone());
        let bands = Rc::new(RefCell::new(side.parts.clone()));
        let editor = cx.new(|cx| {
            let mut editor = EditorState::new(window, cx)
                .language(language)
                .default_value(text);
            let painted = Rc::new(Bands(bands.clone()));
            editor.create_line_decorations_collection(painted, cx);
            let line = line.min(editor.text().lines_len().saturating_sub(1));
            let at = editor.text().line_start_offset(line);
            editor.set_selected_range(at..at, cx);
            editor.focus(window, cx);
            editor
        });
        let shown = editor.clone();
        window.on_next_frame(move |window, _| {
            window.on_next_frame(move |_, cx| shown.update(cx, centre_cursor));
        });
        looked.typing = Some(Typing {
            _typed: cx.subscribe(&editor, |this, editor, event, cx| {
                if matches!(event, InputEvent::Change) {
                    let wanted = editor.read(cx).value().to_string();
                    this.want(wanted, TYPED, cx);
                }
            }),
            editor,
            bands,
        });
        cx.notify();
    }

    pub(super) fn typed_over(&self, cx: &App) -> Option<impl IntoElement + use<>> {
        let typing = self.proposed.as_ref()?.typing.as_ref()?;
        let problem = self.problem.clone().map(|problem| {
            div()
                .px_4()
                .py_2()
                .text_size(px(13.))
                .text_color(ink(cx).muted)
                .child(problem)
        });
        Some(
            v_flex().flex_1().min_h_0().children(problem).child(
                div().flex_1().min_h_0().child(
                    Editor::new(&typing.editor)
                        .appearance(false)
                        .h_full()
                        .text_size(px(self.hub.read(cx).settings.editor.text_size)),
                ),
            ),
        )
    }

    pub(super) fn proposal_detail(&self, cx: &App) -> Option<String> {
        let asked = self.asked()?;
        let asked = asked.read(cx);
        Some(match asked.altered {
            Some(_) => "Changed by you".to_owned(),
            None => format!("by {}", asked.agent.name()),
        })
    }

    pub(super) fn proposal_tools(&self, cx: &mut Context<Self>) -> Option<Div> {
        let looked = self.proposed.as_ref()?;
        let asked = self.asked()?;
        let asked = asked.read(cx);
        let card = asked.cards.iter().find_map(WeakEntity::upgrade);
        let can_type = asked.takes_changes() && !looked.sides.is_empty();
        Some(
            h_flex()
                .gap_2()
                .when(can_type, |this| {
                    let label = if looked.is_typing() {
                        "Show the changes"
                    } else {
                        "Edit the text"
                    };
                    this.child(
                        small_button("type-over", label)
                            .outline()
                            .disabled(!asked.is_shown && !looked.is_typing())
                            .on_click(
                                cx.listener(|this, _, window, cx| this.type_over(window, cx)),
                            ),
                    )
                    .child(
                        tool(
                            "start-over",
                            IconName::RotateCcw,
                            "Go back to what was proposed",
                        )
                        .disabled(asked.altered.is_none())
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(looked) = &mut this.proposed {
                                looked.typing = None;
                            }
                            if let Some(asked) = this.asked() {
                                asked.update(cx, |asked, cx| asked.alter(None, cx));
                            }
                        })),
                    )
                })
                .when_some(card, |this, card| {
                    let armed = card.read(cx).is_armed();
                    let (allow, deny) = (card.downgrade(), card.downgrade());
                    this.child(
                        small_button("deny", "Deny")
                            .outline()
                            .on_click(move |_, _, cx| {
                                deny.update(cx, |card, cx| card.deny(false, cx)).ok();
                            }),
                    )
                    .child(
                        small_button(
                            "allow",
                            if armed {
                                "Press again to allow"
                            } else {
                                "Allow"
                            },
                        )
                        .primary()
                        .disabled(!asked.can_allow())
                        .on_click(move |_, _, cx| {
                            allow.update(cx, RequestCard::allow).ok();
                        }),
                    )
                }),
        )
    }

    pub(super) fn proposal_diff(&self, diff: Diff) -> Diff {
        let hub = self.hub.clone();
        let Some(looked) = &self.proposed else {
            return diff;
        };
        let paths = looked.sides.iter();
        let paths = paths
            .map(|side| (side.to.clone(), side.path.clone()))
            .collect::<Vec<_>>();
        diff.render_header_suffix(move |file: &DiffFile, _: &mut Window, _: &mut App| {
            let known = paths.iter().find(|(name, _)| *name == **file.path());
            let opens = known.filter(|(_, path)| path.is_file()).map(|(_, path)| {
                let (hub, path) = (hub.clone(), path.clone());
                tool("open-file", IconName::File, "Open the file")
                    .on_click(move |_, _, cx| hub.open(Open::File(path.clone()), cx))
            });
            div().children(opens)
        })
    }

    pub(super) fn proposal_notes(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<(Vec<DiffAnnotation>, Draw)> {
        let side = self.proposed.as_ref()?.sides.first()?;
        if !self.asked()?.read(cx).takes_changes() {
            return None;
        }
        let notes = side.parts.iter().enumerate().map(|(at, part)| {
            let (on, line) = if part.new.is_empty() {
                (DiffSide::Original, part.old.end)
            } else {
                (DiffSide::Modified, part.new.end)
            };
            let place = DiffLinePosition::new(side.name.clone(), on, line);
            DiffAnnotation::line(("part", at), place)
        });
        let this = cx.weak_entity();
        let draw: Draw = Rc::new(move |note, _, _| {
            let (this, id) = (this.clone(), note.id().clone());
            let refuse = small_button("refuse", "Refuse this part").outline();
            let refuse = refuse.on_click(move |_, _, cx| {
                if let ElementId::NamedInteger(_, at) = &id {
                    this.update(cx, |this, cx| this.refuse(*at as usize, cx))
                        .ok();
                }
            });
            h_flex().my(px(-8.)).child(refuse).into_any_element()
        });
        Some((notes.collect(), draw))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::direct::{Answer, claude};
    use crate::ui::requests::tests::{always_allow, diff_on, proposal_on, request};
    use crate::ui::session::tests::Told;
    use gpui_kit::TestAppContext;
    use gpui_kit::component::diff::DiffFileStatus;
    use serde_json::json;
    use std::cell::Cell;
    use std::prelude::v1::test;
    use std::thread;

    const NOW: &str = "gate\nhinge\npost\ngrey\nlast\n";

    struct Shown {
        path: PathBuf,
        answers: Rc<RefCell<Vec<Answer>>>,
        card: Entity<RequestCard>,
        asked: WeakEntity<Proposal>,
        tab: Entity<ChangesTab>,
    }

    fn show_an_edit(told: &mut Told) -> Shown {
        let hub = told.hub.clone();
        let folder = hub.read_with(told.cx, |hub, _| hub.paths.home.clone());
        let path = folder.join("gate.txt");
        fs::write(&path, NOW).unwrap();
        let input = json!({"file_path": path, "old_string": "hinge\npost\ngrey",
            "new_string": "oiled hinge\npost\nred"});
        let answers = Rc::<RefCell<Vec<Answer>>>::default();
        let card = told.cx.update(|window, cx| {
            let asked = claude::asked(&json!({"tool": "Edit", "input": input}));
            let about = (Agent::Claude, "gate".to_owned(), Some(folder.clone()));
            let heard = answers.clone();
            let answer = Rc::new(move |answer, _: &mut App| heard.borrow_mut().push(answer));
            cx.new(|cx| RequestCard::here(hub.clone(), asked, about, answer, window, cx))
        });
        let asked = told
            .cx
            .read(|cx| proposal_on(&card, cx))
            .unwrap()
            .downgrade();
        let tab = told.cx.update(|_, cx| {
            let what = What::Proposal(asked.clone());
            cx.new(|cx| ChangesTab::new(hub, folder, what, cx))
        });
        assert!(
            !told
                .cx
                .read(|cx| asked.upgrade().unwrap().read(cx).can_allow())
        );
        told.cx.update(|window, _| window.activate_window());
        told.show(&tab);
        Shown {
            path,
            answers,
            card,
            asked,
            tab,
        }
    }

    #[gpui_kit::test]
    fn what_the_tab_shows_is_what_allow_applies(cx: &mut TestAppContext) {
        let mut told = Told::new("proposed", cx);
        let Shown {
            answers,
            card,
            asked,
            tab,
            ..
        } = show_an_edit(&mut told);
        let now = NOW;
        let seen = |cx: &mut gpui_kit::VisualTestContext| {
            tab.read_with(cx, |tab, _| {
                let side = tab.proposed.as_ref()?.sides.first()?;
                Some((side.wanted.clone(), side.parts.len()))
            })
        };
        let whole = "gate\noiled hinge\npost\nred\nlast\n";
        told.until(|cx| seen(cx) == Some((whole.to_owned(), 2)));
        assert_eq!(
            told.cx.read(|cx| tab.read(cx).title()),
            "Proposed: gate.txt"
        );
        thread::sleep(Duration::from_millis(450));
        let allowed = |told: &mut Told| {
            card.update(told.cx, RequestCard::allow);
            told.cx.run_until_parked();
            answers.borrow_mut().pop()
        };

        tab.update(told.cx, |tab, cx| {
            let asked = asked.upgrade().unwrap();
            asked.update(cx, Proposal::change);
            tab.refuse(0, cx);
            assert!(asked.read(cx).altering.is_none());
        });
        told.until(|cx| asked.read_with(cx, |asked, _| asked.is_shown).unwrap());
        tab.update(told.cx, |tab, cx| tab.refuse(1, cx));
        let half = "gate\noiled hinge\npost\ngrey\nlast\n";
        told.until(|cx| seen(cx) == Some((half.to_owned(), 1)));
        tab.update(told.cx, |tab, cx| tab.refuse(0, cx));
        told.until(|cx| seen(cx) == Some((now.to_owned(), 0)));
        assert!(
            told.cx
                .read(|cx| asked.upgrade().unwrap().read(cx).is_nothing())
        );
        assert_eq!(allowed(&mut told), None);

        asked
            .update(told.cx, |asked, cx| asked.alter(None, cx))
            .unwrap();
        told.until(|cx| seen(cx) == Some((whole.to_owned(), 2)));
        told.cx
            .update(|window, cx| tab.update(cx, |tab, cx| tab.type_over(window, cx)));
        told.cx.run_until_parked();
        told.cx.simulate_input("well ");
        let typed = "gate\nwell oiled hinge\npost\nred\nlast\n";
        told.until(|cx| seen(cx) == Some((typed.to_owned(), 2)));
        told.cx.update(|_, cx| always_allow(&card, cx));
        assert!(answers.borrow().is_empty());
        let Some(Answer::Changed(changed)) = allowed(&mut told) else {
            panic!("the changed edit was not allowed");
        };
        let changed = proposal::claude("Edit", &changed);
        assert_eq!(changed[0].on(now).as_deref(), Some(typed));

        let is_answered = Rc::<Cell<bool>>::default();
        let heard = is_answered.clone();
        let _hearing = told
            .cx
            .update(|_, cx| cx.subscribe(&tab, move |_, _: &Answered, _| heard.set(true)));
        assert!(told.cx.read(|cx| asked.upgrade().unwrap().read(cx).is_open));
        drop(card);
        told.cx.update(|_, _| {});
        told.cx.run_until_parked();
        assert!(is_answered.get());
        drop(tab);
        told.end();
    }

    #[gpui_kit::test]
    fn only_a_change_that_is_on_screen_can_be_allowed(cx: &mut TestAppContext) {
        let mut told = Told::new("on-screen", cx);
        let Shown {
            path,
            answers,
            card,
            asked,
            tab,
        } = show_an_edit(&mut told);
        thread::sleep(Duration::from_millis(450));
        let allowed = |told: &mut Told| {
            card.update(told.cx, RequestCard::allow);
            told.cx.run_until_parked();
            answers.borrow_mut().pop()
        };
        let can_allow = |cx: &mut gpui_kit::VisualTestContext| {
            asked.read_with(cx, |asked, _| asked.can_allow()).unwrap()
        };
        let problem =
            |cx: &mut gpui_kit::VisualTestContext| tab.read_with(cx, |tab, _| tab.problem.clone());
        let wanted = |cx: &mut gpui_kit::VisualTestContext| {
            tab.read_with(cx, |tab, _| {
                Some(tab.proposed.as_ref()?.sides.first()?.wanted.clone())
            })
        };
        told.until(can_allow);

        fs::write(&path, NOW.replace("last", "mine")).unwrap();
        assert_eq!(allowed(&mut told), None);
        told.until(|cx| can_allow(cx) && wanted(cx).unwrap().ends_with("red\nmine\n"));

        fs::write(&path, "gate\n").unwrap();
        tab.update(told.cx, ChangesTab::refresh);
        told.until(|cx| problem(cx).is_some());
        assert!(!can_allow(told.cx));
        assert_eq!(allowed(&mut told), None);
        fs::write(&path, NOW).unwrap();
        tab.update(told.cx, ChangesTab::refresh);
        told.until(can_allow);
        assert_eq!(problem(told.cx), None);

        told.cx
            .update(|window, cx| tab.update(cx, |tab, cx| tab.type_over(window, cx)));
        told.cx.run_until_parked();
        told.cx.simulate_input("w");
        let is_altered = |cx: &mut gpui_kit::VisualTestContext| {
            asked
                .read_with(cx, |asked, _| asked.altered().is_some())
                .unwrap()
        };
        assert!(!is_altered(told.cx) && !can_allow(told.cx));
        assert_eq!(allowed(&mut told), None);
        told.until(can_allow);
        assert!(is_altered(told.cx));
        fs::write(&path, NOW.replace("gate", "mine")).unwrap();
        assert_eq!(allowed(&mut told), None);
        told.until(can_allow);
        assert_eq!(
            wanted(told.cx).as_deref(),
            Some("mine\nwoiled hinge\npost\nred\nlast\n")
        );
        tab.read_with(told.cx, |tab, _| {
            assert!(!tab.proposed.as_ref().unwrap().is_typing());
        });
        assert!(matches!(allowed(&mut told), Some(Answer::Changed(_))));
        drop((card, tab));
        told.end();
    }

    #[gpui_kit::test]
    fn what_is_typed_stays_when_the_file_is_saved_under_it(cx: &mut TestAppContext) {
        let mut told = Told::new("typed-under", cx);
        let Shown {
            path,
            answers,
            card,
            asked,
            tab,
        } = show_an_edit(&mut told);
        thread::sleep(Duration::from_millis(450));
        let can_allow = |cx: &mut gpui_kit::VisualTestContext| {
            asked.read_with(cx, |asked, _| asked.can_allow()).unwrap()
        };
        told.until(can_allow);
        told.cx
            .update(|window, cx| tab.update(cx, |tab, cx| tab.type_over(window, cx)));
        told.cx.run_until_parked();
        told.cx.simulate_input("well ");
        told.until(can_allow);

        fs::write(&path, NOW.replace("post", "mine")).unwrap();
        card.update(told.cx, RequestCard::allow);
        told.until(|cx| tab.read_with(cx, |tab, _| tab.problem.is_some()));
        told.cx.simulate_input("very ");
        told.cx.run_until_parked();
        let typed = |cx: &mut gpui_kit::VisualTestContext| {
            tab.read_with(cx, |tab, cx| {
                let typing = tab.proposed.as_ref()?.typing.as_ref()?;
                Some(typing.editor.read(cx).value().to_string())
            })
        };
        let whole = "gate\nwell very oiled hinge\npost\nred\nlast\n";
        assert_eq!(typed(told.cx).as_deref(), Some(whole));
        assert!(!can_allow(told.cx) && answers.borrow().is_empty());

        fs::write(&path, NOW).unwrap();
        tab.update(told.cx, ChangesTab::refresh);
        told.until(can_allow);
        assert_eq!(typed(told.cx).as_deref(), Some(whole));
        assert_eq!(tab.read_with(told.cx, |tab, _| tab.problem.clone()), None);
        card.update(told.cx, RequestCard::allow);
        let Some(Answer::Changed(changed)) = answers.borrow_mut().pop() else {
            panic!("the typed text was not allowed");
        };
        let changed = proposal::claude("Edit", &changed);
        assert_eq!(changed[0].on(NOW).as_deref(), Some(whole));
        drop((card, tab));
        told.end();
    }

    #[gpui_kit::test]
    fn a_change_that_was_read_again_out_of_sight_is_looked_at_first(cx: &mut TestAppContext) {
        let mut told = Told::new("out-of-sight", cx);
        let Shown {
            path,
            answers,
            card,
            asked,
            tab,
        } = show_an_edit(&mut told);
        thread::sleep(Duration::from_millis(450));
        let can_allow = |cx: &mut gpui_kit::VisualTestContext| {
            asked.read_with(cx, |asked, _| asked.can_allow()).unwrap()
        };
        told.until(can_allow);
        told.show(&card);
        assert!(can_allow(told.cx));

        let now = NOW.replace("last", "mine");
        fs::write(&path, &now).unwrap();
        card.update(told.cx, RequestCard::allow);
        told.until(|cx| {
            tab.read_with(cx, |tab, _| {
                tab.proposed.as_ref().unwrap().sides[0].now == now
            })
        });
        assert!(!can_allow(told.cx));
        card.update(told.cx, RequestCard::allow);
        assert!(answers.borrow().is_empty());

        told.cx.deactivate_window();
        told.show(&tab);
        assert!(!can_allow(told.cx));
        told.cx.update(|window, _| window.activate_window());
        told.until(can_allow);
        card.update(told.cx, RequestCard::allow);
        assert_eq!(answers.borrow_mut().pop(), Some(Answer::Allow));
        drop((card, tab));
        told.end();
    }

    #[gpui_kit::test]
    fn the_card_is_built_again_only_for_another_edit(cx: &mut TestAppContext) {
        let mut told = Told::new("built-again", cx);
        let Shown {
            card, asked, tab, ..
        } = show_an_edit(&mut told);
        let is_shown = |cx: &mut gpui_kit::VisualTestContext| {
            asked.read_with(cx, |asked, _| asked.is_shown).unwrap()
        };
        let drawn = |told: &Told| told.cx.read(|cx| diff_on(&card, cx));
        let first = drawn(&told);
        told.until(is_shown);
        told.cx
            .update(|window, cx| tab.update(cx, |tab, cx| tab.type_over(window, cx)));
        told.cx.run_until_parked();
        told.cx.simulate_input("well");
        assert!(!is_shown(told.cx));
        assert_eq!(drawn(&told), first);
        told.until(is_shown);
        assert_ne!(drawn(&told), first);
        drop((card, tab));
        told.end();
    }

    #[gpui_kit::test]
    fn a_card_made_later_shows_the_changed_edit(cx: &mut TestAppContext) {
        let mut told = Told::new("made-later", cx);
        let hub = told.hub.clone();
        let input = json!({"file_path": "gate.txt", "old_string": "hinge", "new_string": "oil"});
        let card = |told: &mut Told| {
            let request = request("Edit", input.clone());
            told.cx.update(|window, cx| {
                cx.new(|cx| RequestCard::new(hub.clone(), request, window, cx))
            })
        };
        let first = card(&mut told);
        let asked = told.cx.read(|cx| proposal_on(&first, cx)).unwrap();
        asked.update(told.cx, |asked, cx| {
            let (now, wanted) = ("hinge\n".to_owned(), "plum\npear\n".to_owned());
            asked.want(now, wanted, Duration::ZERO, cx);
        });
        told.until(|cx| asked.read_with(cx, |asked, _| asked.altered().is_some()));
        for card in [first, card(&mut told)] {
            let diff = told.cx.read(|cx| diff_on(&card, cx)).unwrap();
            let added = diff.read_with(told.cx, |diff, _| diff.files()[0].additions());
            assert_eq!(added, 2);
        }
        drop((asked, hub));
        told.end();
    }

    #[gpui_kit::test]
    fn what_was_typed_last_counts_after_the_tab_is_closed(cx: &mut TestAppContext) {
        let mut told = Told::new("typed-last", cx);
        let Shown {
            answers,
            card,
            asked,
            tab,
            ..
        } = show_an_edit(&mut told);
        thread::sleep(Duration::from_millis(450));
        let can_allow = |cx: &mut gpui_kit::VisualTestContext| {
            asked.read_with(cx, |asked, _| asked.can_allow()).unwrap()
        };
        told.until(can_allow);
        told.cx
            .update(|window, cx| tab.update(cx, |tab, cx| tab.type_over(window, cx)));
        told.cx.run_until_parked();
        told.cx.simulate_input("well ");
        drop(tab);
        told.show(&card);
        assert!(
            asked
                .read_with(told.cx, |asked, _| !asked.is_open && !asked.can_allow())
                .unwrap()
        );
        told.until(can_allow);
        card.update(told.cx, RequestCard::allow);
        let Some(Answer::Changed(changed)) = answers.borrow_mut().pop() else {
            panic!("the changed edit was not allowed");
        };
        let changed = proposal::claude("Edit", &changed);
        assert_eq!(
            changed[0].on(NOW).as_deref(),
            Some("gate\nwell oiled hinge\npost\nred\nlast\n")
        );
        drop(card);
        told.end();
    }

    #[test]
    fn a_short_path_starts_in_the_folder_the_agent_works_in() {
        let place = |folder: &str, path: &str| {
            let input = json!({"file_path": path, "content": "gate\n"});
            let changes = proposal::claude("Write", &input);
            let folder = Some(PathBuf::from(folder));
            let asked = Proposal::new(Agent::Claude, ("Write", &input), changes, folder);
            asked.places().remove(0).path
        };
        let here = std::env::temp_dir();
        assert_eq!(
            place(here.to_str().unwrap(), "src/gate.rs"),
            here.join("src/gate.rs")
        );
        if cfg!(windows) {
            let far = r"\\wsl.localhost\Ubuntu\home\orchard";
            for (path, found) in [
                ("src/gate.rs", r"\home\orchard\src\gate.rs"),
                ("/srv/plum.rs", r"\srv\plum.rs"),
            ] {
                let whole = format!(r"\\wsl.localhost\Ubuntu{found}");
                assert_eq!(place(far, path).to_str(), Some(whole.as_str()));
            }
        }
    }

    #[test]
    fn a_moved_file_shows_where_it_goes() {
        let folder =
            std::env::temp_dir().join(format!("lattice-goes-elsewhere-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("gate.txt"), NOW).unwrap();
        for (diff, counts) in [
            ("", (0, 0)),
            ("@@ -2,1 +2,1 @@\n-hinge\n+oiled hinge\n", (1, 1)),
        ] {
            let changes = proposal::codex(&json!([{"path": "gate.txt",
                "kind": {"type": "update", "move_path": "yard/fence.txt"},
                "diff": format!("{diff}\n\nMoved to: yard/fence.txt")}]));
            let call = ("Edit", &Value::Null);
            let asked = Proposal::new(Agent::Codex, call, changes, Some(folder.clone()));
            let preview = Preview::of(asked.places(), &folder).unwrap();
            let file = &preview.files[0];
            assert_eq!(file.status(), DiffFileStatus::Renamed);
            assert_eq!(file.original_path().unwrap().as_ref(), "gate.txt");
            assert_eq!(file.path().as_ref(), "yard/fence.txt");
            assert_eq!((file.additions(), file.deletions()), counts);
        }
        fs::remove_dir_all(folder).unwrap();
    }
}
