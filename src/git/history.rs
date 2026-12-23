use super::{command, run};
use std::ops::Range;
use std::path::Path;

const HEADER: &str = "--format=%x1e%H%x1f%h%x1f%ct%x1f%an%x1f%s%x1f";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    pub hash: String,
    pub short: String,
    pub at_ms: u64,
    pub author: String,
    pub subject: String,
    pub path: String,
    pub before: String,
    pub added: Option<usize>,
    pub removed: Option<usize>,
    pub patch: Option<String>,
}

fn header(record: &str) -> Option<(Entry, &str)> {
    let mut fields = record.splitn(6, '\u{1f}');
    let entry = Entry {
        hash: fields.next()?.to_owned(),
        short: fields.next()?.to_owned(),
        at_ms: fields.next()?.parse::<u64>().ok()? * 1_000,
        author: fields.next()?.to_owned(),
        subject: fields.next()?.to_owned(),
        ..Entry::default()
    };
    Some((entry, fields.next()?))
}

fn parse_file_log(output: &str) -> Vec<Entry> {
    output
        .split('\u{1e}')
        .filter_map(|record| {
            let (mut entry, rest) = header(record)?;
            let mut fields = rest.trim_start_matches(['\0', '\n']).split('\0');
            let mut counts = fields.next()?.splitn(3, '\t');
            entry.added = counts.next()?.parse().ok();
            entry.removed = counts.next()?.parse().ok();
            match counts.next()? {
                "" => {
                    entry.before = fields.next()?.to_owned();
                    entry.path = fields.next()?.to_owned();
                }
                path => {
                    entry.before = path.to_owned();
                    entry.path = path.to_owned();
                }
            }
            Some(entry)
        })
        .collect()
}

fn parse_line_log(output: &str) -> Vec<Entry> {
    output
        .split('\u{1e}')
        .filter_map(|record| {
            let (mut entry, patch) = header(record)?;
            let patch = patch.trim_start_matches('\n');
            let named = |mark: &str| {
                patch.lines().find_map(|line| {
                    let name = line.strip_prefix(mark)?;
                    Some(name.trim_end_matches('\t').to_owned())
                })
            };
            entry.path = named("+++ b/")?;
            entry.before = named("--- a/").unwrap_or_else(|| entry.path.clone());
            let changed = |mark: char, file: &str| {
                patch
                    .lines()
                    .filter(|line| line.starts_with(mark) && !line.starts_with(file))
                    .count()
            };
            entry.added = Some(changed('+', "+++ "));
            entry.removed = Some(changed('-', "--- "));
            entry.patch = Some(patch.to_owned());
            Some(entry)
        })
        .collect()
}

pub fn of_file(root: &Path, path: &str, limit: usize) -> Result<Vec<Entry>, String> {
    let limit = limit.to_string();
    run(
        root,
        &[
            "--literal-pathspecs",
            "log",
            "--follow",
            "-z",
            "--numstat",
            HEADER,
            "-n",
            &limit,
            "--",
            path,
        ],
    )
    .map(|output| parse_file_log(&output))
}

pub fn of_lines(
    root: &Path,
    path: &str,
    lines: (usize, usize),
    limit: usize,
) -> Result<Vec<Entry>, String> {
    let range = format!("-L{},{}:{path}", lines.0, lines.1);
    let limit = limit.to_string();
    run(
        root,
        &["log", &range, "--no-ext-diff", HEADER, "-n", &limit],
    )
    .map(|output| parse_line_log(&output))
}

pub fn content(root: &Path, hash: &str, path: &str) -> Option<Vec<u8>> {
    let output = command(root)
        .arg("show")
        .arg(format!("{hash}:{path}"))
        .output()
        .ok()?;
    output.status.success().then_some(output.stdout)
}

pub fn committed_lines(
    changes: &[(Range<usize>, Range<usize>)],
    lines: (usize, usize),
) -> Option<(usize, usize)> {
    let before = |line: usize, end: bool| {
        let mut shift = 0isize;
        for (old, new) in changes {
            if new.end <= line {
                shift += old.len() as isize - new.len() as isize;
            } else if new.start <= line {
                return if end { old.end } else { old.start };
            }
        }
        (line as isize + shift) as usize + usize::from(end)
    };
    let (first, end) = (before(lines.0 - 1, false), before(lines.1 - 1, true));
    (end > first).then_some((first + 1, end))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_file_is_followed_through_a_rename_and_read_in_pages() {
        let root = std::env::temp_dir().join(format!("lattice-log-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        for args in [
            &["init", "-q", "-b", "main"][..],
            &["config", "user.name", "Test"],
            &["config", "user.email", "test@example.invalid"],
            &["config", "core.autocrlf", "false"],
        ] {
            run(&root, args).unwrap();
        }
        let save = |name: &str, text: &str, told: &str| {
            fs::write(root.join(name), text).unwrap();
            run(&root, &["add", "-A"]).unwrap();
            run(&root, &["commit", "-qm", told]).unwrap();
        };
        save("é [a].txt", "one\ntwo\nthree\n", "first");
        run(&root, &["mv", "é [a].txt", "b c.txt"]).unwrap();
        run(&root, &["commit", "-qm", "renamed"]).unwrap();
        save("b c.txt", "one\nTWO\nthree\n", "shouted");
        save("other.txt", "x\n", "unrelated");
        let all = of_file(&root, "b c.txt", 10).unwrap();
        assert_eq!(
            all.iter().map(|e| e.subject.as_str()).collect::<Vec<_>>(),
            ["shouted", "renamed", "first"]
        );
        assert_eq!((all[0].added, all[0].removed), (Some(1), Some(1)));
        assert_eq!(
            (all[1].before.as_str(), all[1].path.as_str()),
            ("é [a].txt", "b c.txt")
        );
        assert_eq!(
            content(&root, &all[2].hash, &all[2].path).unwrap(),
            b"one\ntwo\nthree\n"
        );
        assert_eq!(of_file(&root, "b c.txt", 2).unwrap(), all[..2]);
        let lines = of_lines(&root, "b c.txt", (2, 2), 10).unwrap();
        assert_eq!(
            lines.iter().map(|e| e.subject.as_str()).collect::<Vec<_>>(),
            ["shouted", "first"]
        );
        assert_eq!((lines[0].added, lines[0].removed), (Some(1), Some(1)));
        assert_eq!(lines[1].path, "é [a].txt");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn lines_on_screen_are_found_in_the_committed_file() {
        let added = [(1..1, 1..3)];
        assert_eq!(committed_lines(&added, (4, 5)), Some((2, 3)));
        assert_eq!(committed_lines(&added, (2, 3)), None);
        assert_eq!(committed_lines(&added, (1, 4)), Some((1, 2)));
        let changed = [(2..4, 2..3)];
        assert_eq!(committed_lines(&changed, (3, 3)), Some((3, 4)));
        assert_eq!(committed_lines(&changed, (4, 4)), Some((5, 5)));
        assert_eq!(committed_lines(&[], (7, 9)), Some((7, 9)));
    }
}
