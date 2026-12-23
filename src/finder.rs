use crate::{files, git};
use gpui_kit::Global;
use std::collections::{BTreeSet, HashMap, VecDeque};
use std::path::{MAIN_SEPARATOR, Path, PathBuf};
use std::sync::Arc;
use std::thread;

const WALKED: usize = 300_000;
const IN_NAME: i32 = 10_000;

#[derive(Default)]
pub struct Cache(pub HashMap<PathBuf, Arc<Vec<String>>>);

impl Global for Cache {}

pub fn files(root: &Path) -> Vec<String> {
    let mut found = git::root(root)
        .and_then(|_| listed(root).ok())
        .unwrap_or_else(|| walked(root));
    found.sort_unstable();
    found
}

fn listed(root: &Path) -> Result<Vec<String>, String> {
    Ok(git::run(
        root,
        &[
            "ls-files",
            "-co",
            "--exclude-standard",
            "--deduplicate",
            "-z",
        ],
    )?
    .split('\0')
    .filter(|path| !path.is_empty() && !path.ends_with('/'))
    .map(str::to_owned)
    .collect())
}

fn walked(root: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut waiting = VecDeque::from([(root.to_owned(), String::new())]);
    while let Some((folder, prefix)) = waiting.pop_front() {
        for item in files::list(&folder).unwrap_or_default() {
            if !item.folder {
                found.push(format!("{prefix}{}", item.name));
            } else if !item.quiet {
                waiting.push_back((item.path, format!("{prefix}{}/", item.name)));
            }
        }
        if found.len() >= WALKED {
            break;
        }
    }
    found
}

pub fn folders(files: &[String]) -> Vec<String> {
    let mut found = BTreeSet::new();
    for file in files {
        let mut path = file.as_str();
        while let Some((folder, _)) = path.rsplit_once('/')
            && found.insert(folder)
        {
            path = folder;
        }
    }
    found.into_iter().map(str::to_owned).collect()
}

pub fn relative(root: &Path, path: &Path) -> Option<String> {
    let inside = path.strip_prefix(root).ok()?.to_str()?;
    Some(inside.replace(MAIN_SEPARATOR, "/"))
}

pub fn split_position(query: &str) -> (&str, Option<(u32, u32)>) {
    let mut name = query.trim().trim_end_matches(':');
    let mut numbers = Vec::new();
    while numbers.len() < 2
        && let Some((before, last)) = name.rsplit_once(':')
        && let Ok(number) = last.parse::<u32>()
    {
        numbers.insert(0, number.max(1));
        name = before;
    }
    let position = numbers
        .first()
        .map(|&line| (line, numbers.get(1).copied().unwrap_or(1)));
    (name, position)
}

fn folded(letter: char) -> char {
    if letter.is_ascii() {
        letter.to_ascii_lowercase()
    } else {
        letter.to_lowercase().next().unwrap_or(letter)
    }
}

pub fn words(query: &str) -> Vec<Vec<char>> {
    query
        .split_whitespace()
        .map(|word| {
            word.chars()
                .map(|letter| folded(if letter == '\\' { '/' } else { letter }))
                .collect()
        })
        .collect()
}

#[derive(Default)]
pub struct Matcher {
    letters: Vec<char>,
    scores: Vec<i32>,
    from: Vec<usize>,
}

impl Matcher {
    pub fn score(&mut self, word: &[char], text: &str) -> Option<i32> {
        let mut wanted = word.iter();
        let mut next = wanted.next();
        for letter in text.chars() {
            if Some(&folded(letter)) == next {
                next = wanted.next();
            }
        }
        if next.is_some() || word.is_empty() {
            return None;
        }
        self.letters.clear();
        self.letters.extend(text.chars());
        let width = self.letters.len();
        self.scores.clear();
        self.scores.resize(width * word.len(), i32::MIN);
        self.from.clear();
        self.from.resize(width * word.len(), 0);
        for (row, &wanted) in word.iter().enumerate() {
            let mut best = (i32::MIN, 0);
            for at in row..width {
                if row > 0 && at >= 2 {
                    let earlier = self.scores[(row - 1) * width + at - 2];
                    if earlier > best.0 {
                        best = (earlier, at - 2);
                    }
                }
                if folded(self.letters[at]) != wanted {
                    continue;
                }
                let before = at.checked_sub(1).map(|before| self.letters[before]);
                let bonus = match before {
                    None => 8,
                    Some('/' | '_' | '-' | '.' | ' ') => 7,
                    Some(before) if before.is_lowercase() && self.letters[at].is_uppercase() => 6,
                    _ => 0,
                };
                let (score, from) = if row == 0 {
                    (0, 0)
                } else {
                    let beside = self.scores[(row - 1) * width + at - 1];
                    let joined = beside.saturating_add(5);
                    let jumped = best.0.saturating_sub(1);
                    if beside != i32::MIN && joined >= jumped {
                        (joined, at - 1)
                    } else if best.0 != i32::MIN {
                        (jumped, best.1)
                    } else {
                        continue;
                    }
                };
                self.scores[row * width + at] = score + 1 + bonus;
                self.from[row * width + at] = from;
            }
        }
        let last = (word.len() - 1) * width;
        self.scores[last..].iter().copied().max()
    }

    pub fn positions(&mut self, word: &[char], text: &str) -> Vec<usize> {
        if self.score(word, text).is_none() {
            return Vec::new();
        }
        let width = self.letters.len();
        let last = (word.len() - 1) * width;
        let mut at = (0..width)
            .rev()
            .max_by_key(|&at| self.scores[last + at])
            .unwrap_or_default();
        let mut found = vec![at];
        for row in (1..word.len()).rev() {
            at = self.from[row * width + at];
            found.push(at);
        }
        found.reverse();
        found
    }

    fn path(&mut self, words: &[Vec<char>], path: &str) -> Option<i32> {
        let name = path.rsplit('/').next().unwrap_or(path);
        words.iter().try_fold(0, |total, word| {
            let score = match self.score(word, name) {
                Some(score) => {
                    let whole = name.chars().map(folded).eq(word.iter().copied());
                    IN_NAME + score + if whole { 100 } else { 0 }
                }
                None => self.score(word, path)?,
            };
            Some(total + score)
        })
    }
}

#[derive(Debug, PartialEq)]
pub struct Found<'a> {
    pub root: usize,
    pub path: &'a str,
    pub recent: bool,
}

pub fn rank<'a>(
    roots: &[&'a [String]],
    query: &str,
    recent: &[(usize, String)],
    limit: usize,
) -> Vec<Found<'a>> {
    let words = words(query);
    let used = recent
        .iter()
        .enumerate()
        .map(|(age, (root, path))| ((*root, path.as_str()), age))
        .collect::<HashMap<_, _>>();
    let threads = thread::available_parallelism().map_or(1, |threads| threads.get());
    let (words, used) = (&words, &used);
    let mut found = thread::scope(|scope| {
        let working = roots
            .iter()
            .enumerate()
            .flat_map(|(root, paths)| {
                paths
                    .chunks(paths.len().div_ceil(threads).max(1))
                    .map(move |chunk| (root, chunk))
            })
            .map(|(root, chunk)| {
                scope.spawn(move || {
                    let mut matcher = Matcher::default();
                    chunk
                        .iter()
                        .filter_map(|path| {
                            let score = if words.is_empty() {
                                0
                            } else {
                                matcher.path(words, path)?
                            };
                            let age = used.get(&(root, path.as_str())).copied();
                            let name = path.len() - path.rfind('/').map_or(0, |at| at + 1);
                            let order = (
                                age.is_none(),
                                if words.is_empty() { age } else { None },
                                -score,
                                if words.is_empty() { 0 } else { name },
                                if words.is_empty() { 0 } else { path.len() },
                            );
                            Some((order, root, path.as_str()))
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect::<Vec<_>>();
        working
            .into_iter()
            .flat_map(|worker| worker.join().unwrap())
            .collect::<Vec<_>>()
    });
    if found.len() > limit {
        found.select_nth_unstable(limit);
        found.truncate(limit);
    }
    found.sort_unstable();
    found
        .into_iter()
        .map(|(order, root, path)| Found {
            root,
            path,
            recent: !order.0,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(list: &[&str]) -> Vec<String> {
        list.iter().map(|&path| path.to_owned()).collect()
    }

    fn order<'a>(all: &'a [String], query: &str, recent: &[(usize, String)]) -> Vec<&'a str> {
        rank(&[all], query, recent, 10)
            .into_iter()
            .map(|found| found.path)
            .collect()
    }

    #[test]
    fn names_come_before_paths_and_recent_files_before_the_rest() {
        let all = paths(&[
            "main/notes.md",
            "src/domain.rs",
            "src/main.rs",
            "src/ui/main_menu.rs",
        ]);
        assert_eq!(
            order(&all, "main", &[]),
            [
                "src/main.rs",
                "src/ui/main_menu.rs",
                "src/domain.rs",
                "main/notes.md"
            ]
        );
        assert_eq!(order(&all, "mm", &[])[0], "src/ui/main_menu.rs");
        assert_eq!(order(&all, r"ui\main", &[]), ["src/ui/main_menu.rs"]);
        assert_eq!(order(&all, "main ui", &[]), ["src/ui/main_menu.rs"]);
        assert_eq!(order(&all, "zebra", &[]), [""; 0]);
        let recent = [(0, "src/domain.rs".to_owned())];
        assert_eq!(order(&all, "main", &recent)[0], "src/domain.rs");
        assert_eq!(
            order(&all, "", &recent)[..2],
            ["src/domain.rs", "main/notes.md"]
        );
    }

    #[test]
    fn matched_letters_prefer_the_starts_of_words() {
        let mut matcher = Matcher::default();
        let word = words("fv").remove(0);
        assert_eq!(matcher.positions(&word, "offer_FileView.rs"), [6, 10]);
        assert_eq!(matcher.positions(&word, "nothing"), [0usize; 0]);
    }

    #[test]
    fn a_line_and_column_are_read_from_the_end() {
        assert_eq!(split_position("main.rs"), ("main.rs", None));
        assert_eq!(split_position("main.rs:"), ("main.rs", None));
        assert_eq!(split_position("main.rs:12"), ("main.rs", Some((12, 1))));
        assert_eq!(split_position("main.rs:12:7"), ("main.rs", Some((12, 7))));
        assert_eq!(split_position("a:b"), ("a:b", None));
    }

    #[test]
    fn every_folder_above_a_file_is_named_once() {
        let files = paths(&["a.md", "src/main.rs", "src/ui/list.rs", "src/ui/row.rs"]);
        assert_eq!(folders(&files), ["src", "src/ui"]);
    }

    #[test]
    fn a_plain_folder_is_walked_without_the_heavy_folders() {
        let root = std::env::temp_dir().join(format!("lattice-finder-{}", std::process::id()));
        for folder in ["src", "node_modules"] {
            std::fs::create_dir_all(root.join(folder)).unwrap();
            std::fs::write(root.join(folder).join("a.js"), "").unwrap();
        }
        assert_eq!(files(&root), ["src/a.js"]);
        let inside = root.join("src").join("a.js");
        assert_eq!(relative(&root, &inside).as_deref(), Some("src/a.js"));
        std::fs::remove_dir_all(root).unwrap();
    }
}
