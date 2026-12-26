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
        NextAgentChange,
        PreviousAgentChange,
        KeepAgentChange,
        UndoAgentChange,
        WriteNote,
        CompareWithCommit,
        FormatJson,
        FileHistory,
        LinesHistory,
        EditSnippets,
    ]
);

pub type Command = (IconName, &'static str, Box<dyn Action>);

pub fn command(icon: IconName, label: &'static str, action: impl Action) -> Command {
    (icon, label, Box::new(action))
}

pub struct Handles<T> {
    pub root: Div,
    pub owner: WeakEntity<T>,
}

impl<T: 'static> Handles<T> {
    pub fn on<A: Action>(
        mut self,
        run: impl Fn(&mut T, &mut Window, &mut Context<T>) + 'static,
    ) -> Self {
        let owner = self.owner.clone();
        self.root = self.root.on_action(move |_: &A, window, cx| {
            owner.update(cx, |owner, cx| run(owner, window, cx)).ok();
        });
        self
    }
}

impl Handles<FileTab> {
    fn edit<A: Action>(self, make: fn(&str, &Selections) -> Option<Change>) -> Self {
        self.on::<A>(move |this, window, cx| {
            this.change_text(make, window, cx);
        })
    }
}

pub fn palette_commands() -> Vec<Command> {
    let mut commands = vec![
        command(IconName::Search, "Find in this file", Find),
        command(IconName::Replace, "Replace in this file", Replace),
        command(IconName::ArrowDown, "Next match", FindNext),
        command(IconName::ArrowUp, "Previous match", FindPrevious),
        command(IconName::Hash, "Go to line", GoToLine),
        command(
            IconName::TextCursor,
            "Select the next match",
            SelectNextMatch,
        ),
        command(IconName::TextCursor, "Select every match", SelectAllMatches),
        command(IconName::TextCursor, "Select the line", SelectLine),
        command(IconName::ArrowUp, "Move the line up", MoveLineUp),
        command(IconName::ArrowDown, "Move the line down", MoveLineDown),
        command(IconName::Copy, "Copy the line up", CopyLineUp),
        command(IconName::Copy, "Copy the line down", CopyLineDown),
        command(IconName::Trash, "Delete the line", DeleteLine),
        command(
            IconName::CornerDownLeft,
            "Insert a line below",
            InsertLineBelow,
        ),
        command(
            IconName::CornerUpLeft,
            "Insert a line above",
            InsertLineAbove,
        ),
        command(
            IconName::Brackets,
            "Jump to the matching bracket",
            JumpToBracket,
        ),
        command(IconName::Code, "Comment or uncomment", ToggleComment),
        command(IconName::ChevronRight, "Fold", Fold),
        command(IconName::ChevronDown, "Unfold", Unfold),
        command(IconName::ChevronRight, "Fold all", FoldAll),
        command(IconName::ChevronDown, "Unfold all", UnfoldAll),
        command(
            IconName::CornerDownLeft,
            "Word wrap on or off",
            ToggleWordWrap,
        ),
        command(IconName::Eye, "Preview or source", TogglePreview),
        command(
            IconName::GitCompare,
            "Compare with the last commit",
            CompareWithCommit,
        ),
        command(IconName::ArrowDown, "Next change", NextChange),
        command(IconName::ArrowUp, "Previous change", PreviousChange),
        command(
            IconName::ArrowDown,
            "Next change by an agent",
            NextAgentChange,
        ),
        command(
            IconName::ArrowUp,
            "Previous change by an agent",
            PreviousAgentChange,
        ),
        command(
            IconName::Check,
            "Keep the agent's change here",
            KeepAgentChange,
        ),
        command(
            IconName::Undo2,
            "Undo the agent's change here",
            UndoAgentChange,
        ),
        command(
            IconName::MessageSquareText,
            "Write a note to the agent on these lines",
            WriteNote,
        ),
        command(IconName::Braces, "Format file", FormatJson),
        command(IconName::RotateCcwClock, "File history", FileHistory),
        command(
            IconName::RotateCcwClock,
            "History of these lines",
            LinesHistory,
        ),
        command(
            IconName::Code,
            "Edit snippets for this kind of file",
            EditSnippets,
        ),
        command(
            IconName::Maximize,
            "Select more around the cursor",
            SelectMore,
        ),
        command(
            IconName::Minimize,
            "Select less around the cursor",
            SelectLess,
        ),
        command(IconName::CornerDownLeft, "Join lines", JoinLines),
        command(
            IconName::ArrowDown,
            "Sort the selected lines, A to Z",
            SortLines,
        ),
        command(
            IconName::ArrowUp,
            "Sort the selected lines, Z to A",
            SortLinesBackwards,
        ),
        command(IconName::ArrowUp, "Make uppercase", MakeUppercase),
        command(IconName::ArrowDown, "Make lowercase", MakeLowercase),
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
                let end = value[range.end..]
                    .find('\n')
                    .map_or(value.len(), |at| range.end + at + 1);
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
        let root = Handles {
            root,
            owner: cx.weak_entity(),
        }
        .on::<Find>(|this, window, cx| this.open_find(false, window, cx))
        .on::<Replace>(|this, window, cx| this.open_find(true, window, cx))
        .on::<FindNext>(|this, window, cx| this.find_step(true, window, cx))
        .on::<FindPrevious>(|this, window, cx| this.find_step(false, window, cx))
        .on::<GoToLine>(Self::open_go_to)
        .on::<SelectNextMatch>(|this, _, cx| this.select_next(cx))
        .on::<SelectAllMatches>(|this, _, cx| this.select_all_matches(cx))
        .edit::<MoveLineUp>(|text, held| edit::move_lines(text, held, false))
        .edit::<MoveLineDown>(|text, held| edit::move_lines(text, held, true))
        .edit::<CopyLineUp>(|text, held| edit::copy_lines(text, held, false))
        .edit::<CopyLineDown>(|text, held| edit::copy_lines(text, held, true))
        .edit::<DeleteLine>(edit::delete_lines)
        .edit::<InsertLineBelow>(|text, held| edit::insert_line(text, held, true))
        .edit::<InsertLineAbove>(|text, held| edit::insert_line(text, held, false))
        .on::<ToggleComment>(Self::comment)
        .on::<SelectLine>(|this, _, cx| this.select_line(cx))
        .on::<SelectMore>(|this, _, cx| this.select_more(cx))
        .on::<SelectLess>(|this, _, cx| this.select_less(cx))
        .edit::<JoinLines>(edit::join_lines)
        .edit::<SortLines>(|text, held| edit::sort_lines(text, held, false))
        .edit::<SortLinesBackwards>(|text, held| edit::sort_lines(text, held, true))
        .edit::<MakeUppercase>(|text, held| edit::change_case(text, held, str::to_uppercase))
        .edit::<MakeLowercase>(|text, held| edit::change_case(text, held, str::to_lowercase))
        .on::<JumpToBracket>(|this, _, cx| this.jump_to_bracket(cx))
        .on::<Fold>(|this, _, cx| this.fold(true, cx))
        .on::<Unfold>(|this, _, cx| this.fold(false, cx))
        .on::<FoldAll>(|this, _, cx| {
            if let Some(editor) = this.editor() {
                editor.update(cx, EditorState::fold_all);
            }
        })
        .on::<UnfoldAll>(|this, _, cx| {
            if let Some(editor) = this.editor() {
                editor.update(cx, EditorState::unfold_all);
            }
        })
        .on::<ToggleWordWrap>(|this, _, cx| {
            this.change_editor(|settings| settings.word_wrap = !settings.word_wrap, cx)
        })
        .on::<TogglePreview>(|this, window, cx| {
            let next = if this.shown == Shown::Source {
                Shown::Preview
            } else {
                Shown::Source
            };
            this.show_as(next, window, cx)
        })
        .on::<NextChange>(|this, _, cx| this.jump_to_change(true, cx))
        .on::<PreviousChange>(|this, _, cx| this.jump_to_change(false, cx))
        .on::<NextAgentChange>(|this, window, cx| this.step_to_change(true, window, cx))
        .on::<PreviousAgentChange>(|this, window, cx| this.step_to_change(false, window, cx))
        .on::<KeepAgentChange>(|this, window, cx| this.decide_here(true, window, cx))
        .on::<UndoAgentChange>(|this, window, cx| this.decide_here(false, window, cx))
        .on::<WriteNote>(Self::remark_here)
        .on::<CompareWithCommit>(Self::compare)
        .on::<FormatJson>(Self::format)
        .on::<FileHistory>(|this, _, cx| this.show_history(cx))
        .on::<EditSnippets>(|this, _, cx| this.edit_snippets(cx))
        .on::<LinesHistory>(|this, _, cx| this.show_line_history(cx))
        .root;
        match self.help() {
            Some(help) => language::bind(&help, root),
            None => root,
        }
    }
}
