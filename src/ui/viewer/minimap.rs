use super::FileTab;
use super::brackets::LARGEST;
use super::history::tint;
use super::text::Code;
use crate::theme::ink;
use crate::ui::parts::after;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::highlighter::{DiagnosticSeverity, HighlightTheme, SyntaxHighlighter};
use gpui_kit::component::input::{EditorState, Rope, RopeExt};
use gpui_kit::*;
use std::ops::Range;
use std::rc::Rc;
use std::time::Duration;

const WIDTH: f32 = 90.;
const LEFT: f32 = 5.;
const MARK: f32 = 3.;
const ROW: f64 = 2.;
const COLUMNS: usize = 2_000;
const TOGETHER: usize = 500;
const AFTER: Duration = Duration::from_millis(250);

struct Run {
    start: usize,
    end: usize,
    color: Hsla,
}

#[derive(Default)]
pub struct Minimap {
    lines: Vec<Vec<Run>>,
    held: Option<f64>,
    _drawing: Option<Task<()>>,
}

fn drawn(
    language: &str,
    text: &Rope,
    theme: &HighlightTheme,
    plain: Hsla,
    tab: usize,
) -> Vec<Vec<Run>> {
    let mut highlighter = SyntaxHighlighter::new(language);
    highlighter.update(None, text, None);
    let mut lines = Vec::with_capacity(text.lines_len());
    for start in (0..text.lines_len()).step_by(TOGETHER) {
        let last = (start + TOGETHER).min(text.lines_len()) - 1;
        let part = text.line_start_offset(start)..text.line_end_offset(last);
        let mut styles = highlighter.styles(&part, theme).into_iter().peekable();
        let (mut offset, mut column) = (part.start, 0);
        let mut line: Vec<Run> = Vec::new();
        for letter in text.slice(part).chars() {
            if letter == '\n' {
                lines.push(std::mem::take(&mut line));
                column = 0;
            } else {
                if !letter.is_whitespace() && column < COLUMNS {
                    while styles.next_if(|(range, _)| range.end <= offset).is_some() {}
                    let color = styles
                        .peek()
                        .filter(|(range, _)| range.start <= offset)
                        .and_then(|(_, style)| style.color)
                        .unwrap_or(plain);
                    match line.last_mut() {
                        Some(run) if run.end == column && run.color == color => run.end += 1,
                        _ => line.push(Run {
                            start: column,
                            end: column + 1,
                            color,
                        }),
                    }
                }
                column += if letter == '\t' {
                    tab - column % tab
                } else {
                    1
                };
            }
            offset += letter.len_utf8();
        }
        lines.push(line);
    }
    lines
}

#[derive(Clone)]
pub struct Sketch(Rc<Vec<Vec<Run>>>);

impl Sketch {
    pub fn new(language: &str, text: &str, cx: &App) -> Self {
        let theme = &cx.theme().highlight_theme;
        let lines = drawn(language, &Rope::from(text), theme, ink(cx).text, 2);
        Self(Rc::new(lines))
    }

    pub fn shown(&self) -> impl IntoElement {
        let lines = self.0.clone();
        canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                for (row, runs) in lines.iter().enumerate() {
                    for run in runs {
                        let end = run.end.min((WIDTH - LEFT) as usize);
                        if run.start < end {
                            let place =
                                point(px(LEFT + run.start as f32), px(row as f32 * ROW as f32));
                            window.paint_quad(fill(
                                Bounds::new(
                                    bounds.origin + place,
                                    size(px((end - run.start) as f32), px(ROW as f32)),
                                ),
                                run.color.opacity(0.6),
                            ));
                        }
                    }
                }
            },
        )
        .flex_shrink_0()
        .w(px(WIDTH))
        .h_full()
    }
}

#[derive(Clone, Copy)]
struct Place {
    line: f64,
    height: f64,
    scrolled: f64,
    scrolls: f64,
    whole: f64,
    tall: f64,
}

impl Place {
    fn new(content: f64, scrolled: f64, line: f64, height: f64) -> Self {
        Self {
            line,
            height,
            scrolled,
            scrolls: (content - height).max(0.),
            whole: content / line * ROW,
            tall: height / line * ROW,
        }
    }

    fn of(editor: &EditorState, height: f64) -> Option<Self> {
        Some(Self::new(
            editor.content_height_f64(),
            -editor.scroll_y_f64(),
            f64::from(f32::from(editor.line_height()?)),
            height,
        ))
    }

    fn part(&self) -> f64 {
        if self.scrolls > 0. {
            self.scrolled / self.scrolls
        } else {
            0.
        }
    }

    fn above(&self) -> f64 {
        (self.whole - self.height).max(0.) * self.part()
    }

    fn travel(&self) -> f64 {
        self.whole.min(self.height) - self.tall
    }

    fn top(&self) -> f64 {
        self.travel() * self.part()
    }

    fn pressed(mut self, y: f64) -> Self {
        if !(self.top()..self.top() + self.tall).contains(&y) {
            let wanted = (self.above() + y) / ROW * self.line - self.height / 2.;
            self.scrolled = wanted.clamp(0., self.scrolls);
        }
        self
    }

    fn dragged(mut self, y: f64, held: f64) -> Self {
        if self.scrolls > 0. {
            self.scrolled = ((y - held) / self.travel()).clamp(0., 1.) * self.scrolls;
        }
        self
    }
}

impl FileTab {
    pub(super) fn draw_minimap(&mut self, cx: &mut Context<Self>) {
        let on = self.settings(cx).minimap;
        let (theme, plain) = (cx.theme().highlight_theme.clone(), ink(cx).text);
        let Some(code) = self.code_mut() else {
            return;
        };
        let text = code.editor.read(cx).text().clone();
        if !on || text.len() > LARGEST {
            code.minimap = Minimap::default();
            return;
        }
        let (language, tab) = (code.language, code.indent.width);
        let pause = cx.background_executor().timer(AFTER);
        let drawing = cx.background_spawn(async move {
            pause.await;
            drawn(language, &text, &theme, plain, tab)
        });
        code.minimap._drawing = Some(after(drawing, cx, |this, lines, cx| {
            if let Some(code) = this.code_mut() {
                code.minimap.lines = lines;
                cx.notify();
            }
        }));
    }

    fn hold_minimap(&mut self, y: f64, height: f64, cx: &mut Context<Self>) {
        if let Some(code) = self.code_mut()
            && let Some(place) = Place::of(code.editor.read(cx), height)
        {
            let place = place.pressed(y);
            code.minimap.held = Some(y - place.top());
            scroll(code, place, cx);
        }
    }

    fn drag_minimap(&mut self, y: f64, height: f64, cx: &mut Context<Self>) {
        if let Some(code) = self.code_mut()
            && let Some(held) = code.minimap.held
            && let Some(place) = Place::of(code.editor.read(cx), height)
        {
            scroll(code, place.dragged(y, held), cx);
        }
    }

    pub(super) fn minimap_width(&self) -> Pixels {
        let is_shown = self
            .code()
            .is_some_and(|code| !code.minimap.lines.is_empty());
        px(if is_shown { WIDTH } else { 0. })
    }

    pub(super) fn minimap(&self, code: &Code, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        if code.minimap.lines.is_empty() {
            return None;
        }
        let this = cx.entity();
        Some(
            canvas(
                |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::BlockMouse),
                move |bounds, hitbox, window, cx| {
                    paint(this.read(cx), bounds, window, cx);
                    let height = f64::from(f32::from(bounds.size.height));
                    let along =
                        move |at: Point<Pixels>| f64::from(f32::from(at.y - bounds.origin.y));
                    let (file, over) = (this.clone(), hitbox.clone());
                    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                        if phase.bubble()
                            && event.button == MouseButton::Left
                            && over.is_hovered(window)
                        {
                            file.update(cx, |file, cx| {
                                file.hold_minimap(along(event.position), height, cx);
                            });
                        }
                    });
                    let file = this.clone();
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                        if phase.bubble() && event.dragging() {
                            file.update(cx, |file, cx| {
                                file.drag_minimap(along(event.position), height, cx);
                            });
                        }
                    });
                    let file = this.clone();
                    window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                        if phase.bubble() {
                            file.update(cx, |file, cx| {
                                if let Some(code) = file.code_mut()
                                    && code.minimap.held.take().is_some()
                                {
                                    cx.notify();
                                }
                            });
                        }
                    });
                    window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                        if phase.bubble() && hitbox.is_hovered(window) {
                            this.update(cx, |file, cx| {
                                if let Some(editor) = file.editor() {
                                    editor.update(cx, |editor, cx| {
                                        let turned = event.delta.pixel_delta(px(20.)).y;
                                        editor.scroll_by_y_f64(f64::from(f32::from(turned)), cx);
                                    });
                                }
                            });
                        }
                    });
                },
            )
            .flex_shrink_0()
            .w(px(WIDTH))
            .h_full(),
        )
    }
}

fn scroll(code: &Code, place: Place, cx: &mut App) {
    code.editor.update(cx, |editor, cx| {
        editor.set_scroll_y_f64(-place.scrolled, cx);
    });
}

fn paint(file: &FileTab, bounds: Bounds<Pixels>, window: &mut Window, cx: &App) {
    let Some(code) = file.code() else {
        return;
    };
    let editor = code.editor.read(cx);
    let height = f64::from(f32::from(bounds.size.height));
    let Some(place) = Place::of(editor, height) else {
        return;
    };
    let (ink, map, text) = (ink(cx), editor.display_map(), editor.text());
    let above = place.above();
    let first = (above / ROW).ceil() as usize;
    let last = (((above + height) / ROW) as usize).min(map.display_row_count());
    if first >= last {
        return;
    }
    let block = |rows: Range<usize>, from: f32, to: f32, color: Hsla| {
        let top = px((rows.start as f64 * ROW - above) as f32);
        fill(
            Bounds::new(
                bounds.origin + point(px(from), top),
                size(px(to - from), px((rows.len() as f64 * ROW) as f32)),
            ),
            color,
        )
    };
    let lines = map.display_row_to_buffer_line(first)..map.display_row_to_buffer_line(last - 1) + 1;
    for hunk in &code.history.hunks {
        let end = hunk.new.end.max(hunk.new.start + 1).min(lines.end);
        let start = hunk.new.start.max(lines.start);
        if start < end {
            let rows =
                map.buffer_line_to_display_row(start)..map.buffer_line_to_display_row(end - 1) + 1;
            window.paint_quad(block(rows, 0., MARK, tint(hunk, ink)));
        }
    }
    for problem in editor.diagnostics().into_iter().flat_map(|set| set.iter()) {
        let color = match problem.diagnostic.severity {
            DiagnosticSeverity::Error => ink.danger,
            DiagnosticSeverity::Warning => ink.warning,
            _ => continue,
        };
        let line = problem.diagnostic.range.start.line as usize;
        if lines.contains(&line) {
            let row = map.buffer_line_to_display_row(line);
            window.paint_quad(block(row..row + 1, LEFT, WIDTH, color.opacity(0.45)));
        }
    }
    let wrapped = map.wrap_row_count() > map.buffer_line_count();
    window.paint_layer(bounds, |window| {
        for row in first..last {
            let line = map.display_row_to_buffer_line(row);
            let Some(runs) = code.minimap.lines.get(line) else {
                break;
            };
            let before = if wrapped {
                let start = map.display_row_column_to_offset(row, 0);
                text.offset_to_char_index(start)
                    - text.offset_to_char_index(text.line_start_offset(line))
            } else {
                0
            };
            for run in runs {
                let from = LEFT + run.start.saturating_sub(before) as f32;
                let to = (LEFT + run.end.saturating_sub(before) as f32).min(WIDTH);
                if from >= WIDTH {
                    break;
                }
                if from < to {
                    window.paint_quad(block(row..row + 1, from, to, run.color.opacity(0.6)));
                }
            }
        }
    });
    if place.scrolls > 0. {
        let slider = Bounds::new(
            bounds.origin + point(px(0.), px(place.top() as f32)),
            size(bounds.size.width, px(place.tall as f32)),
        );
        let held = code.minimap.held.is_some();
        window.paint_quad(fill(slider, if held { ink.selection } else { ink.soft }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    fn drawn(language: &str, text: &str) -> Vec<Vec<Run>> {
        let theme = HighlightTheme::default_dark();
        super::drawn(language, &Rope::from(text), &theme, white(), 4)
    }

    #[test]
    fn a_line_is_drawn_word_by_word_in_the_colours_of_its_text() {
        let lines = drawn("rust", "fn a() {\n\t\"b c\"\n\n}");
        let spans = |line: &[Run]| {
            line.iter()
                .map(|run| (run.start, run.end))
                .collect::<Vec<_>>()
        };
        assert_eq!(lines.len(), 4);
        assert_eq!(spans(&lines[0])[0], (0, 2));
        assert_eq!(spans(&lines[1]), [(4, 6), (7, 9)]);
        assert_ne!(lines[0][0].color, lines[1][0].color);
        assert!(lines[2].is_empty());
        assert_eq!(drawn("no such language", "a b")[0][1].color, white());
    }

    #[test]
    fn kotlin_is_drawn_in_its_own_colours() {
        let line = &drawn("kotlin", "fun a() = \"b\" // c")[0];
        let color = |at| {
            line.iter()
                .find(|run| (run.start..run.end).contains(&at))
                .unwrap()
                .color
        };
        let (keyword, string, comment) = (color(0), color(11), color(14));
        assert!(
            [keyword, string, comment]
                .iter()
                .all(|&color| color != white())
        );
        assert!(keyword != string && string != comment && comment != keyword);
    }
    #[test]
    fn the_part_in_view_moves_with_the_text_and_the_pointer() {
        let place = |scrolled| Place::new(100_000., scrolled, 20., 800.);
        assert_eq!((place(0.).above(), place(0.).top()), (0., 0.));
        let end = place(99_200.);
        assert_eq!(end.above(), 9_200.);
        assert_eq!(end.top() + end.tall, 800.);
        let half = place(49_600.);
        let shown = half.scrolled / half.line * ROW - half.above();
        assert!((shown - half.top()).abs() < 1e-6);
        let pressed = place(0.).pressed(400.);
        assert_eq!(pressed.scrolled, 200. * 20. - 400.);
        let held = 400. - pressed.top();
        assert!((pressed.dragged(400., held).scrolled - pressed.scrolled).abs() < 1e-6);
        assert_eq!(pressed.dragged(5_000., held).scrolled, 99_200.);
        assert_eq!(pressed.dragged(-5_000., held).scrolled, 0.);
        let short = Place::new(300., 0., 20., 800.);
        assert_eq!((short.top(), short.pressed(700.).scrolled), (0., 0.));
        assert_eq!(short.dragged(700., 0.).scrolled, 0.);
    }
}
