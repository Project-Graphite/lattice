use super::{GridSize, Terminal};
use crate::theme::{Ink, ink, mono};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::color::Colors;
use alacritty_terminal::term::{TermMode, point_to_viewport};
use alacritty_terminal::vte::ansi::{Color, CursorShape, NamedColor, Rgb};
use gpui_kit::*;

pub struct TerminalElement {
    terminal: Entity<Terminal>,
}

struct Block {
    row: usize,
    columns: std::ops::Range<usize>,
    color: Hsla,
}

struct Cursor {
    bounds: Bounds<Pixels>,
    shape: CursorShape,
    text: Option<ShapedLine>,
}

pub struct Frame {
    origin: Point<Pixels>,
    cell: Size<Pixels>,
    font_size: Pixels,
    blocks: Vec<Block>,
    stretches: Vec<Stretch>,
    cursor: Option<Cursor>,
    marked: Option<(Point<Pixels>, ShapedLine)>,
    thumb: Option<Bounds<Pixels>>,
}

struct Style {
    fg: Hsla,
    bg: Option<Hsla>,
}

struct Stretch {
    row: usize,
    column: usize,
    next: usize,
    text: String,
    runs: Vec<TextRun>,
    drawn: Flags,
}

pub fn indexed_color(index: usize, ink: &Ink) -> Hsla {
    match index {
        0..16 => ink.ansi[index],
        16..232 => {
            let channel = |step: usize| match step {
                0 => 0,
                step => 55 + 40 * step as u32,
            };
            let index = index - 16;
            rgb(channel(index / 36) << 16 | channel(index / 6 % 6) << 8 | channel(index % 6)).into()
        }
        232..256 => rgb((8 + 10 * (index as u32 - 232)) * 0x010101).into(),
        _ if index == NamedColor::Background as usize => ink.background,
        _ if index == NamedColor::DimForeground as usize => ink.muted,
        _ if (NamedColor::DimBlack as usize..=NamedColor::DimWhite as usize).contains(&index) => {
            ink.ansi[index - NamedColor::DimBlack as usize].opacity(0.7)
        }
        _ => ink.text,
    }
}

fn solid(color: Rgb) -> Hsla {
    rgb((color.r as u32) << 16 | (color.g as u32) << 8 | color.b as u32).into()
}

fn resolve(color: Color, colors: &Colors, ink: &Ink) -> Hsla {
    let index = match color {
        Color::Spec(color) => return solid(color),
        Color::Named(name) => name as usize,
        Color::Indexed(index) => index as usize,
    };
    colors[index].map_or_else(|| indexed_color(index, ink), solid)
}

fn style(cell: &Cell, colors: &Colors, ink: &Ink) -> Style {
    let mut fg = resolve(cell.fg, colors, ink);
    let mut bg =
        (cell.bg != Color::Named(NamedColor::Background)).then(|| resolve(cell.bg, colors, ink));
    if cell.flags.contains(Flags::INVERSE) {
        let background = bg.unwrap_or(ink.background);
        bg = Some(fg);
        fg = background;
    }
    if cell.flags.contains(Flags::DIM) {
        fg = fg.opacity(0.65);
    }
    if cell.flags.contains(Flags::HIDDEN) {
        fg = fg.opacity(0.);
    }
    Style { fg, bg }
}

fn drawn(flags: Flags, linked: bool) -> Flags {
    let mut drawn = flags & (Flags::BOLD_ITALIC | Flags::UNDERCURL | Flags::STRIKEOUT);
    drawn.set(
        Flags::UNDERLINE,
        linked || flags.intersects(Flags::ALL_UNDERLINES),
    );
    drawn
}

fn run(family: &SharedString, drawn: Flags, color: Hsla, len: usize) -> TextRun {
    TextRun {
        len,
        font: Font {
            weight: if drawn.contains(Flags::BOLD) {
                FontWeight::BOLD
            } else {
                FontWeight::NORMAL
            },
            style: if drawn.contains(Flags::ITALIC) {
                FontStyle::Italic
            } else {
                FontStyle::Normal
            },
            ..font(family.clone())
        },
        color,
        background_color: None,
        underline: drawn.contains(Flags::UNDERLINE).then(|| UnderlineStyle {
            thickness: px(1.),
            color: Some(color),
            wavy: drawn.contains(Flags::UNDERCURL),
        }),
        strikethrough: drawn
            .contains(Flags::STRIKEOUT)
            .then(|| StrikethroughStyle {
                thickness: px(1.),
                color: Some(color),
            }),
    }
}

impl TerminalElement {
    pub fn new(terminal: Entity<Terminal>) -> Self {
        Self { terminal }
    }
}

impl Element for TerminalElement {
    type RequestLayoutState = ();
    type PrepaintState = Frame;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let layout = window.request_layout(
            gpui_kit::Style {
                size: Size::full(),
                ..Default::default()
            },
            [],
            cx,
        );
        (layout, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Frame {
        let ink = ink(cx);
        let terminal = self.terminal.read(cx);
        let (font_size, row) = (terminal.font_size, 1.08 * terminal.line_spacing.max(1.));
        let text = window.text_system().clone();
        let family = mono(cx);
        let font_id = text.resolve_font(&font(family.clone()));
        let cell = size(
            text.ch_advance(font_id, font_size)
                .unwrap_or(font_size * 0.6),
            window.pixel_snap(
                (text.ascent(font_id, font_size) + text.descent(font_id, font_size).abs()) * row,
            ),
        );
        let grid = GridSize {
            columns: ((bounds.size.width / cell.width) as usize).max(2),
            lines: ((bounds.size.height / cell.height) as usize).max(1),
            cell,
        };
        self.terminal.update(cx, |terminal, _| {
            terminal.bounds = bounds;
            terminal.resize(grid);
        });

        let terminal = self.terminal.read(cx);
        let focused = terminal.focus.is_focused(window);
        let term = terminal.term.lock();
        let content = term.renderable_content();
        let offset = content.display_offset;
        let mut blocks: Vec<Block> = Vec::new();
        let mut stretches = Vec::new();
        let mut pending: Option<Stretch> = None;
        let first = -(offset as i32);
        let chosen = terminal.chosen_cells(&term);
        let mut matches = terminal
            .finder
            .as_ref()
            .map(|finder| finder.shown(term.history_size(), first..first + grid.lines as i32))
            .unwrap_or_default()
            .into_iter()
            .peekable();
        let at = |row: usize, column: usize| {
            bounds.origin + point(cell.width * column as f32, cell.height * row as f32)
        };
        for item in content.display_iter {
            let Some(place) = point_to_viewport(offset, item.point) else {
                continue;
            };
            if place.line >= grid.lines {
                break;
            }
            let (row, column) = (place.line, place.column.0);
            let current = item.cell;
            if current.flags.contains(Flags::WIDE_CHAR_SPACER) {
                continue;
            }
            let width = if current.flags.contains(Flags::WIDE_CHAR) {
                2
            } else {
                1
            };
            let mut look = style(current, content.colors, ink);
            if content
                .selection
                .is_some_and(|selection| selection.contains(item.point))
                || chosen.iter().any(|(line, columns)| {
                    *line == item.point.line && columns.contains(&item.point.column.0)
                })
            {
                look.bg = Some(ink.selection);
            } else {
                while matches
                    .next_if(|(_, found)| *found.end() < item.point)
                    .is_some()
                {}
                if let Some((current, found)) = matches.peek()
                    && found.contains(&item.point)
                {
                    look.bg = Some(if *current {
                        ink.warning.opacity(0.5)
                    } else {
                        ink.selection
                    });
                }
            }
            if let Some(color) = look.bg {
                match blocks.last_mut() {
                    Some(last)
                        if last.row == row && last.columns.end == column && last.color == color =>
                    {
                        last.columns.end += width;
                    }
                    _ => blocks.push(Block {
                        row,
                        columns: column..column + width,
                        color,
                    }),
                }
            }
            let decorated = current
                .flags
                .intersects(Flags::ALL_UNDERLINES | Flags::STRIKEOUT);
            if (current.c == ' ' && !decorated) || current.c == '\0' || current.c == '\t' {
                continue;
            }
            let linked = terminal
                .hovered_link
                .as_ref()
                .is_some_and(|(start, end, _)| (*start..=*end).contains(&item.point));
            let mut len = current.c.len_utf8();
            let extends = width == 1
                && pending
                    .as_ref()
                    .is_some_and(|ready| ready.row == row && ready.next == column);
            if !extends {
                stretches.extend(pending.take());
            }
            let ready = pending.get_or_insert_with(|| Stretch {
                row,
                column,
                next: column,
                text: String::new(),
                runs: Vec::new(),
                drawn: Flags::empty(),
            });
            ready.text.push(current.c);
            let combining = current.zerowidth();
            for &mark in combining.into_iter().flatten() {
                ready.text.push(mark);
                len += mark.len_utf8();
            }
            let drawn = drawn(current.flags, linked);
            match ready.runs.last_mut() {
                Some(last) if ready.drawn == drawn && last.color == look.fg => last.len += len,
                _ => ready.runs.push(run(&family, drawn, look.fg, len)),
            }
            ready.drawn = drawn;
            ready.next = column + width;
            if width == 2 || combining.is_some() {
                stretches.extend(pending.take());
            }
        }
        stretches.extend(pending.take());

        let shown = content.mode.contains(TermMode::SHOW_CURSOR) && terminal.exit_code.is_none();
        let place =
            point_to_viewport(offset, content.cursor.point).filter(|at| at.line < grid.lines);
        let cursor = place
            .filter(|_| shown && content.cursor.shape != CursorShape::Hidden)
            .map(|place| {
                let under = &term.grid()[content.cursor.point];
                let wide = under.flags.contains(Flags::WIDE_CHAR);
                let shape = if focused {
                    content.cursor.shape
                } else {
                    CursorShape::HollowBlock
                };
                Cursor {
                    bounds: Bounds::new(
                        at(place.line, place.column.0),
                        size(cell.width * if wide { 2. } else { 1. }, cell.height),
                    ),
                    shape,
                    text: (shape == CursorShape::Block && under.c != ' ').then(|| {
                        text.shape_line(
                            under.c.to_string().into(),
                            font_size,
                            &[run(
                                &family,
                                drawn(under.flags, false),
                                ink.background,
                                under.c.len_utf8(),
                            )],
                            None,
                        )
                    }),
                }
            });
        let marked = terminal.marked.as_ref().zip(place).map(|(marked, place)| {
            let line = text.shape_line(
                marked.clone().into(),
                font_size,
                &[TextRun {
                    background_color: Some(ink.overlay),
                    ..run(&family, Flags::UNDERLINE, ink.text, marked.len())
                }],
                None,
            );
            (at(place.line, place.column.0), line)
        });
        let history = term.history_size();
        let thumb = (offset > 0).then(|| {
            let total = (history + grid.lines) as f32;
            let height = (bounds.size.height * (grid.lines as f32 / total)).max(px(24.));
            let top = (bounds.size.height - height) * (1. - offset as f32 / history as f32);
            Bounds::new(
                point(bounds.right() + px(4.), bounds.top() + top),
                size(px(4.), height),
            )
        });
        Frame {
            origin: bounds.origin,
            cell,
            font_size,
            blocks,
            stretches,
            cursor,
            marked,
            thumb,
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        frame: &mut Frame,
        window: &mut Window,
        cx: &mut App,
    ) {
        let ink = ink(cx);
        let focus = self.terminal.read(cx).focus.clone();
        window.handle_input(
            &focus,
            ElementInputHandler::new(bounds, self.terminal.clone()),
            cx,
        );
        let (origin, cell) = (frame.origin, frame.cell);
        let at = |row: usize, column: usize| {
            origin + point(cell.width * column as f32, cell.height * row as f32)
        };
        for block in &frame.blocks {
            window.paint_quad(fill(
                Bounds::new(
                    at(block.row, block.columns.start),
                    size(cell.width * block.columns.len() as f32, cell.height),
                ),
                block.color,
            ));
        }
        let paint = |line: &ShapedLine, origin, window: &mut Window, cx: &mut App| {
            let _ = line.paint_background(origin, cell.height, TextAlign::Left, None, window, cx);
            let _ = line.paint(origin, cell.height, TextAlign::Left, None, window, cx);
        };
        let text = window.text_system().clone();
        for one in &frame.stretches {
            let words = one.text.clone().into();
            let line = text.shape_line(words, frame.font_size, &one.runs, Some(cell.width));
            paint(&line, at(one.row, one.column), window, cx);
        }
        if let Some(cursor) = &frame.cursor {
            let body = match cursor.shape {
                CursorShape::Beam => Bounds::new(cursor.bounds.origin, size(px(2.), cell.height)),
                CursorShape::Underline => Bounds::new(
                    cursor.bounds.origin + point(px(0.), cell.height - px(2.)),
                    size(cursor.bounds.size.width, px(2.)),
                ),
                _ => cursor.bounds,
            };
            if cursor.shape == CursorShape::HollowBlock {
                window.paint_quad(outline(body, ink.muted, BorderStyle::Solid));
            } else {
                window.paint_quad(fill(body, ink.text));
            }
            if let Some(line) = &cursor.text {
                paint(line, cursor.bounds.origin, window, cx);
            }
        }
        if let Some((origin, line)) = &frame.marked {
            paint(line, *origin, window, cx);
        }
        if let Some(thumb) = frame.thumb {
            window.paint_quad(fill(thumb, ink.outline_strong).corner_radii(px(2.)));
        }
        let terminal = self.terminal.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
            if phase.bubble() {
                terminal.update(cx, |terminal, cx| terminal.mouse_move(event, cx));
            }
        });
        let terminal = self.terminal.clone();
        window.on_mouse_event(move |event: &MouseUpEvent, phase, _, cx| {
            if phase.bubble() && {
                let terminal = terminal.read(cx);
                terminal.selecting || terminal.pressed.is_some()
            } {
                terminal.update(cx, |terminal, cx| terminal.mouse_up(event, cx));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn the_colour_cube_and_the_grey_ramp_match_xterm() {
        let dark = &crate::theme::dark();
        assert_eq!(indexed_color(16, dark), rgb(0x000000).into());
        assert_eq!(indexed_color(196, dark), rgb(0xFF0000).into());
        assert_eq!(indexed_color(231, dark), rgb(0xFFFFFF).into());
        assert_eq!(indexed_color(232, dark), rgb(0x080808).into());
        assert_eq!(indexed_color(255, dark), rgb(0xEEEEEE).into());
    }
}
