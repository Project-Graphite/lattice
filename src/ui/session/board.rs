use super::SessionTab;
use super::entries::written;
use super::figures::{chart, progress};
use crate::board::{self, Board, Card, Kept, Part, Standing};
use crate::diagrams::{Drawn, Look, drawn};
use crate::direct::Command;
use crate::theme::{corner, ink};
use crate::ui::controls::{columns, scroll_bar};
use crate::ui::motion::glow;
use crate::ui::parts::{HubExt, Pressed, headline, quiet, spawn_then};
use crate::ui::{ago, heading, icon, now_ms, tool};
use gpui_kit::assets::IconName;
use gpui_kit::component::text::{TextView, TextViewStyle};
use gpui_kit::component::{Icon, Selectable, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

const WIDTH: f32 = 340.;
const LEAST: f32 = 220.;
const HEIGHT: f32 = 340.;
const LOWEST: f32 = 140.;
const TEXT: f32 = 12.5;

pub(super) fn is_squat(size: Size<Pixels>) -> bool {
    size.height < px(800.) && size.width >= px(2. * WIDTH)
}

#[derive(Clone)]
pub(super) struct Edge(EntityId);

impl Render for Edge {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

pub struct BoardView {
    pub(super) tab: WeakEntity<SessionTab>,
    pub(super) kept: Kept,
    pub(super) follows: Option<Task<()>>,
    before: Option<(Board, Instant)>,
    pictures: HashMap<String, (Look, Option<Arc<Drawn>>)>,
    drawing: Option<Task<()>>,
    scroll: ScrollHandle,
    _closing: Subscription,
}

fn let_go(pictures: impl IntoIterator<Item = (Look, Option<Arc<Drawn>>)>, cx: &mut App) {
    for drawn in pictures.into_iter().filter_map(|(_, drawn)| drawn) {
        for image in &drawn.images {
            cx.drop_image(image.clone(), None);
        }
    }
}

impl BoardView {
    fn new(tab: WeakEntity<SessionTab>, kept: Kept, cx: &mut Context<Self>) -> Self {
        let mut view = Self {
            _closing: cx.on_release(|this, cx| {
                let_go(this.pictures.drain().map(|(_, picture)| picture), cx);
            }),
            tab,
            kept,
            follows: None,
            before: None,
            pictures: HashMap::new(),
            drawing: None,
            scroll: ScrollHandle::new(),
        };
        view.follow(cx);
        view
    }

    fn take(&mut self, kept: Kept, cx: &mut Context<Self>) {
        self.change(kept, cx);
        self.follow(cx);
    }

    pub(super) fn change(&mut self, kept: Kept, cx: &mut Context<Self>) {
        let old = std::mem::replace(&mut self.kept, kept).board;
        self.before = Some((old, cx.background_executor().now()));
        let board = &self.kept.board;
        let gone = self
            .pictures
            .extract_if(|source, _| !board.diagrams().any(|known| known == source));
        let_go(gone.map(|(_, picture)| picture).collect::<Vec<_>>(), cx);
        cx.notify();
    }

    fn draw_next(&mut self, cx: &mut Context<Self>) {
        let look = Look {
            ink: ink(cx),
            text: TEXT,
        };
        let is_missing = |source: &&String| {
            let known = self.pictures.get(*source);
            known.is_none_or(|(seen, _)| *seen != look)
        };
        let next = self.kept.board.diagrams().find(is_missing).cloned();
        let Some(source) = next.filter(|_| self.drawing.is_none()) else {
            return;
        };
        let (wanted, renderer) = (source.clone(), cx.svg_renderer());
        let drawing = async move { drawn(wanted, look, renderer) };
        self.drawing = Some(spawn_then(cx, drawing, move |this, drawn, cx| {
            this.drawing = None;
            let old = this.pictures.insert(source, (look, drawn.map(Arc::new)));
            let_go(old, cx);
            cx.notify();
        }));
    }

    fn new_since(&self, is_known: impl Fn(&Board) -> bool) -> Option<Instant> {
        let (before, since) = self.before.as_ref()?;
        (!is_known(before)).then_some(*since)
    }

    fn glows(&self, is_known: impl Fn(&Board) -> bool, window: &Window, cx: &App) -> Option<Div> {
        Some(glow(self.new_since(is_known)?, window, cx)?.rounded(corner(6.)))
    }

    fn written(&self, id: String, text: &str) -> TextView {
        let tab = self.tab.clone();
        TextView::markdown(SharedString::from(id), text.to_owned())
            .image_source(|_| ImageSource::from(|_: &mut Window, _: &mut App| None))
            .style(
                TextViewStyle::default()
                    .code_block(StyleRefinement::default().text_size(px(TEXT - 0.5))),
            )
            .selectable(true)
            .on_link_click(move |link, _, _, cx| {
                tab.update(cx, |tab, cx| {
                    if !tab.open_from_board(link, cx) {
                        tab.follow_link(link, cx);
                    }
                })
                .ok();
            })
    }

    fn words(&self, id: &str, card: &Card, cx: &App) -> Div {
        let ink = ink(cx);
        let note = card.note.as_ref();
        v_flex()
            .flex_1()
            .min_w_0()
            .when(card.state == Some(Standing::Doing), |this| {
                this.font_medium()
            })
            .child(
                self.written(format!("{id}-text"), &card.text)
                    .when(card.state == Some(Standing::Done), |this| {
                        this.text_color(ink.muted)
                    }),
            )
            .children(note.map(|note| {
                let note = self.written(format!("{id}-note"), note);
                quiet(11.5, note.text_color(ink.muted), cx).font_normal()
            }))
    }

    fn mark(state: Standing, cx: &App) -> Icon {
        let ink = ink(cx);
        let (glyph, color) = match state {
            Standing::Done => (IconName::Check, ink.positive),
            Standing::Doing => (IconName::ChevronRight, ink.text),
            Standing::Waiting => (IconName::Minus, ink.muted),
            Standing::Stuck => (IconName::TriangleAlert, ink.warning),
        };
        icon(glyph, 12.).text_color(color)
    }

    fn columns(&self, at: usize, part: &Part, window: &Window, cx: &App) -> impl IntoElement {
        let ink = ink(cx);
        let mut cards = part.columns.iter().flat_map(|column| &column.cards);
        let has_states = cards.any(|card| card.state.is_some());
        let parts = part.columns.iter().enumerate().map(|(place, column)| {
            let cards = column.cards.iter().enumerate().map(|(row, card)| {
                let is_known = |before: &Board| before.has_card(&column.name, card);
                h_flex()
                    .relative()
                    .items_start()
                    .gap_1p5()
                    .px_2()
                    .py_1p5()
                    .rounded(corner(6.))
                    .bg(ink.raised)
                    .children(card.state.map(|state| Self::mark(state, cx).mt(px(3.))))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .children(card.when.clone().map(|when| quiet(11.5, when, cx)))
                            .child(self.words(&format!("{at}-{place}-{row}"), card, cx)),
                    )
                    .children(self.glows(is_known, window, cx))
            });
            v_flex()
                .gap_1p5()
                .child(
                    h_flex()
                        .gap_1p5()
                        .child(heading(column.name.clone(), cx))
                        .when(has_states, |this| {
                            this.child(quiet(11.5, column.cards.len().to_string(), cx))
                        }),
                )
                .children(cards)
        });
        columns("board-columns", 130., size(px(10.), px(14.)), parts)
    }

    fn timeline(&self, at: usize, part: &Part, window: &Window, cx: &App) -> Div {
        let ink = ink(cx);
        let last = part.timeline.len().saturating_sub(1);
        v_flex().children(part.timeline.iter().enumerate().map(|(row, card)| {
            let mark = match card.state {
                Some(state) => Self::mark(state, cx).into_any_element(),
                None => div()
                    .size(px(7.))
                    .rounded_full()
                    .bg(ink.muted)
                    .into_any_element(),
            };
            h_flex()
                .items_stretch()
                .gap_2()
                .child(
                    v_flex()
                        .w(px(12.))
                        .flex_shrink_0()
                        .items_center()
                        .child(
                            div()
                                .h(px(19.))
                                .flex()
                                .items_center()
                                .flex_shrink_0()
                                .child(mark),
                        )
                        .when(row < last, |this| {
                            this.child(div().w(px(1.)).flex_1().bg(ink.outline_strong))
                        }),
                )
                .child(
                    v_flex()
                        .relative()
                        .flex_1()
                        .min_w_0()
                        .when(row < last, |this| this.pb_3())
                        .children(card.when.clone().map(|when| quiet(11.5, when, cx)))
                        .child(self.words(&format!("{at}-{row}"), card, cx))
                        .children(self.glows(|before| before.has_moment(card), window, cx)),
                )
        }))
    }

    fn diagram(&self, at: usize, source: &str, cx: &App) -> Option<AnyElement> {
        let (_, drawn) = self.pictures.get(source)?;
        let Some(drawn) = drawn.clone() else {
            let code = written(("code", at), source, px(TEXT - 0.5));
            return Some(code.into_any_element());
        };
        let (tab, large, size) = (self.tab.clone(), drawn.large.clone(), drawn.size);
        let paint = move |place: Bounds<Pixels>, (): (), window: &mut Window, _: &mut App| {
            let image = drawn.shown_at(f32::from(place.size.width) * window.scale_factor());
            window
                .paint_image(place, place, Corners::default(), image, 0, false)
                .ok();
        };
        let picture = div()
            .id(("diagram", at))
            .pressable("Open picture", ink(cx))
            .w(size.width)
            .max_w_full()
            .aspect_ratio(size.width / size.height)
            .cursor_pointer()
            .child(canvas(|_, _, _| (), paint).size_full())
            .on_click(move |_, window, cx| {
                tab.update(cx, |tab, cx| {
                    let picture = Arc::new(large.bytes().to_vec());
                    tab.open_large(vec![picture], 0, large.clone(), window, cx);
                })
                .ok();
            });
        let framed = div()
            .p_2()
            .flex()
            .justify_center()
            .border_1()
            .border_color(ink(cx).outline)
            .rounded(corner(6.))
            .bg(ink(cx).background)
            .child(picture);
        Some(framed.into_any_element())
    }

    fn part(&self, at: usize, part: &Part, window: &Window, cx: &App) -> Div {
        let has_words = part.text.is_some()
            || part.diagram.is_some()
            || part.chart.is_some()
            || !part.progress.is_empty();
        v_flex()
            .relative()
            .gap_3()
            .children(
                part.text
                    .as_ref()
                    .map(|text| self.written(format!("{at}-said"), text)),
            )
            .children(
                part.diagram
                    .as_ref()
                    .and_then(|source| self.diagram(at, source, cx)),
            )
            .when(!part.progress.is_empty(), |this| {
                this.child(progress(&part.progress, cx))
            })
            .children(part.chart.as_ref().map(|drawn| chart(drawn, cx)))
            .children(
                has_words
                    .then(|| self.glows(|before| before.has_words(part), window, cx))
                    .flatten(),
            )
            .when(!part.columns.is_empty(), |this| {
                this.child(self.columns(at, part, window, cx))
            })
            .when(!part.timeline.is_empty(), |this| {
                this.child(self.timeline(at, part, window, cx))
            })
    }
}

impl Render for BoardView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.draw_next(cx);
        let Kept {
            board, changed_ms, ..
        } = &self.kept;
        let tab = self.tab.clone();
        let parts = board.parts.iter().enumerate();
        let parts = parts.map(|(at, part)| self.part(at, part, window, cx));
        v_flex()
            .size_full()
            .text_size(px(TEXT))
            .child(
                h_flex()
                    .h(px(40.))
                    .flex_shrink_0()
                    .pl_3()
                    .pr_2()
                    .gap_2()
                    .child(
                        headline(14., board.title.clone())
                            .flex_1()
                            .min_w_0()
                            .truncate(),
                    )
                    .child(quiet(11.5, ago(*changed_ms), cx).flex_shrink_0())
                    .child(
                        tool("close-board", IconName::Close, "Close the board").on_click(
                            move |_, _, cx| {
                                tab.update(cx, |tab, cx| tab.turn_board(cx)).ok();
                            },
                        ),
                    ),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("board")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .child(v_flex().pl_3().pr_4().pb_4().gap_4().children(parts)),
                    )
                    .child(scroll_bar(&self.scroll, cx)),
            )
    }
}

impl SessionTab {
    fn show_board(&mut self, kept: Option<Kept>, cx: &mut Context<Self>) {
        let tab = cx.weak_entity();
        match (&self.board, kept) {
            (Some(board), Some(kept)) => board.update(cx, |board, cx| board.take(kept, cx)),
            (_, kept) => {
                self.board = kept.map(|kept| cx.new(|cx| BoardView::new(tab, kept, cx)));
            }
        }
        cx.notify();
    }

    pub(super) fn fetch_board(&mut self, cx: &mut Context<Self>) {
        self.board = None;
        let data = &self.hub.read(cx).paths.data;
        let kept = self.id.as_ref().and_then(|id| Kept::of(data, id));
        self.show_board(kept, cx);
    }

    pub(super) fn draw_board(&mut self, key: String, said: &Value, cx: &mut Context<Self>) {
        let data = self.hub.read(cx).paths.data.clone();
        let session = said["session"].as_str().unwrap_or_default();
        let answer = board::answer(said, &data, session, now_ms());
        let kept = Kept::of(&data, session);
        let is_new = (said["action"] == "show" || said["action"] == "change") && answer.is_ok();
        let diagrams = kept.iter().filter(|_| is_new);
        let diagrams = diagrams.flat_map(|kept| kept.board.diagrams().cloned());
        let diagrams = diagrams.collect::<Vec<_>>();
        if self.id.as_deref() == Some(session) && (is_new || kept.is_none()) {
            self.show_board(kept, cx);
        }
        let look = Look {
            ink: ink(cx),
            text: TEXT,
        };
        let renderer = cx.svg_renderer();
        let trying = async move {
            let mut sources = diagrams.into_iter();
            sources.any(|source| drawn(source, look, renderer.clone()).is_none())
        };
        spawn_then(cx, trying, move |this, has_failed, _| {
            let mut seen = answer.unwrap_or_else(|problem| problem);
            if has_failed {
                seen += ". A diagram on it could not be drawn, so its source shows instead. Lattice draws Mermaid flowcharts and sequence diagrams";
            }
            this.tell_agent(Command::Seen {
                key,
                seen,
                picture: None,
            });
        })
        .detach();
    }

    pub(super) fn turn_board(&mut self, cx: &mut Context<Self>) {
        let (Some(board), Some(session)) = (&self.board, &self.id) else {
            return;
        };
        let data = self.hub.read(cx).paths.data.clone();
        let kept = board.update(cx, |board, cx| {
            board.kept.is_closed = !board.kept.is_closed;
            board.kept.has_news = false;
            cx.notify();
            board.kept.keep(&data, session)
        });
        if let Err(problem) = kept {
            self.hub.fail(format!("Couldn't save board: {problem}"), cx);
        }
        cx.notify();
    }

    pub(super) fn board_button(&self, cx: &mut Context<Self>) -> Option<Div> {
        let kept = &self.board.as_ref()?.read(cx).kept;
        let (is_closed, has_news) = (kept.is_closed, kept.has_news);
        let tip = match (is_closed, has_news) {
            (false, _) => "Close the board",
            (true, false) => "Show the board",
            (true, true) => "Show updated board",
        };
        Some(
            div()
                .relative()
                .child(
                    tool("board", IconName::SquareKanban, tip)
                        .selected(!is_closed)
                        .on_click(cx.listener(|this, _, _, cx| this.turn_board(cx))),
                )
                .when(has_news, |this| {
                    this.child(
                        div()
                            .absolute()
                            .top(px(1.))
                            .right(px(1.))
                            .size(px(6.))
                            .rounded_full()
                            .bg(ink(cx).mark),
                    )
                }),
        )
    }

    pub(super) fn lies_over(&self, window: &Window, cx: &App) -> bool {
        self.hub.read(cx).is_tall(window) && !self.is_squat.get()
    }

    pub(super) fn pull_edge(
        &mut self,
        event: &DragMoveEvent<Edge>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.drag(cx).0 != cx.entity_id() {
            return;
        }
        let row = event.bounds;
        if self.lies_over(window, cx) {
            let height = f32::from(event.event.position.y - row.top());
            let height = height.min(f32::from(row.size.height) / 2.).max(LOWEST);
            self.hub
                .update(cx, |hub, _| hub.state.board_height = Some(height));
        } else {
            let width = f32::from(row.right() - event.event.position.x);
            let width = width.min(f32::from(row.size.width) / 2.).max(LEAST);
            self.hub
                .update(cx, |hub, _| hub.state.board_width = Some(width));
        }
        self.pulls_edge = true;
        cx.notify();
    }

    pub(super) fn side(&mut self, is_over: bool, cx: &mut Context<Self>) -> Option<Div> {
        if self.pulls_edge && !cx.has_active_drag() {
            self.pulls_edge = false;
            let hub = self.hub.clone();
            cx.defer(move |cx| hub.update(cx, |hub, cx| hub.save_state(cx)));
        }
        let ink = ink(cx);
        let board = self.board.clone();
        let board = board.filter(|board| !board.read(cx).kept.is_closed);
        let details = self.details.clone();
        if board.is_none() && details.is_none() {
            return None;
        }
        let edge = || {
            div()
                .id("board-edge")
                .group("board-edge")
                .absolute()
                .occlude()
                .flex()
                .justify_center()
                .map(|this| match is_over {
                    true => this.left_0().right_0().bottom(px(-4.)).h(px(7.)),
                    false => this.top_0().bottom_0().left(px(-4.)).w(px(7.)),
                })
                .map(|this| match is_over {
                    true => this.flex_col().cursor_row_resize(),
                    false => this.cursor_col_resize(),
                })
                .child(
                    div()
                        .map(|this| match is_over {
                            true => this.h(px(2.)).w_full(),
                            false => this.w(px(2.)).h_full(),
                        })
                        .group_hover("board-edge", |style| style.bg(ink.muted)),
                )
                .on_drag(Edge(cx.entity_id()), |edge, _, _, cx| {
                    cx.new(|_| edge.clone())
                })
                .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                    if event.click_count() == 2 {
                        this.hub.update(cx, |hub, cx| {
                            if is_over {
                                hub.state.board_height = None;
                            } else {
                                hub.state.board_width = None;
                            }
                            hub.save_state(cx);
                        });
                        cx.notify();
                    }
                }))
        };
        let state = &self.hub.read(cx).state;
        let width = state.board_width.unwrap_or(WIDTH);
        let height = state.board_height.unwrap_or(HEIGHT);
        let is_shared = board.is_some() && details.is_some();
        Some(
            div()
                .relative()
                .flex()
                .flex_shrink_0()
                .border_color(ink.outline)
                .bg(ink.surface)
                .map(|this| match is_over {
                    true => this
                        .w_full()
                        .h(px(height))
                        .max_h(relative(0.5))
                        .border_b_1(),
                    false => this.flex_col().h_full().max_w(relative(0.5)).border_l_1(),
                })
                .map(|this| match &board {
                    _ if is_over => this.child(deferred(edge())),
                    Some(_) => this.w(px(width)).child(deferred(edge())),
                    None => this.w(px(300.)),
                })
                .children(board.map(|board| div().flex_1().min_w_0().min_h_0().child(board)))
                .children(details.map(|details| {
                    div()
                        .min_h_0()
                        .map(|this| match is_over && is_shared {
                            true => this.w(px(300.)).flex_shrink_0(),
                            false => this.flex_1().min_w_0(),
                        })
                        .when(is_shared, |this| {
                            match is_over {
                                true => this.border_l_1(),
                                false => this.border_t_1(),
                            }
                            .border_color(ink.outline)
                        })
                        .child(details)
                })),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::direct::Event;
    use crate::mailbox::locked;
    use crate::ui::session::link::tests::Wire;
    use crate::ui::session::tests::Told;
    use gpui_kit::TestAppContext;
    use serde_json::json;
    use std::prelude::v1::test;

    fn asks(wire: &Wire, told: &mut Told, said: Value) -> String {
        locked(&wire.commands).clear();
        let mut said = said;
        said["session"] = json!("gate");
        let draws = Event::Draws {
            key: "b".to_owned(),
            said,
        };
        wire.say(told, [draws]);
        let commands = locked(&wire.commands);
        let seen = commands.iter().find_map(|command| match command {
            Command::Seen { seen, .. } => Some(seen.clone()),
            _ => None,
        });
        seen.expect("it was not answered")
    }

    fn shown(plums: &str) -> Value {
        json!({"action": "show", "title": "Harvest", "parts": [
            {"text": "Two trees are left, see [the plan](plan.md)"},
            {"columns": [
                {"name": "To pick", "cards": [{"text": "Plums", "state": plums}]},
                {"name": "Picked", "cards": [{"text": "Pears", "note": "In the shed"}]},
            ]},
            {"timeline": [{"when": "Monday", "text": "Sort"}, {"text": "Sell", "state": "done"}]},
        ]})
    }

    fn stands(tab: &Entity<SessionTab>, told: &mut Told) -> Option<(bool, bool)> {
        tab.read_with(told.cx, |tab, cx| {
            let kept = &tab.board.as_ref()?.read(cx).kept;
            Some((!kept.is_closed, kept.has_news))
        })
    }

    #[gpui_kit::test]
    fn a_board_opens_quietly_and_stays_closed_once_you_close_it(cx: &mut TestAppContext) {
        let mut told = Told::new("board-opens", cx);
        let wire = Wire::new(&mut told, None);
        wire.say(&mut told, [Event::Ready]);
        assert_eq!(wire.press(&mut told, "o i l"), "oil");
        assert_eq!(stands(&wire.tab, &mut told), None);
        assert_eq!(
            asks(&wire, &mut told, shown("waiting")),
            "The board is up to date"
        );
        assert_eq!(stands(&wire.tab, &mut told), Some((true, false)));
        told.cx.simulate_keystrokes("space i t");
        assert_eq!(wire.written(&mut told), "oil it");

        let turn = |told: &mut Told| {
            wire.tab.update(told.cx, SessionTab::turn_board);
            told.cx.run_until_parked();
        };
        turn(&mut told);
        asks(&wire, &mut told, shown("waiting"));
        assert_eq!(stands(&wire.tab, &mut told), Some((false, false)));
        assert!(asks(&wire, &mut told, shown("done")).contains("has closed it"));
        assert_eq!(stands(&wire.tab, &mut told), Some((false, true)));
        turn(&mut told);
        assert_eq!(stands(&wire.tab, &mut told), Some((true, false)));

        let hub = told.hub.clone();
        let again = told
            .cx
            .update(|window, cx| cx.new(|cx| SessionTab::past(hub, "gate".to_owned(), window, cx)));
        assert_eq!(stands(&again, &mut told), Some((true, false)));
        drop(again);
        asks(&wire, &mut told, json!({"action": "remove"}));
        assert_eq!(stands(&wire.tab, &mut told), None);
        drop(wire);
        told.end();
    }

    #[gpui_kit::test]
    fn a_board_goes_with_the_session_that_drew_it(cx: &mut TestAppContext) {
        let mut told = Told::new("board-session", cx);
        let wire = Wire::new(&mut told, None);
        wire.say(&mut told, [Event::Ready]);
        asks(&wire, &mut told, shown("doing"));
        let id = |tab: &SessionTab, _: &App| tab.id.clone();
        wire.say(
            &mut told,
            [Event::Session("fence".to_owned()), Event::Began],
        );
        assert_eq!(wire.tab.read_with(told.cx, id).as_deref(), Some("fence"));
        assert_eq!(stands(&wire.tab, &mut told), None);
        asks(&wire, &mut told, shown("done"));
        assert_eq!(stands(&wire.tab, &mut told), None);
        wire.say(&mut told, [Event::Session("gate".to_owned()), Event::Began]);
        assert_eq!(stands(&wire.tab, &mut told), Some((true, false)));
        drop(wire);
        told.end();
    }

    #[gpui_kit::test]
    fn only_what_changed_on_a_board_is_new(cx: &mut TestAppContext) {
        let mut told = Told::new("board-new", cx);
        let wire = Wire::new(&mut told, None);
        wire.say(&mut told, [Event::Ready]);
        let new = |told: &mut Told| {
            wire.tab.read_with(told.cx, |tab, cx| {
                let board = tab.board.as_ref().unwrap().read(cx);
                let is_new =
                    |is_known: &dyn Fn(&Board) -> bool| board.new_since(is_known).is_some();
                let [words, columns, timeline] = &board.kept.board.parts[..] else {
                    panic!("it has other parts");
                };
                let cards = columns.columns.iter().flat_map(|column| {
                    let cards = column.cards.iter();
                    cards.map(|card| is_new(&|before| before.has_card(&column.name, card)))
                });
                let moment = &timeline.timeline[0];
                let rest = [
                    is_new(&|before| before.has_words(words)),
                    is_new(&|before| before.has_moment(moment)),
                ];
                cards.chain(rest).collect::<Vec<_>>()
            })
        };
        asks(&wire, &mut told, shown("waiting"));
        assert_eq!(new(&mut told), [false; 4]);
        asks(&wire, &mut told, shown("done"));
        assert_eq!(new(&mut told), [true, false, false, false]);
        asks(&wire, &mut told, shown("done"));
        assert_eq!(new(&mut told), [false; 4]);
        drop(wire);
        told.end();
    }

    #[gpui_kit::test]
    fn a_diagram_on_a_board_is_drawn_and_one_that_cannot_be_is_told(cx: &mut TestAppContext) {
        let mut told = Told::new("board-diagram", cx);
        let wire = Wire::new(&mut told, None);
        wire.say(&mut told, [Event::Ready]);
        let broken = "flowchart TB\n    Pick[ --> Sort{\n".repeat(20);
        let sorts = "flowchart TB\n    Pick --> Sort";
        let with = |diagram: &str| json!({"action": "show", "title": "Sorting", "parts": [{"diagram": diagram}]});
        for (source, is_drawn) in [(sorts, true), (broken.as_str(), false)] {
            let mut said = with(source);
            said["session"] = json!("gate");
            locked(&wire.commands).clear();
            let draws = Event::Draws {
                key: "b".to_owned(),
                said,
            };
            wire.say(&mut told, [draws]);
            told.until(|cx| {
                wire.tab.read_with(cx, |tab, cx| {
                    let pictures = &tab.board.as_ref().unwrap().read(cx).pictures;
                    let known = pictures.get(source);
                    known.is_some_and(|(_, drawn)| drawn.is_some() == is_drawn)
                })
            });
            told.until(|_| {
                let commands = locked(&wire.commands);
                commands.iter().any(|command| {
                    matches!(command, Command::Seen { seen, .. } if seen.contains("could not be drawn") != is_drawn)
                })
            });
        }
        let known =
            |tab: &SessionTab, cx: &App| tab.board.as_ref().unwrap().read(cx).pictures.len();
        assert_eq!(wire.tab.read_with(told.cx, known), 1);
        drop(wire);
        told.end();
    }

    #[gpui_kit::test]
    fn the_edge_of_a_board_is_dragged_and_leaves_half_to_the_conversation(cx: &mut TestAppContext) {
        let mut told = Told::new("board-edge", cx);
        let wire = Wire::new(&mut told, None);
        wire.say(&mut told, [Event::Ready]);
        asks(&wire, &mut told, shown("doing"));
        let whole = told
            .cx
            .update(|window, _| f32::from(window.viewport_size().width));
        let drag = |from: f32, to: f32, told: &mut Told| {
            let (left, none) = (MouseButton::Left, Modifiers::none());
            let at = |right: f32| point(px(whole - right), px(300.));
            told.cx.simulate_mouse_move(at(from), None, none);
            told.cx.simulate_mouse_down(at(from), left, none);
            for right in [from + (to - from) / 2., to, to] {
                told.cx.simulate_mouse_move(at(right), left, none);
            }
            told.cx.simulate_mouse_up(at(to), left, none);
            told.cx.run_until_parked();
            told.hub.read_with(told.cx, |hub, _| {
                let kept = crate::settings::load::<crate::settings::State>(&hub.paths.state);
                let kept = kept.unwrap().board_width;
                assert_eq!(hub.state.board_width, kept);
                kept.unwrap()
            })
        };
        assert_eq!(drag(WIDTH, 300., &mut told), 300.);
        assert_eq!(drag(300., 60., &mut told), LEAST);
        assert_eq!(drag(LEAST, whole - 20., &mut told), whole / 2.);
        drop(wire);
        told.end();
    }

    #[gpui_kit::test]
    fn in_a_tall_window_a_board_lies_over_the_conversation(cx: &mut TestAppContext) {
        let mut told = Told::new("board-over", cx);
        let wire = Wire::new(&mut told, None);
        wire.say(&mut told, [Event::Ready]);
        asks(&wire, &mut told, shown("doing"));
        told.cx.simulate_resize(size(px(800.), px(1_600.)));
        told.cx.run_until_parked();
        let kept = |told: &mut Told| {
            told.hub.read_with(told.cx, |hub, _| {
                (hub.state.board_height, hub.state.board_width)
            })
        };
        let drag = |from: f32, to: f32, told: &mut Told| {
            let (left, none) = (MouseButton::Left, Modifiers::none());
            let at = |y: f32| point(px(400.), px(y));
            told.cx.simulate_mouse_move(at(from), None, none);
            told.cx.simulate_mouse_down(at(from), left, none);
            for y in [from + (to - from) / 2., to, to] {
                told.cx.simulate_mouse_move(at(y), left, none);
            }
            told.cx.simulate_mouse_up(at(to), left, none);
            told.cx.run_until_parked();
        };
        let edge = (300..900).step_by(3).find(|&y| {
            drag(y as f32, y as f32 + 60., &mut told);
            kept(&mut told).0.is_some()
        });
        let edge = edge.expect("the board has an edge to drag") as f32;
        let (height, width) = kept(&mut told);
        assert!((height.unwrap() - HEIGHT - 60.).abs() < 6., "{height:?}");
        assert_eq!(width, None);
        drag(edge + 60., 1_590., &mut told);
        let most = kept(&mut told).0.unwrap();
        assert!(most < 800., "{most}");
        drop(wire);
        told.end();
    }
}
