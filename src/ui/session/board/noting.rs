use super::{BoardView, copying};
use crate::board::{Board, Moves, OnBoard, Spot};
use crate::files::hashed;
use crate::theme::{corner, ink};
use crate::ui::composer::Adding;
use crate::ui::parts::{HubExt, Pressed, quiet};
use crate::ui::remarks::{At, Remark, RemarkBox, Remarking, Remarks, finish, write};
use crate::ui::session::SessionTab;
use crate::ui::{heading, icon, tool};
use gpui_kit::assets::IconName;
use gpui_kit::component::{StyledExt, h_flex, v_flex};
use gpui_kit::*;

const BOX_HEIGHT: Pixels = px(130.);

#[derive(Default)]
pub(super) struct Noted {
    waiting: Vec<(OnBoard, String, WeakEntity<Remark>)>,
    writing: Option<(OnBoard, WeakEntity<RemarkBox>)>,
}

impl Noted {
    pub(super) fn writes_on(&self, spot: &Spot) -> bool {
        let writing = self.writing.as_ref();
        writing.is_some_and(|(on, _)| !on.is_gone && on.spot == *spot)
    }

    pub(super) fn within(&self, section: &Spot) -> usize {
        let inside = |on: &OnBoard| on.spot.card.is_some() && on.spot.section() == *section;
        let waiting = self.waiting.iter();
        waiting.filter(|(on, ..)| !on.is_gone && inside(on)).count()
    }
}

impl Remarking for SessionTab {
    fn remarks(&mut self) -> &mut Remarks {
        &mut self.remarks
    }

    fn collect(&mut self, remark: Entity<Remark>, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        cx.defer(move |cx| {
            Self::in_its_window(&this, cx, |this, window, cx| {
                this.take_note(remark, window, cx);
            });
        });
    }

    fn come_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let board = self.board.as_ref().map(|board| board.read(cx));
        let board = board.filter(|board| !board.kept.is_closed && board.chosen.is_some());
        match board.map(|board| board.focus.clone()) {
            Some(focus) => window.focus(&focus, cx),
            None => self.focus(window, cx),
        }
    }
}

impl SessionTab {
    pub(in crate::ui::session) fn take_note(
        &mut self,
        remark: Entity<Remark>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sending {
            return self.held_notes.push(remark);
        }
        let adding = Adding::Remark(remark.clone());
        if !self.reading && self.add(adding, window, cx).is_ok() {
            return;
        }
        self.composer.update(cx, |composer, cx| {
            composer.add(Adding::Remark(remark), window, cx);
        });
        if !self.has_box(cx) {
            self.hub
                .say("Your note waits in the message box of the conversation", cx);
        }
    }

    pub(super) fn follow_notes(&mut self, old: Option<&Board>, cx: &mut Context<Self>) {
        let board = self.board.as_ref();
        let board = board.map(|board| board.read(cx).kept.board.clone());
        let moves = old
            .zip(board.as_ref())
            .map(|(old, board)| Moves::between(old, board));
        for remark in self.remarks.known(cx) {
            remark.update(cx, |remark, cx| {
                if let At::Board(on) = &mut remark.at {
                    let before = on.clone();
                    on.follow(moves.as_ref(), board.as_ref());
                    if *on != before {
                        cx.notify();
                    }
                }
            });
        }
        if board.is_none() {
            self.finish_note(cx);
        }
    }

    pub(in crate::ui::session) fn finish_note(&mut self, cx: &mut Context<Self>) {
        if let Some(focus) = finish(self, cx) {
            let this = cx.weak_entity();
            cx.defer(move |cx| {
                Self::in_its_window(&this, cx, |this, window, cx| {
                    if this.shown && focus.is_focused(window) {
                        this.focus(window, cx);
                    }
                });
            });
        }
    }

    pub(super) fn noted(&self, cx: &App) -> Noted {
        let waiting = self.remarks.written().filter_map(|remark| {
            let known = remark.read(cx);
            let At::Board(on) = &known.at else {
                return None;
            };
            let words = known.words.replace('\n', " ");
            Some((on.clone(), words, remark.downgrade()))
        });
        let writing = self.remarks.writing();
        Noted {
            waiting: waiting.collect(),
            writing: writing.and_then(|made| match self.remarks.is_written_at(cx)? {
                At::Board(on) => Some((on.clone(), made.downgrade())),
                _ => None,
            }),
        }
    }
}

impl BoardView {
    pub(super) fn note_on(&mut self, spot: &Spot, window: &mut Window, cx: &mut Context<Self>) {
        let board = &self.kept.board;
        let quote = match board.card(spot) {
            Some(card) => copying::card(card),
            None => {
                let sections = board.sections();
                let mut sections = sections.iter();
                let section = sections.find(|section| section.spot == *spot);
                section.map(copying::section).unwrap_or_default()
            }
        };
        let on = OnBoard {
            title: board.title.clone(),
            spot: spot.clone(),
            is_gone: false,
        };
        let remark = cx.new(|_| Remark::new(At::Board(on), &quote));
        self.tab
            .update(cx, |tab, cx| write(tab, remark, window, cx))
            .ok();
    }

    fn remark(&self, words: &str, remark: &WeakEntity<Remark>, cx: &App) -> Div {
        let ink = ink(cx);
        let (tab, id) = (self.tab.clone(), remark.entity_id());
        let (changed, dropped) = (remark.clone(), remark.clone());
        h_flex()
            .min_w_0()
            .pl_1p5()
            .rounded(corner(5.))
            .bg(ink.overlay)
            .text_size(px(11.5))
            .font_normal()
            .child(
                h_flex()
                    .id(("note", id))
                    .pressable(format!("Your note: {words}"), ink)
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .cursor_pointer()
                    .child(icon(IconName::MessageSquareText, 12.).text_color(ink.muted))
                    .child(div().min_w_0().truncate().child(words.to_owned()))
                    .on_click(move |_, window, cx| {
                        if let Some(remark) = changed.upgrade() {
                            tab.update(cx, |tab, cx| write(tab, remark, window, cx))
                                .ok();
                        }
                    }),
            )
            .child(
                tool(("drop-note", id), IconName::Close, "Remove this note").on_click(
                    move |_, _, cx| {
                        dropped.update(cx, Remark::drop_it).ok();
                    },
                ),
            )
    }

    pub(super) fn notes_on(&self, spot: &Spot, cx: &App) -> Vec<Div> {
        let waiting = self.noted.waiting.iter();
        waiting
            .filter(|(on, ..)| !on.is_gone && on.spot == *spot)
            .map(|(_, words, remark)| self.remark(words, remark, cx))
            .collect()
    }

    pub(super) fn gone(&self, cx: &App) -> Option<Div> {
        let waiting = self.noted.waiting.iter().filter(|(on, ..)| on.is_gone);
        let rows = waiting.map(|(on, words, remark)| {
            v_flex()
                .gap_1()
                .child(quiet(11.5, on.spot.label(), cx))
                .child(self.remark(words, remark, cx))
        });
        let mut rows = rows.collect::<Vec<_>>();
        let writing = self.noted.writing.as_ref().filter(|(on, _)| on.is_gone);
        rows.extend(writing.map(|(on, made)| {
            v_flex()
                .gap_1()
                .child(quiet(11.5, on.spot.label(), cx))
                .children(made.upgrade())
        }));
        (!rows.is_empty()).then(|| {
            v_flex()
                .gap_1p5()
                .child(heading("No longer on the board", cx))
                .children(rows)
        })
    }

    pub(super) fn anchor(&self) -> Option<Spot> {
        let (on, _) = self.noted.writing.as_ref().filter(|(on, _)| !on.is_gone)?;
        let section = on.spot.section();
        Some(match self.kept.fold_of(&section) {
            Some(_) => section,
            None => on.spot.clone(),
        })
    }

    pub(super) fn note_box(&self) -> Option<Deferred> {
        let place = self.places.borrow().get(&self.anchor()?).copied();
        let (_, made) = self.noted.writing.as_ref()?;
        let area = self.scroll.bounds();
        let top = place
            .map_or(px(0.), |place| {
                place.bottom() + self.scroll.offset().y - area.top() + px(4.)
            })
            .clamp(px(0.), (area.size.height - BOX_HEIGHT).max(px(0.)));
        Some(deferred(
            div().absolute().top(top).left_2().right_3().child(
                div()
                    .w_full()
                    .max_w(px(640.))
                    .shadow_lg()
                    .child(made.upgrade()?),
            ),
        ))
    }

    pub(super) fn note_button(&self, spot: &Spot, cx: &Context<Self>) -> Div {
        let noted = spot.clone();
        div()
            .absolute()
            .top(px(1.))
            .right(px(1.))
            .invisible()
            .group_hover("spot", |style| style.visible())
            .rounded(corner(5.))
            .bg(ink(cx).raised)
            .child(
                tool(
                    ("write-note", hashed(spot)),
                    IconName::MessageSquareText,
                    "Write a note",
                )
                .tab_stop(false)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.note_on(&noted, window, cx);
                })),
            )
    }
}
