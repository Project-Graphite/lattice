use similar::{Algorithm, DiffTag, capture_diff_slices_deadline};
use std::ops::Range;
use std::time::Instant;

#[derive(Clone, Debug, PartialEq)]
pub struct Hunk {
    pub old: Range<usize>,
    pub new: Range<usize>,
}

pub fn split(text: &str) -> Vec<&str> {
    text.split_inclusive('\n').collect()
}

pub fn hunks(old: &str, new: &str) -> Vec<Hunk> {
    hunks_until(old, new, None)
}

pub fn hunks_until(old: &str, new: &str, deadline: Option<Instant>) -> Vec<Hunk> {
    capture_diff_slices_deadline(Algorithm::Myers, &split(old), &split(new), deadline)
        .into_iter()
        .filter(|op| op.tag() != DiffTag::Equal)
        .map(|op| Hunk {
            old: op.old_range(),
            new: op.new_range(),
        })
        .collect()
}

pub fn moved(hunks: &[Hunk], line: usize) -> usize {
    match hunks.iter().rev().find(|hunk| hunk.old.start <= line) {
        Some(hunk) if line < hunk.old.end => {
            hunk.new.start + (line - hunk.old.start).min(hunk.new.len().saturating_sub(1))
        }
        Some(hunk) => line - hunk.old.end + hunk.new.end,
        None => line,
    }
}

pub fn patch(name: &str, to: &str, old: &str, new: &str) -> String {
    let (before, after) = (split(old), split(new));
    let changes = hunks(old, new);
    let mut body = String::new();
    let mut line = |mark: char, text: &str| {
        body.push(mark);
        body.push_str(text.trim_end_matches(['\n', '\r']));
        body.push('\n');
    };
    let mut at = 0;
    for hunk in &changes {
        before[at..hunk.old.start].iter().for_each(|l| line(' ', l));
        before[hunk.old.clone()].iter().for_each(|l| line('-', l));
        after[hunk.new.clone()].iter().for_each(|l| line('+', l));
        at = hunk.old.end;
    }
    before[at..].iter().for_each(|l| line(' ', l));
    let moved = if name == to {
        String::new()
    } else {
        format!("rename from {name}\nrename to {to}\n")
    };
    format!(
        "diff --git a/{name} b/{to}\n{moved}--- a/{name}\n+++ b/{to}\n@@ -{},{} +{},{} @@\n{body}",
        usize::from(!before.is_empty()),
        before.len(),
        usize::from(!after.is_empty()),
        after.len(),
    )
}

pub fn apply(base: &str, staged: &str, new: &str, chosen: &Hunk) -> String {
    let (before, kept, after) = (split(base), split(staged), split(new));
    let mut parts = hunks(base, staged)
        .into_iter()
        .filter(|hunk| {
            let is_replaced = if hunk.old.is_empty() {
                chosen.old.start <= hunk.old.start && hunk.old.start <= chosen.old.end
            } else {
                hunk.old.start < chosen.old.end && chosen.old.start < hunk.old.end
            };
            !is_replaced
        })
        .map(|hunk| (hunk.old, &kept[hunk.new]))
        .collect::<Vec<_>>();
    parts.push((chosen.old.clone(), &after[chosen.new.clone()]));
    parts.sort_by_key(|(old, _)| (old.start, old.end));
    let mut result = String::new();
    let mut at = 0;
    for (old, lines) in parts {
        result.extend(before[at..old.start].iter().chain(lines).copied());
        at = old.end;
    }
    result.extend(before[at..].iter().copied());
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hunk(old: Range<usize>, new: Range<usize>) -> Hunk {
        Hunk { old, new }
    }

    #[test]
    fn added_changed_and_removed_lines_are_told_apart() {
        assert!(hunks("a\nb\n", "a\nb\n").is_empty());
        assert_eq!(hunks("a\nc\n", "a\nb\nc\n"), [hunk(1..1, 1..2)]);
        assert_eq!(hunks("a\nb\nc\n", "a\nc\n"), [hunk(1..2, 1..1)]);
        assert_eq!(hunks("a\nb\nc\n", "a\nx\nc\n"), [hunk(1..2, 1..2)]);
        assert_eq!(
            hunks("1\n2\n3\n4\n5\n", "one\n2\n3\n4\nfive\n"),
            [hunk(0..1, 0..1), hunk(4..5, 4..5)]
        );
        assert_eq!(hunks("", "a\n"), [hunk(0..0, 0..1)]);
        assert_eq!(hunks("a\n", ""), [hunk(0..1, 0..0)]);
    }

    #[test]
    fn a_line_is_followed_through_every_change_around_it() {
        let found = hunks("a\nb\nc\nd\ne\n", "new\na\nB\nc\ne\n");
        let places = [0, 1, 2, 3, 4, 5].map(|line| moved(&found, line));
        assert_eq!(places, [1, 2, 3, 4, 4, 5]);
    }

    #[test]
    fn one_part_can_be_taken_without_the_others() {
        let (old, new) = ("1\n2\n3\n4\n5\n", "one\n2\n3\n4\nfive\n");
        assert_eq!(apply(old, old, new, &hunk(0..1, 0..1)), "one\n2\n3\n4\n5\n");
        assert_eq!(
            apply(old, old, new, &hunk(4..5, 4..5)),
            "1\n2\n3\n4\nfive\n"
        );
        assert_eq!(apply("a\nb\n", "a\nb\n", "a\n", &hunk(1..2, 1..1)), "a\n");
    }

    #[test]
    fn what_was_staged_beside_a_part_stays_staged() {
        let base = "1\n2\n3\n4\n";
        let taken = |staged: &str, new: &str| apply(base, staged, new, &hunks(base, new)[0]);
        assert_eq!(
            taken("1\ntwo\n3\n4\n", "1\n2\nIII\n4\n"),
            "1\ntwo\nIII\n4\n"
        );
        assert_eq!(taken("1\n2\n4\n", "1\nII\n3\n4\n"), "1\nII\n4\n");
        assert_eq!(
            taken("1\ntwo\n3\n4\n", "1\n2\nnew\n3\n4\n"),
            "1\ntwo\nnew\n3\n4\n"
        );
        assert_eq!(taken("1\ntwo\n3\n4\n", "1\nII\n3\n4\n"), "1\nII\n3\n4\n");
        assert_eq!(
            taken("1\n2\nnew\n3\n4\n", "1\n2\nnew\nIII\n4\n"),
            "1\n2\nnew\nIII\n4\n"
        );
    }
}
