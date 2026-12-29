use super::SessionTab;
use super::entries::{Row, plus_minus};
use crate::agents::edits::Record;
use crate::agents::review::{self, Answer, Undone};
use crate::agents::transcript::Entry;
use crate::files;
use crate::mailbox::locked;
use crate::theme::{corner, ink};
use crate::ui::changes::review;
use crate::ui::kinds::file_icon;
use crate::ui::motion::Arrivals;
use crate::ui::parts::{HubExt, Pressed, chevron, plural, small_button, spawn_then};
use crate::ui::{Open, icon};
use crate::wsl;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::h_flex;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex};

#[derive(Default)]
pub struct Answers {
    record: Option<Arc<Mutex<Record>>>,
    shown: Vec<Answer>,
    undone: HashMap<u64, (Vec<Undone>, usize)>,
    opened: HashSet<u64>,
    arrived: Arrivals,
    pub is_stale: bool,
    pub problem: Option<String>,
    _counting: Option<Task<()>>,
}

impl SessionTab {
    pub(super) fn recount(&mut self, cx: &mut Context<Self>) {
        self.answers.is_stale = true;
        self.count_answers(cx);
    }

    pub(super) fn count_answers(&mut self, cx: &mut Context<Self>) {
        let is_first = self.answers.record.is_none();
        let can_wait = !self.shown || !self.reading || self.is_working && !is_first;
        let is_busy = self._reading.is_some() || self.answers._counting.is_some();
        if !self.answers.is_stale || can_wait || is_busy {
            return;
        }
        let (Some(id), Some((agent, path, _))) = (&self.id, self.transcript(cx)) else {
            return;
        };
        if wsl::asleep(&path) {
            return;
        }
        self.answers.is_stale = false;
        let tab = cx.weak_entity();
        let (record, earlier) = self.hub.update(cx, |hub, cx| {
            if hub.talks.insert(id.clone(), tab).is_none() {
                cx.notify();
            }
            (hub.record_of(id), hub.copied_from(id))
        });
        self.answers.record = Some(record.clone());
        let counting = async move {
            let mut record = locked(&record);
            record.read_all(agent, &path, &earlier)?;
            Ok::<_, std::io::Error>(review::answers(agent, &mut record))
        };
        self.answers._counting = Some(spawn_then(cx, counting, move |this, counted, cx| {
            this.answers._counting = None;
            match counted {
                Ok(shown) => {
                    let newest = shown.last().map(|answer| answer.step.place);
                    if !is_first && newest != this.newest() {
                        let now = cx.background_executor().now();
                        let place = newest.map(|place| place as usize);
                        this.answers.arrived.add(place, now);
                    }
                    this.answers.shown = shown;
                    this.answers.problem = None;
                    this.list.remeasure_items(0..this.rows.len());
                    cx.notify();
                }
                Err(error) => {
                    this.answers.problem = Some(format!("Couldn't read changes: {error}"));
                    cx.notify();
                }
            }
            this.count_answers(cx);
        }));
    }

    fn newest(&self) -> Option<u64> {
        Some(self.answers.shown.last()?.step.place)
    }

    fn answer_under(&self, at: usize) -> Option<&Answer> {
        if self.helper_said().is_some() {
            return None;
        }
        let said = self.said();
        let next = match self.rows.get(at + 1) {
            Some(Row::Entry(next) | Row::Steps(next, _)) => *next,
            None if self.part.is_some() || self.is_working => return None,
            None => said.entries.len(),
        };
        if said
            .entries
            .get(next)
            .is_some_and(|entry| !entry.begins_an_answer())
        {
            return None;
        }
        let answers = &self.answers.shown;
        match said.entries[..next]
            .iter()
            .rposition(Entry::begins_an_answer)
        {
            Some(asked) => {
                let place = said.place(asked)?;
                let is_over = said.place(next) != Some(place);
                let found = answers.binary_search_by_key(&place, |answer| answer.step.place);
                answers.get(found.ok().filter(|_| is_over)?)
            }
            None => answers
                .iter()
                .find(|answer| answer.step.until == said.place(next)),
        }
    }

    pub(super) fn what_it_changed(
        &self,
        at: usize,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let answer = self.answer_under(at)?;
        let (step, files) = (&answer.step, &answer.left);
        let ink = ink(cx);
        let (place, at_ms) = (step.place, step.at_ms);
        let undone = self.answers.undone.get(&place);
        let is_undone = undone.is_some();
        if files.is_empty() && !is_undone {
            return None;
        }
        let is_open = self.answers.opened.contains(&place) && !files.is_empty();
        let told = plural(step.files, "file");
        let change = if is_undone {
            let put_back = cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.put_answer_back(place, cx);
            });
            small_button(("put-back", at), "Redo").on_click(put_back)
        } else {
            let undo = cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.undo_answer(place, cx);
            });
            small_button(("undo-answer", at), "Undo").on_click(undo)
        };
        let count = |of: fn(&(usize, usize)) -> usize| {
            files.iter().map(|(_, lines)| of(lines)).sum::<usize>()
        };
        let group = SharedString::from(format!("answer-{at}"));
        let line = h_flex()
            .id(("answer", at))
            .group(group.clone())
            .min_h(px(32.))
            .px_3()
            .gap_2()
            .rounded(corner(8.))
            .text_color(ink.muted)
            .when(!files.is_empty(), |this| {
                this.pressable(format!("Edited {told}"), ink)
                    .aria_expanded(is_open)
                    .cursor_pointer()
                    .hover(|style| style.text_color(ink.text).bg(ink.surface))
                    .child(chevron("opened", is_open, 14.))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.answers.opened.remove(&place) {
                            this.answers.opened.insert(place);
                        }
                        this.list.pause_following_tail();
                        this.list.remeasure_items(at..at + 1);
                        cx.notify();
                    }))
            })
            .when(files.is_empty(), |this| {
                this.child(icon(IconName::Undo2, 14.))
            })
            .child(div().flex_shrink_0().child(format!("Edited {told}")))
            .child(match undone {
                Some((_, 0)) if files.is_empty() => div().child("Undone"),
                Some((_, stays)) if files.is_empty() => {
                    div().child(format!("Undone, except {}", plural(*stays, "edit")))
                }
                _ => plus_minus(count(|lines| lines.0), count(|lines| lines.1), ink),
            })
            .child(div().flex_1())
            .child(
                h_flex()
                    .gap_1()
                    .when(!is_open && !is_undone, |this| {
                        this.invisible().group_hover(group, |style| style.visible())
                    })
                    .when(!files.is_empty(), |this| {
                        let review = small_button(("review-answer", at), "Review").ghost();
                        this.child(review.on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.review_answer(at_ms, cx);
                        })))
                    })
                    .child(change.ghost()),
            );
        let files = files.iter().enumerate().filter(|_| is_open);
        let files = files.map(|(file, (path, lines))| {
            let (name, path) = (files::name(path), path.clone());
            h_flex()
                .id(("answer-file", file))
                .pressable(format!("Open {name}"), ink)
                .min_h(px(28.))
                .ml_3()
                .px_2()
                .gap_2()
                .rounded(corner(6.))
                .text_color(ink.muted)
                .cursor_pointer()
                .hover(|style| style.text_color(ink.text).bg(ink.surface))
                .child(match file_icon(&path).only_coloured(14.) {
                    Some(mark) => mark.into_any_element(),
                    None => icon(IconName::FilePen, 14.).into_any_element(),
                })
                .child(div().min_w_0().truncate().child(name))
                .child(plus_minus(lines.0, lines.1, ink).flex_shrink_0())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.open_changed(&path, at_ms, cx);
                }))
        });
        let row = div()
            .id(("answer-row", at))
            .pt_1()
            .text_size(self.small())
            .child(line)
            .children(files.collect::<Vec<_>>());
        let arrived = &self.answers.arrived;
        Some(arrived.show(place as usize, div().child(row), window, cx))
    }

    fn open_changed(&self, path: &Path, at_ms: u64, cx: &mut Context<Self>) {
        if path.is_file() {
            self.hub.open(Open::File(path.to_owned()), cx);
        } else {
            self.review_answer(at_ms, cx);
        }
    }

    fn review_answer(&self, at_ms: u64, cx: &mut Context<Self>) {
        if let Some(id) = &self.id {
            self.hub
                .update(cx, |hub, cx| hub.open(review(hub, id, Some(at_ms)), cx));
        }
    }

    fn undo_answer(&mut self, place: u64, cx: &mut Context<Self>) {
        let (Some(id), Some(record), Some((agent, path, _))) =
            (&self.id, self.answers.record.clone(), self.transcript(cx))
        else {
            return;
        };
        let hub = self.hub.read(cx);
        let (earlier, data) = (hub.copied_from(id), hub.paths.data.clone());
        let undoing = async move {
            let mut record = locked(&record);
            match record.read_all(agent, &path, &earlier) {
                Ok(()) => review::undo_answer(agent, &record, place, &data),
                Err(error) => {
                    let problem = format!("Couldn't read changes: {error}");
                    (Vec::new(), 0, Some(problem))
                }
            }
        };
        spawn_then(cx, undoing, move |this, (done, stays, problem), cx| {
            this.settle_answer(place, (done, stays), problem, cx);
        })
        .detach();
    }

    fn put_answer_back(&mut self, place: u64, cx: &mut Context<Self>) {
        let (undone, stays) = self.answers.undone.remove(&place).unwrap_or_default();
        let data = self.hub.read(cx).paths.data.clone();
        let putting = async move { review::put_back(undone, &data) };
        spawn_then(cx, putting, move |this, (left, problem), cx| {
            this.settle_answer(place, (left, stays), problem, cx);
        })
        .detach();
    }

    fn settle_answer(
        &mut self,
        place: u64,
        undone: (Vec<Undone>, usize),
        problem: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if !undone.0.is_empty() {
            self.answers.undone.insert(place, undone);
        }
        if let Some(id) = &self.id {
            self.hub
                .update(cx, |hub, cx| hub.changed_files_of(id, problem, cx));
        }
        cx.notify();
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::ui::HubEvent;
    use crate::ui::session::tests::Told;
    use gpui_kit::TestAppContext;
    use gpui_kit::VisualTestContext;
    use serde_json::{Value, json};
    use std::cell::RefCell;
    use std::fs;
    use std::path::PathBuf;
    use std::prelude::v1::test;
    use std::rc::Rc;

    fn place(name: &str) -> PathBuf {
        let root = std::env::current_dir()
            .unwrap()
            .join("target")
            .join(format!("lattice-{name}-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn at(minute: usize) -> String {
        format!("2026-12-22T10:{minute:02}:00Z")
    }

    fn asks(root: &Path, minute: usize, said: Value) -> Value {
        json!({"type":"user","timestamp":at(minute),"cwd":root,"message":{"content":said}})
    }

    fn edits(root: &Path, minute: usize, line: usize, lines: [&str; 2]) -> Value {
        json!({"type":"user","timestamp":at(minute),"cwd":root,
            "message":{"content":[{"type":"tool_result","content":"ok"}]},
            "toolUseResult":{"filePath":root.join("gate.txt"),"structuredPatch":[
                {"oldStart":line,"newStart":line,"lines":lines}]}})
    }

    fn says(root: &Path, minute: usize, text: &str) -> Value {
        json!({"type":"assistant","timestamp":at(minute),"cwd":root,
            "message":{"id":text,"model":"claude-opus-5-6",
                "content":[{"type":"text","text":text}],
                "usage":{"input_tokens":1,"output_tokens":1}}})
    }

    fn opened(id: &str, talk: &str, told: &mut Told) -> (PathBuf, Entity<SessionTab>) {
        let hub = told.hub.clone();
        let home = hub.read_with(told.cx, |hub, _| hub.paths.home.clone());
        let talks = home.join(".claude").join("projects").join("orchard");
        fs::write(talks.join(format!("{id}.jsonl")), talk).unwrap();
        hub.read_with(told.cx, |hub, _| hub.indexer.refresh());
        told.until(|cx| hub.read_with(cx, |hub, _| hub.session(id).is_some()));
        let tab = told
            .cx
            .update(|window, cx| cx.new(|cx| SessionTab::past(hub, id.to_owned(), window, cx)));
        told.show(&tab);
        told.cx
            .update(|window, cx| tab.update(cx, |tab, cx| tab.show(true, window, cx)));
        (talks, tab)
    }

    fn shown(tab: &Entity<SessionTab>, cx: &mut VisualTestContext) -> Vec<(String, usize)> {
        tab.read_with(cx, |tab, _| {
            let answers = (0..tab.rows.len()).filter_map(|at| tab.answer_under(at));
            let told = answers.map(|answer| (answer.step.title.clone(), answer.left.len()));
            told.collect()
        })
    }

    pub fn left(tab: &SessionTab) -> Vec<Vec<String>> {
        let shown = tab.answers.shown.iter();
        let left = shown.map(|answer| answer.left.iter().map(|(path, _)| files::name(path)));
        left.map(Iterator::collect).collect()
    }

    pub fn turns(tab: &mut SessionTab, at: usize, undoes: bool, cx: &mut Context<SessionTab>) {
        let place = tab.answers.shown[at].step.place;
        if undoes {
            tab.undo_answer(place, cx);
        } else {
            tab.put_answer_back(place, cx);
        }
    }

    #[gpui_kit::test]
    fn an_answer_says_what_it_changed_and_takes_it_back(cx: &mut TestAppContext) {
        let mut told = Told::new("answers", cx);
        let hub = told.hub.clone();
        let root = place("answers-gate");
        let file = root.join("gate.txt");
        fs::write(&file, "gate\noiled hinge\npost\nred\n").unwrap();
        let talk = [
            asks(&root, 1, "Oil the hinge".into()),
            edits(&root, 2, 2, ["-hinge", "+oiled hinge"]),
            says(&root, 3, "Oiled"),
            asks(&root, 4, "Is it dry?".into()),
            says(&root, 5, "Yes"),
            asks(&root, 6, "Paint the gate".into()),
            edits(&root, 7, 4, ["-grey", "+red"]),
            says(&root, 8, "Painted"),
        ];
        let talk = talk.map(|line| format!("{line}\n")).concat();
        let (talks, tab) = opened("hinge", &talk, &mut told);
        let shown = |cx: &mut VisualTestContext| shown(&tab, cx);
        let is = |hinge, gate| {
            let titles = ["Oil the hinge", "Paint the gate"].map(str::to_owned);
            let [oil, paint] = titles;
            vec![(oil, hinge), (paint, gate)]
        };
        told.until(|cx| shown(cx) == is(1, 1));

        let undo = |told: &mut Told, at: usize| {
            tab.update(told.cx, |tab, cx| {
                let step = tab.answers.shown[at].step.clone();
                tab.undo_answer(step.place, cx);
            });
        };
        undo(&mut told, 0);
        told.until(|cx| shown(cx) == is(0, 1));
        let text = || fs::read_to_string(&file).unwrap();
        assert_eq!(text(), "gate\nhinge\npost\nred\n");
        let place = tab.read_with(told.cx, |tab, _| tab.answers.shown[0].step.place);
        tab.update(told.cx, |tab, cx| tab.put_answer_back(place, cx));
        told.until(|cx| shown(cx) == is(1, 1));
        assert_eq!(text(), "gate\noiled hinge\npost\nred\n");
        tab.read_with(told.cx, |tab, _| assert!(tab.answers.undone.is_empty()));

        let half_written = format!("{talk}{}", asks(&root, 9, "Latch the gate".into()));
        fs::write(talks.join("hinge.jsonl"), &half_written).unwrap();
        let helpers = talks.join("hinge").join("subagents");
        fs::create_dir_all(&helpers).unwrap();
        let latched = edits(&root, 10, 3, ["-post", "+latched post"]);
        fs::write(helpers.join("agent-a.jsonl"), format!("{latched}\n")).unwrap();
        fs::write(&file, "gate\noiled hinge\nlatched post\nred\n").unwrap();
        let record = hub.update(told.cx, |hub, _| hub.record_of("hinge"));
        let mut read = locked(&record);
        let path = talks.join("hinge.jsonl");
        read.read_on(crate::agents::Agent::Claude, &path).unwrap();
        assert_eq!((read.edits.len(), read.asked.len()), (3, 3));
        drop(read);
        fs::write(&path, format!("{half_written}\n")).unwrap();
        undo(&mut told, 1);
        told.until(|_| text().ends_with("grey\n"));
        assert_eq!(text(), "gate\noiled hinge\nlatched post\ngrey\n");
        drop((tab, hub));
        told.end();
        fs::remove_dir_all(root).unwrap();
    }

    #[gpui_kit::test]
    fn what_a_helper_said_has_no_line_of_the_answer_that_sent_it(cx: &mut TestAppContext) {
        let mut told = Told::new("no-line-for-helpers", cx);
        let root = place("helped-gate");
        fs::write(root.join("gate.txt"), "oiled hinge\n").unwrap();
        let sends = |minute: usize, content: Value, result: Value| {
            let kind = if result.is_null() {
                "assistant"
            } else {
                "user"
            };
            json!({"type":kind,"timestamp":at(minute),"cwd":root,
                "message":{"content":[content]},"toolUseResult":result})
        };
        let talk = [
            asks(&root, 1, "Oil the hinge".into()),
            edits(&root, 2, 1, ["-hinge", "+oiled hinge"]),
            sends(
                3,
                json!({"type":"tool_use","id":"t1","name":"Agent","input":{"description":"Find oil"}}),
                Value::Null,
            ),
            sends(
                4,
                json!({"type":"tool_result","tool_use_id":"t1","content":"Started"}),
                json!({"isAsync":true,"agentId":"h1"}),
            ),
            says(&root, 5, "Oiled"),
        ];
        let talk = talk.map(|line| format!("{line}\n")).concat();
        let home = told.hub.read_with(told.cx, |hub, _| hub.paths.home.clone());
        let talks = home.join(".claude").join("projects").join("orchard");
        let helpers = talks.join("helped").join("subagents");
        fs::create_dir_all(&helpers).unwrap();
        let about = json!({"agentType":"Explore","description":"Find oil","toolUseId":"t1"});
        fs::write(helpers.join("agent-h1.meta.json"), about.to_string()).unwrap();
        let said = asks(&root, 4, "Look for oil".into());
        fs::write(helpers.join("agent-h1.jsonl"), format!("{said}\n")).unwrap();
        let (_, tab) = opened("helped", &talk, &mut told);
        told.until(|cx| shown(&tab, cx) == [("Oil the hinge".to_owned(), 1)]);
        told.cx.update(|window, cx| {
            tab.update(cx, |tab, cx| tab.open_helper("h1".to_owned(), window, cx));
        });
        told.until(|cx| {
            tab.update(cx, |tab, cx| {
                tab.look_at_work(cx);
                tab.helper_said()
                    .is_some_and(|said| said.place(0) == Some(0))
            })
        });
        assert!(shown(&tab, told.cx).is_empty());
        tab.update(told.cx, |tab, _| tab.leave_helper());
        assert_eq!(shown(&tab, told.cx).len(), 1);
        drop(tab);
        told.end();
        fs::remove_dir_all(root).unwrap();
    }

    #[gpui_kit::test]
    fn a_changed_file_opens_itself_and_a_deleted_one_its_review(cx: &mut TestAppContext) {
        let mut told = Told::new("opens-changed", cx);
        let root = place("opened-gate");
        let file = root.join("gate.txt");
        fs::write(&file, "oiled hinge\n").unwrap();
        let talk = [
            asks(&root, 1, "Oil the hinge".into()),
            edits(&root, 2, 1, ["-hinge", "+oiled hinge"]),
            says(&root, 3, "Oiled"),
        ];
        let talk = talk.map(|line| format!("{line}\n")).concat();
        let (_, tab) = opened("opens-changed", &talk, &mut told);
        told.until(|cx| tab.read_with(cx, |tab, _| left(tab) == [["gate.txt"]]));
        let found = Rc::<RefCell<Vec<_>>>::default();
        let heard = found.clone();
        let _hearing = told.cx.update(|_, cx| {
            cx.subscribe(&told.hub, move |_, event, _| match event {
                HubEvent::Open(Open::File(path)) => heard.borrow_mut().push((path.clone(), None)),
                HubEvent::Open(Open::Review { id, answer, .. }) => {
                    heard.borrow_mut().push((id.into(), *answer));
                }
                _ => {}
            })
        });
        let open = |told: &mut Told| {
            tab.update(told.cx, |tab, cx| {
                let answer = &tab.answers.shown[0];
                tab.open_changed(&answer.left[0].0, answer.step.at_ms, cx);
                answer.step.at_ms
            })
        };
        open(&mut told);
        fs::remove_file(&file).unwrap();
        let at_ms = open(&mut told);
        assert_eq!(
            found.borrow()[..],
            [(file, None), ("opens-changed".into(), Some(at_ms))]
        );
        let at_hand = |told: &Told| {
            let hub = &told.hub;
            hub.read_with(told.cx, |hub, _| hub.sessions_at_hand().len())
        };
        assert_eq!(at_hand(&told), 1);
        drop(tab);
        let nothing = told.cx.new(|_| Empty);
        told.show(&nothing);
        assert_eq!(at_hand(&told), 0);
        told.end();
        fs::remove_dir_all(root).unwrap();
    }

    #[gpui_kit::test]
    fn a_picture_alone_starts_an_answer_and_undoing_one_tells_what_stays(cx: &mut TestAppContext) {
        let mut told = Told::new("pictured-talk", cx);
        let root = place("pictured-gate");
        let file = root.join("gate.txt");
        fs::write(&file, "oiled hinge\nred gate\nlatched post\n").unwrap();
        let picture = json!({"type":"image","source":{"type":"base64","data":"iVBORw=="}});
        let talk = [
            asks(&root, 1, "Oil the hinge".into()),
            edits(&root, 2, 1, ["-hinge", "+oiled hinge"]),
            edits(&root, 2, 1, ["-dry", "+wet"]),
            says(&root, 3, "Oiled"),
            asks(&root, 4, json!([picture])),
            edits(&root, 5, 2, ["-gate", "+red gate"]),
            says(&root, 6, "Painted"),
            asks(
                &root,
                7,
                json!([{"type":"text","text":"Latch it"}, picture]),
            ),
            edits(&root, 8, 3, ["-post", "+latched post"]),
            says(&root, 9, "Latched"),
        ];
        let talk = talk.map(|line| format!("{line}\n")).concat();
        let (_, tab) = opened("pictured", &talk, &mut told);
        let is = |left: [usize; 3]| {
            let titles = ["Oil the hinge", "A picture", "Latch it"].map(str::to_owned);
            titles.into_iter().zip(left).collect::<Vec<_>>()
        };
        told.until(|cx| shown(&tab, cx) == is([1, 1, 1]));
        tab.update(told.cx, |tab, cx| turns(tab, 0, true, cx));
        told.until(|cx| shown(&tab, cx) == is([0, 1, 1]));
        let text = fs::read_to_string(&file).unwrap();
        assert_eq!(text, "hinge\nred gate\nlatched post\n");
        tab.read_with(told.cx, |tab, _| {
            let mut undone = tab.answers.undone.values();
            assert!(undone.next().is_some_and(|(_, stays)| *stays == 1));
        });
        drop(tab);
        told.end();
        fs::remove_dir_all(root).unwrap();
    }
}
