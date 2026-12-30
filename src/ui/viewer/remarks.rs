use super::text::Code;
use super::{FileTab, lines};
use crate::theme::{corner, ink};
use crate::ui::parts::{HubExt, Pressed, quiet, tip};
use crate::ui::remarks::{At, Remark, Remarking, Remarks, UNFINISHED, write};
use crate::ui::{Hub, Open, icon};
use gpui_kit::assets::IconName;
use gpui_kit::component::h_flex;
use gpui_kit::component::input::{InputHitArea, Rope, RopeExt};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::time::Instant;

const BOX_HEIGHT: Pixels = px(130.);
const FOLDS: Pixels = px(22.);

impl Remarking for FileTab {
    fn remarks(&mut self) -> &mut Remarks {
        &mut self.remarks
    }

    fn collect(&mut self, remark: Entity<Remark>, cx: &mut Context<Self>) {
        let session = match &remark.read(cx).at {
            At::Lines { lines, .. } => self.changed_by(*lines),
            At::Plan | At::Board(..) => None,
        };
        self.hub.open(Open::Remark { remark, session }, cx);
    }

    fn come_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus(window, cx);
    }

    fn typed(&mut self, remark: &Entity<Remark>, cx: &mut Context<Self>) {
        self.hub.update(cx, |hub, cx| hub.keep_note(remark, cx));
    }
}

fn found_near(text: &Rope, quote: &str, line: usize) -> Option<usize> {
    let quote = quote.lines().filter(|quoted| *quoted != "…");
    let quote = quote.map(str::trim_end).collect::<Vec<_>>();
    if quote.iter().all(|quoted| quoted.is_empty()) {
        return None;
    }
    let text = text.to_string();
    let lines = text.lines().map(str::trim_end).collect::<Vec<_>>();
    lines
        .windows(quote.len())
        .enumerate()
        .filter(|(_, held)| *held == quote)
        .map(|(at, _)| at + 1)
        .min_by_key(|at| at.abs_diff(line))
}

impl FileTab {
    pub(super) fn remark_here(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(code) = self.code() {
            let line = code.editor.read(cx).cursor_position().line as usize + 1;
            self.remark_on(self.lines(cx).unwrap_or((line, line)), window, cx);
        }
    }

    fn remark_on(&mut self, lines: (usize, usize), window: &mut Window, cx: &mut Context<Self>) {
        let Some(code) = self.code() else {
            return;
        };
        let text = code.editor.read(cx).text();
        let quote = (lines.0..=lines.1)
            .map(|line| format!("{}\n", text.slice_line(line - 1).to_string().trim_end()))
            .collect::<String>();
        let at = At::Lines {
            path: self.path.clone(),
            lines,
            of: None,
        };
        let remark = cx.new(|_| Remark::new(at, &quote));
        write(self, remark, window, cx);
    }

    fn unfinished_here(&self, cx: &App) -> Vec<Entity<Remark>> {
        let notes = self.hub.read(cx).notes();
        let here = notes.filter(|remark| {
            let remark = remark.read(cx);
            remark.is_unfinished
                && matches!(&remark.at, At::Lines { path, of: None, .. } if *path == self.path)
        });
        here.filter(|remark| !self.remarks.written().any(|known| known == **remark))
            .cloned()
            .collect()
    }

    #[cfg(test)]
    pub(super) fn unfinished_notes(&self, cx: &App) -> usize {
        self.unfinished_here(cx).len()
    }

    pub(super) fn find_remarks(&self, cx: &mut Context<Self>) {
        let Some(code) = self.code() else {
            return;
        };
        let text = code.editor.read(cx).text().clone();
        for remark in self.unfinished_here(cx) {
            remark.update(cx, |remark, cx| {
                if let At::Lines { lines, .. } = &mut remark.at
                    && let Some(first) = found_near(&text, &remark.quote, lines.0)
                    && first != lines.0
                {
                    *lines = (first, first + lines.1 - lines.0);
                    cx.notify();
                }
            });
        }
    }

    pub(super) fn follow_remarks(&mut self, before: &Rope, now: &Rope, cx: &mut Context<Self>) {
        let mut written = self.remarks.written().collect::<Vec<_>>();
        written.extend(self.unfinished_here(cx));
        if written.is_empty() || before.lines_len() == now.lines_len() {
            return;
        }
        let deadline = Some(Instant::now() + super::text::FOLLOWING);
        let hunks = lines::hunks_until(&before.to_string(), &now.to_string(), deadline);
        for remark in written {
            remark.update(cx, |remark, _| {
                if let At::Lines { lines, .. } = &mut remark.at {
                    let moved = |line: usize| lines::moved(&hunks, line - 1) + 1;
                    *lines = (moved(lines.0), moved(lines.1));
                }
            });
        }
        self.hub.update(cx, Hub::notes_changed);
    }

    pub(super) fn point_at(
        &mut self,
        event: &MouseMoveEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let hit = self.code().and_then(|code| {
            let editor = code.editor.read(cx);
            let hit = editor.hit_test(event.position)?;
            let row = hit.row?;
            let is_on_it = event.position.y <= editor.row_bounds(row)?.bottom();
            is_on_it.then_some((row, hit.area))
        });
        self.point_at_part(hit.as_ref().map(|(row, _)| *row), cx);
        let gutter = hit.filter(|(_, area)| matches!(area, InputHitArea::Gutter { .. }));
        self.set_pointed(gutter.map(|(row, _)| row), cx);
    }

    pub(super) fn set_pointed(&mut self, pointed: Option<usize>, cx: &mut Context<Self>) {
        if self.pointed != pointed {
            self.pointed = pointed;
            cx.notify();
        }
    }

    fn add_button(&self, code: &Code, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let ink = ink(cx);
        let line = self.pointed? + 1;
        let editor = code.editor.read(cx);
        let place = editor.row_bounds(line - 1)?;
        let area = code.area.get();
        let text = editor.input_bounds().left() - area.left() + editor.text_origin_offset()?;
        let chosen = self.lines(cx);
        let lines = chosen
            .filter(|&(first, last)| (first..=last).contains(&line))
            .unwrap_or((line, line));
        Some(
            div()
                .id("add-remark")
                .pressable("Write a note to the agent", ink)
                .absolute()
                .top(place.top() - area.top())
                .left((text - FOLDS - place.size.height).max(px(0.)))
                .size(place.size.height)
                .flex()
                .items_center()
                .justify_center()
                .rounded(corner(5.))
                .bg(ink.text)
                .text_color(ink.background)
                .cursor_pointer()
                .child(icon(IconName::Plus, 13.))
                .tooltip(tip("Write a note to the agent"))
                .on_mouse_move(|_, _, cx| cx.stop_propagation())
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.remark_on(lines, window, cx);
                })),
        )
    }

    fn remark_box(&self, code: &Code, cx: &App) -> Option<Div> {
        let made = self.remarks.writing()?;
        let At::Lines { lines, .. } = self.remarks.is_written_at(cx)? else {
            return None;
        };
        let editor = code.editor.read(cx);
        let last = editor.text().lines_len().min(lines.1).saturating_sub(1);
        let area = code.area.get();
        let top = editor
            .row_bounds(last)
            .map_or(px(0.), |row| row.bottom() - area.top())
            .clamp(px(0.), (area.size.height - BOX_HEIGHT).max(px(0.)));
        Some(
            h_flex()
                .absolute()
                .top(top)
                .left(px(48.))
                .right(px(24.))
                .child(
                    div()
                        .w_full()
                        .max_w(px(640.))
                        .shadow_lg()
                        .child(made.clone()),
                ),
        )
    }

    pub(super) fn remarks_drawn(&self, code: &Code, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let add = self.add_button(code, cx).map(IntoElement::into_any_element);
        let open = self.remark_box(code, cx).map(IntoElement::into_any_element);
        add.into_iter().chain(open).collect()
    }

    pub(super) fn remark_ends(&self, cx: &mut Context<Self>) -> Vec<(usize, AnyElement)> {
        let ink = ink(cx);
        let unfinished = self.unfinished_here(cx).into_iter();
        let written = self.remarks.written().chain(unfinished).enumerate();
        let ends = written.filter_map(|(at, remark)| {
            let known = remark.read(cx);
            let At::Lines { lines, .. } = &known.at else {
                return None;
            };
            let writing = self.remarks.writing();
            if known.is_unfinished && writing.is_some_and(|made| made.read(cx).is_about(&remark)) {
                return None;
            }
            let (line, words) = (lines.1 - 1, known.words.replace('\n', " "));
            let is_unfinished = known.is_unfinished;
            let what = if is_unfinished {
                UNFINISHED
            } else {
                "Your note"
            };
            let remark = remark.downgrade();
            let end = h_flex()
                .id(("remark", at))
                .pressable(format!("{what}: {words}"), ink)
                .occlude()
                .min_w_0()
                .max_w(px(420.))
                .px_1p5()
                .gap_1()
                .rounded(corner(5.))
                .bg(ink.raised)
                .text_color(ink.text)
                .cursor_pointer()
                .child(icon(IconName::MessageSquareText, 12.).flex_shrink_0())
                .when(is_unfinished, |this| {
                    this.child(quiet(11.5, UNFINISHED, cx).flex_shrink_0())
                })
                .child(div().min_w_0().truncate().child(words))
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(remark) = remark.upgrade() {
                        write(this, remark, window, cx);
                    }
                }));
            Some((line, end.into_any_element()))
        });
        ends.collect()
    }
}
