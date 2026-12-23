use super::edit::{Selections, word_at};
use gpui_kit::component::highlighter::SyntaxHighlighter;
use gpui_kit::component::input::Rope;
use std::ops::Range;

fn wider(wanted: &Range<usize>, held: &Range<usize>) -> bool {
    wanted.start <= held.start && held.end <= wanted.end && wanted != held
}

fn trimmed(text: &str, range: Range<usize>) -> Range<usize> {
    let part = &text[range.clone()];
    let start = range.start + part.len() - part.trim_start().len();
    start..(range.start + part.trim_end().len()).max(start)
}

pub fn grown(language: &str, text: &str, selections: &Selections) -> Selections {
    let mut highlighter = SyntaxHighlighter::new(language);
    highlighter.update(None, &Rope::from(text), None);
    let around = |held: &Range<usize>| {
        let mut node = highlighter
            .tree()?
            .root_node()
            .descendant_for_byte_range(held.start, held.end)?;
        loop {
            let outer = node.parent()?;
            let brackets = node
                .child(0)
                .zip(node.child(node.child_count().saturating_sub(1)))
                .filter(|(open, close)| {
                    matches!(
                        (open.kind(), close.kind()),
                        ("(", ")") | ("[", "]") | ("{", "}")
                    )
                })
                .map(|(open, close)| trimmed(text, open.end_byte()..close.start_byte()));
            if let Some(found) = brackets
                .into_iter()
                .chain([node.byte_range()])
                .find(|range| wider(range, held))
            {
                return Some(found);
            }
            node = outer;
        }
    };
    selections
        .iter()
        .map(|(held, reversed)| {
            let line = trimmed(
                text,
                text[..held.start].rfind('\n').map_or(0, |at| at + 1)
                    ..text[held.start..]
                        .find('\n')
                        .map_or(text.len(), |at| held.start + at),
            );
            let found = word_at(text, held.start)
                .filter(|word| held.is_empty() && wider(word, held))
                .or_else(|| around(held))
                .or_else(|| Some(line).filter(|line| wider(line, held)))
                .unwrap_or(0..text.len());
            (found, *reversed)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    fn steps(language: &str, text: &str, at: usize, count: usize) -> Vec<String> {
        let mut held = vec![(at..at, false)];
        (0..count)
            .map(|_| {
                held = grown(language, text, &held);
                text[held[0].0.clone()].to_owned()
            })
            .collect()
    }

    #[test]
    fn a_selection_grows_by_what_the_code_means() {
        let text = "fn a() {\n    call(one, two.three);\n}\n\nfn b() {}\n";
        let at = text.find("three").unwrap() + 2;
        assert_eq!(
            steps("rust", text, at, 9),
            [
                "three",
                "two.three",
                "one, two.three",
                "(one, two.three)",
                "call(one, two.three)",
                "call(one, two.three);",
                "{\n    call(one, two.three);\n}",
                "fn a() {\n    call(one, two.three);\n}",
                text
            ]
        );
    }

    #[test]
    fn plain_text_grows_by_word_line_and_file() {
        assert_eq!(
            steps("text", "a\n  b cd e\nf", 7, 4),
            ["cd", "b cd e", "a\n  b cd e\nf", "a\n  b cd e\nf"]
        );
    }
}
