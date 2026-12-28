use super::{Change, FileChange, run, status, untracked_diff};
use crate::files;
use std::path::Path;

const ROOM: usize = 60_000;
const SMALLEST: usize = 200;
const FILES: usize = 300;
const RECENT: &str = "15";
const LONGEST_MESSAGE: usize = 1_500;
const TEMPLATE: &str = "pull_request_template";

pub fn commit(root: &Path, started: &str) -> Result<String, String> {
    let status = status(root)?;
    let mut args = vec!["diff", "--no-ext-diff", "--find-renames"];
    let files = if status.staged.is_empty() {
        &status.unstaged
    } else {
        args.push("--cached");
        &status.staged
    };
    if files.is_empty() {
        return Err("There is nothing to commit".to_owned());
    }
    let mut changes = run(root, &args)?;
    for file in files {
        if file.change == Change::Untracked && changes.len() < 2 * ROOM {
            changes.push_str(&untracked_diff(root, &file.path)?);
        }
    }
    Ok(format!(
        include_str!("../../assets/briefs/commit.md"),
        started = begun("message", started),
        recent = messages(root, &["-n", RECENT, "--no-merges"]),
        files = listed(files.iter().map(named).collect()),
        changes = fitted(&changes),
    ))
}

pub fn pull(root: &Path, title: &str, description: &str) -> Result<String, String> {
    let base =
        base(root).ok_or("Lattice couldn't identify the base branch for this pull request")?;
    let (own, both) = (format!("{base}..HEAD"), format!("{base}...HEAD"));
    let commits = messages(root, &["-n", "50", "--reverse", &own]);
    if commits.is_empty() {
        return Err(format!(
            "{base} already contains all commits from this branch"
        ));
    }
    let diff = |more: &str| {
        run(
            root,
            &["diff", "--no-ext-diff", "--find-renames", more, &both],
        )
    };
    let template = template(root)
        .map(|text| {
            format!(
                "\nFill in this template of the repository. Keep its headings and their order, replace its hints, and tick a box only when the changes show it:\n\n{text}\n"
            )
        })
        .unwrap_or_default();
    Ok(format!(
        include_str!("../../assets/briefs/pull.md"),
        template = template,
        started = [begun("title", title), begun("description", description)].concat(),
        recent = messages(root, &["-n", RECENT, "--no-merges", &base]),
        commits = commits,
        files = listed(diff("--name-status")?.lines().map(str::to_owned).collect()),
        changes = fitted(&diff("--patch")?),
    ))
}

pub fn title_and_description(written: &str) -> (&str, &str) {
    let (title, description) = written.split_once('\n').unwrap_or((written, ""));
    (
        title.trim_start_matches(['#', ' ']).trim(),
        description.trim(),
    )
}

fn begun(what: &str, text: &str) -> String {
    match text.trim() {
        "" => String::new(),
        text => format!(
            "\nThe person already wrote this {what}. Keep what it says and finish it:\n\n{text}\n"
        ),
    }
}

fn base(root: &Path) -> Option<String> {
    run(root, &["rev-parse", "--abbrev-ref", "origin/HEAD"])
        .map(|name| name.trim().to_owned())
        .ok()
        .or_else(|| {
            ["origin/main", "origin/master"]
                .into_iter()
                .find(|name| run(root, &["rev-parse", "--verify", "--quiet", name]).is_ok())
                .map(str::to_owned)
        })
}

fn messages(root: &Path, which: &[&str]) -> String {
    let args = [&["log", "--format=%B%x1e"], which].concat();
    run(root, &args)
        .unwrap_or_default()
        .split('\u{1e}')
        .map(str::trim)
        .filter(|message| !message.is_empty())
        .map(|message| &message[..message.floor_char_boundary(LONGEST_MESSAGE)])
        .collect::<Vec<_>>()
        .join("\n\n---\n\n")
}

fn template(root: &Path) -> Option<String> {
    [root.join(".github"), root.to_owned(), root.join("docs")]
        .iter()
        .flat_map(|folder| files::entries(folder))
        .find(|entry| {
            let name = entry.file_name().to_string_lossy().to_lowercase();
            name.strip_prefix(TEMPLATE)
                .is_some_and(|end| matches!(end, "" | ".md" | ".txt"))
        })
        .and_then(|entry| std::fs::read_to_string(entry.path()).ok())
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
}

fn named(file: &FileChange) -> String {
    let from = file
        .from
        .as_ref()
        .map(|from| format!(" (was {from})"))
        .unwrap_or_default();
    format!("{} {}{from}", file.change.letter(), file.path)
}

fn listed(mut files: Vec<String>) -> String {
    let more = files.len().saturating_sub(FILES);
    files.truncate(FILES);
    if more > 0 {
        files.push(format!("and {more} more files"));
    }
    files.join("\n")
}

fn parts(diff: &str) -> Vec<&str> {
    let mut starts = diff
        .match_indices("\ndiff --")
        .map(|(at, _)| at + 1)
        .collect::<Vec<_>>();
    starts.push(diff.len());
    let mut from = 0;
    starts
        .into_iter()
        .map(|until| &diff[std::mem::replace(&mut from, until)..until])
        .collect()
}

fn fitted(diff: &str) -> String {
    if diff.len() <= ROOM {
        return diff.to_owned();
    }
    let parts = parts(diff);
    let mut smallest_first = (0..parts.len()).collect::<Vec<_>>();
    smallest_first.sort_by_key(|&at| parts[at].len());
    let mut kept = vec![0; parts.len()];
    let mut left = ROOM;
    for (done, at) in smallest_first.into_iter().enumerate() {
        kept[at] = parts[at].len().min(left / (parts.len() - done));
        left -= kept[at];
    }
    let shown = parts.iter().zip(kept).map(|(part, kept)| {
        if kept == part.len() {
            return (*part).to_owned();
        }
        let end = part[..part.floor_char_boundary(kept)]
            .rfind('\n')
            .filter(|_| kept >= SMALLEST)
            .map_or(0, |at| at + 1);
        if end == 0 {
            return String::new();
        }
        let lines = part[end..].lines().count();
        format!(
            "{}[{lines} more lines of this file are left out]\n",
            &part[..end]
        )
    });
    format!(
        "These changes were too long to give you whole. Long files are cut, which each one says at its end, and files that are only in the list above were left out. Describe what you can see and don't guess the rest.\n\n{}",
        shown.collect::<String>()
    )
}

#[cfg(test)]
mod tests {
    use super::super::tests::repository_with;
    use super::super::{commit as record, stage};
    use super::*;
    use std::fs;

    #[test]
    fn the_message_is_asked_about_what_the_commit_will_hold() {
        let root = repository_with("brief", &[("a.txt", "one\n"), ("b.txt", "one\n")]);
        assert_eq!(
            commit(&root, ""),
            Err("There is nothing to commit".to_owned())
        );
        fs::write(root.join("a.txt"), "two\n").unwrap();
        fs::write(root.join("b.txt"), "three\n").unwrap();
        fs::write(root.join("new.txt"), "four\n").unwrap();
        let all = commit(&root, "").unwrap();
        for part in [
            "\nfirst\n",
            "M a.txt",
            "+two",
            "+three",
            "U new.txt",
            "+four",
        ] {
            assert!(all.contains(part), "{part} is missing");
        }
        assert!(!all.contains("The person already wrote"));
        stage(&root, &["a.txt".to_owned()]).unwrap();
        let staged = commit(&root, " Say why \n").unwrap();
        assert!(staged.contains("+two") && staged.contains("finish it:\n\nSay why\n"));
        assert!(!staged.contains("b.txt") && !staged.contains("new.txt"));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_pull_request_is_described_from_its_own_commits_and_the_template() {
        let root = repository_with("brief-pull", &[("a.txt", "one\n")]);
        assert!(pull(&root, "", "").is_err());
        run(&root, &["update-ref", "refs/remotes/origin/main", "HEAD"]).unwrap();
        assert_eq!(
            pull(&root, "", ""),
            Err("origin/main already contains all commits from this branch".to_owned())
        );
        run(&root, &["switch", "-q", "-c", "side"]).unwrap();
        fs::write(root.join("a.txt"), "two\n").unwrap();
        run(&root, &["add", "-A"]).unwrap();
        record(&root, "second\n\nBecause two is more.").unwrap();
        let asked = pull(&root, "", "").unwrap();
        for part in ["Because two is more.", "M\ta.txt", "+two", "\nfirst\n"] {
            assert!(asked.contains(part), "{part} is missing");
        }
        assert!(!asked.contains("template"));
        fs::create_dir(root.join(".github")).unwrap();
        fs::write(
            root.join(".github").join("PULL_REQUEST_TEMPLATE.md"),
            "## Why\n",
        )
        .unwrap();
        assert!(
            pull(&root, "", "")
                .unwrap()
                .contains("show it:\n\n## Why\n")
        );
        fs::remove_dir_all(root).unwrap();
        assert_eq!(
            title_and_description("# Count to two\n\n## Why\nIt is more.\n"),
            ("Count to two", "## Why\nIt is more.")
        );
    }

    #[test]
    fn long_changes_are_cut_where_they_are_longest() {
        let file = |name: &str, lines: usize| {
            format!(
                "diff --git a/{name} b/{name}\n{}",
                "+a changed line é\n".repeat(lines)
            )
        };
        let small = file("small.rs", 20);
        assert_eq!(fitted(&small), small);
        let diff = [
            file("lock.json", 40_000),
            small.clone(),
            file("big.rs", 9_000),
        ]
        .concat();
        let cut = fitted(&diff);
        assert!(cut.len() < ROOM + 1_000);
        assert!(cut.contains(&small));
        for name in ["lock.json", "big.rs"] {
            assert!(cut.contains(&format!("diff --git a/{name}")));
        }
        assert_eq!(
            cut.matches("more lines of this file are left out]").count(),
            2
        );
        let many = (0..5_000).map(|at| file(&format!("{at}.rs"), 10));
        assert!(fitted(&many.collect::<String>()).len() < ROOM + 1_000);
    }
}
