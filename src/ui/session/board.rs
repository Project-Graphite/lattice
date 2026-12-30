use super::SessionTab;
use super::entries::written;
use super::figures::chart;
use crate::board::{self, Board, Card, Fold, Holds, Kept, Section, Spot, Standing, mark};
use crate::diagrams::{Drawn, Look, drawn};
use crate::direct::Command;
use crate::files::hashed;
use crate::theme::{corner, ink};
use crate::ui::controls::columns;
use crate::ui::motion::{arriving, glow};
use crate::ui::parts::{HubExt, Pressed, chevron, headline, plural, quiet, spawn_then};
use crate::ui::scroll::Scrolls;
use crate::ui::viewer::WriteNote;
use crate::ui::{ago, heading, icon, now_ms, tool};
use gpui_kit::assets::IconName;
use gpui_kit::base::{ElementExt, TextSelection};
use gpui_kit::component::text::{TextView, TextViewState, TextViewStyle};
use gpui_kit::component::{Icon, Selectable, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde_json::Value;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

pub(in crate::ui) use commenting::Shown;
pub(super) use comparing::{Pair, nudged};
pub(in crate::ui) use copying::card as in_words;
pub(in crate::ui) use placing::{glyph, label, told};

mod asking;
mod commenting;
mod comparing;
mod copying;
mod looking;
mod picturing;
mod placing;
mod reaching;

const WIDTH: f32 = 340.;
const LEAST: f32 = 220.;
const HEIGHT: f32 = 340.;
const LOWEST: f32 = 140.;
const TEXT: f32 = 12.5;
const NOTE_LINES: usize = 2;
const NOTE_FITS: Pixels = px(48.);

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
    is_earlier: bool,
    has_newer: bool,
    pub(super) follows: Option<Task<()>>,
    before: Option<(Board, Instant)>,
    unfolded: Option<(Vec<Fold>, Instant)>,
    notes: HashMap<Spot, (Entity<TextViewState>, Subscription)>,
    heights: Rc<RefCell<HashMap<Spot, Pixels>>>,
    places: Rc<RefCell<HashMap<Spot, Bounds<Pixels>>>>,
    commented: commenting::Commented,
    answers: asking::Answers,
    chosen: Option<Spot>,
    focus: FocusHandle,
    pictures: HashMap<String, (Look, Option<Arc<Drawn>>)>,
    drawing: Option<Task<()>>,
    hung: HashMap<String, picturing::Hung>,
    hanging: Option<Task<()>>,
    lines: HashMap<String, f32>,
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
                for hung in this.hung.values_mut() {
                    hung.let_go(cx);
                }
            }),
            tab,
            kept,
            is_earlier: false,
            has_newer: false,
            follows: None,
            before: None,
            unfolded: None,
            notes: HashMap::new(),
            heights: Rc::default(),
            places: Rc::default(),
            commented: commenting::Commented::default(),
            answers: asking::Answers::default(),
            chosen: None,
            focus: cx.focus_handle(),
            pictures: HashMap::new(),
            drawing: None,
            hung: HashMap::new(),
            hanging: None,
            lines: HashMap::new(),
            scroll: ScrollHandle::new(),
        };
        view.read_notes(cx);
        view.follow(cx);
        view
    }

    fn take(&mut self, kept: Kept, cx: &mut Context<Self>) {
        self.change(kept, cx);
        self.look_again();
        self.follow(cx);
    }

    pub(super) fn change(&mut self, kept: Kept, cx: &mut Context<Self>) {
        let old = std::mem::replace(&mut self.kept, kept).board;
        let chosen = self.chosen.take();
        let moves = board::Moves::between(&old, &self.kept.board);
        self.chosen = chosen.and_then(|chosen| moves.moved(&chosen));
        self.before = Some((old, cx.background_executor().now()));
        self.read_notes(cx);
        let board = &self.kept.board;
        let gone = self
            .pictures
            .extract_if(|source, _| !board.diagrams().any(|known| known == source));
        let_go(gone.map(|(_, picture)| picture).collect::<Vec<_>>(), cx);
        let gone = self
            .hung
            .extract_if(|file, _| !board.files().any(|known| known == file));
        for (_, mut hung) in gone.collect::<Vec<_>>() {
            hung.let_go(cx);
        }
        self.lines
            .retain(|file, _| board.files().any(|known| known == file));
        cx.notify();
    }

    fn read_notes(&mut self, cx: &mut Context<Self>) {
        let mut known = std::mem::take(&mut self.notes);
        for section in self.kept.board.sections() {
            for (spot, card) in section.spots().into_iter().zip(section.cards()) {
                let Some(note) = &card.note else {
                    continue;
                };
                let read = known.remove(&spot).unwrap_or_else(|| {
                    let state = cx.new(|cx| TextViewState::markdown(note, cx));
                    let changed = cx.observe(&state, |_, _, cx| cx.notify());
                    (state, changed)
                });
                read.0.update(cx, |state, cx| state.set_text(note, cx));
                self.notes.insert(spot, read);
            }
        }
    }

    fn keep(&self, cx: &mut Context<Self>) {
        cx.notify();
        let Some(tab) = self.tab.upgrade().filter(|_| !self.is_earlier) else {
            return;
        };
        let tab = tab.read(cx);
        let Some(session) = &tab.id else {
            return;
        };
        let kept = self.kept.keep(&tab.hub.read(cx).paths.data, session);
        if let Err(problem) = kept {
            let hub = tab.hub.clone();
            hub.fail(format!("Couldn't save board: {problem}"), cx);
        }
    }

    fn turn(&mut self, spot: &Spot, cx: &mut Context<Self>) {
        if let Some(fold) = self.kept.turn(spot) {
            self.unfolded = Some((vec![fold], cx.background_executor().now()));
        }
        self.keep(cx);
    }

    fn can_fold(&self) -> bool {
        self.kept.board.sections().iter().any(Section::can_fold)
    }

    fn turn_all(&mut self, cx: &mut Context<Self>) {
        if self.kept.is_folded() {
            self.unfolded = Some((self.kept.unfold_all(), cx.background_executor().now()));
        } else {
            self.kept.fold_all();
            self.chosen = self.chosen.take().map(|chosen| chosen.section());
        }
        self.keep(cx);
    }

    fn turn_note(&mut self, spot: &Spot, cx: &mut Context<Self>) {
        match self.kept.opened.iter().position(|opened| opened == spot) {
            Some(at) => {
                self.kept.opened.remove(at);
            }
            None if self.is_shortened(spot, cx) => self.kept.opened.push(spot.clone()),
            None => return,
        }
        self.keep(cx);
    }

    fn is_shortened(&self, spot: &Spot, cx: &App) -> bool {
        let note = self.notes.get(spot);
        !self.kept.opened.contains(spot) && note.is_some_and(|(note, _)| note.read(cx).is_clamped())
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

    fn opened_since(&self, spot: &Spot) -> Option<(&Fold, Instant)> {
        let (folds, since) = self.unfolded.as_ref()?;
        let fold = folds.iter().find(|fold| fold.spot == *spot)?;
        Some((fold, *since))
    }

    fn glows(
        &self,
        spot: &Spot,
        marks: &[u64],
        is_known: impl Fn(&Board) -> bool,
        window: &Window,
        cx: &App,
    ) -> Option<Div> {
        let opened = self.opened_since(&spot.section());
        let unseen = opened.filter(|(fold, _)| marks.iter().any(|mark| !fold.seen.contains(mark)));
        let unseen = unseen.map(|(_, since)| since);
        let since = self.new_since(is_known).max(unseen)?;
        Some(glow(since, window, cx)?.rounded(corner(6.)))
    }

    fn dressed(&self, view: TextView) -> TextView {
        let tab = self.tab.clone();
        view.image_source(|_| ImageSource::from(|_: &mut Window, _: &mut App| None))
            .style(
                TextViewStyle::default()
                    .code_block(StyleRefinement::default().text_size(px(TEXT - 0.5))),
            )
            .selectable(true)
            .on_link_click(move |link, event, window, cx| {
                tab.update(cx, |tab, cx| {
                    if event.is_right_click() {
                        tab.offer_link(link, event.position(), window, cx);
                    } else if !tab.open_from_board(link, cx) {
                        tab.follow_link(link, cx);
                    }
                })
                .ok();
            })
    }

    fn written(&self, id: String, text: &str) -> TextView {
        self.dressed(TextView::markdown(SharedString::from(id), text.to_owned()))
    }

    fn note(&self, spot: &Spot, cx: &Context<Self>) -> Option<Div> {
        let (state, _) = self.notes.get(spot)?;
        let ink = ink(cx);
        let key = hashed(spot);
        let is_open = self.kept.opened.contains(spot);
        let is_shortened = self.is_shortened(spot, cx);
        let is_long = |height: &Pixels| *height > NOTE_FITS;
        let height = self.heights.borrow().get(spot).copied();
        let turns = match is_open {
            true => height.filter(is_long).map(|_| "Show less"),
            false => is_shortened.then_some("Show all"),
        };
        let (heights, view, measured) = (self.heights.clone(), cx.weak_entity(), spot.clone());
        let (pressed, turned) = (spot.clone(), spot.clone());
        let text = self
            .dressed(TextView::new(state))
            .when(!is_open, |this| this.max_lines(NOTE_LINES))
            .text_color(ink.muted);
        let text = div()
            .id(("note-text", key))
            .relative()
            .child(text)
            .on_prepaint(move |place, window, cx| {
                let height = place.size.height;
                let before = heights.borrow_mut().insert(measured, height);
                if before.as_ref().is_some_and(is_long) != is_long(&height) {
                    window.defer(cx, move |_, cx| {
                        view.update(cx, |_, cx| cx.notify()).ok();
                    });
                }
            })
            .when(is_shortened, |this| {
                this.on_click(cx.listener(move |this, _, window, cx| {
                    if !TextSelection::has_selection(window, cx) {
                        this.turn_note(&pressed, cx);
                    }
                }))
            });
        let turn = turns.map(|label| {
            div()
                .id(("turn-note", key))
                .pressable(label, ink)
                .text_color(ink.muted)
                .hover(|style| style.text_color(ink.text).underline())
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| this.turn_note(&turned, cx)))
        });
        let note = v_flex().items_start().child(text.w_full()).children(turn);
        Some(quiet(11.5, note, cx).font_normal())
    }

    fn words(&self, spot: &Spot, card: &Card, cx: &Context<Self>) -> Div {
        let ink = ink(cx);
        let title = self
            .written(format!("{:x}-text", hashed(spot)), &card.text)
            .when(card.state == Some(Standing::Done), |this| {
                this.text_color(ink.muted)
            });
        v_flex()
            .flex_1()
            .min_w_0()
            .when(card.state == Some(Standing::Doing), |this| {
                this.font_medium()
            })
            .child(match &card.opens {
                None => title.into_any_element(),
                Some(opens) => div()
                    .id(("title", hashed(spot)))
                    .cursor_pointer()
                    .child(title)
                    .on_click(self.opening(opens, cx))
                    .into_any_element(),
            })
            .children(self.note(spot, cx))
            .children(
                card.opens
                    .as_ref()
                    .map(|opens| h_flex().child(self.place_line(spot, opens, cx))),
            )
            .children(
                self.comments_on(spot, cx)
                    .into_iter()
                    .map(|comment| comment.mt_1().mb(px(2.))),
            )
    }

    pub(in crate::ui) fn mark(state: Standing, cx: &App) -> Icon {
        let ink = ink(cx);
        let (glyph, color) = match state {
            Standing::Done => (IconName::Check, ink.positive),
            Standing::Doing => (IconName::ChevronRight, ink.text),
            Standing::Waiting => (IconName::Minus, ink.muted),
            Standing::Stuck => (IconName::TriangleAlert, ink.warning),
        };
        icon(glyph, 12.).text_color(color)
    }

    fn placed(
        &self,
        spot: &Spot,
        element: Div,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let ink = ink(cx);
        let is_chosen = self.chosen.as_ref() == Some(spot) && self.focus.is_focused(window);
        let is_written = self.commented.writes_on(spot);
        let line = BoxShadow::new(px(0.), px(0.), ink.text)
            .spread_radius(px(1.5))
            .inset();
        let is_anchor = self.anchor().as_ref() == Some(spot);
        let (places, scroll, view) = (self.places.clone(), self.scroll.clone(), cx.weak_entity());
        let placed = spot.clone();
        element
            .id(("spot", hashed(spot)))
            .relative()
            .when(is_chosen || is_written, |this| this.shadow(vec![line]))
            .on_prepaint(move |place, window, cx| {
                let place = Bounds::new(place.origin - scroll.offset(), place.size);
                let before = places.borrow_mut().insert(placed, place);
                if is_anchor && before != Some(place) {
                    window.defer(cx, move |_, cx| {
                        view.update(cx, |_, cx| cx.notify()).ok();
                    });
                }
            })
    }

    fn reached(
        &self,
        spot: &Spot,
        element: Div,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let (commented, asked) = (spot.clone(), spot.clone());
        self.placed(spot, element, window, cx)
            .group("spot")
            .on_action(cx.listener(move |this, _: &WriteNote, window, cx| {
                this.comment_on(&commented, window, cx);
            }))
            .on_mouse_up(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseUpEvent, window, cx| {
                    cx.stop_propagation();
                    this.offer(Some(&asked), event.position, window, cx);
                }),
            )
            .children((!self.is_earlier).then(|| self.comment_button(spot, cx)))
    }

    fn cards(&self, section: &Section, window: &Window, cx: &Context<Self>) -> Div {
        let ink = ink(cx);
        let cards = section.spots().into_iter().zip(section.cards());
        v_flex().gap_1p5().children(cards.map(|(spot, card)| {
            let is_known = |before: &Board| before.has_card(&spot.name, card);
            let row = h_flex()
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
                        .child(self.words(&spot, card, cx)),
                )
                .children(self.glows(&spot, &[mark(card)], is_known, window, cx));
            self.reached(&spot, row, window, cx)
        }))
    }

    fn timeline(&self, section: &Section, window: &Window, cx: &Context<Self>) -> Div {
        let ink = ink(cx);
        let cards = section.cards();
        let last = cards.len().saturating_sub(1);
        let cards = section.spots().into_iter().zip(cards).enumerate();
        v_flex().children(cards.map(|(row, (spot, card))| {
            let state = match card.state {
                Some(state) => Self::mark(state, cx).into_any_element(),
                None => div()
                    .size(px(7.))
                    .rounded_full()
                    .bg(ink.muted)
                    .into_any_element(),
            };
            let is_known = |before: &Board| before.has_moment(card);
            let moment = v_flex()
                .min_w_0()
                .rounded(corner(6.))
                .children(card.when.clone().map(|when| quiet(11.5, when, cx)))
                .child(self.words(&spot, card, cx))
                .children(self.glows(&spot, &[mark(card)], is_known, window, cx));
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
                                .child(state),
                        )
                        .when(row < last, |this| {
                            this.child(div().w(px(1.)).flex_1().bg(ink.outline_strong))
                        }),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .when(row < last, |this| this.pb_3())
                        .child(self.reached(&spot, moment, window, cx)),
                )
        }))
    }

    fn diagram(&self, key: u64, source: &str, cx: &App) -> Option<AnyElement> {
        let (_, drawn) = self.pictures.get(source)?;
        let Some(drawn) = drawn.clone() else {
            let code = written(("code", key), source, px(TEXT - 0.5));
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
            .id(("diagram", key))
            .pressable("Open picture", ink(cx))
            .w(size.width)
            .max_w_full()
            .aspect_ratio(size.width / size.height)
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

    fn fold_mark(&self, spot: &Spot, name: String, cx: &Context<Self>) -> Stateful<Div> {
        let (key, turned) = (hashed(spot), spot.clone());
        let is_open = self.kept.fold_of(spot).is_none();
        h_flex()
            .id(("fold", key))
            .pressable(name, ink(cx))
            .aria_expanded(is_open)
            .min_w_0()
            .gap_1()
            .rounded(corner(4.))
            .child(chevron(("turned", key), is_open, 11.).text_color(ink(cx).muted))
            .on_click(cx.listener(move |this, _, _, cx| this.turn(&turned, cx)))
    }

    fn head(&self, section: &Section, window: &Window, cx: &Context<Self>) -> Stateful<Div> {
        let ink = ink(cx);
        let spot = &section.spot;
        let fold = self.kept.fold_of(spot);
        let marks = section.marks();
        let has_news = fold.is_some_and(|fold| fold.seen != marks);
        let comments = fold.map_or(0, |_| self.commented.within(spot));
        let columns = &self.kept.board.parts[section.part].columns;
        let mut cards = columns.iter().flat_map(|column| &column.cards);
        let has_states =
            matches!(section.holds, Holds::Column(_)) && cards.any(|card| card.state.is_some());
        let count = section.count().filter(|_| fold.is_some() || has_states);
        let title = heading(spot.title(), cx).min_w_0();
        let title = title.when(matches!(section.holds, Holds::Text(_)), |this| {
            this.truncate()
        });
        let told = [
            Some(spot.title()),
            count.map(|count| count.to_string()),
            has_news.then(|| "changed".to_owned()),
            (comments > 0).then(|| plural(comments, "comment")),
        ];
        let told = told.into_iter().flatten().collect::<Vec<_>>().join(", ");
        let marks_beside = [
            count.map(|count| {
                quiet(11.5, count.to_string(), cx)
                    .flex_shrink_0()
                    .into_any_element()
            }),
            has_news.then(|| {
                div()
                    .size(px(6.))
                    .flex_shrink_0()
                    .rounded_full()
                    .bg(ink.mark)
                    .into_any_element()
            }),
            (comments > 0).then(|| {
                icon(IconName::MessageSquareText, 12.)
                    .text_color(ink.muted)
                    .into_any_element()
            }),
        ];
        let marks_beside = marks_beside.into_iter().flatten();
        let row = match section.can_fold() {
            true => {
                let title = h_flex()
                    .min_w_0()
                    .gap_1p5()
                    .child(title)
                    .children(marks_beside);
                h_flex().child(self.fold_mark(spot, told, cx).child(title))
            }
            false => h_flex().gap_1p5().child(title).children(marks_beside),
        };
        let is_known = |before: &Board| {
            let mut sections = before.sections().into_iter();
            fold.is_none() || sections.any(|known| known.marks() == marks)
        };
        let glows = self.glows(spot, &[], is_known, window, cx);
        self.reached(
            spot,
            row.mx(px(-4.)).px_1().rounded(corner(4.)).children(glows),
            window,
            cx,
        )
    }

    fn said(
        &self,
        section: &Section,
        text: &str,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let spot = &section.spot;
        let words = self.written(format!("{:x}-said", hashed(spot)), text);
        let row = h_flex()
            .items_start()
            .gap_1()
            .rounded(corner(4.))
            .when(section.can_fold(), |this| {
                this.child(self.fold_mark(spot, spot.title(), cx).h(px(19.)))
            })
            .child(div().flex_1().min_w_0().child(words));
        self.reached(spot, row, window, cx)
    }

    fn section(&self, section: &Section, window: &Window, cx: &Context<Self>) -> Stateful<Div> {
        let spot = &section.spot;
        let key = hashed(spot);
        let is_folded = self.kept.fold_of(spot).is_some();
        let body = match section.holds {
            _ if is_folded => None,
            Holds::Text(text) => Some(self.said(section, text, window, cx).into_any_element()),
            Holds::Diagram(source) => self.diagram(key, source, cx),
            Holds::Progress(bars) => {
                Some(self.progress(section, bars, window, cx).into_any_element())
            }
            Holds::Chart(drawn) => Some(chart(drawn, cx).into_any_element()),
            Holds::Question(question) => {
                let question = self.question(section, question, window, cx);
                Some(question.into_any_element())
            }
            Holds::Picture(picture) => {
                let picture = self.picture(section, picture, window, cx);
                Some(picture.into_any_element())
            }
            Holds::Column(_) => Some(self.cards(section, window, cx).into_any_element()),
            Holds::Timeline(_) => Some(self.timeline(section, window, cx).into_any_element()),
        };
        let body = body.map(|body| {
            let body = v_flex().child(body);
            match self.opened_since(spot) {
                Some((_, since)) => arriving(body, since, window, cx),
                None => body,
            }
        });
        let has_words = section.cards().is_empty() && !matches!(section.holds, Holds::Column(_));
        let part = &self.kept.board.parts[section.part];
        let is_known = |before: &Board| is_folded || before.has_words(part);
        let glows = has_words.then(|| self.glows(spot, &section.marks(), is_known, window, cx));
        let head = is_folded || !matches!(section.holds, Holds::Text(_) | Holds::Question(_));
        let asked = spot.clone();
        v_flex()
            .id(("section", key))
            .relative()
            .min_w_0()
            .gap_1p5()
            .on_mouse_up(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseUpEvent, window, cx| {
                    cx.stop_propagation();
                    this.offer(Some(&asked), event.position, window, cx);
                }),
            )
            .children(head.then(|| self.head(section, window, cx)))
            .children(self.comments_on(spot, cx))
            .children(body)
            .children(glows.flatten())
    }

    fn part(&self, sections: &[Section], window: &Window, cx: &Context<Self>) -> Div {
        let is_column = |section: &Section| matches!(section.holds, Holds::Column(_));
        let together = sections.chunk_by(|one, next| is_column(one) && is_column(next));
        v_flex().gap_3().children(together.map(|sections| {
            let shown = sections
                .iter()
                .map(|section| self.section(section, window, cx));
            match sections.iter().any(is_column) {
                true => {
                    columns("board-columns", 130., size(px(10.), px(14.)), shown).into_any_element()
                }
                false => v_flex().children(shown).into_any_element(),
            }
        }))
    }
}

impl Render for BoardView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.draw_next(cx);
        self.hang_next(cx);
        let tab = self.tab.upgrade();
        let told = tab.map(|tab| {
            let tab = tab.read(cx);
            let commented = tab.commented(&self.kept.comments, cx);
            match self.is_earlier {
                true => (commented.only_read(), asking::Answers::default()),
                false => (commented, tab.answers_in(&self.kept, cx)),
            }
        });
        (self.commented, self.answers) = told.unwrap_or_default();
        let Kept {
            board, changed_ms, ..
        } = &self.kept;
        let ink = ink(cx);
        let tab = self.tab.clone();
        let sections = board.sections();
        let parts = sections.chunk_by(|one, next| one.part == next.part);
        let parts = parts.map(|sections| self.part(sections, window, cx));
        let turn = self.can_fold().then(|| {
            let (glyph, label) = reaching::turns_all(self.kept.is_folded());
            tool("fold-board", glyph, label).on_click(cx.listener(|this, _, _, cx| {
                this.turn_all(cx);
            }))
        });
        v_flex()
            .size_full()
            .key_context("Board")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::pressed))
            .on_action(cx.listener(|this, _: &WriteNote, window, cx| {
                this.comment_here(window, cx);
            }))
            .capture_any_mouse_down(cx.listener(|this, _, _, _| this.chosen = None))
            .on_mouse_up(
                MouseButton::Right,
                cx.listener(|this, event: &MouseUpEvent, window, cx| {
                    this.offer(None, event.position, window, cx);
                }),
            )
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
                            .when(self.is_earlier, |this| this.text_color(ink.muted))
                            .flex_1()
                            .min_w_0()
                            .truncate(),
                    )
                    .child(quiet(11.5, ago(*changed_ms), cx).flex_shrink_0())
                    .child(h_flex().children(self.looks_back(cx)).children(turn).child(
                        tool("close-board", IconName::Close, "Close the board").on_click(
                            move |_, window, cx| {
                                tab.update(cx, |tab, cx| tab.press_board(window, cx)).ok();
                            },
                        ),
                    )),
            )
            .children(self.earlier_bar(cx))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .id("board")
                            .size_full()
                            .scrolls_by(&self.scroll)
                            .child(
                                v_flex()
                                    .pl_3()
                                    .pr_4()
                                    .pb_4()
                                    .gap_4()
                                    .children(self.gone(cx))
                                    .children(parts),
                            ),
                    )
                    .children(self.comment_box(cx)),
            )
            .children(self.answers_bar(cx))
    }
}

impl SessionTab {
    fn show_board(&mut self, kept: Option<Kept>, cx: &mut Context<Self>) {
        let tab = cx.weak_entity();
        let old = self.board.as_ref();
        let old = old.map(|board| board.read(cx).kept.clone());
        match (&self.board, kept) {
            (Some(board), Some(kept)) => board.update(cx, |board, cx| board.take(kept, cx)),
            (_, kept) => {
                self.board = kept.map(|kept| cx.new(|cx| BoardView::new(tab, kept, cx)));
            }
        }
        self.follow_comments(old.as_ref(), cx);
        if let Some(past) = &self.past {
            let now = self.board.as_ref().map(|board| &board.read(cx).kept.board);
            let has_changed = now != old.as_ref().map(|old| &old.board);
            let stands = now.is_some();
            past.update(cx, |past, cx| {
                past.has_newer = stands && (past.has_newer || has_changed);
                cx.notify();
            });
        }
        cx.notify();
    }

    pub(super) fn fetch_board(&mut self, cx: &mut Context<Self>) {
        self.board = None;
        self.past = None;
        self.read_earlier(cx);
        let data = &self.hub.read(cx).paths.data;
        let kept = self.id.as_ref().and_then(|id| Kept::of(data, id));
        self.show_board(kept, cx);
        self.follow_on_table(cx);
    }

    fn draw_on_table(&mut self, key: String, said: &Value, cx: &mut Context<Self>) {
        let session = said["session"].as_str().unwrap_or_default();
        let followed = self.followed_on_table(cx);
        let answer = self
            .hub
            .update(cx, |hub, cx| hub.draw_on_table(said, session, cx));
        self.clear_table(cx);
        if self.followed_on_table(cx) != followed {
            self.follow_on_table(cx);
        }
        self.tell_agent(Command::Seen {
            key,
            seen: answer.unwrap_or_else(|problem| problem),
            picture: None,
        });
    }

    pub(super) fn draw_board(&mut self, key: String, said: &Value, cx: &mut Context<Self>) {
        if said["table"] == true {
            return self.draw_on_table(key, said, cx);
        }
        let data = self.hub.read(cx).paths.data.clone();
        let session = said["session"].as_str().unwrap_or_default();
        let answer = board::answer(said, &data, session, now_ms());
        let kept = Kept::of(&data, session);
        let is_new = (said["action"] == "show" || said["action"] == "change") && answer.is_ok();
        let pictures = kept.iter().filter(|_| is_new);
        let pictures = pictures.flat_map(|kept| kept.board.files().cloned());
        let pictures = pictures.collect::<Vec<_>>();
        let diagrams = kept.iter().filter(|_| is_new);
        let diagrams = diagrams.flat_map(|kept| kept.board.diagrams().cloned());
        let diagrams = diagrams.collect::<Vec<_>>();
        if self.id.as_deref() == Some(session) && (is_new || kept.is_none()) {
            self.read_earlier(cx);
            self.show_board(kept, cx);
        }
        let reach = self.reach_of_pictures(cx);
        let look = Look {
            ink: ink(cx),
            text: TEXT,
        };
        let renderer = cx.svg_renderer();
        let trying = async move {
            let mut sources = diagrams.into_iter();
            let has_failed = sources.any(|source| drawn(source, look, renderer.clone()).is_none());
            let missing = pictures.into_iter().filter_map(|file| {
                let problem = picturing::problem_with(&file, &reach, renderer.clone())?;
                Some(format!(". The picture {file} is not shown: {problem}"))
            });
            (has_failed, missing.collect::<String>())
        };
        spawn_then(cx, trying, move |this, (has_failed, missing), _| {
            let mut seen = answer.unwrap_or_else(|problem| problem);
            if has_failed {
                seen += ". A diagram on it could not be drawn, so its source shows instead. Lattice draws Mermaid flowcharts and sequence diagrams";
            }
            seen += &missing;
            this.tell_agent(Command::Seen {
                key,
                seen,
                picture: None,
            });
        })
        .detach();
    }

    pub(super) fn turn_board(&mut self, cx: &mut Context<Self>) {
        let was_past = self.past.take().is_some();
        if self.board.is_none() {
            if let Some(last) = self.earlier.last().filter(|_| !was_past).cloned() {
                self.show_earlier(last, cx);
            }
            return cx.notify();
        }
        self.change_board(
            |kept| {
                kept.is_closed = !kept.is_closed;
                kept.has_news = false;
            },
            cx,
        );
        self.finish_comment(cx);
    }

    pub(super) fn board_button(&self, cx: &mut Context<Self>) -> Option<Div> {
        let Some(board) = &self.board else {
            let tip = match self.past.is_some() {
                true => "Close the board",
                false => "Show earlier boards",
            };
            let button = tool("board", IconName::SquareKanban, tip)
                .selected(self.past.is_some())
                .on_click(cx.listener(|this, _, window, cx| this.press_board(window, cx)));
            return (!self.earlier.is_empty()).then(|| div().child(button));
        };
        let kept = &board.read(cx).kept;
        let is_closed = kept.is_closed;
        let is_open = is_closed && kept.awaits();
        let has_unsent = is_closed && !self.answers_in(kept, cx).chosen.is_empty();
        let awaits = is_open || has_unsent;
        let has_news = kept.has_news || awaits;
        let tip = match (is_closed, has_news) {
            (false, _) => "Close the board",
            (true, false) => "Show the board",
            (true, true) if is_open => "Answer the question on the board",
            (true, true) if awaits => "Send your answers on the board",
            (true, true) => "Show updated board",
        };
        Some(
            div()
                .relative()
                .child(
                    tool("board", IconName::SquareKanban, tip)
                        .selected(!is_closed)
                        .on_click(cx.listener(|this, _, window, cx| this.press_board(window, cx))),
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
        let board = self.past.clone().or(board);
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
pub(super) mod tests {
    use super::*;
    use crate::board::Went;
    use crate::direct::Event;
    use crate::live::Activity;
    use crate::mailbox::locked;
    use crate::terminal::Terminal;
    use crate::ui::saying::tests::{echoing, live};
    use crate::ui::session::SessionEvent;
    use crate::ui::session::link::tests::Wire;
    use crate::ui::session::sleep::tests::show_a_prompt;
    use crate::ui::session::tests::Told;
    use gpui_kit::{TestAppContext, VisualTestContext};
    use serde_json::json;
    use std::prelude::v1::test;
    use std::time::Duration;

    pub fn asks(wire: &Wire, told: &mut Told, said: Value) -> String {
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

    pub fn shown(plums: &str) -> Value {
        json!({"action": "show", "title": "Harvest", "parts": [
            {"text": "Two trees are left, see [the plan](plan.md)"},
            {"columns": [
                {"name": "To pick", "cards": [{"text": "Plums", "state": plums}]},
                {"name": "Picked", "cards": [{"text": "Pears", "note": "In the shed"}]},
            ]},
            {"timeline": [{"when": "Monday", "text": "Sort"}, {"text": "Sell", "state": "done"}]},
        ]})
    }

    pub fn without_plums() -> Value {
        let pears = json!({"name": "Picked", "cards": [{"text": "Pears"}]});
        json!({"action": "show", "title": "Harvest", "parts": [{"columns": [pears]}]})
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

    pub fn board_of(tab: &Entity<SessionTab>, told: &mut Told) -> Entity<BoardView> {
        tab.read_with(told.cx, |tab, _| tab.board.clone().unwrap())
    }

    pub fn place_of(board: &Entity<BoardView>, text: &str, told: &mut Told) -> Bounds<Pixels> {
        board.read_with(told.cx, |board, _| {
            let places = board.places.borrow();
            let mut places = places.iter();
            let (_, place) = places
                .find(|(spot, _)| match &spot.card {
                    Some(card) => card.text == text,
                    None => spot.title() == text,
                })
                .expect("it is not on the board");
            Bounds::new(place.origin + board.scroll.offset(), place.size)
        })
    }

    fn click(board: &Entity<BoardView>, text: &str, told: &mut Told) {
        let at = place_of(board, text, told).origin + point(px(16.), px(8.));
        told.cx.simulate_click(at, Modifiers::none());
        told.cx.run_until_parked();
    }

    fn folded(board: &Entity<BoardView>, told: &mut Told) -> Vec<String> {
        board.read_with(told.cx, |board, _| {
            let folds = board.kept.folds.iter();
            folds.map(|fold| fold.spot.title()).collect()
        })
    }

    #[gpui_kit::test]
    fn what_you_fold_stays_folded_when_the_agent_changes_the_board(cx: &mut TestAppContext) {
        let mut told = Told::new("board-folds", cx);
        let wire = Wire::new(&mut told, None);
        wire.say(&mut told, [Event::Ready]);
        assert_eq!(wire.press(&mut told, "o i l"), "oil");
        asks(&wire, &mut told, shown("waiting"));
        let board = board_of(&wire.tab, &mut told);
        click(&board, "To pick", &mut told);
        assert_eq!(folded(&board, &mut told), ["To pick"]);
        told.cx.simulate_keystrokes("space i t");
        assert_eq!(wire.written(&mut told), "oil it");

        asks(&wire, &mut told, shown("done"));
        assert_eq!(folded(&board, &mut told), ["To pick"]);
        let hub = told.hub.clone();
        let again = told
            .cx
            .update(|window, cx| cx.new(|cx| SessionTab::past(hub, "gate".to_owned(), window, cx)));
        let known = board_of(&again, &mut told);
        assert_eq!(folded(&known, &mut told), ["To pick"]);
        drop((again, known));

        click(&board, "To pick", &mut told);
        assert!(folded(&board, &mut told).is_empty());
        board.read_with(told.cx, |board, _| {
            let sections = board.kept.board.sections();
            let (fold, _) = board.opened_since(&sections[1].spot).unwrap();
            assert_ne!(fold.seen, sections[1].marks());
        });
        board.update(told.cx, BoardView::turn_all);
        assert_eq!(folded(&board, &mut told), ["To pick", "Picked", "Timeline"]);
        board.update(told.cx, BoardView::turn_all);
        assert!(folded(&board, &mut told).is_empty());
        drop((board, wire));
        told.end();
    }

    fn commented(tab: &Entity<SessionTab>, told: &mut Told) -> Vec<(String, String, Went, bool)> {
        tab.read_with(told.cx, |tab, cx| {
            let comments = &tab.board.as_ref().unwrap().read(cx).kept.comments;
            let known = comments.iter().map(|comment| {
                let (on, words) = (&comment.on, comment.words.clone());
                (on.spot.label(), words, comment.went, on.is_gone)
            });
            known.collect()
        })
    }

    fn message(tab: &Entity<SessionTab>, told: &mut Told) -> String {
        tab.read_with(told.cx, |tab, cx| tab.message(cx).shown())
    }

    pub fn comment(wire: &Wire, card: &str, keys: &str, told: &mut Told) {
        let board = board_of(&wire.tab, told);
        told.cx.update(|window, cx| {
            wire.tab.update(cx, |tab, cx| tab.focus(window, cx));
        });
        let go = |told: &mut Told| {
            told.cx.update(|window, cx| {
                wire.tab.update(cx, |tab, cx| tab.go_to_board(window, cx));
            });
            told.cx.run_until_parked();
        };
        go(told);
        told.cx.simulate_keystrokes("home");
        let is_there = |told: &mut Told| {
            board.read_with(told.cx, |board, _| {
                let chosen = board.chosen.as_ref().map(Spot::label);
                chosen.as_deref() == Some(card)
            })
        };
        for _ in 0..12 {
            if !is_there(told) {
                told.cx.simulate_keystrokes("down");
            }
        }
        assert!(is_there(told), "{card} was not reached");
        told.cx.dispatch_action(WriteNote);
        told.cx.run_until_parked();
        told.cx.simulate_keystrokes(keys);
        told.cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn a_comment_on_a_card_is_sent_from_there_and_stays_on_it(cx: &mut TestAppContext) {
        let mut told = Told::new("board-comments", cx);
        let wire = Wire::new(&mut told, None);
        wire.say(&mut told, [Event::Ready]);
        asks(&wire, &mut told, shown("waiting"));
        comment(&wire, "Plums", "r i p e enter", &mut told);
        let ripe = |went, gone| ("Plums".to_owned(), "ripe".to_owned(), went, gone);
        assert_eq!(commented(&wire.tab, &mut told), [ripe(Went::Unsent, false)]);
        let board = board_of(&wire.tab, &mut told);
        let is_on_the_board = |told: &mut Told| {
            told.cx
                .update(|window, cx| board.read(cx).focus.is_focused(window))
        };
        assert!(is_on_the_board(&mut told));
        assert!(message(&wire.tab, &mut told).is_empty());
        let on = "On the card \"Plums\" in the column \"To pick\" of your board \"Harvest\":";
        let sent = wire.sent().remove(0);
        assert!(sent.starts_with("<board_comment on=\"Plums\" at=\""));
        assert!(sent.ends_with(&format!("\n{on}\n</board_comment>\n\nripe")));

        asks(&wire, &mut told, shown("done"));
        assert_eq!(commented(&wire.tab, &mut told), [ripe(Went::Unsent, false)]);
        asks(&wire, &mut told, without_plums());
        assert_eq!(commented(&wire.tab, &mut told), [ripe(Went::Unsent, true)]);
        asks(&wire, &mut told, shown("done"));
        assert_eq!(commented(&wire.tab, &mut told), [ripe(Went::Unsent, false)]);
        wire.say(&mut told, [Event::Taken("said-1".to_owned())]);
        assert_eq!(commented(&wire.tab, &mut told), [ripe(Went::Sent, false)]);
        asks(&wire, &mut told, without_plums());
        assert!(commented(&wire.tab, &mut told).is_empty());
        assert!(message(&wire.tab, &mut told).is_empty());
        drop((board, wire));
        told.end();
    }

    #[gpui_kit::test]
    fn sending_a_waiting_comment_from_its_card_does_not_open_it_again(cx: &mut TestAppContext) {
        let mut told = Told::new("board-send-now", cx);
        let wire = Wire::new(&mut told, None);
        wire.say(&mut told, [Event::Ready]);
        asks(&wire, &mut told, shown("waiting"));
        wire.say(&mut told, [Event::Began]);
        comment(&wire, "Plums", "r i p e enter", &mut told);
        assert!(wire.sent().is_empty());
        let board = board_of(&wire.tab, &mut told);
        let card = place_of(&board, "Plums", &mut told);
        let arrow = card.bottom_right() - point(px(36.), px(18.));
        told.cx.simulate_mouse_move(arrow, None, Modifiers::none());
        told.cx.run_until_parked();
        told.cx.simulate_click(arrow, Modifiers::none());
        told.cx.run_until_parked();
        assert_eq!(wire.sent().len(), 1);
        let ripe = ("Plums".to_owned(), "ripe".to_owned(), Went::Unsent, false);
        assert_eq!(commented(&wire.tab, &mut told), [ripe]);
        drop((board, wire));
        told.end();
    }

    #[gpui_kit::test]
    fn a_comment_you_are_writing_is_kept_when_the_board_goes(cx: &mut TestAppContext) {
        let mut told = Told::new("board-goes", cx);
        let wire = Wire::new(&mut told, None);
        wire.say(&mut told, [Event::Ready]);
        asks(&wire, &mut told, shown("waiting"));
        comment(&wire, "Plums", "r i p e", &mut told);
        asks(&wire, &mut told, json!({"action": "remove"}));
        assert_eq!(stands(&wire.tab, &mut told), None);
        assert!(message(&wire.tab, &mut told).ends_with("> Plums (waiting)\n\nripe"));
        assert!(wire.sent().is_empty());
        told.cx.simulate_keystrokes("space o i l");
        assert!(wire.written(&mut told).ends_with("ripe oil"));
        drop(wire);
        told.end();
    }

    #[gpui_kit::test]
    fn a_comment_from_the_terminal_view_waits_when_the_agent_takes_none(cx: &mut TestAppContext) {
        let mut told = Told::new("board-terminal", cx);
        let hub = told.hub.clone();
        let terminal = told.cx.update(|_, cx| {
            let settings = hub.read(cx).settings.clone();
            Terminal::open(echoing(), &settings, cx).unwrap()
        });
        let wire = Wire::new(&mut told, Some(terminal.clone()));
        told.until(|cx| terminal.read_with(cx, |terminal, _| terminal.takes_a_paste()));
        wire.say(&mut told, [Event::Session("gate".to_owned()), Event::Ready]);
        asks(&wire, &mut told, shown("waiting"));
        wire.say(&mut told, [Event::Gone(None)]);
        wire.tab.update(told.cx, |tab, _| tab.reading = false);
        let rests = |cx: &mut VisualTestContext, draft: &str| {
            hub.update(cx, |hub, _| {
                hub.live.sessions = vec![live("gate", Activity::Idle, now_ms())];
            });
            show_a_prompt(cx, &terminal, draft);
        };
        rests(told.cx, "Oil");
        comment(&wire, "Plums", "r i p e enter", &mut told);
        let ripe = |went| ("Plums".to_owned(), "ripe".to_owned(), went, false);
        for _ in 0..4 {
            told.cx.executor().advance_clock(Duration::from_secs(1));
            told.cx.run_until_parked();
            assert_eq!(commented(&wire.tab, &mut told), [ripe(Went::Unsent)]);
            let screen = terminal.read_with(told.cx, |terminal, _| terminal.screen_text());
            assert!(!screen.contains("ripe"), "{screen}");
            rests(told.cx, "Oil");
        }
        told.until(|cx| {
            let text = terminal.read_with(cx, |terminal, _| terminal.screen_text());
            let is_typed = text.contains("ripe");
            if !is_typed {
                rests(cx, "");
            }
            is_typed
        });
        assert_eq!(commented(&wire.tab, &mut told), [ripe(Went::Sent)]);
        assert!(message(&wire.tab, &mut told).is_empty());
        terminal.update(told.cx, |terminal, cx| terminal.stop(cx));
        drop((wire, terminal, hub));
        told.end();
    }

    #[gpui_kit::test]
    fn a_long_note_opens_on_a_click_and_not_while_you_select(cx: &mut TestAppContext) {
        let mut told = Told::new("board-long", cx);
        let wire = Wire::new(&mut told, None);
        wire.say(&mut told, [Event::Ready]);
        let long = "The ladder is broken and the shed is locked. ".repeat(12);
        let card = json!({"text": "Plums", "note": long});
        let said = json!({"action": "show", "title": "Harvest", "parts": [
            {"columns": [{"name": "To pick", "cards": [card]}]},
        ]});
        asks(&wire, &mut told, said);
        let board = board_of(&wire.tab, &mut told);
        let opened = |told: &mut Told| board.read_with(told.cx, |board, _| board.kept.opened.len());
        let short = place_of(&board, "Plums", &mut told);
        let at = short.origin + point(px(40.), px(38.));
        let (left, none) = (MouseButton::Left, Modifiers::none());
        told.cx.simulate_mouse_move(at, None, none);
        told.cx.simulate_mouse_down(at, left, none);
        for by in [20., 60.] {
            told.cx
                .simulate_mouse_move(at + point(px(by), px(0.)), left, none);
        }
        told.cx
            .simulate_mouse_up(at + point(px(60.), px(0.)), left, none);
        told.cx.run_until_parked();
        assert_eq!(opened(&mut told), 0);
        told.cx.simulate_click(at, none);
        told.cx.run_until_parked();
        assert_eq!(opened(&mut told), 1);
        let whole = place_of(&board, "Plums", &mut told);
        assert!(whole.size.height > short.size.height + px(30.));
        told.cx.simulate_click(at, none);
        told.cx.run_until_parked();
        assert_eq!(opened(&mut told), 1);
        drop((board, wire));
        told.end();
    }

    #[gpui_kit::test]
    fn a_card_offers_its_menu_to_the_mouse_and_the_keyboard(cx: &mut TestAppContext) {
        let mut told = Told::new("board-menu", cx);
        let wire = Wire::new(&mut told, None);
        wire.say(&mut told, [Event::Ready]);
        asks(&wire, &mut told, shown("waiting"));
        let menus = Rc::<RefCell<Vec<Point<Pixels>>>>::default();
        let heard = menus.clone();
        let hearing = told.cx.update(|_, cx| {
            cx.subscribe(&wire.tab, move |_, event, _| {
                if let SessionEvent::Menu(at, _) = event {
                    heard.borrow_mut().push(*at);
                }
            })
        });
        let board = board_of(&wire.tab, &mut told);
        let place = place_of(&board, "Plums", &mut told);
        let (right, none) = (MouseButton::Right, Modifiers::none());
        told.cx.simulate_mouse_down(place.center(), right, none);
        told.cx.simulate_mouse_up(place.center(), right, none);
        told.cx.run_until_parked();
        assert_eq!(*menus.borrow(), [place.center()]);
        told.cx.update(|window, cx| {
            wire.tab.update(cx, |tab, cx| tab.go_to_board(window, cx));
        });
        told.cx.simulate_keystrokes("down down shift-f10");
        assert_eq!(menus.borrow()[1..], [place.bottom_left()]);
        told.cx.simulate_keystrokes("left left");
        assert_eq!(folded(&board, &mut told), ["To pick"]);
        told.cx.simulate_keystrokes("right escape o i l");
        assert!(folded(&board, &mut told).is_empty());
        assert_eq!(wire.written(&mut told), "oil");
        drop((board, hearing, wire));
        told.end();
    }
}
