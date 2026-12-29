use crate::local_history::{self, Why};
use crate::mailbox::locked;
use crate::{files, git};
use regex::{Regex, RegexBuilder};
use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::process::{Child, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::SystemTime;

pub const CAP: usize = 2_000;
const BEFORE: usize = 24;
const AFTER: usize = 160;
const WIDEST: usize = 4;
const BOM: &[u8] = "\u{feff}".as_bytes();

#[derive(Clone, Default, PartialEq)]
pub struct Query {
    pub text: String,
    pub case: bool,
    pub word: bool,
    pub regex: bool,
    pub include: String,
    pub exclude: String,
}

#[derive(Debug)]
pub struct Hit {
    pub line: u32,
    pub column: u32,
    pub span: Range<usize>,
    pub preview: [String; 3],
    whole: u64,
}

#[derive(Debug)]
pub struct File {
    pub path: PathBuf,
    pub name: String,
    pub hits: Vec<Hit>,
}

#[derive(Debug)]
pub struct Found {
    pub files: Vec<File>,
    pub count: usize,
    pub more: bool,
    pub started: SystemTime,
}

pub struct Change {
    path: PathBuf,
    before: Vec<u8>,
    after: Vec<u8>,
}

#[derive(Default)]
struct Running {
    stopped: bool,
    child: Option<Child>,
}

#[derive(Clone, Default)]
pub struct Stop(Arc<Mutex<Running>>);

impl Stop {
    fn kill(running: &mut Running) {
        if let Some(mut child) = running.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    pub fn stop(&self) {
        let mut running = locked(&self.0);
        running.stopped = true;
        Self::kill(&mut running);
    }
}

fn patterns(typed: &str) -> Vec<String> {
    let mut whole = Vec::new();
    let (mut depth, mut next) = (0, String::new());
    for letter in typed.chars().chain([',']) {
        depth += match letter {
            '{' => 1,
            '}' => -1,
            _ => 0,
        };
        if letter == ',' && depth <= 0 {
            whole.push(std::mem::take(&mut next));
        } else {
            next.push(letter);
        }
    }
    whole
        .iter()
        .flat_map(|pattern| braces(pattern.trim()))
        .filter_map(|pattern| {
            let pattern = pattern.replace('\\', "/");
            let (inside, anchored) = match pattern.strip_prefix("./") {
                Some(rest) => (rest, true),
                None => (pattern.as_str(), pattern.starts_with("**/")),
            };
            let inside = inside.trim_matches('/');
            (!inside.is_empty()).then(|| match anchored {
                true => inside.to_owned(),
                false => format!("**/{inside}"),
            })
        })
        .collect()
}

fn braces(pattern: &str) -> Vec<String> {
    let Some((before, rest)) = pattern.split_once('{') else {
        return vec![pattern.to_owned()];
    };
    let Some((choices, after)) = rest.split_once('}') else {
        return vec![pattern.to_owned()];
    };
    choices
        .split(',')
        .flat_map(|choice| braces(&format!("{before}{}{after}", choice.trim())))
        .collect()
}

fn pathspecs(include: &str, exclude: &str, repository: bool) -> Vec<String> {
    let both = |magic: &'static str, typed: &str| {
        patterns(typed).into_iter().flat_map(move |pattern| {
            [
                format!(":({magic}){pattern}"),
                format!(":({magic}){pattern}/**"),
            ]
        })
    };
    let heavy = files::MARKS
        .into_iter()
        .chain([".git"])
        .filter(|_| !repository)
        .map(|mark| format!(":(exclude,glob)**/{mark}/**"));
    both("glob,icase", include)
        .chain(both("exclude,glob,icase", exclude))
        .chain(heavy)
        .collect()
}

fn marked(line: &[u8], room: usize) -> (Vec<u8>, Vec<Range<usize>>) {
    let (mut plain, mut spans, mut open) = (Vec::new(), Vec::new(), None);
    let mut rest = line;
    while let Some(&byte) = rest.first() {
        if let Some(after) = rest.strip_prefix(b"\x1b[31m") {
            open = Some(plain.len());
            rest = after;
        } else if let Some(after) = rest.strip_prefix(b"\x1b[m") {
            spans.extend(
                open.take()
                    .filter(|_| spans.len() < room)
                    .map(|start| start..plain.len()),
            );
            rest = after;
        } else {
            plain.push(byte);
            rest = &rest[1..];
        }
    }
    (plain, spans)
}

fn parse(record: &[u8], room: usize) -> Option<(String, Vec<Hit>)> {
    let mut fields = record.splitn(3, |&byte| byte == 0);
    let path = String::from_utf8_lossy(fields.next()?).into_owned();
    let line = std::str::from_utf8(fields.next()?).ok()?.parse().ok()?;
    let text = fields.next()?;
    let text = text.strip_suffix(b"\n").unwrap_or(text);
    let text = text.strip_suffix(b"\r").unwrap_or(text);
    let (plain, spans) = marked(text, room);
    let whole = files::hashed(&plain);
    let shown = |bytes: &[u8]| String::from_utf8_lossy(bytes).replace('\t', " ");
    let start = match line {
        1 if plain.starts_with(BOM) => BOM.len(),
        _ => 0,
    };
    let (mut read, mut column) = (start, 1);
    let hits = spans
        .into_iter()
        .map(|span| {
            let passed = &plain[read.min(span.start)..span.start];
            column += String::from_utf8_lossy(passed).chars().count() as u32;
            read = span.start;
            let before = plain[start.min(span.start)..span.start].trim_ascii_start();
            let before = shown(&before[before.len().saturating_sub(WIDEST * (BEFORE + 1))..]);
            let near = |from: usize, to: usize| {
                shown(&plain[from..to.min(from + WIDEST * AFTER)])
                    .chars()
                    .take(AFTER)
                    .collect()
            };
            let cut = before.chars().count().saturating_sub(BEFORE);
            let lead = if cut > 0 { "…" } else { "" };
            Hit {
                line,
                column,
                preview: [
                    format!("{lead}{}", before.chars().skip(cut).collect::<String>()),
                    near(span.start, span.end),
                    near(span.end, plain.len()),
                ],
                span,
                whole,
            }
        })
        .collect();
    Some((path, hits))
}

fn grep(root: &Path, query: &Query) -> std::process::Command {
    let repository = git::root(root).is_some();
    let mut command = git::without_launcher(root);
    for setting in [
        "color.grep.match=red",
        "color.grep.matchSelected=red",
        "color.grep.filename=normal",
        "color.grep.lineNumber=normal",
        "color.grep.separator=normal",
        "color.grep.selected=normal",
        "color.grep.context=normal",
        "color.grep.function=normal",
        "color.grep.column=normal",
        "grep.column=false",
        "grep.fullName=false",
        "submodule.recurse=false",
    ] {
        command.args(["-c", setting]);
    }
    command.args([
        "grep",
        "--color=always",
        "-n",
        "-I",
        "-z",
        "--exclude-standard",
        if repository {
            "--untracked"
        } else {
            "--no-index"
        },
        if query.regex { "-P" } else { "-F" },
    ]);
    if !query.case {
        command.arg("-i");
    }
    if query.word {
        command.arg("-w");
    }
    command.args(["-e", &query.text, "--"]).args(pathspecs(
        &query.include,
        &query.exclude,
        repository,
    ));
    command
}

pub fn run(roots: &[PathBuf], query: &Query, stop: &Stop) -> Result<Found, String> {
    let mut found = Found {
        files: Vec::new(),
        count: 0,
        more: false,
        started: SystemTime::now(),
    };
    for root in roots {
        let mut child = grep(root, query)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| format!("couldn't start git: {error}"))?;
        let (Some(out), Some(mut errors)) = (child.stdout.take(), child.stderr.take()) else {
            continue;
        };
        {
            let mut running = locked(&stop.0);
            running.child = Some(child);
            if running.stopped {
                Stop::kill(&mut running);
                return Ok(found);
            }
        }
        let complaints = thread::spawn(move || {
            let mut text = String::new();
            let _ = errors.read_to_string(&mut text);
            text
        });
        let mut out = BufReader::new(out);
        let mut record = Vec::new();
        while !found.more
            && out
                .read_until(b'\n', &mut record)
                .map_err(|error| error.to_string())?
                > 0
        {
            if let Some((name, mut hits)) = parse(&record, CAP - found.count + 1) {
                if found.count + hits.len() > CAP {
                    hits.truncate(CAP - found.count);
                    found.more = true;
                }
                found.count += hits.len();
                let path = root.join(name.replace('/', std::path::MAIN_SEPARATOR_STR));
                match found.files.last_mut() {
                    Some(file) if file.path == path => file.hits.extend(hits),
                    _ if hits.is_empty() => {}
                    _ => found.files.push(File { path, name, hits }),
                }
            }
            record.clear();
        }
        let mut running = locked(&stop.0);
        if found.more || running.stopped {
            Stop::kill(&mut running);
            return Ok(found);
        }
        let Some(mut child) = running.child.take() else {
            return Ok(found);
        };
        drop(running);
        let status = child.wait().map_err(|error| error.to_string())?;
        if !matches!(status.code(), Some(0 | 1)) {
            let text = complaints.join().unwrap_or_default();
            let text = text.trim().trim_start_matches("fatal: ");
            return Err(text.trim_start_matches("-e option, ").to_owned());
        }
    }
    Ok(found)
}

pub struct With {
    text: String,
    pattern: Option<Regex>,
}

pub fn template(typed: &str, groups: usize) -> String {
    let mut made = String::new();
    let mut letters = typed.chars().peekable();
    while let Some(letter) = letters.next() {
        let next = letters.peek().copied();
        match (letter, next) {
            ('\\', Some(escaped @ ('n' | 'r' | 't' | '\\'))) => {
                letters.next();
                made.push(match escaped {
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    other => other,
                });
            }
            ('$', Some('$')) => {
                letters.next();
                made.push_str("$$");
            }
            ('$', Some('&')) => {
                letters.next();
                made.push_str("${0}");
            }
            ('$', _) => {
                let mut group = None;
                while let Some(digit) = letters.peek().and_then(|next| next.to_digit(10)) {
                    let longer = group.unwrap_or(0) * 10 + digit as usize;
                    if longer >= groups {
                        break;
                    }
                    group = Some(longer);
                    letters.next();
                }
                match group {
                    Some(group) => made.push_str(&format!("${{{group}}}")),
                    None => made.push_str("$$"),
                }
            }
            (letter, _) => made.push(letter),
        }
    }
    made
}

impl With {
    pub fn new(query: &Query, typed: &str) -> Result<Self, String> {
        if !query.regex || !typed.contains(['$', '\\']) {
            return Ok(Self {
                text: typed.to_owned(),
                pattern: None,
            });
        }
        let pattern = RegexBuilder::new(&query.text)
            .case_insensitive(!query.case)
            .build()
            .map_err(|_| {
                "Capture groups such as $1 are unavailable for the expression".to_owned()
            })?;
        Ok(Self {
            text: template(typed, pattern.captures_len()),
            pattern: Some(pattern),
        })
    }

    pub fn put(&self, line: &str, span: &Range<usize>) -> Option<String> {
        let Some(pattern) = &self.pattern else {
            return Some(self.text.clone());
        };
        let found = pattern
            .captures_at(line, span.start)
            .filter(|found| found.get(0).is_some_and(|all| all.range() == *span))?;
        let mut put = String::new();
        found.expand(&self.text, &mut put);
        Some(put)
    }
}

fn replaced(content: &[u8], hits: &[Hit], with: &With) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(content.len());
    let mut used = 0;
    for (at, line) in content.split_inclusive(|&byte| byte == b'\n').enumerate() {
        let here = hits
            .iter()
            .filter(|hit| hit.line as usize == at + 1)
            .collect::<Vec<_>>();
        if here.is_empty() {
            out.extend_from_slice(line);
            continue;
        }
        let text = line.strip_suffix(b"\n").unwrap_or(line);
        let text = text.strip_suffix(b"\r").unwrap_or(text);
        let shown = std::str::from_utf8(text).ok()?;
        let mut done = 0;
        for hit in here {
            if hit.whole != files::hashed(text) {
                return None;
            }
            out.extend_from_slice(&line[done..hit.span.start]);
            let put = with.put(shown, &hit.span)?;
            if line.ends_with(b"\r\n") {
                out.extend_from_slice(put.replace("\r\n", "\n").replace('\n', "\r\n").as_bytes());
            } else {
                out.extend_from_slice(put.as_bytes());
            }
            done = hit.span.end;
            used += 1;
        }
        out.extend_from_slice(&line[done..]);
    }
    (used == hits.len()).then_some(out)
}

pub fn replace(
    file: &File,
    only: Option<usize>,
    with: &With,
    searched: SystemTime,
    data: &Path,
) -> Result<Change, String> {
    let name = &file.name;
    let problem = |error: std::io::Error| format!("{name}: {error}");
    let stale = || format!("{name} changed since the search");
    let modified = fs::metadata(&file.path)
        .and_then(|metadata| metadata.modified())
        .map_err(problem)?;
    if modified > searched {
        return Err(stale());
    }
    let before = fs::read(&file.path).map_err(problem)?;
    if std::str::from_utf8(&before).is_err() {
        return Err(format!("Skipped {name} because it isn't UTF-8"));
    }
    let hits = match only {
        Some(at) => std::slice::from_ref(file.hits.get(at).ok_or_else(stale)?),
        None => &file.hits,
    };
    let after = replaced(&before, hits, with).ok_or_else(stale)?;
    let is_written = local_history::keep_bytes(data, &file.path, &before, Why::Replaced)
        .and_then(|()| files::write_over(&file.path, &before, &after))
        .map_err(problem)?;
    if !is_written {
        return Err(stale());
    }
    Ok(Change {
        path: file.path.clone(),
        before,
        after,
    })
}

pub fn undo(changes: &[Change]) -> Result<(), String> {
    let kept = changes
        .iter()
        .filter(|change| {
            let written = files::write_over(&change.path, &change.after, &change.before);
            !matches!(written, Ok(true))
        })
        .map(|change| files::name(&change.path))
        .collect::<Vec<_>>();
    if kept.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "Skipped because the file changed after replacement: {}",
            kept.join(", ")
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn query(text: &str) -> Query {
        Query {
            text: text.to_owned(),
            ..Query::default()
        }
    }

    fn found(root: &Path, query: &Query) -> Vec<(String, u32, u32)> {
        run(&[root.to_owned()], query, &Stop::default())
            .unwrap()
            .files
            .iter()
            .flat_map(|file| {
                file.hits
                    .iter()
                    .map(|hit| (file.name.clone(), hit.line, hit.column))
            })
            .collect()
    }

    fn at(name: &str, line: u32, column: u32) -> (String, u32, u32) {
        (name.to_owned(), line, column)
    }

    #[test]
    fn include_and_leave_out_patterns_work_like_vs_code() {
        assert_eq!(
            patterns(r"*.ts, src\lib/ ,./docs,**/x,*.{js,css}, "),
            [
                "**/*.ts",
                "**/src/lib",
                "docs",
                "**/x",
                "**/*.js",
                "**/*.css"
            ]
        );
        assert_eq!(
            pathspecs("./a", "b", true),
            [
                ":(glob,icase)a",
                ":(glob,icase)a/**",
                ":(exclude,glob,icase)**/b",
                ":(exclude,glob,icase)**/b/**"
            ]
        );
        assert!(pathspecs("", "", false).contains(&":(exclude,glob)**/node_modules/**".to_owned()));
    }

    #[test]
    fn a_grep_line_gives_every_match_with_its_column() {
        let (path, hits) = parse(
            b"a b.txt\x001\x00\xef\xbb\xbf\t\xc3\xa9 \x1b[31mone\x1b[m \x1b[31mone\x1b[m\r\n",
            CAP,
        )
        .unwrap();
        assert_eq!(path, "a b.txt");
        let columns = hits.iter().map(|hit| hit.column).collect::<Vec<_>>();
        assert_eq!(columns, [4, 8]);
        assert_eq!(hits[0].preview, ["é ", "one", " one"]);
        assert_eq!(hits[1].preview, ["é one ", "one", ""]);
    }

    #[test]
    fn a_very_long_line_is_read_only_as_far_as_its_matches_are_shown() {
        let line = "\x1b[31mone\x1b[m, two ".repeat(200_000);
        let (_, hits) = parse(format!("a.txt\x007\x00{line}\n").as_bytes(), 1_000).unwrap();
        assert_eq!(hits.len(), 1_000);
        let last = &hits[999];
        assert_eq!((last.column, last.span.start), (999 * 9 + 1, 999 * 9));
        let before = format!("…{}", &"one, two ".repeat(4)[36 - BEFORE..]);
        assert_eq!(last.preview[..2], [before, "one".to_owned()]);
        assert_eq!(last.preview[2].chars().count(), AFTER);
    }

    #[test]
    fn a_regular_expression_replace_can_use_its_groups() {
        let grouped = Query {
            regex: true,
            ..query(r"(\w+)=(\d+)")
        };
        let with = With::new(&grouped, "$2x = $1 $& $$").unwrap();
        assert_eq!(with.put("say A=12;", &(4..8)).unwrap(), "12x = A A=12 $");
        assert_eq!(with.put("say A=12;", &(5..8)), None);
        let literal = With::new(&query("a"), "$1").unwrap();
        assert_eq!(literal.put("a", &(0..1)).unwrap(), "$1");
    }

    #[test]
    fn searching_and_replacing_keeps_line_endings_and_refuses_stale_files() {
        for repository in [false, true] {
            let root = std::env::temp_dir().join(format!(
                "lattice-search-{repository}-{}",
                std::process::id()
            ));
            let data = root.with_extension("data");
            fs::create_dir_all(root.join("sub")).unwrap();
            if repository {
                git::run(&root, &["init", "-q"]).unwrap();
            }
            let windows = "\u{feff}-dash (x) Dash\r\nother\r\n-dash\r\n";
            fs::write(root.join("a.txt"), windows).unwrap();
            fs::write(root.join("sub/b.md"), "dashes -DASH\n").unwrap();
            fs::write(root.join("c.bin"), b"-dash\0").unwrap();
            assert_eq!(
                found(&root, &query("-dash")),
                [at("a.txt", 1, 1), at("a.txt", 3, 1), at("sub/b.md", 1, 8)]
            );
            let exact = Query {
                case: true,
                word: true,
                ..query("Dash")
            };
            assert_eq!(found(&root, &exact), [at("a.txt", 1, 11)]);
            assert_eq!(found(&root, &query("(x)")), [at("a.txt", 1, 7)]);
            let pattern = Query {
                regex: true,
                include: "sub".to_owned(),
                ..query("das+h(es)?")
            };
            assert_eq!(
                found(&root, &pattern),
                [at("sub/b.md", 1, 1), at("sub/b.md", 1, 9)]
            );
            let broken = Query {
                regex: true,
                ..query("(")
            };
            assert!(run(std::slice::from_ref(&root), &broken, &Stop::default()).is_err());
            assert!(found(&root, &query("zebra")).is_empty());

            let results = run(
                std::slice::from_ref(&root),
                &query("-dash"),
                &Stop::default(),
            )
            .unwrap();
            let first = &results.files[0];
            let plus = With::new(&query("-dash"), "+").unwrap();
            let one = replace(first, Some(1), &plus, results.started, &data).unwrap();
            assert_eq!(
                fs::read_to_string(root.join("a.txt")).unwrap(),
                "\u{feff}-dash (x) Dash\r\nother\r\n+\r\n"
            );
            assert!(replace(first, None, &plus, results.started, &data).is_err());
            undo(std::slice::from_ref(&one)).unwrap();
            assert_eq!(fs::read_to_string(root.join("a.txt")).unwrap(), windows);
            let results = run(
                std::slice::from_ref(&root),
                &query("-dash"),
                &Stop::default(),
            )
            .unwrap();
            let nothing = With::new(&query("-dash"), "").unwrap();
            let all = replace(&results.files[0], None, &nothing, results.started, &data).unwrap();
            assert_eq!(
                fs::read_to_string(root.join("a.txt")).unwrap(),
                "\u{feff} (x) Dash\r\nother\r\n\r\n"
            );
            fs::write(root.join("a.txt"), "edited").unwrap();
            assert!(undo(std::slice::from_ref(&all)).is_err());
            assert_eq!(fs::read_to_string(root.join("a.txt")).unwrap(), "edited");
            let kept = local_history::versions(&data, &root.join("a.txt"));
            assert_eq!(kept[0].why, Why::Replaced);
            assert_eq!(
                local_history::contents(&kept[0].file).unwrap(),
                windows.as_bytes()
            );
            fs::remove_dir_all(&data).unwrap();
            fs::remove_dir_all(&root)
                .or_else(|_| remove_read_only(&root))
                .unwrap();
        }
    }

    fn remove_read_only(folder: &Path) -> std::io::Result<()> {
        for entry in fs::read_dir(folder)?.flatten() {
            if entry.file_type()?.is_dir() {
                remove_read_only(&entry.path())?;
            } else {
                let mut permissions = entry.metadata()?.permissions();
                #[allow(clippy::permissions_set_readonly_false)]
                permissions.set_readonly(false);
                fs::set_permissions(entry.path(), permissions)?;
                fs::remove_file(entry.path())?;
            }
        }
        fs::remove_dir(folder)
    }

    #[test]
    fn a_long_list_of_matches_is_capped_and_says_so() {
        let root = std::env::temp_dir().join(format!("lattice-cap-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("many.txt"), "x x x\n".repeat(1_000)).unwrap();
        let results = run(std::slice::from_ref(&root), &query("x"), &Stop::default()).unwrap();
        assert_eq!((results.count, results.more), (CAP, true));
        assert_eq!(results.files[0].hits.len(), CAP);
        fs::remove_dir_all(root).unwrap();
    }
}
