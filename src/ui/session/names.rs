use super::SessionTab;
use crate::ui::Open;
use crate::ui::links::open_link;
use crate::ui::parts::after;
use crate::wsl;
use gpui_kit::{AppContext, Context};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const LONGEST: usize = 300;
const ENDS_A_WORD: [char; 11] = ['`', '<', '>', '[', ']', '|', '"', '*', '—', '–', '…'];

type Known = HashMap<String, Option<String>>;

fn is_a_name(word: &str) -> bool {
    word.len() <= LONGEST
        && word.contains(['/', '\\', '.'])
        && word.contains(char::is_alphanumeric)
        && !word.contains("://")
        && !word.starts_with("file:")
        && !word.contains(['<', '>', '|', '?', '*', '"', '%'])
        && (!word.chars().take(2).all(|letter| "/\\".contains(letter)) || is_awake(word))
}

fn is_awake(name: &str) -> bool {
    let place = Path::new(name);
    wsl::split(place).is_some() && !wsl::asleep(place)
}

fn is_far(name: &str, folder: &Path) -> bool {
    let place = Path::new(name);
    place.is_absolute() && wsl::split(place).is_none() && !wsl::is_near(place, folder)
}

fn place_of(name: &str, folder: &Path) -> Option<String> {
    let mut place = name.replace('\\', "/");
    let is_number = |text: &str| !text.is_empty() && text.bytes().all(|one| one.is_ascii_digit());
    if let Some((file, lines)) = place.rsplit_once(':')
        && let Some((first, last)) = lines.split_once('-')
        && is_number(first)
        && is_number(last)
    {
        place = format!("{file}#L{first}");
    }
    match open_link(&place, Some(folder)) {
        Open::File(_) | Open::FileAt { .. } => Some(place),
        Open::Place(_) if place.contains('/') => Some(place),
        _ => None,
    }
}

fn link(shown: &str, name: &str, folder: &Path, known: &mut Known) -> String {
    let place = (is_a_name(name) && !is_far(name, folder)).then(|| {
        let place = known.entry(name.to_owned());
        place.or_insert_with(|| place_of(name, folder)).clone()
    });
    match place.flatten() {
        Some(place) => format!("[{shown}](<{place}>)"),
        None => shown.to_owned(),
    }
}

fn run_of(text: &str, letter: char) -> usize {
    text.len() - text.trim_start_matches(letter).len()
}

fn closed(text: &str, open: char, close: char) -> Option<usize> {
    let mut depth = 0;
    for (at, letter) in text.char_indices() {
        depth += i32::from(letter == open) - i32::from(letter == close);
        if depth == 0 {
            return Some(at + 1);
        }
    }
    None
}

fn code_span(text: &str) -> Option<(usize, usize)> {
    let marks = run_of(text, '`');
    let mut at = marks;
    while let Some(next) = text[at..].find('`') {
        let run = run_of(&text[at + next..], '`');
        if run == marks {
            return Some((marks, at + next + marks));
        }
        at += next + run;
    }
    None
}

fn link_there(text: &str) -> Option<usize> {
    let words = closed(text, '[', ']')?;
    let place = match text[words..].chars().next()? {
        '(' => closed(&text[words..], '(', ')'),
        '[' => closed(&text[words..], '[', ']'),
        _ => None,
    };
    Some(words + place?)
}

fn to_a_place(link: &str) -> Option<String> {
    let words = closed(link, '[', ']')?;
    let place = link[words..].strip_prefix('(')?.strip_suffix(')')?.trim();
    let is_place = Path::new(place).is_absolute() || place.starts_with(['~', '/', '\\']);
    let is_broken = place.contains([' ', '\\']) && !place.contains(['<', '>', '"']);
    ((is_place || place.starts_with("file:")) && is_broken)
        .then(|| format!("{}(<{}>)", &link[..words], place.replace('\\', "/")))
}

fn in_line(mut line: &str, folder: &Path, known: &mut Known, drawn: &mut String) {
    while let Some(first) = line.chars().next() {
        let taken = match first {
            '`' => match code_span(line) {
                Some((1, end)) => {
                    let name = line[1..end - 1].trim();
                    drawn.push_str(&link(&line[..end], name, folder, known));
                    line = &line[end..];
                    continue;
                }
                Some((_, end)) => end,
                None => line.len(),
            },
            '[' => {
                let end = link_there(line).unwrap_or(1);
                let is_picture = drawn.ends_with('!');
                if let Some(link) = to_a_place(&line[..end]).filter(|_| !is_picture) {
                    drawn.push_str(&link);
                    line = &line[end..];
                    continue;
                }
                end
            }
            '<' => line.find('>').map_or(1, |end| end + 1),
            letter if letter.is_whitespace() || ENDS_A_WORD.contains(&letter) => letter.len_utf8(),
            _ => {
                let end = |letter: char| letter.is_whitespace() || ENDS_A_WORD.contains(&letter);
                let word = &line[..line.find(end).unwrap_or(line.len())];
                let name = word.trim_start_matches(['(', '\'', '_', '~']);
                let before = word.len() - name.len();
                let is_in_home = name.starts_with(['/', '\\']) && word[..before].ends_with('~');
                let before = before - usize::from(is_in_home);
                let name = &word[before..];
                let name = name.trim_end_matches(|letter: char| ".,;:!?)'_~".contains(letter));
                drawn.push_str(&word[..before]);
                drawn.push_str(&link(name, name, folder, known));
                drawn.push_str(&word[before + name.len()..]);
                line = &line[word.len()..];
                continue;
            }
        };
        drawn.push_str(&line[..taken]);
        line = &line[taken..];
    }
}

pub fn linked(text: &str, folder: &Path) -> Option<String> {
    let mut drawn = String::with_capacity(text.len());
    let mut known = Known::new();
    let mut fence = None;
    for line in text.split_inclusive('\n') {
        let is_mark = |letter: char| {
            letter.is_whitespace() || letter.is_ascii_digit() || "-+*>.)".contains(letter)
        };
        let start = line.trim_start_matches(is_mark);
        let marks = ['`', '~'].map(|letter| (letter, run_of(start, letter)));
        let marks = marks.into_iter().find(|(_, run)| *run >= 3);
        let is_code = fence.is_some();
        match (fence, marks) {
            (None, Some((letter, run))) if letter == '~' || !start[run..].contains('`') => {
                fence = marks;
            }
            (Some((letter, long)), Some((closes, run)))
                if letter == closes && run >= long && start[run..].trim().is_empty() =>
            {
                fence = None;
            }
            _ => {}
        }
        let is_kept = is_code
            || fence.is_some()
            || line.starts_with("    ")
            || line.starts_with('\t')
            || start.starts_with('<')
            || start.starts_with('[') && start.contains("]:");
        if is_kept {
            drawn.push_str(line);
        } else {
            in_line(line, folder, &mut known, &mut drawn);
        }
    }
    (drawn != text).then_some(drawn)
}

impl SessionTab {
    pub(super) fn with_links(&self, key: String, text: &str, cx: &Context<Self>) -> String {
        let mut names = self.unfolded.names.borrow_mut();
        if let Some((_, linked)) = names.get(&key).filter(|(known, _)| known == text) {
            return linked.clone().unwrap_or_else(|| text.to_owned());
        }
        let folder = self.cwd.clone();
        let is_near = |folder: &PathBuf| wsl::is_on_this_pc(folder) && !wsl::asleep(folder);
        if let Some(folder) = folder.filter(is_near) {
            let words = text.to_owned();
            names.insert(key.clone(), (words.clone(), None));
            let looking = cx.background_spawn(async move {
                let linked = linked(&words, &folder)?;
                Some((words, Some(linked)))
            });
            after(looking, cx, |this, found, cx| {
                if let Some(found) = found {
                    this.unfolded.names.borrow_mut().insert(key, found);
                    cx.notify();
                }
            })
            .detach();
        }
        text.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::session::tests::Told;
    use gpui_kit::TestAppContext;
    use std::fs;
    use std::prelude::v1::test;

    #[gpui_kit::test]
    fn a_name_is_not_looked_up_in_a_folder_of_another_pc(cx: &mut TestAppContext) {
        let told = Told::new("another-pc", cx);
        let hub = told.hub.clone();
        let tab = told.cx.update(|window, cx| {
            cx.new(|cx| SessionTab::past(hub.clone(), "gate".to_owned(), window, cx))
        });
        for (folder, looks) in [(r"\\orchard\share", !cfg!(windows)), (r"C:\orchard", true)] {
            tab.update(told.cx, |tab, cx| {
                tab.cwd = Some(PathBuf::from(folder));
                let shown = tab.with_links("a".to_owned(), "See gate.rs", cx);
                assert_eq!(shown, "See gate.rs");
                assert_eq!(tab.unfolded.names.borrow().contains_key("a"), looks);
            });
        }
        drop((tab, hub));
        told.end();
    }

    #[test]
    fn a_file_named_in_an_answer_becomes_a_link_when_it_is_there() {
        let folder =
            std::env::temp_dir().join(format!("lattice-file-links-{}", std::process::id()));
        fs::create_dir_all(folder.join("app/(shop)/[id]")).unwrap();
        for name in [
            "gate.rs",
            "my notes.md",
            "page.html",
            "app/(shop)/[id]/a_b.tsx",
        ] {
            fs::write(folder.join(name), "").unwrap();
        }
        let linked = |text: &str| linked(text, &folder);
        for (text, wanted) in [
            ("See gate.rs.", "See [gate.rs](<gate.rs>)."),
            ("Open page.html", "Open [page.html](<page.html>)"),
            ("(gate.rs:4:2)", "([gate.rs:4:2](<gate.rs:4:2>))"),
            ("**gate.rs:4-9**", "**[gate.rs:4-9](<gate.rs#L4>)**"),
            (
                "`gate.rs`, `cargo run`",
                "[`gate.rs`](<gate.rs>), `cargo run`",
            ),
            ("`my notes.md`", "[`my notes.md`](<my notes.md>)"),
            ("- `app\\(shop)`", "- [`app\\(shop)`](<app/(shop)>)"),
            (
                "| `app/(shop)/[id]/a_b.tsx` |",
                "| [`app/(shop)/[id]/a_b.tsx`](<app/(shop)/[id]/a_b.tsx>) |",
            ),
            (
                "```\ngate.rs\n```\ngate.rs",
                "```\ngate.rs\n```\n[gate.rs](<gate.rs>)",
            ),
        ] {
            assert_eq!(linked(text).as_deref(), Some(wanted), "{text}");
        }
        for same in [
            "It is e.g. closed and/or open.",
            "app has no slash",
            "[the gate](gate.rs) and [gate.rs][1]",
            "[1]: gate.rs",
            "<gate.rs> ``gate.rs``",
            "https://orchard.test/gate.rs",
            "\\\\orchard\\share\\gate.rs //orchard/share/gate.rs",
            "`\\\\orchard\\share\\gate.rs` and /",
            "    gate.rs",
            "- ```sh\n  gate.rs\n  ```",
            "~~~\n```\ngate.rs\n~~~",
            "`gate.rs",
        ] {
            assert_eq!(linked(same), None, "{same}");
        }
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_link_to_a_folder_is_read_however_it_is_written() {
        let folder = std::env::temp_dir();
        for (text, wanted) in [
            #[cfg(windows)]
            (r"[a](C:\My work\.agents)", "[a](<C:/My work/.agents>)"),
            (r"See [a](~\.claude\).", "See [a](<~/.claude/>)."),
            ("[a](file:///C:/My work)", "[a](<file:///C:/My work>)"),
            (r"[a](\\orchard\share)", "[a](<//orchard/share>)"),
        ] {
            assert_eq!(linked(text, &folder).as_deref(), Some(wanted), "{text}");
        }
        for same in [
            "[a](C:/work)",
            r"![a](C:\My work\gate.png)",
            r"![a](\\orchard\share\gate.png)",
            "[a](https://orchard.test/a b)",
        ] {
            assert_eq!(linked(same, &folder), None, "{same}");
        }
    }

    #[test]
    fn a_folder_outside_the_session_becomes_a_link_when_it_is_there() {
        let folder =
            std::env::temp_dir().join(format!("lattice-folder-names-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let home = crate::system::home().unwrap();
        let mut inside = crate::files::entries(&home).map(|entry| entry.path());
        let is_plain = |name: String| name.bytes().all(|one| one.is_ascii_alphanumeric());
        let known = inside.find(|path| path.is_dir() && is_plain(crate::files::name(path)));
        let far = home.display().to_string();
        let far_place = far.replace('\\', "/");
        let mut cases = vec![(format!("`{far}`"), format!("[`{far}`](<{far_place}>)"))];
        if let Some(known) = known.map(|path| format!("~/{}", crate::files::name(&path))) {
            cases.extend([
                (
                    format!("In {known}/."),
                    format!("In [{known}/](<{known}/>)."),
                ),
                (format!("`{known}`"), format!("[`{known}`](<{known}>)")),
                (
                    format!("Not ~~{known}~~"),
                    format!("Not ~~[{known}](<{known}>)~~"),
                ),
            ]);
        }
        for (text, wanted) in cases {
            assert_eq!(linked(&text, &folder), Some(wanted), "{text}");
        }
        assert_eq!(linked("~/orchard-that-is-gone", &folder), None);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_name_that_leads_to_another_pc_is_never_looked_up() {
        for name in [
            r"\\orchard\share\gate.rs",
            "//orchard/share/gate.rs",
            r"/\orchard/share/gate.rs",
            r"file:\\orchard\share\gate.rs",
            "file://orchard/share/gate.rs",
            "%5C%5Corchard%5Cshare%5Cgate.rs",
        ] {
            assert!(!is_a_name(name), "{name}");
        }
        assert!(is_a_name(r"C:\orchard\gate.rs"));
    }
}
