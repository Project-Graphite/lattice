use super::brackets::Brackets;
use super::commands::*;
use super::edit::{self, Change, Selections};
use super::format::{Indent, Shape, language};
use super::history::History;
use super::language::{self, Language, Offered};
use super::lines;
use super::minimap::Minimap;
use super::preview::{Preview, Rich};
use super::review::Reviewing;
use super::safety::Stamp;
use super::{Body, By, Conflict, FileEvent, FileTab, Loaded, Shown};
use crate::direct::Until;
use crate::settings::EditorSettings;
use crate::theme::{Ink, corner, ink};
use crate::ui::parts::Pressed;
use crate::ui::web;
use crate::ui::workspace::{AddToMessage, AskAgent, OpenSelected};
use gpui_kit::component::diff::DiffState;
use gpui_kit::component::input::{
    Editor, EditorState, InputEvent, Position, RangeDecoration, RangeDecorationCollection,
    RangeDecorationStyle, Rope, RopeExt, TabSize,
};
use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::component::{ActiveTheme, Theme, h_flex};
use gpui_kit::*;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::ops::Range;
use std::rc::Rc;
use std::time::{Duration, Instant};

const STICKY_LINES: usize = 5;
pub const FOLLOWING: Duration = Duration::from_millis(50);

pub struct Code {
    pub editor: Entity<EditorState>,
    pub saved: Rope,
    pub shape: Shape,
    pub rules: super::Rules,
    pub stamp: Stamp,
    pub writing: bool,
    pub save_again: Option<By>,
    pub holds: Vec<Until>,
    pub cannot_save: Option<SharedString>,
    pub told_failure: bool,
    pub autosaved: bool,
    pub picked: Vec<Range<usize>>,
    pub grown: Vec<Selections>,
    pub disk: super::safety::Disk,
    pub converted: bool,
    pub chosen: bool,
    pub tidied: Option<String>,
    pub drafting: Option<Task<()>>,
    pub comparing: Option<Entity<DiffState>>,
    pub preview: Option<Preview>,
    pub history: History,
    pub review: Reviewing,
    pub language: &'static str,
    pub help: Entity<Language>,
    pub indent: Indent,
    pub finds: RangeDecorationCollection,
    brackets: RangeDecorationCollection,
    pub colours: Brackets,
    pub minimap: Minimap,
    cursor: usize,
    selected: Range<usize>,
    pressed: bool,
    followed: usize,
    pub area: Rc<Cell<Bounds<Pixels>>>,
    _changes: [Subscription; 3],
    _page: Option<Subscription>,
}

impl Code {
    pub fn in_git(&self) -> bool {
        self.history.base.is_some()
    }

    pub fn open_change(&self, text: &str) -> Option<((usize, usize), String)> {
        let hunk = self.history.hunks.get(self.history.open?)?;
        let marked = |mark: char, text: &str, lines: Range<usize>| {
            lines::split(text)[lines]
                .iter()
                .map(|line| format!("{mark}{}\n", line.trim_end()))
                .collect::<String>()
        };
        Some((
            (hunk.new.start + 1, hunk.new.end.max(hunk.new.start + 1)),
            marked('-', self.history.base.as_ref()?, hunk.old.clone())
                + &marked('+', text, hunk.new.clone()),
        ))
    }
}

pub fn new_editor(
    text: String,
    language: &'static str,
    window: &mut Window,
    cx: &mut App,
) -> Entity<EditorState> {
    cx.new(|cx| {
        EditorState::new(window, cx)
            .language(language)
            .searchable(false)
            .default_value(text)
    })
}

pub fn apply(
    editor: &Entity<EditorState>,
    settings: &EditorSettings,
    window: &mut Window,
    cx: &mut App,
) {
    editor.update(cx, |editor, cx| {
        editor.set_soft_wrap(settings.word_wrap, window, cx);
        editor.set_show_whitespaces(settings.whitespace, window, cx);
        editor.set_indent_guides(settings.indent_guides, window, cx);
        editor.set_line_number(settings.line_numbers, window, cx);
        editor.set_auto_close(settings.auto_close, window, cx);
    });
}

pub fn line_end(
    editor: &EditorState,
    area: Bounds<Pixels>,
    line: usize,
    hinted: Pixels,
    ink: &Ink,
) -> Option<Div> {
    let end = editor.text().line_end_offset(line);
    let at = editor.range_to_bounds(&(end..end))?;
    let top = at.origin.y - area.origin.y;
    if top < px(0.) || top + at.size.height > area.size.height {
        return None;
    }
    Some(
        h_flex()
            .absolute()
            .top(top)
            .left(at.origin.x - area.origin.x + hinted + px(32.))
            .right(px(16.))
            .h(at.size.height)
            .gap_4()
            .overflow_hidden()
            .text_size(px(11.5))
            .text_color(ink.faint),
    )
}

pub fn set_indent(editor: &Entity<EditorState>, indent: Indent, cx: &mut Context<FileTab>) {
    editor.update(cx, |editor, cx| {
        editor.set_tab_size(
            TabSize {
                tab_size: indent.width,
                hard_tabs: indent.tabs,
            },
            cx,
        );
    });
}

pub fn apply_change(
    editor: &Entity<EditorState>,
    change: Change,
    window: &mut Window,
    cx: &mut App,
) {
    editor.update(cx, |editor, cx| {
        editor.begin_undo_group();
        editor.set_selected_range(change.range, cx);
        editor.replace(change.text, window, cx);
        editor.set_selections(change.selections, cx);
        editor.end_undo_group();
    });
}

pub fn replace_text(editor: &Entity<EditorState>, text: &str, window: &mut Window, cx: &mut App) {
    let state = editor.read(cx);
    let old = state.value();
    let scroll = state.scroll_offset();
    let folded: Vec<usize> = state
        .display_map()
        .folded_ranges()
        .iter()
        .map(|fold| fold.start_line)
        .collect();
    let Some(change) = edit::difference(&old, text, Vec::new()) else {
        return;
    };
    let hunks = lines::hunks_until(&old, text, Some(Instant::now() + FOLLOWING));
    let place = |offset| {
        let at = state.text().offset_to_position(offset);
        Position::new(lines::moved(&hunks, at.line as usize) as u32, at.character)
    };
    let places = state
        .selections()
        .into_iter()
        .map(|(range, reversed)| (place(range.start), place(range.end), reversed))
        .collect::<Vec<_>>();
    apply_change(editor, change, window, cx);
    editor.update(cx, |editor, cx| {
        let selections = places
            .iter()
            .map(|(start, end, reversed)| {
                let offset = |at| editor.text().position_to_offset(at);
                (offset(start)..offset(end), *reversed)
            })
            .collect();
        editor.set_selections(selections, cx);
        for line in folded {
            editor.set_folded(lines::moved(&hunks, line), true, cx);
        }
        editor.set_scroll_offset(scroll, cx);
    });
}

pub fn centre_cursor(editor: &mut EditorState, cx: &mut Context<EditorState>) {
    let cursor = editor.cursor();
    if let Some(bounds) = editor.range_to_bounds(&(cursor..cursor)) {
        let view = editor.input_bounds();
        let mut scroll = editor.scroll_offset();
        scroll.y += view.center().y - bounds.center().y;
        scroll.y = scroll.y.min(px(0.));
        editor.set_scroll_offset(scroll, cx);
    }
}

pub fn reveal(editor: &mut EditorState, line: usize, cx: &mut Context<EditorState>) {
    let (Some(visible), Some(height)) = (editor.visible_row_range(), editor.line_height()) else {
        return;
    };
    let shown = (editor.input_bounds().size.height / height) as usize;
    if line <= visible.start + 1 || line + 2 >= visible.start + shown {
        let mut scroll = editor.scroll_offset();
        let wanted = line.saturating_sub(shown / 2);
        scroll.y = (scroll.y - height * (wanted as f32 - visible.start as f32)).min(px(0.));
        editor.set_scroll_offset(scroll, cx);
    }
}

pub fn popover(top: Pixels, ink: &Ink) -> Div {
    div()
        .absolute()
        .top(top)
        .left(px(48.))
        .right(px(24.))
        .occlude()
        .rounded(corner(8.))
        .border_1()
        .border_color(ink.outline_strong)
        .bg(ink.overlay)
        .shadow_lg()
}

fn menu(
    menu: NativeMenu,
    selected: &str,
    language: &str,
    in_git: bool,
    offered: Offered,
) -> NativeMenu {
    use gpui_kit::component::input::{Copy, Cut, Paste, SelectAll};
    let menu = menu
        .menu("Ask an agent", Box::new(AskAgent))
        .menu("Add to the message", Box::new(AddToMessage))
        .menu("Write a note to the agent", Box::new(WriteNote));
    let menu = match web::sought(selected) {
        Some((label, _)) => menu.menu(label, Box::new(OpenSelected)),
        None => menu,
    };
    let menu = menu
        .separator()
        .menu("Cut", Box::new(Cut))
        .menu("Copy", Box::new(Copy))
        .menu("Paste", Box::new(Paste))
        .menu("Select all", Box::new(SelectAll))
        .separator();
    let menu = offered
        .add(menu)
        .menu("Select every match", Box::new(SelectAllMatches))
        .menu("Comment or uncomment", Box::new(ToggleComment))
        .menu("Find", Box::new(Find))
        .menu("Go to line", Box::new(GoToLine))
        .separator()
        .menu("Fold all", Box::new(FoldAll))
        .menu("Unfold all", Box::new(UnfoldAll))
        .menu("Toggle word wrap", Box::new(ToggleWordWrap));
    let menu = if language == "json" || offered.format {
        menu.menu("Format file", Box::new(FormatJson))
    } else {
        menu
    };
    let menu = menu.separator().menu("File history", Box::new(FileHistory));
    if in_git {
        menu.menu("Line history", Box::new(LinesHistory))
            .menu("Compare with the last commit", Box::new(CompareWithCommit))
    } else {
        menu
    }
}

impl FileTab {
    pub(super) fn open_text(
        &mut self,
        loaded: Loaded,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Body {
        let Loaded {
            text,
            mut shape,
            stamp,
            rules,
            draft,
        } = loaded;
        let language = language(&self.path, &text);
        let saved = Rope::from(text.as_str());
        let mut conflict = None;
        let (mut converted, mut chosen) = (false, false);
        let value = match draft {
            Some(draft) if draft.text != text || draft.shape() != shape => {
                let theirs = shape;
                shape = draft.shape();
                converted = shape != theirs;
                chosen = draft.chosen;
                if draft.stamp() != stamp {
                    conflict = Some(Conflict {
                        compare: self.compared(&text, &draft.text, cx),
                        theirs: text.clone(),
                        shape: theirs,
                        stamp,
                    });
                }
                self.unsaved = true;
                draft.text
            }
            Some(draft) => {
                chosen = draft.chosen;
                self.has_kept(self.drafts.put_now(None), cx);
                text
            }
            None => text,
        };
        self.conflict = conflict;
        let mut indent = Indent::detect(&value);
        indent.tabs = rules.tabs.unwrap_or(indent.tabs);
        indent.width = rules.width.unwrap_or(indent.width);
        let editor = new_editor(value, language, window, cx);
        let settings = self.settings(cx).clone();
        apply(&editor, &settings, window, cx);
        set_indent(&editor, indent, cx);
        let (finds, brackets) = editor.update(cx, |editor, cx| {
            editor.set_gutter_decorations_width(px(6.), cx);
            (
                editor.create_range_decorations_collection(Vec::new(), cx),
                editor.create_range_decorations_collection(Vec::new(), cx),
            )
        });
        let history = History::new(&editor, cx);
        let review = Reviewing::new(&editor, cx);
        let colours = Brackets::new(&editor, cx);
        let help = language::attach(&editor, &self.path, &self.desk, window, cx);
        let changes = [
            cx.subscribe(&editor, |this, _, event, cx| match event {
                InputEvent::Change => this.edited(cx),
                InputEvent::Blur => {
                    this.released(cx);
                    this.leave(cx);
                }
                _ => {}
            }),
            cx.observe(&editor, |this, _, cx| this.moved(cx)),
            cx.observe_global::<Theme>(Self::draw_minimap),
        ];
        let preview = Rich::of(&self.path).map(|rich| {
            let known = match rich {
                Rich::Page => language::project_of,
                _ => language::folder_of,
            };
            let root = known(self.desk.read(cx), &self.path, cx);
            Preview::new(
                rich,
                self.hub.clone(),
                &self.path,
                root,
                &editor,
                window,
                cx,
            )
        });
        let page = match &preview {
            Some(Preview::Page(page)) => Some(cx.subscribe_in(page, window, Self::hear_html)),
            _ => None,
        };
        self.body = Body::Text(Box::new(Code {
            editor,
            saved,
            shape,
            rules,
            stamp,
            writing: false,
            save_again: None,
            holds: Vec::new(),
            cannot_save: None,
            told_failure: false,
            autosaved: false,
            picked: Vec::new(),
            grown: Vec::new(),
            disk: Default::default(),
            converted,
            chosen,
            tidied: None,
            drafting: None,
            comparing: None,
            preview,
            history,
            review,
            language,
            help,
            indent,
            finds,
            brackets,
            colours,
            minimap: Minimap::default(),
            cursor: usize::MAX,
            selected: 0..0,
            pressed: false,
            followed: 0,
            area: Rc::default(),
            _changes: changes,
            _page: page,
        }));
        self.load_history(cx);
        self.look_for_changes(cx);
        self.colour_brackets(cx);
        self.draw_minimap(cx);
        std::mem::replace(&mut self.body, Body::Waiting)
    }

    fn moved(&mut self, cx: &mut Context<Self>) {
        let color = ink(cx).muted;
        let Some(code) = self.code_mut() else {
            return;
        };
        let selected = code.editor.read(cx).selected_range();
        if selected != code.selected && !code.pressed {
            code.selected = selected;
            cx.emit(FileEvent::Moved);
        }
        let cursor = code.editor.read(cx).cursor();
        if cursor != code.cursor {
            code.cursor = cursor;
            let text = code.editor.read(cx).text();
            let row = text.offset_to_point(cursor).row;
            let near = text.line_start_offset(row.saturating_sub(2_000))
                ..text.line_end_offset((row + 2_000).min(text.lines_len().saturating_sub(1)));
            let part = text.slice(near.clone()).to_string();
            let marks = edit::matching_bracket(&part, cursor - near.start)
                .map(|(here, there)| {
                    [here, there].map(|at| {
                        RangeDecoration::new(near.start + at..near.start + at + 1)
                            .with_style(RangeDecorationStyle::Frame)
                            .with_color(color)
                    })
                })
                .into_iter()
                .flatten()
                .collect();
            code.brackets.set(marks, cx);
            self.blame(cx);
            self.follow_cursor(cx);
        }
        self.follow_preview(cx);
        cx.notify();
    }

    fn released(&mut self, cx: &mut Context<Self>) {
        if self
            .code_mut()
            .is_some_and(|code| std::mem::take(&mut code.pressed))
        {
            self.moved(cx);
        }
    }

    fn typed(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let keys = &event.keystroke;
        if keys.modifiers.control && !keys.modifiers.alt || !self.settings(cx).auto_close {
            return;
        }
        let mut typed = keys.key_char.as_deref().unwrap_or_default().chars();
        let (Some(open), None) = (typed.next(), typed.next()) else {
            return;
        };
        let focused = self.editor().is_some_and(|editor| {
            editor
                .read(cx)
                .focus_handle(cx)
                .contains_focused(window, cx)
        });
        if focused
            && self.change_text(
                |value, selections| edit::surround(value, selections, open),
                window,
                cx,
            )
        {
            cx.stop_propagation();
        }
    }

    fn sticky(&self, code: &Code, cx: &mut Context<Self>) -> Option<Div> {
        if !self.settings(cx).sticky_headers {
            return None;
        }
        let ink = ink(cx);
        let editor = code.editor.read(cx);
        let height = editor.line_height()?;
        let scrolled = -editor.scroll_offset().y;
        if scrolled <= px(0.) {
            return None;
        }
        let map = editor.display_map();
        let top_row = (scrolled / height) as usize;
        let top = map.display_row_to_buffer_line(top_row);
        let mut around: Vec<usize> = Vec::new();
        for fold in editor.fold_candidates() {
            if fold.start_line < top + around.len() + 1 && fold.end_line > top + around.len() + 1 {
                around.push(fold.start_line);
            }
        }
        if around.is_empty() {
            return None;
        }
        let skipped = around.len().saturating_sub(STICKY_LINES);
        let left = editor.input_bounds().origin.x - code.area.get().origin.x
            + editor.text_origin_offset()?;
        let text = editor.text();
        let rows = around.into_iter().skip(skipped).map(|line| {
            let written = text.slice_line(line).to_string();
            let written = written
                .trim_end()
                .replace('\t', &" ".repeat(code.indent.width));
            let target = code.editor.clone();
            div()
                .id(("sticky", line))
                .named(written.clone())
                .h(height)
                .pl(left)
                .whitespace_nowrap()
                .overflow_hidden()
                .cursor_pointer()
                .hover(|style| style.bg(ink.raised))
                .child(SharedString::from(written))
                .on_click(move |_, window, cx| {
                    target.update(cx, |editor, cx| {
                        editor.set_cursor_position(Position::new(line as u32, 0), window, cx);
                    });
                })
        });
        Some(
            gpui_kit::component::v_flex()
                .absolute()
                .top_0()
                .left_0()
                .right(px(14.))
                .occlude()
                .bg(ink.background)
                .border_b_1()
                .border_color(ink.outline)
                .font_family(cx.theme().mono_font_family.clone())
                .text_size(px(self.settings(cx).text_size))
                .text_color(ink.muted)
                .children(rows),
        )
    }

    fn line_ends(&self, code: &Code, window: &Window, cx: &mut Context<Self>) -> Vec<Div> {
        let ink = ink(cx);
        let remarks = self.remark_ends(cx);
        let (editor, help) = (code.editor.read(cx), code.help.read(cx));
        let mut ends: BTreeMap<usize, Vec<AnyElement>> = BTreeMap::new();
        for (at, line, title) in help.lenses() {
            if editor.row_bounds(line).is_some() {
                let help = code.help.clone();
                ends.entry(line).or_default().push(
                    div()
                        .id(("lens", at))
                        .named(title.to_owned())
                        .flex_shrink_0()
                        .occlude()
                        .cursor_pointer()
                        .hover(|style| style.text_color(ink.text))
                        .child(title.to_owned())
                        .on_click(move |_, window, cx| {
                            help.update(cx, |help, cx| help.follow_lens(at, window, cx));
                        })
                        .into_any_element(),
                );
            }
        }
        if let Some((line, note)) = &code.history.note
            && *line < editor.text().lines_len()
        {
            ends.entry(*line).or_default().push(
                div()
                    .min_w_0()
                    .truncate()
                    .child(note.clone())
                    .into_any_element(),
            );
        }
        for (line, end) in remarks {
            if line < editor.text().lines_len() {
                ends.entry(line).or_default().insert(0, end);
            }
        }
        let area = code.area.get();
        let fonts = window.text_system();
        let font = fonts.resolve_font(&font(cx.theme().mono_font_family.clone()));
        let letter = fonts
            .em_advance(font, px(self.settings(cx).text_size))
            .unwrap_or_default();
        ends.into_iter()
            .filter_map(|(line, notes)| {
                let hinted = letter * help.hinted(line) as f32;
                Some(line_end(editor, area, line, hinted, ink)?.children(notes))
            })
            .collect()
    }

    pub(super) fn code_area(
        &self,
        code: &Code,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let size = self.settings(cx).text_size;
        let area = code.area.clone();
        let this = cx.weak_entity();
        let watch = canvas(
            move |bounds, _, _| area.set(bounds),
            move |bounds, _, window, _| {
                let file = this.clone();
                window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                    if phase.capture() {
                        file.update(cx, Self::released).ok();
                    }
                });
                window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture || !bounds.contains(&window.mouse_position())
                    {
                        return;
                    }
                    let turned = event.delta.pixel_delta(px(20.)).y;
                    if !event.modifiers.control {
                        let scrolled = this.update(cx, |this, cx| this.scroll_room(turned, cx));
                        if scrolled.unwrap_or_default() {
                            cx.stop_propagation();
                        }
                        return;
                    }
                    cx.stop_propagation();
                    if turned != px(0.) {
                        let step = if turned > px(0.) { 1. } else { -1. };
                        this.update(cx, |this, cx| {
                            this.change_editor(move |settings| settings.text_size_by(step), cx);
                        })
                        .ok();
                    }
                });
            },
        )
        .absolute()
        .size_full();
        let (language, in_git) = (code.language, code.in_git());
        let (help, editor) = (code.help.downgrade(), code.editor.downgrade());
        let text = div()
            .id("code")
            .key_context("FileEditor")
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .pt(self.room())
            .capture_key_down(cx.listener(Self::typed))
            .on_mouse_move(cx.listener(Self::point_at))
            .on_hover(cx.listener(|this, is_inside, _, cx| {
                if !is_inside {
                    this.point_at_part(None, cx);
                    this.set_pointed(None, cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    if let Some(code) = this.code_mut() {
                        code.pressed = true;
                    }
                    this.clicked_gutter(event.position, cx);
                }),
            )
            .child(watch)
            .child(
                Editor::new(&code.editor)
                    .h_full()
                    .appearance(false)
                    .text_size(px(size))
                    .context_menu(move |empty, _, cx| {
                        let offered = help.read_with(cx, |help, cx| help.offered(cx));
                        let selected =
                            editor.read_with(cx, |editor, _| editor.selected_text().to_string());
                        let selected = selected.unwrap_or_default();
                        menu(
                            empty,
                            &selected,
                            language,
                            in_git,
                            offered.unwrap_or_default(),
                        )
                    }),
            )
            .children(self.line_ends(code, window, cx))
            .children(self.changes_drawn(code, cx))
            .children(self.remarks_drawn(code, cx))
            .children(self.sticky(code, cx))
            .children(self.change_popover(code, cx));
        div()
            .relative()
            .flex()
            .size_full()
            .child(text)
            .children(self.minimap(code, cx))
            .children(self.bar_view(self.minimap_width(), cx))
    }

    pub(super) fn follow_preview(&mut self, cx: &mut Context<Self>) {
        if self.shown != Shown::Both {
            return;
        }
        if let Some(code) = self.code_mut()
            && let Some(preview) = &code.preview
        {
            let editor = code.editor.read(cx);
            if let Some(visible) = editor.visible_row_range()
                && visible.start != code.followed
            {
                code.followed = visible.start;
                let part = visible.start as f32 / editor.text().lines_len().max(1) as f32;
                preview.scroll_to(part, cx);
            }
        }
    }
}
