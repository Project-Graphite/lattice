use super::FileTab;
use super::lines;
use super::text::{self, Code};
use crate::theme::{MONO_FONT, ink};
use crate::ui::Hub;
use crate::ui::debugger::{Debugger, DebuggerEvent};
use gpui_kit::component::Sizable;
use gpui_kit::component::input::{
    EditorState, GutterColumn, Input, InputEvent, InputHitArea, InputState, LineDecoration,
    LineDecorationCollection, LineDecorationProvider,
};
use gpui_kit::*;
use std::cell::Cell;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Instant;

struct Marks {
    debugger: Entity<Debugger>,
    path: PathBuf,
    hovered: Rc<Cell<Option<usize>>>,
}

impl LineDecorationProvider for Marks {
    fn line_decorations(&self, _: Range<usize>, cx: &App) -> Vec<LineDecoration> {
        self.debugger
            .read(cx)
            .decorations(&self.path, self.hovered.get(), cx)
    }

    fn has_gutter_icons(&self) -> bool {
        true
    }
}

pub struct Breakpoints {
    debugger: Entity<Debugger>,
    lines: LineDecorationCollection,
    hovered: Rc<Cell<Option<usize>>>,
    asking: Option<(usize, Entity<InputState>, Subscription)>,
    before: SharedString,
    _marks: Subscription,
}

impl Breakpoints {
    pub fn new(
        hub: &Entity<Hub>,
        path: PathBuf,
        editor: &Entity<EditorState>,
        cx: &mut Context<FileTab>,
    ) -> Self {
        let debugger = Debugger::of(hub, cx);
        let hovered = Rc::default();
        let marks = Rc::new(Marks {
            debugger: debugger.clone(),
            path,
            hovered: Rc::clone(&hovered),
        });
        let on = hub.read(cx).on("debug");
        let (lines, before) = editor.update(cx, |editor, cx| {
            (
                editor.create_line_decorations_collection(marks, cx),
                editor.value(),
            )
        });
        if !on {
            lines.clear(cx);
        }
        Self {
            _marks: cx.subscribe(&debugger, |_, _, event, cx| {
                if matches!(event, DebuggerEvent::Marks) {
                    cx.notify();
                }
            }),
            debugger,
            lines,
            hovered,
            asking: None,
            before,
        }
    }
}

impl FileTab {
    pub(super) fn show_breakpoints(&mut self, cx: &mut Context<Self>) {
        let on = self.hub.read(cx).on("debug");
        let path = self.path.clone();
        let Some(code) = self.code_mut() else {
            return;
        };
        let points = &mut code.breakpoints;
        if on {
            let marks = Marks {
                debugger: points.debugger.clone(),
                path,
                hovered: points.hovered.clone(),
            };
            points.lines.set_provider(Rc::new(marks), cx);
        } else {
            points.asking = None;
            points.lines.clear(cx);
        }
    }

    pub(super) fn follow_lines(&mut self, cx: &mut Context<Self>) {
        let path = self.path.clone();
        let Some(code) = self.code_mut() else {
            return;
        };
        let text = code.editor.read(cx).value();
        let before = std::mem::replace(&mut code.breakpoints.before, text.clone());
        let debugger = code.breakpoints.debugger.clone();
        if debugger.read(cx).breakpoints(&path, cx).is_empty() {
            return;
        }
        let hunks = lines::hunks_until(&before, &text, Some(Instant::now() + text::FOLLOWING));
        debugger.update(cx, |debugger, cx| {
            debugger.follow(&path, |line| lines::moved(&hunks, line), cx);
        });
    }

    fn breakpoint_line(&self, position: Point<Pixels>, cx: &App) -> Option<usize> {
        let hit = self.code()?.editor.read(cx).hit_test(position)?;
        let beside = matches!(
            hit.area,
            InputHitArea::Gutter {
                column: Some(GutterColumn::Icons),
                ..
            }
        );
        hit.row.filter(|_| beside)
    }

    pub(super) fn clicked_breakpoint(
        &mut self,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> bool {
        let line = self.breakpoint_line(position, cx);
        if let Some(line) = line {
            self.toggle_breakpoint(line, cx);
        }
        line.is_some()
    }

    pub(super) fn point_at_gutter(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let line = self.breakpoint_line(position, cx);
        if let Some(code) = self.code()
            && code.breakpoints.hovered.replace(line) != line
        {
            cx.notify();
        }
    }

    fn toggle_breakpoint(&mut self, line: usize, cx: &mut Context<Self>) {
        if let Some(code) = self.code() {
            code.breakpoints
                .debugger
                .clone()
                .update(cx, |debugger, cx| debugger.toggle(&self.path, line, cx));
        }
    }

    pub(super) fn toggle_breakpoint_here(&mut self, cx: &mut Context<Self>) {
        if let Some(editor) = self.editor() {
            let line = editor.read(cx).cursor_position().line;
            self.toggle_breakpoint(line as usize, cx);
        }
    }

    pub(super) fn ask_condition(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let path = self.path.clone();
        let Some(code) = self.code_mut() else {
            return;
        };
        let line = code.editor.read(cx).cursor_position().line as usize;
        let debugger = code.breakpoints.debugger.clone();
        let known = debugger
            .read(cx)
            .breakpoints(&path, cx)
            .iter()
            .find(|known| known.line == line)
            .and_then(|known| known.condition.clone())
            .unwrap_or_default();
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(known)
                .placeholder("Pause only when this is true, such as count > 3")
        });
        let answering =
            cx.subscribe_in(
                &input,
                window,
                move |this, input, event, window, cx| match event {
                    InputEvent::PressEnter { .. } => {
                        let condition = input.read(cx).value();
                        debugger.update(cx, |debugger, cx| {
                            debugger.set_condition(&path, line, &condition, cx);
                        });
                        this.close_condition(window, cx);
                    }
                    InputEvent::Blur => {
                        if let Some(code) = this.code_mut() {
                            code.breakpoints.asking = None;
                            cx.notify();
                        }
                    }
                    _ => {}
                },
            );
        input.update(cx, |input, cx| input.focus(window, cx));
        code.breakpoints.asking = Some((line, input, answering));
        cx.notify();
    }

    pub(super) fn close_condition(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let closed = self
            .code_mut()
            .is_some_and(|code| code.breakpoints.asking.take().is_some());
        if closed {
            self.focus(window, cx);
            cx.notify();
        }
        closed
    }

    pub(super) fn paused_strip(&self, code: &Code, cx: &App) -> Option<impl IntoElement + use<>> {
        let (line, color) = code
            .breakpoints
            .debugger
            .read(cx)
            .paused_line(&self.path, cx)?;
        let editor = code.editor.clone();
        Some(
            canvas(
                |_, _, _| (),
                move |area, _, window, cx| {
                    if let Some(row) = editor.read(cx).row_bounds(line) {
                        window.paint_quad(fill(row.intersect(&area), color.opacity(0.16)));
                    }
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
    }

    pub(super) fn condition_popover(&self, code: &Code, cx: &App) -> Option<Div> {
        let (line, input, _) = code.breakpoints.asking.as_ref()?;
        let top = code.editor.read(cx).row_bounds(*line)?.bottom() - code.area.get().origin.y;
        let ink = ink(cx);
        Some(
            div()
                .absolute()
                .top(top)
                .left(px(48.))
                .right(px(24.))
                .occlude()
                .rounded(px(8.))
                .border_1()
                .border_color(ink.outline_strong)
                .bg(ink.overlay)
                .shadow_lg()
                .p_1()
                .font_family(MONO_FONT)
                .child(Input::new(input).small().appearance(false)),
        )
    }
}
