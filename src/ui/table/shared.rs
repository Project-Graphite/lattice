use super::TableTab;
use crate::board::table::{self, Row};
use crate::board::{Card, Comment, Kept, Kind, OnBoard, Spot, Standing};
use crate::files::hashed;
use crate::mods::Gathering;
use crate::scopes::{Sight, homes};
use crate::seats::{self, BAR_MS, Helper, Scene};
use crate::settings::Shared;
use crate::theme::{corner, ink};
use crate::ui::controls::columns;
use crate::ui::parts::{HubExt, Pressed, headline, one_line, quiet, tip};
use crate::ui::remarks::{At, Remark, Remarking, Remarks, write};
use crate::ui::restarting::every_session;
use crate::ui::scroll::Scrolls;
use crate::ui::session::SessionTab;
use crate::ui::session::board::{BoardView, Shown, glyph, in_words, label, told};
use crate::ui::{Hub, agent_icon, ago, icon, now_ms, tool};
use gpui_kit::assets::IconName;
use gpui_kit::component::text::TextView;
use gpui_kit::component::{StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::Value;

const TEXT: f32 = 12.5;
pub(super) const WIDTH: f32 = 320.;
pub(super) const BESIDE: f32 = 980.;

fn session_at(hub: &Entity<Hub>, id: &str, cx: &App) -> Option<Entity<SessionTab>> {
    let mut sessions = every_session(hub, cx).into_iter();
    sessions.find(|tab| tab.read(cx).id.as_deref() == Some(id))
}

impl Hub {
    pub(super) fn scene_at(&self, sight: Sight, helpers: &[Helper]) -> Scene {
        let live = self.live.sessions.iter();
        seats::scene(
            &live
                .filter(|session| sight.has(&session.id, session.cwd.as_deref()))
                .cloned()
                .collect::<Vec<_>>(),
            &self.index.sessions,
            |record| self.is_archived(record) || !sight.has(&record.id, record.cwd.as_deref()),
            helpers,
            &self.gatherings(sight).cloned().collect::<Vec<Gathering>>(),
            now_ms(),
        )
    }

    pub(super) fn work_at(&self, sight: Sight, scene: &Scene) -> Vec<Row> {
        let now = now_ms();
        let left = self.on_table.iter().filter_map(|(id, kept)| {
            let session = self.session(id)?;
            let is_near = now.saturating_sub(session.updated_ms) < BAR_MS;
            let is_here =
                is_near && !self.is_archived(session) && sight.has(id, session.cwd.as_deref());
            is_here.then(|| Row {
                id: Some(session.id.clone()),
                agent: Some(session.agent),
                title: session.title.clone(),
                folder: session.cwd.clone(),
                cards: table::cards(kept).cloned().collect(),
                is_told: false,
                left_ms: Some(session.updated_ms),
            })
        });
        table::rows(scene, &self.on_table, left)
    }

    fn work_seen_by(&self, id: &str) -> Vec<Row> {
        let mut spaces = homes(&self.scopes, id, self.cwd_of(id));
        if spaces.is_empty() {
            let all = self.scopes.iter().map(|scope| scope.space);
            spaces.extend(all.filter(|space| self.sight(*space).of(Shared::Table).everything()));
        }
        let mut rows = Vec::<Row>::new();
        for space in spaces {
            let sight = self.sight(space).of(Shared::Table);
            for row in self.work_at(sight, &self.scene_at(sight, &[])) {
                if !rows.contains(&row) {
                    rows.push(row);
                }
            }
        }
        let is_there = rows.iter().any(|row| row.id.as_deref() == Some(id));
        if let Some(own) = self.on_table.get(id).filter(|_| !is_there) {
            rows.insert(
                0,
                Row {
                    id: Some(id.to_owned()),
                    cards: table::cards(own).cloned().collect(),
                    ..Row::default()
                },
            );
        }
        rows
    }

    pub(in crate::ui) fn draw_on_table(
        &mut self,
        said: &Value,
        session: &str,
        cx: &mut Context<Self>,
    ) -> Result<String, String> {
        if !self.on("table") {
            return Err("The person has turned the round table off".to_owned());
        }
        if said["action"] == "read" {
            return Ok(table::read(&self.work_seen_by(session), session));
        }
        let old = self.on_table.get(session).cloned();
        let (next, told) = table::change(said, old, now_ms())?;
        self.keep_on_table(session, next, cx)
            .map_err(|problem| format!("Lattice could not keep your work: {problem}"))?;
        Ok(told)
    }

    fn keep_on_table(
        &mut self,
        session: &str,
        next: Option<Kept>,
        cx: &mut Context<Self>,
    ) -> std::io::Result<()> {
        table::keep(&self.paths.data, session, next.as_ref())?;
        match next {
            Some(next) => {
                self.know_comments(session, &next.comments);
                self.on_table.insert(session.to_owned(), next);
            }
            None => {
                self.on_table.remove(session);
            }
        }
        cx.notify();
        Ok(())
    }

    pub(in crate::ui) fn change_on_table(
        &mut self,
        session: &str,
        change: impl FnOnce(&mut Kept),
        cx: &mut Context<Self>,
    ) {
        let Some(old) = self.on_table.get(session) else {
            return;
        };
        let mut next = old.clone();
        change(&mut next);
        next.comments.retain(Comment::helps);
        if next == *old {
            return;
        }
        let is_needed = table::cards(&next).next().is_some() || !next.comments.is_empty();
        let kept = self.keep_on_table(session, is_needed.then_some(next), cx);
        if let Err(problem) = kept {
            self.fail(format!("Couldn't save round table board: {problem}"), cx);
        }
    }
}

impl Remarking for TableTab {
    fn remarks(&mut self) -> &mut Remarks {
        &mut self.remarks
    }

    fn collect(&mut self, remark: Entity<Remark>, cx: &mut Context<Self>) {
        let owner = self.writes_to.take();
        let Some(comment) = remark.read(cx).comment() else {
            return;
        };
        let hub = self.hub.clone();
        cx.defer(move |cx| {
            let tab = owner.and_then(|(owner, _)| session_at(&hub, &owner, cx));
            match tab {
                Some(tab) => SessionTab::say_from_table(&tab, comment, cx),
                None => hub.fail("Agent has left. Comment not sent", cx),
            }
        });
    }

    fn leave(&mut self, remark: Entity<Remark>, cx: &mut Context<Self>) {
        if let Some(((owner, _), comment)) = self.writes_to.take().zip(remark.read(cx).comment()) {
            self.hub.update(cx, |hub, cx| {
                hub.change_on_table(&owner, |kept| kept.comments.push(comment), cx);
            });
        }
    }
}

impl TableTab {
    fn comment_on(
        &mut self,
        owner: String,
        card: &Card,
        spot: Spot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let on = OnBoard {
            title: "Round table".to_owned(),
            spot: spot.clone(),
            is_gone: false,
            answer: None,
            is_at_table: true,
        };
        let remark = Remark::new(At::Board(on, now_ms()), &in_words(card));
        write(self, cx.new(|_| remark), window, cx);
        self.writes_to = Some((owner, spot));
    }

    pub(super) fn turn_board(&self, cx: &mut Context<Self>) {
        self.hub.update(cx, |hub, cx| {
            hub.state.hides_table_board ^= true;
            hub.save_state(cx);
            cx.notify();
        });
        cx.notify();
    }

    fn comment(&self, owner: &str, shown: &Shown, cx: &App) -> Div {
        let ink = ink(cx);
        let at_ms = shown.comment.at_ms;
        let words = shown.comment.words.replace('\n', " ");
        let [again, removed] = [(); 2].map(|()| (self.hub.clone(), owner.to_owned()));
        let said = shown.comment.clone();
        let line = h_flex()
            .id(("table-comment", at_ms))
            .flex_1()
            .min_w_0()
            .gap_1p5()
            .when_some(shown.why, |line, why| line.tooltip(tip(why)))
            .child(icon(IconName::MessageSquareText, 12.).text_color(ink.muted))
            .child(one_line(words))
            .child(quiet(11.5, shown.state, cx).flex_none());
        h_flex()
            .min_h(px(20.))
            .gap_1()
            .text_size(px(11.5))
            .font_normal()
            .occlude()
            .child(line)
            .children((shown.fails() && shown.can_send).then(|| {
                div()
                    .id(("try-table-comment", at_ms))
                    .pressable("Try again", ink)
                    .flex_none()
                    .cursor_pointer()
                    .hover(|style| style.underline())
                    .child("Try again")
                    .on_click(move |_, _, cx| {
                        let (hub, owner) = &again;
                        if let Some(tab) = session_at(hub, owner, cx) {
                            SessionTab::say_from_table(&tab, said.clone(), cx);
                        }
                    })
            }))
            .children(shown.can_change().then(|| {
                tool(("drop-table-comment", at_ms), IconName::Close, "Remove").on_click(
                    move |_, _, cx| {
                        let (hub, owner) = &removed;
                        if let Some(tab) = session_at(hub, owner, cx) {
                            tab.update(cx, |tab, cx| tab.remove_comment(at_ms, cx));
                        }
                    },
                )
            }))
    }

    fn item(
        &self,
        row: &Row,
        (spot, card): (Spot, &Card),
        (tab, shown): (Option<&Entity<SessionTab>>, &[Shown]),
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let ink = ink(cx);
        let key = hashed((&row.id, &spot));
        let is_muted = row.left_ms.is_some() || card.state == Some(Standing::Done);
        let words = |id: &'static str, text: &str| {
            let id = SharedString::from(format!("{id}-{key:x}"));
            TextView::markdown(id, text.to_owned())
                .image_source(|_| ImageSource::from(|_: &mut Window, _: &mut App| None))
                .on_link_click(|_, _, _, _| {})
        };
        let place = card.opens.as_ref().map(|opens| {
            let line = h_flex()
                .id(("table-opens", key))
                .max_w_full()
                .gap_1()
                .text_size(px(11.5))
                .font_normal()
                .text_color(ink.muted)
                .child(icon(glyph(opens), 12.).flex_shrink_0())
                .child(div().min_w_0().truncate().child(told(opens)));
            let line = match tab.cloned() {
                None => line,
                Some(tab) => {
                    let opens = opens.clone();
                    line.pressable(label(&opens), ink)
                        .cursor_pointer()
                        .hover(|style| style.text_color(ink.text).underline())
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            tab.update(cx, |tab, cx| tab.open_place(opens.clone(), cx));
                        })
                }
            };
            h_flex().child(line)
        });
        let id = row.id.clone();
        let writes = self.writes_to.as_ref();
        let writes = writes.filter(|(owner, on)| Some(owner) == id.as_ref() && *on == spot);
        let made = writes.and_then(|_| self.remarks.writing().cloned());
        let here = shown.iter().filter(|shown| {
            let on = &shown.comment.on;
            !on.is_gone && on.spot == spot
        });
        let here = here.map(|shown| self.comment(id.as_deref().unwrap_or_default(), shown, cx));
        let here = here.collect::<Vec<_>>();
        let can_comment =
            !row.is_told && tab.is_some_and(|tab| tab.read(cx).can_comment(cx)) && made.is_none();
        let commented = (id.clone(), card.clone(), spot);
        let press = h_flex()
            .id(("table-item", key))
            .group("table-item")
            .relative()
            .items_start()
            .gap_1p5()
            .px_2()
            .py_1p5()
            .rounded(corner(6.))
            .bg(ink.raised)
            .children(
                card.state
                    .map(|state| BoardView::mark(state, cx).mt(px(3.))),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .when(is_muted, |this| this.text_color(ink.muted))
                    .when(card.state == Some(Standing::Doing), |this| {
                        this.font_medium()
                    })
                    .child(words("table-text", &card.text))
                    .children(card.note.as_ref().map(|note| {
                        let note = words("table-note", note).text_color(ink.muted);
                        quiet(11.5, note, cx).font_normal()
                    }))
                    .children(place)
                    .children(here),
            )
            .children(can_comment.then(|| {
                div()
                    .absolute()
                    .top_1()
                    .right_1()
                    .rounded(corner(5.))
                    .bg(ink.raised)
                    .invisible()
                    .group_hover("table-item", |style| style.visible())
                    .child(
                        tool(
                            ("comment-on-table", key),
                            IconName::MessageSquareText,
                            "Comment",
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                cx.stop_propagation();
                                let (Some(owner), card, spot) = commented.clone() else {
                                    return;
                                };
                                this.comment_on(owner, &card, spot, window, cx);
                            },
                        )),
                    )
            }));
        let press = match id {
            None => press,
            Some(id) => press
                .pressable(format!("{}. Open {}", card.text, row.title), ink)
                .cursor_pointer()
                .hover(|style| style.bg(ink.overlay))
                .on_click(cx.listener(move |this, _, _, cx| this.open(id.clone(), cx))),
        };
        v_flex()
            .id(("table-spot", key))
            .gap_1()
            .child(press)
            .children(made)
    }

    fn worker(&self, at: usize, row: &Row, cx: &Context<Self>) -> Div {
        let ink = ink(cx);
        let kept = row.id.as_ref();
        let kept = kept.and_then(|id| self.hub.read(cx).on_table.get(id));
        let tab = row.id.as_ref().and_then(|id| session_at(&self.hub, id, cx));
        let shown = tab.as_ref().filter(|_| kept.is_some());
        let shown = shown.map(|tab| tab.read(cx).comments_on_table(cx));
        let shown = shown.unwrap_or_default();
        let spots = match kept.filter(|_| !row.is_told) {
            Some(kept) => {
                let sections = kept.board.sections();
                sections
                    .iter()
                    .flat_map(|section| section.spots())
                    .collect()
            }
            None => vec![Spot {
                kind: Kind::Column,
                name: String::new(),
                nth: at,
                card: None,
            }],
        };
        let beside = match row.left_ms {
            Some(left) => Some(format!("Left {} ago", ago(left))),
            None => row.is_told.then(|| "Told by Lattice".to_owned()),
        };
        let beside = beside.map(|words| quiet(11.5, words.replace("now ago", "just now"), cx));
        let head = h_flex()
            .gap_1p5()
            .text_size(px(11.5))
            .text_color(ink.muted)
            .child(agent_icon(row.agent, 13.).flex_shrink_0())
            .when(!row.is_told, |head| {
                head.child(one_line(row.title.clone()).font_semibold())
            })
            .when(row.is_told, |head| {
                head.child(one_line(row.agent.map_or("Agent", |agent| agent.name())))
            })
            .children(beside.map(|beside| beside.flex_shrink_0()));
        let items = spots.into_iter().zip(&row.cards);
        let items = items.map(|item| self.item(row, item, (tab.as_ref(), &shown), cx));
        let gone = shown.iter().filter(|shown| shown.comment.on.is_gone);
        let gone = gone.map(|shown| {
            let label = quiet(11.5, shown.comment.on.spot.label(), cx);
            let owner = row.id.as_deref().unwrap_or_default();
            v_flex().child(label).child(self.comment(owner, shown, cx))
        });
        v_flex()
            .gap_1p5()
            .child(head)
            .children(items)
            .children(gone)
    }

    pub(super) fn takes(rows: &[Row], width: f32) -> f32 {
        let cards = rows.iter().map(|row| row.cards.len()).sum::<usize>();
        let count = ((width + 16.) / 276.).max(1.).floor();
        56. + (rows.len() as f32 * 38. + cards as f32 * 52.) / count
    }

    pub(super) fn rows(&self, scene: &Scene, cx: &App) -> Vec<Row> {
        let hub = self.hub.read(cx);
        let rows = hub.work_at(self.desk.read(cx).sight(hub).of(Shared::Table), scene);
        match rows.iter().all(|row| row.is_told) {
            true => Vec::new(),
            false => rows,
        }
    }

    pub(super) fn board(&self, rows: &[Row], is_beside: bool, cx: &Context<Self>) -> Stateful<Div> {
        let ink = ink(cx);
        let workers = rows.iter().enumerate();
        let workers = workers.map(|(at, row)| self.worker(at, row, cx));
        let list = match is_beside {
            true => v_flex().gap_4().children(workers).into_any_element(),
            false => {
                columns("table-workers", 260., size(px(16.), px(16.)), workers).into_any_element()
            }
        };
        let head = h_flex()
            .h(px(40.))
            .flex_shrink_0()
            .gap_2()
            .child(headline(14., "Shared board").flex_1())
            .child(
                tool("close-table-board", IconName::Close, "Close the board")
                    .on_click(cx.listener(|this, _, _, cx| this.turn_board(cx))),
            );
        let panel = v_flex()
            .id("table-board")
            .text_size(px(TEXT))
            .child(head.when(is_beside, |head| head.pl_3().pr_2()));
        match is_beside {
            true => panel
                .w(px(WIDTH))
                .h_full()
                .flex_shrink_0()
                .border_l_1()
                .border_color(ink.outline)
                .child(
                    div()
                        .id("table-board-list")
                        .flex_1()
                        .min_h_0()
                        .scrolls()
                        .child(div().pl_3().pr_4().pb_4().child(list)),
                ),
            false => panel.child(list),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::Agent;
    use crate::direct::Event;
    use crate::live::Activity;
    use crate::scopes::Scope;
    use crate::ui::desk::Desk;
    use crate::ui::saying::tests::live;
    use crate::ui::session::link::tests::Wire;
    use crate::ui::session::tests::Told;
    use crate::ui::{HubEvent, Open};
    use serde_json::json;
    use std::cell::RefCell;
    use std::prelude::v1::test;
    use std::rc::Rc;

    fn puts(told: &mut Told, session: &str, text: &str) {
        let said = json!({"action": "change", "changes": [{"text": text, "state": "doing"}]});
        told.hub.clone().update(told.cx, |hub, cx| {
            hub.draw_on_table(&said, session, cx).unwrap();
        });
    }

    fn sits(hub: &mut Hub, ids: &[&str]) {
        hub.live.sessions = ids
            .iter()
            .map(|id| {
                let mut session = live(id, Activity::Working, 1);
                session.title = format!("Work of {id}");
                session
            })
            .collect();
    }

    fn table(told: &mut Told) -> Entity<TableTab> {
        let hub = told.hub.clone();
        let table = told.cx.update(|window, cx| {
            let desk = cx.new(|_| Desk::new(hub));
            cx.new(|cx| TableTab::new(desk, window, cx))
        });
        told.show(&table);
        table
    }

    #[gpui_kit::test]
    fn an_agent_reads_only_the_work_at_its_own_table(cx: &mut TestAppContext) {
        let mut told = Told::new("table-scope", cx);
        for id in ["ada", "ben", "far", "lost"] {
            puts(&mut told, id, &format!("{id} digs"));
        }
        let hub = told.hub.clone();
        let reads = |told: &mut Told, id: &str| {
            hub.update(told.cx, |hub, cx| {
                let read = json!({"action": "read"});
                let read = hub.draw_on_table(&read, id, cx).unwrap();
                ["ada", "ben", "far", "lost"].map(|one| read.contains(&format!("{one} digs")))
            })
        };
        hub.update(told.cx, |hub, _| {
            sits(hub, &["ada", "ben", "far"]);
            hub.settings.workspaces.keep_apart = true;
            hub.settings.workspaces.shared.clear();
            hub.scopes = [(1, &["ada", "ben"][..]), (2, &["far"])]
                .into_iter()
                .map(|(space, own)| Scope {
                    space,
                    own: own.iter().map(|id| (*id).to_owned()).collect(),
                    ..Scope::default()
                })
                .collect();
        });
        assert_eq!(reads(&mut told, "ada"), [true, true, false, false]);
        assert_eq!(reads(&mut told, "far"), [false, false, true, false]);
        assert_eq!(reads(&mut told, "lost"), [false, false, false, true]);
        hub.update(told.cx, |hub, _| {
            hub.settings.workspaces.shared.insert(Shared::Table);
        });
        assert_eq!(reads(&mut told, "ada"), [true, true, true, false]);
        drop(hub);
        told.end();
    }

    #[gpui_kit::test]
    fn work_goes_when_its_agent_has_left_for_good(cx: &mut TestAppContext) {
        let mut told = Told::new("table-leaves", cx);
        puts(&mut told, "gate", "Hang it");
        let hub = told.hub.clone();
        let shows = |told: &mut Told| {
            hub.read_with(told.cx, |hub, _| {
                let sight = hub.sight(0).of(Shared::Table);
                let rows = hub.work_at(sight, &hub.scene_at(sight, &[]));
                let mut rows = rows.into_iter();
                rows.find(|row| !row.is_told)
                    .map(|row| row.left_ms.is_some())
            })
        };
        hub.update(told.cx, |hub, _| sits(hub, &["gate"]));
        assert_eq!(shows(&mut told), Some(false));
        hub.update(told.cx, |hub, _| sits(hub, &[]));
        assert_eq!(shows(&mut told), Some(true));
        hub.update(told.cx, |hub, _| {
            hub.index.sessions[0].updated_ms = now_ms() - BAR_MS;
        });
        assert_eq!(shows(&mut told), None);
        hub.update(told.cx, |hub, _| {
            hub.index.sessions[0].updated_ms = now_ms();
            hub.state.archived.insert("gate".to_owned());
        });
        assert_eq!(shows(&mut told), None);
        drop(hub);
        told.end();
    }

    #[gpui_kit::test]
    fn the_page_shows_the_board_beside_or_below_and_folds_it_away(cx: &mut TestAppContext) {
        let mut told = Told::new("table-page", cx);
        let names = (0..10).map(|at| format!("agent{at}")).collect::<Vec<_>>();
        let page = table(&mut told);
        for count in [1, 10] {
            let names = names[..count].iter().map(String::as_str);
            let names = names.collect::<Vec<_>>();
            told.hub.clone().update(told.cx, |hub, cx| {
                sits(hub, &names);
                cx.notify();
            });
            for name in names {
                puts(&mut told, name, &format!("{name} digs"));
            }
            for (width, is_beside) in [(1400., true), (600., false)] {
                told.cx.simulate_resize(size(px(width), px(900.)));
                told.cx.run_until_parked();
                page.read_with(told.cx, |page, cx| {
                    assert_eq!(page.has_room_beside.get(), is_beside);
                    let hub = page.hub.read(cx);
                    let sight = page.desk.read(cx).sight(hub).of(Shared::Table);
                    let rows = page.rows(&hub.scene_at(sight, &[]), cx);
                    assert_eq!(rows.len(), count);
                });
            }
        }
        let is_hidden = |told: &mut Told| {
            page.update(told.cx, |page, cx| page.turn_board(cx));
            told.cx.run_until_parked();
            let hub = told.hub.clone();
            hub.read_with(told.cx, |hub, _| hub.state.hides_table_board)
        };
        assert!(is_hidden(&mut told));
        assert!(!is_hidden(&mut told));
        drop(page);
        told.end();
    }

    #[gpui_kit::test]
    fn a_comment_on_the_table_goes_to_the_agent_whose_work_it_is(cx: &mut TestAppContext) {
        let mut told = Told::new("table-comment", cx);
        let wire = Wire::new(&mut told, None);
        wire.say(&mut told, [Event::Ready]);
        let hub = told.hub.clone();
        hub.update(told.cx, |hub, _| {
            sits(hub, &["gate", "ben"]);
            hub.live.sessions[0].agent = Some(Agent::Codex);
            hub.without_tab.insert("gate".to_owned(), wire.tab.clone());
        });
        for (id, text) in [("ben", "Mow"), ("gate", "Hang it")] {
            puts(&mut told, id, text);
        }
        let before = hub.read_with(told.cx, |hub, _| hub.on_table["ben"].clone());
        let page = table(&mut told);
        let (card, spot) = hub.read_with(told.cx, |hub, _| {
            let kept = &hub.on_table["gate"];
            let card = table::cards(kept).next().unwrap().clone();
            (card, kept.board.sections()[0].spots()[0].clone())
        });
        told.cx.update(|window, cx| {
            page.update(cx, |page, cx| {
                page.comment_on("gate".to_owned(), &card, spot, window, cx);
            });
        });
        told.cx.simulate_keystrokes("o i l enter");
        told.until(|_| !wire.sent().is_empty());
        let sent = wire.sent().concat();
        assert!(
            sent.contains("On your work \"Hang it\" on the round table's board:"),
            "{sent}"
        );
        assert!(sent.ends_with("oil"), "{sent}");
        hub.read_with(told.cx, |hub, _| {
            assert_eq!(hub.on_table["gate"].comments[0].words, "oil");
            assert_eq!(hub.on_table["ben"], before);
        });
        let opened = Rc::<RefCell<Vec<String>>>::default();
        let heard = opened.clone();
        let hearing = told.cx.update(|_, cx| {
            cx.subscribe(&hub, move |_, event, _| {
                if let HubEvent::Open(Open::Session(id)) = event {
                    heard.borrow_mut().push(id.clone());
                }
            })
        });
        page.update(told.cx, |page, cx| page.open("gate".to_owned(), cx));
        told.cx.run_until_parked();
        assert_eq!(*opened.borrow(), ["gate"]);
        hub.update(told.cx, |hub, _| hub.without_tab.clear());
        drop((page, hub, wire, hearing));
        told.end();
    }
}
