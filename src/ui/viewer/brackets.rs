use super::FileTab;
use crate::theme::{Ink, ink};
use gpui_kit::component::highlighter::SyntaxHighlighter;
use gpui_kit::component::input::{EditorState, Rope, TextDecoration, TextDecorationCollection};
use gpui_kit::*;
use std::time::Duration;

pub const LARGEST: usize = 2 * 1024 * 1024;
const AFTER: Duration = Duration::from_millis(250);

pub struct Brackets {
    marks: TextDecorationCollection,
    _marking: Option<Task<()>>,
}

impl Brackets {
    pub fn new(editor: &Entity<EditorState>, cx: &mut Context<FileTab>) -> Self {
        Self {
            marks: editor.update(cx, |editor, cx| {
                editor.create_decorations_collection(Vec::new(), cx)
            }),
            _marking: None,
        }
    }
}

fn colours(ink: &Ink) -> [Hsla; 3] {
    [ink.ansi[11], ink.ansi[13], ink.ansi[12]]
}

fn nested(language: &str, text: &str) -> Vec<(usize, usize)> {
    let mut highlighter = SyntaxHighlighter::new(language);
    highlighter.update(None, &Rope::from(text), None);
    let Some(tree) = highlighter.tree() else {
        return Vec::new();
    };
    let mut found = Vec::new();
    let mut open = Vec::new();
    let mut at = tree.walk();
    loop {
        let node = at.node();
        let close = match node.kind() {
            "(" => Some(")"),
            "[" => Some("]"),
            "{" | "${" => Some("}"),
            _ => None,
        };
        if let Some(close) = close {
            found.push((node.end_byte() - 1, open.len()));
            open.push(close);
        } else if open.last() == Some(&node.kind()) {
            open.pop();
            found.push((node.start_byte(), open.len()));
        }
        if at.goto_first_child() {
            continue;
        }
        while !at.goto_next_sibling() {
            if !at.goto_parent() {
                return found;
            }
        }
    }
}

impl FileTab {
    pub(super) fn colour_brackets(&mut self, cx: &mut Context<Self>) {
        let on = self.settings(cx).brackets;
        let Some(code) = self.code_mut() else {
            return;
        };
        let text = code.editor.read(cx).text().clone();
        if !on || text.len() > LARGEST {
            code.colours._marking = None;
            code.colours.marks.clear(cx);
            return;
        }
        let language = code.language;
        code.colours._marking = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(AFTER).await;
            let found = cx
                .background_spawn(async move { nested(language, &text.to_string()) })
                .await;
            this.update(cx, |this, cx| {
                let colours = colours(ink(cx));
                let marks = found
                    .into_iter()
                    .map(|(at, depth)| {
                        TextDecoration::new(
                            at..at + 1,
                            HighlightStyle {
                                color: Some(colours[depth % colours.len()]),
                                ..HighlightStyle::default()
                            },
                        )
                    })
                    .collect();
                if let Some(code) = this.code_mut() {
                    code.colours.marks.set(marks, cx);
                }
            })
            .ok();
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn brackets_are_told_apart_by_depth_and_those_in_text_are_left_alone() {
        let text = "fn a(b: [u8; 2]) { let c = \"(\"; /* [ */ d({}) }";
        let marked = nested("rust", text)
            .into_iter()
            .map(|(at, depth)| (&text[at..at + 1], depth))
            .collect::<Vec<_>>();
        assert_eq!(
            marked,
            [
                ("(", 0),
                ("[", 1),
                ("]", 1),
                (")", 0),
                ("{", 0),
                ("(", 1),
                ("{", 2),
                ("}", 2),
                (")", 1),
                ("}", 0)
            ]
        );
        assert!(nested("no such language", text).is_empty());
    }
}
