use super::composer::quoted;
use super::parts::{quiet, small_button};
use super::saying::Piece;
use super::{icon, tool};
use crate::board::{Board, Comment, Moves, OnBoard, Went};
use crate::theme::{corner, ink};
use crate::{files, wsl};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Escape, InputEvent, Textarea, TextareaState};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::path::{Path, PathBuf};

const LINES_QUOTED: usize = 20;
pub const UNFINISHED: &str = "Unfinished note";

#[derive(Clone, Debug, PartialEq)]
pub enum At {
    Lines {
        path: PathBuf,
        lines: (usize, usize),
        of: Option<String>,
    },
    Plan,
    Board(OnBoard, u64),
}

pub struct Remark {
    pub at: At,
    pub plan: Option<u64>,
    pub quote: String,
    pub words: String,
    pub is_dropped: bool,
    pub is_unfinished: bool,
}

fn numbers((first, last): (usize, usize)) -> String {
    if first == last {
        first.to_string()
    } else {
        format!("{first}-{last}")
    }
}

impl Remark {
    pub fn new(at: At, quote: &str) -> Self {
        let mut lines = quote.lines();
        let mut kept = lines.by_ref().take(LINES_QUOTED).collect::<Vec<_>>();
        if lines.next().is_some() {
            kept.push("…");
        }
        Self {
            at,
            plan: None,
            quote: kept.join("\n"),
            words: String::new(),
            is_dropped: false,
            is_unfinished: false,
        }
    }

    pub fn quote(&self) -> &str {
        &self.quote
    }

    pub fn label(&self) -> String {
        match &self.at {
            At::Lines { path, lines, .. } => format!("{}:{}", files::name(path), numbers(*lines)),
            At::Plan => "The plan".to_owned(),
            At::Board(on, _) => on.spot.label(),
        }
    }

    pub fn place(&self, folder: Option<&Path>) -> String {
        let place = match &self.at {
            At::Lines { path, lines, of } => {
                let short = folder.and_then(|folder| path.strip_prefix(folder).ok());
                let path =
                    short.map_or_else(|| wsl::shown(path), |path| path.display().to_string());
                let of = of.as_ref().map(|of| format!(" {of}")).unwrap_or_default();
                format!("On {}:{}{of}:", path.replace('\\', "/"), numbers(*lines))
            }
            At::Plan if self.quote.is_empty() => return "On the whole plan:\n".to_owned(),
            At::Plan => "On this part of the plan:".to_owned(),
            At::Board(on, _) if self.quote.is_empty() || !on.needs_quote() => {
                return format!("{}\n", on.told());
            }
            At::Board(on, _) => on.told(),
        };
        format!("{place}\n{}", quoted(&self.quote))
    }

    pub fn told(&self, folder: Option<&Path>) -> String {
        format!("{}{}", self.place(folder), self.words)
    }

    pub fn piece(&self, folder: Option<&Path>) -> Piece {
        Piece {
            label: self.label(),
            text: self.told(folder),
            is_own: true,
        }
    }

    pub fn comment(&self) -> Option<Comment> {
        let At::Board(on, at_ms) = &self.at else {
            return None;
        };
        Some(Comment {
            at_ms: *at_ms,
            on: on.clone(),
            quote: self.quote.clone(),
            words: self.words.clone(),
            went: Went::Unsent,
        })
    }

    pub fn drop_it(&mut self, cx: &mut Context<Self>) {
        self.is_dropped = true;
        cx.notify();
    }
}

pub struct Finished {
    keeps: bool,
}

pub struct Typed;

pub struct RemarkBox {
    remark: Entity<Remark>,
    input: Entity<TextareaState>,
    is_new: bool,
    is_sent: bool,
    can_go: bool,
    heard: Option<Subscription>,
}

impl EventEmitter<Finished> for RemarkBox {}
impl EventEmitter<Typed> for RemarkBox {}

impl RemarkBox {
    fn new(remark: Entity<Remark>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let words = remark.read(cx).words.clone();
        let is_sent = matches!(remark.read(cx).at, At::Board(..));
        let is_new = is_sent || words.is_empty() || remark.read(cx).is_unfinished;
        let can_go = !is_sent && !words.is_empty();
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 10)
                .submit_on_enter(true)
                .placeholder(match is_sent {
                    true => "Write a comment",
                    false => "Say what should change here",
                })
                .default_value(words)
        });
        input.update(cx, |input, cx| input.focus(window, cx));
        Self {
            remark,
            is_new,
            is_sent,
            can_go,
            heard: Some(cx.subscribe(&input, |this, _, event, cx| match event {
                InputEvent::PressEnter { shift: false, .. } => this.finish(cx),
                InputEvent::Change if this.is_new && !this.is_sent => this.typed(cx),
                _ => {}
            })),
            input,
        }
    }

    pub fn is_about(&self, remark: &Entity<Remark>) -> bool {
        self.remark == *remark
    }

    pub fn quote<'a>(&self, cx: &'a App) -> &'a str {
        self.remark.read(cx).quote()
    }

    fn typed(&self, cx: &mut Context<Self>) {
        let words = self.input.read(cx).value().to_string();
        self.remark.update(cx, |remark, _| {
            remark.is_unfinished = true;
            remark.words = words;
        });
        cx.emit(Typed);
    }

    fn keep(&mut self, cx: &mut Context<Self>) {
        self.heard = None;
        let words = self.input.read(cx).value().trim().to_owned();
        let remark = self.remark.read(cx);
        self.is_new |= remark.is_dropped && remark.words != words;
        self.remark.update(cx, |remark, cx| {
            remark.is_dropped = words.is_empty();
            remark.is_unfinished = false;
            remark.words = words;
            cx.notify();
        });
    }

    fn finish(&mut self, cx: &mut Context<Self>) {
        self.keep(cx);
        cx.emit(Finished { keeps: true });
    }

    fn leave(cx: &mut Context<Self>) {
        cx.emit(Finished { keeps: false });
    }
}

impl Render for RemarkBox {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        v_flex()
            .w_full()
            .occlude()
            .rounded(corner(8.))
            .border_1()
            .border_color(ink.outline_strong)
            .bg(ink.surface)
            .capture_action(cx.listener(|_, _: &Escape, _, cx| {
                cx.stop_propagation();
                Self::leave(cx);
            }))
            .child(
                Textarea::new(&self.input)
                    .appearance(false)
                    .bordered(false)
                    .text_size(px(13.)),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .px_2()
                    .pb_2()
                    .gap_2()
                    .justify_end()
                    .when(self.can_go, |this| {
                        this.child(small_button("remove-remark", "Remove").ghost().on_click(
                            cx.listener(|this, _, _, cx| {
                                this.remark.update(cx, Remark::drop_it);
                                Self::leave(cx);
                            }),
                        ))
                    })
                    .child(
                        small_button("leave-remark", "Cancel")
                            .ghost()
                            .on_click(cx.listener(|_, _, _, cx| Self::leave(cx))),
                    )
                    .child(
                        small_button(
                            "write-remark",
                            match self.is_new {
                                _ if self.is_sent => "Send",
                                true => "Add note",
                                false => "Save",
                            },
                        )
                        .primary()
                        .on_click(cx.listener(|this, _, _, cx| this.finish(cx))),
                    ),
            )
    }
}

#[derive(Default)]
pub struct Remarks {
    writing: Option<(Entity<RemarkBox>, [Subscription; 2])>,
    written: Vec<(WeakEntity<Remark>, [Subscription; 2])>,
}

impl Remarks {
    pub fn writing(&self) -> Option<&Entity<RemarkBox>> {
        self.writing.as_ref().map(|(made, _)| made)
    }

    pub fn written(&self) -> impl Iterator<Item = Entity<Remark>> {
        self.written
            .iter()
            .filter_map(|(remark, _)| remark.upgrade())
    }

    pub fn known(&self, cx: &App) -> Vec<Entity<Remark>> {
        let mut known = self.written().collect::<Vec<_>>();
        let open = self.writing().map(|made| made.read(cx).remark.clone());
        known.extend(open.filter(|open| !known.contains(open)));
        known
    }

    pub fn follow(&self, moves: Option<&Moves>, board: Option<&Board>, cx: &mut App) {
        for remark in self.known(cx) {
            remark.update(cx, |remark, cx| {
                if let At::Board(on, _) = &mut remark.at {
                    let before = on.clone();
                    on.follow(moves, board);
                    if *on != before {
                        cx.notify();
                    }
                }
            });
        }
    }

    pub fn is_written_at<'a>(&self, cx: &'a App) -> Option<&'a At> {
        Some(&self.writing()?.read(cx).remark.read(cx).at)
    }
}

pub trait Remarking: Sized + 'static {
    fn remarks(&mut self) -> &mut Remarks;
    fn collect(&mut self, remark: Entity<Remark>, cx: &mut Context<Self>);
    fn leave(&mut self, remark: Entity<Remark>, cx: &mut Context<Self>) {
        self.collect(remark, cx);
    }
    fn come_back(&mut self, _: &mut Window, _: &mut Context<Self>) {}
    fn typed(&mut self, _: &Entity<Remark>, _: &mut Context<Self>) {}
}

fn settle<V: Remarking>(this: &mut V, made: &Entity<RemarkBox>, keeps: bool, cx: &mut Context<V>) {
    let (remark, is_new) = (made.read(cx).remark.clone(), made.read(cx).is_new);
    let known = remark.read(cx);
    if is_new && !known.is_unfinished && !known.words.is_empty() {
        let changed = cx.observe(&remark, |_, _, cx| cx.notify());
        let gone = cx.observe_release(&remark, |this, _, cx| {
            let written = &mut this.remarks().written;
            written.retain(|(remark, _)| remark.upgrade().is_some());
            cx.notify();
        });
        let written = &mut this.remarks().written;
        written.retain(|(known, _)| *known != remark.downgrade());
        written.push((remark.downgrade(), [changed, gone]));
        match keeps {
            true => this.collect(remark, cx),
            false => this.leave(remark, cx),
        }
    }
}

pub fn finish<V: Remarking>(this: &mut V, cx: &mut Context<V>) -> Option<FocusHandle> {
    let (open, _) = this.remarks().writing.take()?;
    open.update(cx, RemarkBox::keep);
    settle(this, &open, false, cx);
    cx.notify();
    Some(open.read(cx).input.focus_handle(cx))
}

pub fn write<V: Remarking>(
    this: &mut V,
    remark: Entity<Remark>,
    window: &mut Window,
    cx: &mut Context<V>,
) {
    finish(this, cx);
    let made = cx.new(|cx| RemarkBox::new(remark, window, cx));
    let heard = cx.subscribe_in(
        &made,
        window,
        |this, made, finished: &Finished, window, cx| {
            this.remarks().writing = None;
            settle(this, made, finished.keeps, cx);
            this.come_back(window, cx);
            cx.notify();
        },
    );
    let typed = cx.subscribe(&made, |this, made, _: &Typed, cx| {
        let remark = made.read(cx).remark.clone();
        this.typed(&remark, cx);
    });
    this.remarks().writing = Some((made, [heard, typed]));
    cx.notify();
}

pub fn card<V: Remarking>(remark: &Entity<Remark>, view: &WeakEntity<V>, cx: &App) -> Div {
    let ink = ink(cx);
    let (view, changed, dropped) = (view.clone(), remark.downgrade(), remark.downgrade());
    h_flex()
        .w_full()
        .items_start()
        .occlude()
        .gap_2()
        .pl_2p5()
        .pr_1()
        .py_1()
        .rounded(corner(8.))
        .border_1()
        .border_color(ink.outline_strong)
        .bg(ink.surface)
        .text_size(px(13.))
        .child(
            div()
                .pt(px(4.))
                .text_color(ink.muted)
                .child(icon(IconName::MessageSquareText, 13.)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .py(px(2.))
                .when(remark.read(cx).is_unfinished, |this| {
                    this.child(quiet(12., UNFINISHED, cx))
                })
                .child(remark.read(cx).words.clone()),
        )
        .child(
            tool("change-remark", IconName::SquarePen, "Change this note").on_click(
                move |_, window, cx| {
                    if let Some(remark) = changed.upgrade() {
                        view.update(cx, |view, cx| write(view, remark, window, cx))
                            .ok();
                    }
                },
            ),
        )
        .child(
            tool("drop-remark", IconName::Close, "Remove this note").on_click(move |_, _, cx| {
                dropped.update(cx, Remark::drop_it).ok();
            }),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn a_note_says_where_it_belongs_and_quotes_the_lines() {
        let at = |lines, of: Option<&str>| At::Lines {
            path: PathBuf::from("C:/orchard/src/gate.rs"),
            lines,
            of: of.map(str::to_owned),
        };
        let mut remark = Remark::new(at((4, 5), None), "let hinge = 1;\nlet gate = 2;\n");
        remark.words = "Oil it first".to_owned();
        assert_eq!(remark.label(), "gate.rs:4-5");
        assert_eq!(
            remark.told(Some(Path::new("C:/orchard"))),
            "On src/gate.rs:4-5:\n> let hinge = 1;\n> let gate = 2;\n\nOil it first"
        );
        let old = Remark::new(at((4, 4), Some("before the change")), "hinge");
        assert!(
            old.told(None)
                .starts_with("On C:/orchard/src/gate.rs:4 before the change:\n> hinge\n")
        );
        let long = "plum\n".repeat(LINES_QUOTED + 3);
        let long = Remark::new(At::Plan, &long).told(None);
        assert_eq!(long.matches("> plum").count(), LINES_QUOTED);
        assert!(long.starts_with("On this part of the plan:\n") && long.contains("> …\n"));
        let mut whole = Remark::new(At::Plan, "");
        whole.words = "Paint it last".to_owned();
        assert_eq!(whole.told(None), "On the whole plan:\nPaint it last");
    }
}
