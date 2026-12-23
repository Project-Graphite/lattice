use super::fed;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Same,
    Added,
    Removed,
}

#[derive(Clone, Debug)]
struct Line {
    hunk: usize,
    kind: Kind,
    old: usize,
    new: usize,
    text: String,
    unended: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Patch {
    hunks: Vec<String>,
    lines: Vec<Line>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Place {
    Old(usize),
    New(usize),
}

fn starts(line: &str) -> Option<(usize, usize)> {
    let (old, new) = line.strip_prefix("@@ -")?.split_once(" +")?;
    let number = |text: &str| text.split([',', ' ']).next()?.parse().ok();
    Some((number(old)?, number(new)?))
}

impl Patch {
    pub fn read(text: &str) -> Self {
        let mut patch = Self::default();
        let (mut old, mut new) = (0, 0);
        for line in text.split_inclusive('\n') {
            if let Some(found) = starts(line) {
                (old, new) = found;
                patch.hunks.push(line.to_owned());
                continue;
            }
            let Some(hunk) = patch.hunks.len().checked_sub(1) else {
                continue;
            };
            let (kind, text) = match line.split_at_checked(1) {
                Some(("+", text)) => (Kind::Added, text),
                Some(("-", text)) => (Kind::Removed, text),
                Some(("\\", _)) => {
                    if let Some(last) = patch.lines.last_mut() {
                        last.unended = true;
                    }
                    continue;
                }
                Some((" ", text)) => (Kind::Same, text),
                _ => (Kind::Same, line),
            };
            patch.lines.push(Line {
                hunk,
                kind,
                old,
                new,
                text: text.to_owned(),
                unended: false,
            });
            old += usize::from(kind != Kind::Added);
            new += usize::from(kind != Kind::Removed);
        }
        patch
    }

    pub fn changes(&self) -> Vec<(Place, Vec<usize>)> {
        (0..self.lines.len())
            .filter(|&at| self.lines[at].kind != Kind::Same)
            .collect::<Vec<_>>()
            .chunk_by(|&one, &next| {
                one + 1 == next && self.lines[one].hunk == self.lines[next].hunk
            })
            .map(|change| {
                let place = change
                    .iter()
                    .map(|&at| &self.lines[at])
                    .find(|line| line.kind == Kind::Added)
                    .map_or(Place::Old(self.lines[change[0]].old), |line| {
                        Place::New(line.new)
                    });
                (place, change.to_vec())
            })
            .collect()
    }

    pub fn between(&self, from: Place, to: Place) -> Vec<usize> {
        let find = |place: Place| {
            self.lines.iter().position(|line| match place {
                Place::Old(at) => line.kind != Kind::Added && line.old == at,
                Place::New(at) => line.kind != Kind::Removed && line.new == at,
            })
        };
        let (Some(one), Some(other)) = (find(from), find(to)) else {
            return Vec::new();
        };
        let skipped = match (from, to) {
            (Place::Old(_), Place::Old(_)) => Kind::Added,
            (Place::New(_), Place::New(_)) => Kind::Removed,
            _ => Kind::Same,
        };
        (one.min(other)..=one.max(other))
            .filter(|&at| ![Kind::Same, skipped].contains(&self.lines[at].kind))
            .collect()
    }

    fn only(&self, path: &str, chosen: &[usize], back: bool) -> Option<String> {
        let mut out = format!("--- a/{path}\t\n+++ b/{path}\t\n");
        for (hunk, header) in self.hunks.iter().enumerate() {
            let lines = self
                .lines
                .iter()
                .enumerate()
                .filter(|(_, line)| line.hunk == hunk);
            if !lines.clone().any(|(at, _)| chosen.contains(&at)) {
                continue;
            }
            out.push_str(header);
            let mut ended = [false; 2];
            for (at, line) in lines {
                let mark = match line.kind {
                    Kind::Same => ' ',
                    _ if chosen.contains(&at) && line.text.contains('\u{fffd}') => return None,
                    Kind::Added if chosen.contains(&at) => '+',
                    Kind::Removed if chosen.contains(&at) => '-',
                    kind if (kind == Kind::Added) == back => ' ',
                    _ => continue,
                };
                for (ended, on) in ended.iter_mut().zip([mark != '+', mark != '-']) {
                    if on && std::mem::replace(ended, line.unended) {
                        return None;
                    }
                }
                out.push(mark);
                out.push_str(&line.text);
                if line.unended {
                    out.push_str("\\ No newline at end of file\n");
                }
            }
        }
        Some(out)
    }
}

pub fn stage(
    root: &Path,
    path: &str,
    patch: &Patch,
    chosen: &[usize],
    back: bool,
) -> Result<(), String> {
    let text = patch
        .only(path, chosen, back)
        .ok_or("These lines can't be moved on their own. Use the whole file instead")?;
    let mut args = vec!["apply", "--cached", "--recount", "--whitespace=nowarn"];
    if back {
        args.push("--reverse");
    }
    fed(root, &args, text.as_bytes()).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::tests::repository_with;
    use crate::git::{Change, FileChange, diff, run};
    use std::fs;

    fn read(root: &Path, name: &str, staged: bool) -> Patch {
        let file = FileChange {
            path: name.to_owned(),
            from: None,
            change: Change::Modified,
        };
        Patch::read(&diff(root, &file, staged).unwrap())
    }

    #[test]
    fn single_changes_and_lines_are_staged_and_taken_back() {
        let name = "my file.txt";
        let before = (1..=30).map(|at| format!("{at}\n")).collect::<String>();
        let root = repository_with("parts", &[(name, &before)]);
        let after = before
            .replace("2\n3\n", "two\nthree\nmore\n")
            .replacen("25\n", "", 1)
            .replacen("28\n", "28\nnew\n", 1);
        fs::write(root.join(name), &after).unwrap();
        let index = || run(&root, &["show", &format!(":{name}")]).unwrap();

        let patch = read(&root, name, false);
        let changes = patch.changes();
        assert_eq!(changes.len(), 3);
        assert_eq!(changes[1].0, Place::Old(25));
        stage(&root, name, &patch, &changes[1].1, false).unwrap();
        assert_eq!(index(), before.replacen("25\n", "", 1));

        let patch = read(&root, name, false);
        let lines = patch.between(Place::New(3), Place::New(4));
        assert_eq!(lines.len(), 2);
        stage(&root, name, &patch, &lines, false).unwrap();
        assert_eq!(
            index(),
            before
                .replacen("3\n", "3\nthree\nmore\n", 1)
                .replacen("25\n", "", 1)
        );

        let patch = read(&root, name, true);
        assert_eq!(patch.changes().len(), 2);
        let lines = patch.between(Place::New(5), Place::New(5));
        stage(&root, name, &patch, &lines, true).unwrap();
        assert_eq!(
            index(),
            before
                .replacen("3\n", "3\nthree\n", 1)
                .replacen("25\n", "", 1)
        );
        assert_eq!(fs::read_to_string(root.join(name)).unwrap(), after);

        let stale = patch.changes().remove(0).1;
        assert!(stage(&root, name, &patch, &stale, true).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_file_without_a_last_line_break_stays_whole() {
        let root = repository_with("unended", &[("a.txt", "one\nlast")]);
        fs::write(root.join("a.txt"), "ONE\nlast\nmore").unwrap();
        let index = || run(&root, &["show", ":a.txt"]).unwrap();
        let patch = read(&root, "a.txt", false);
        let more = patch.between(Place::New(3), Place::New(3));
        assert!(stage(&root, "a.txt", &patch, &more, false).is_err());
        assert_eq!(index(), "one\nlast");
        stage(&root, "a.txt", &patch, &patch.changes().remove(0).1, false).unwrap();
        assert_eq!(index(), "ONE\nlast\nmore");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn part_of_a_new_file_can_be_taken_back() {
        let root = repository_with("added", &[("a.txt", "one\n")]);
        fs::write(root.join("b.txt"), "one\ntwo\nthree\n").unwrap();
        run(&root, &["add", "b.txt"]).unwrap();
        let patch = read(&root, "b.txt", true);
        let two = patch.between(Place::New(2), Place::New(2));
        stage(&root, "b.txt", &patch, &two, true).unwrap();
        assert_eq!(run(&root, &["show", ":b.txt"]).unwrap(), "one\nthree\n");
        fs::remove_dir_all(root).unwrap();
    }
}
