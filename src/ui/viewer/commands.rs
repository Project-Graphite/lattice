use super::edit::{self, Change, Selections};
use super::language;
use super::preview::format_json;
use super::{FileTab, Shown, grow, text};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{EditorState, RopeExt};
use gpui_kit::*;

actions!(
    editor,
    [
        Find,
        Replace,
        FindNext,
        FindPrevious,
        GoToLine,
        SelectNextMatch,
        SelectAllMatches,
        MoveLineUp,
        MoveLineDown,
        CopyLineUp,
        CopyLineDown,
        DeleteLine,
        InsertLineBelow,
        InsertLineAbove,
        ToggleComment,
        SelectLine,
        SelectMore,
        SelectLess,
        JoinLines,
        SortLines,
        SortLinesBackwards,
        MakeUppercase,
        MakeLowercase,
        JumpToBracket,
        Fold,
        Unfold,
        FoldAll,
        UnfoldAll,
        ToggleWordWrap,
        TogglePreview,
        NextChange,
        PreviousChange,
        CompareWithCommit,
        FormatJson,
        FileHistory,
        LinesHistory,
        EditSnippets,
        ToggleBreakpoint,
        BreakpointCondition,
    ]
);

pub fn palette_commands() -> Vec<(IconName, &'static str, Box<dyn Action>)> {
    let mut commands: Vec<(IconName, &'static str, Box<dyn Action>)> = vec![
        (IconName::Search, "Find in this file", Box::new(Find)),
        (IconName::Replace, "Replace in this file", Box::new(Replace)),
        (IconName::ArrowDown, "Next match", Box::new(FindNext)),
        (IconName::ArrowUp, "Previous match", Box::new(FindPrevious)),
        (IconName::Hash, "Go to line", Box::new(GoToLine)),
        (
            IconName::TextCursor,
            "Select the next match",
            Box::new(SelectNextMatch),
        ),
        (
            IconName::TextCursor,
            "Select every match",
            Box::new(SelectAllMatches),
        ),
        (
            IconName::TextCursor,
            "Select the line",
            Box::new(SelectLine),
        ),
        (IconName::ArrowUp, "Move the line up", Box::new(MoveLineUp)),
        (
            IconName::ArrowDown,
            "Move the line down",
            Box::new(MoveLineDown),
        ),
        (IconName::Copy, "Copy the line up", Box::new(CopyLineUp)),
        (IconName::Copy, "Copy the line down", Box::new(CopyLineDown)),
        (IconName::Trash, "Delete the line", Box::new(DeleteLine)),
        (
            IconName::CornerDownLeft,
            "Insert a line below",
            Box::new(InsertLineBelow),
        ),
        (
            IconName::CornerUpLeft,
            "Insert a line above",
            Box::new(InsertLineAbove),
        ),
        (
            IconName::Brackets,
            "Jump to the matching bracket",
            Box::new(JumpToBracket),
        ),
        (
            IconName::Code,
            "Comment or uncomment",
            Box::new(ToggleComment),
        ),
        (IconName::ChevronRight, "Fold", Box::new(Fold)),
        (IconName::ChevronDown, "Unfold", Box::new(Unfold)),
        (IconName::ChevronRight, "Fold all", Box::new(FoldAll)),
        (IconName::ChevronDown, "Unfold all", Box::new(UnfoldAll)),
        (
            IconName::CornerDownLeft,
            "Word wrap on or off",
            Box::new(ToggleWordWrap),
        ),
        (IconName::Eye, "Preview or source", Box::new(TogglePreview)),
        (
            IconName::GitCompare,
            "Compare with the last commit",
            Box::new(CompareWithCommit),
        ),
        (IconName::ArrowDown, "Next change", Box::new(NextChange)),
        (
            IconName::ArrowUp,
            "Previous change",
            Box::new(PreviousChange),
        ),
        (IconName::Braces, "Format file", Box::new(FormatJson)),
        (
            IconName::RotateCcwClock,
            "File history",
            Box::new(FileHistory),
        ),
        (
            IconName::RotateCcwClock,
            "History of these lines",
            Box::new(LinesHistory),
        ),
        (
            IconName::Code,
            "Edit snippets for this kind of file",
            Box::new(EditSnippets),
        ),
        (
            IconName::Maximize,
            "Select more around the cursor",
            Box::new(SelectMore),
        ),
        (
            IconName::Minimize,
            "Select less around the cursor",
            Box::new(SelectLess),
        ),
        (IconName::CornerDownLeft, "Join lines", Box::new(JoinLines)),
        (
            IconName::ArrowDown,
            "Sort the selected lines, A to Z",
            Box::new(SortLines),
        ),
        (
            IconName::ArrowUp,
            "Sort the selected lines, Z to A",
            Box::new(SortLinesBackwards),
        ),
        (IconName::ArrowUp, "Make uppercase", Box::new(MakeUppercase)),
        (
            IconName::ArrowDown,
            "Make lowercase",
            Box::new(MakeLowercase),
        ),
        (
            IconName::Bug,
            "Add or remove a breakpoint",
            Box::new(ToggleBreakpoint),
        ),
        (
            IconName::Bug,
            "Breakpoint with a condition",
            Box::new(BreakpointCondition),
        ),
    ];
    commands.extend(language::commands());
    commands
}

impl FileTab {
    pub(super) fn selections(&self, cx: &App) -> Option<(String, Selections)> {
        let editor = self.code()?.editor.read(cx);
        Some((editor.value().to_string(), editor.selections()))
    }

    pub(super) fn change_text(
        &mut self,
        make: impl FnOnce(&str, &Selections) -> Option<Change>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(editor) = self.editor() else {
            return false;
        };
        let Some((value, selections)) = self.selections(cx) else {
            return false;
        };
        if !editor.read(cx).is_editable() {
            return false;
        }
        let Some(change) = make(&value, &selections) else {
            return false;
        };
        text::apply_change(&editor, change, window, cx);
        true
    }

    fn select(&mut self, selections: Selections, cx: &mut Context<Self>) {
        if let Some(editor) = self.editor()
            && !selections.is_empty()
        {
            editor.update(cx, |editor, cx| {
                for (range, _) in &selections {
                    let at = editor.text().offset_to_position(range.start);
                    editor.unfold_at(at, cx);
                }
                editor.set_selections(selections, cx);
            });
        }
    }

    fn lines(
        &mut self,
        make: fn(&str, &Selections) -> Option<Change>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.change_text(make, window, cx);
    }

    fn comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(style) = self.code().and_then(|code| edit::comment(code.language)) else {
            return;
        };
        self.change_text(
            |value, selections| edit::toggle_comment(value, selections, style),
            window,
            cx,
        );
    }

    fn select_next(&mut self, cx: &mut Context<Self>) {
        let Some((value, mut selections)) = self.selections(cx) else {
            return;
        };
        let from_a_word = selections[0].0.is_empty()
            || self.code().is_some_and(|code| {
                let mut ranges = selections.iter().map(|(range, _)| range);
                code.picked.len() == selections.len()
                    && ranges.all(|range| code.picked.contains(range))
            });
        let next = if from_a_word {
            edit::next_word(&value, &selections)
        } else {
            edit::next_occurrence(&value, &selections)
        };
        if let Some(next) = next {
            if selections[0].0.is_empty() {
                selections = vec![(next, false)];
            } else {
                selections.insert(0, (next, false));
            }
            if let Some(code) = self.code_mut() {
                code.picked = if from_a_word {
                    selections.iter().map(|(range, _)| range.clone()).collect()
                } else {
                    Vec::new()
                };
            }
            self.select(selections, cx);
            if let (Some(editor), Some((_, selections))) = (self.editor(), self.selections(cx)) {
                editor.update(cx, |editor, cx| {
                    let line = editor.text().offset_to_position(selections[0].0.start).line;
                    text::reveal(editor, line as usize, cx);
                });
            }
        }
    }

    fn select_all_matches(&mut self, cx: &mut Context<Self>) {
        if let Some((value, selections)) = self.selections(cx) {
            self.select(edit::all_occurrences(&value, &selections), cx);
        }
    }

    fn select_line(&mut self, cx: &mut Context<Self>) {
        let Some((value, selections)) = self.selections(cx) else {
            return;
        };
        let selections = selections
            .iter()
            .map(|(range, _)| {
                let start = value[..range.start].rfind('\n').map_or(0, |at| at + 1);
                let from = if range.end > start && value[..range.end].ends_with('\n') {
                    range.end - 1
                } else {
                    range.end
                };
                let next = value[from..]
                    .find('\n')
                    .map_or(value.len(), |at| from + at + 1);
                let end = if range.end > range.start && value[..range.end].ends_with('\n') {
                    value[range.end..]
                        .find('\n')
                        .map_or(value.len(), |at| range.end + at + 1)
                } else {
                    next
                };
                (start..end, false)
            })
            .collect();
        self.select(selections, cx);
    }

    fn select_more(&mut self, cx: &mut Context<Self>) {
        let Some((value, held)) = self.selections(cx) else {
            return;
        };
        let Some(language) = self.code().map(|code| code.language) else {
            return;
        };
        self.select(grow::grown(language, &value, &held), cx);
        if let Some((_, grown)) = self.selections(cx)
            && grown != held
            && let Some(code) = self.code_mut()
        {
            if code.grown.last() != Some(&held) {
                code.grown = vec![held];
            }
            code.grown.push(grown);
        }
    }

    fn select_less(&mut self, cx: &mut Context<Self>) {
        let Some((_, held)) = self.selections(cx) else {
            return;
        };
        if let Some(code) = self.code_mut()
            && code.grown.last() == Some(&held)
        {
            code.grown.pop();
            if let Some(before) = code.grown.last().cloned() {
                self.select(before, cx);
            }
        }
    }

    fn jump_to_bracket(&mut self, cx: &mut Context<Self>) {
        let Some((value, selections)) = self.selections(cx) else {
            return;
        };
        let cursor = selections[0].0.end;
        if let Some((here, there)) = edit::matching_bracket(&value, cursor) {
            let to = if cursor == here + 1 && there > here {
                there + 1
            } else {
                there
            };
            self.select(vec![(to..to, false)], cx);
        }
    }

    fn fold(&mut self, folded: bool, cx: &mut Context<Self>) {
        let Some(editor) = self.editor() else {
            return;
        };
        editor.update(cx, |editor, cx| {
            let line = editor.cursor_position().line as usize;
            let start = editor
                .fold_candidates()
                .iter()
                .filter(|fold| fold.start_line <= line && line <= fold.end_line)
                .filter(|fold| editor.display_map().is_folded_at(fold.start_line) != folded)
                .map(|fold| fold.start_line)
                .max();
            if let Some(start) = start {
                let at = gpui_kit::component::input::Position::new(start as u32, 0);
                let offset = editor.text().position_to_offset(&at);
                if folded {
                    editor.set_selected_range(offset..offset, cx);
                }
                editor.set_folded(start, folded, cx);
            }
        });
    }

    fn format(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(code) = self.code()
            && code.help.read(cx).offered(cx).format
        {
            let indent = code.indent;
            code.help
                .clone()
                .update(cx, |help, cx| help.format_now(indent, cx));
        } else {
            self.format_json(window, cx);
        }
    }

    fn format_json(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(code) = self.code() else {
            return;
        };
        if code.language != "json" {
            return;
        }
        let unit = code.indent.unit();
        self.change_text(
            |value, _| {
                let pretty = format_json(value, &unit)?;
                edit::difference(value, &pretty, vec![(0..0, false)])
            },
            window,
            cx,
        );
    }

    fn find_step(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.finding() {
            self.open_find(false, window, cx);
        }
        self.step(forward, cx);
    }

    pub(super) fn bind_commands(&self, root: Div, cx: &mut Context<Self>) -> Div {
        macro_rules! on {
            ($root:ident, $action:ident, |$this:ident, $window:ident, $cx:ident| $body:expr) => {
                $root.on_action(cx.listener(|$this, _: &$action, $window, $cx| $body))
            };
        }
        let root = on!(root, Find, |this, window, cx| this
            .open_find(false, window, cx));
        let root = on!(root, Replace, |this, window, cx| this
            .open_find(true, window, cx));
        let root = on!(root, FindNext, |this, window, cx| {
            this.find_step(true, window, cx)
        });
        let root = on!(root, FindPrevious, |this, window, cx| {
            this.find_step(false, window, cx)
        });
        let root = on!(root, GoToLine, |this, window, cx| this
            .open_go_to(window, cx));
        let root = on!(root, SelectNextMatch, |this, _window, cx| this
            .select_next(cx));
        let root = on!(root, SelectAllMatches, |this, _window, cx| {
            this.select_all_matches(cx)
        });
        let root = on!(root, MoveLineUp, |this, window, cx| {
            this.lines(|t, s| edit::move_lines(t, s, false), window, cx)
        });
        let root = on!(root, MoveLineDown, |this, window, cx| {
            this.lines(|t, s| edit::move_lines(t, s, true), window, cx)
        });
        let root = on!(root, CopyLineUp, |this, window, cx| {
            this.lines(|t, s| edit::copy_lines(t, s, false), window, cx)
        });
        let root = on!(root, CopyLineDown, |this, window, cx| {
            this.lines(|t, s| edit::copy_lines(t, s, true), window, cx)
        });
        let root = on!(root, DeleteLine, |this, window, cx| {
            this.lines(edit::delete_lines, window, cx)
        });
        let root = on!(root, InsertLineBelow, |this, window, cx| {
            this.lines(|t, s| edit::insert_line(t, s, true), window, cx)
        });
        let root = on!(root, InsertLineAbove, |this, window, cx| {
            this.lines(|t, s| edit::insert_line(t, s, false), window, cx)
        });
        let root = on!(root, ToggleComment, |this, window, cx| this
            .comment(window, cx));
        let root = on!(root, SelectLine, |this, _window, cx| this.select_line(cx));
        let root = on!(root, SelectMore, |this, _window, cx| this.select_more(cx));
        let root = on!(root, SelectLess, |this, _window, cx| this.select_less(cx));
        let root = on!(root, JoinLines, |this, window, cx| {
            this.lines(edit::join_lines, window, cx)
        });
        let root = on!(root, SortLines, |this, window, cx| {
            this.lines(|t, s| edit::sort_lines(t, s, false), window, cx)
        });
        let root = on!(root, SortLinesBackwards, |this, window, cx| {
            this.lines(|t, s| edit::sort_lines(t, s, true), window, cx)
        });
        let root = on!(root, MakeUppercase, |this, window, cx| {
            this.lines(
                |t, s| edit::change_case(t, s, str::to_uppercase),
                window,
                cx,
            )
        });
        let root = on!(root, MakeLowercase, |this, window, cx| {
            this.lines(
                |t, s| edit::change_case(t, s, str::to_lowercase),
                window,
                cx,
            )
        });
        let root = on!(root, JumpToBracket, |this, _window, cx| this
            .jump_to_bracket(cx));
        let root = on!(root, Fold, |this, _window, cx| this.fold(true, cx));
        let root = on!(root, Unfold, |this, _window, cx| this.fold(false, cx));
        let root = on!(root, FoldAll, |this, _window, cx| {
            if let Some(editor) = this.editor() {
                editor.update(cx, EditorState::fold_all);
            }
        });
        let root = on!(root, UnfoldAll, |this, _window, cx| {
            if let Some(editor) = this.editor() {
                editor.update(cx, EditorState::unfold_all);
            }
        });
        let root = on!(root, ToggleWordWrap, |this, _window, cx| {
            this.change_editor(|settings| settings.word_wrap = !settings.word_wrap, cx)
        });
        let root = on!(root, TogglePreview, |this, window, cx| {
            let next = if this.shown == Shown::Source {
                Shown::Preview
            } else {
                Shown::Source
            };
            this.show_as(next, window, cx)
        });
        let root = on!(root, NextChange, |this, _window, cx| this
            .jump_to_change(true, cx));
        let root = on!(root, PreviousChange, |this, _window, cx| {
            this.jump_to_change(false, cx)
        });
        let root = on!(root, CompareWithCommit, |this, window, cx| {
            this.compare(window, cx)
        });
        let root = on!(root, FormatJson, |this, window, cx| this.format(window, cx));
        let root = on!(root, FileHistory, |this, _window, cx| this.show_history(cx));
        let root = on!(root, EditSnippets, |this, _window, cx| {
            this.edit_snippets(cx)
        });
        let root = on!(root, LinesHistory, |this, _window, cx| {
            this.show_line_history(cx)
        });
        let root = on!(root, ToggleBreakpoint, |this, _window, cx| {
            this.toggle_breakpoint_here(cx)
        });
        let root = on!(root, BreakpointCondition, |this, window, cx| {
            this.ask_condition(window, cx)
        });
        match self.help() {
            Some(help) => language::bind(&help, root),
            None => root,
        }
    }
}
