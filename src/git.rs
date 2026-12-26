pub mod brief;
pub mod combine;
pub mod graph;
pub mod guard;
pub mod history;
pub mod manage;
pub mod part;
pub mod stray;

use crate::files::{self, ops};
use crate::system::Quietly;
use crate::wsl;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

const LOG_LIMIT: &str = "60";
const UNTRACKED_PREVIEW_BYTES: u64 = 512 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Added,
    Modified,
    Deleted,
    Renamed,
    Untracked,
    Conflicted,
}

impl Change {
    pub fn letter(self) -> &'static str {
        match self {
            Self::Added => "A",
            Self::Modified => "M",
            Self::Deleted => "D",
            Self::Renamed => "R",
            Self::Untracked => "U",
            Self::Conflicted => "!",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileChange {
    pub path: String,
    pub from: Option<String>,
    pub change: Change,
}

impl FileChange {
    fn paths(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.path.as_str()).chain(self.from.as_deref())
    }

    pub fn on_disk(&self, root: &Path) -> PathBuf {
        root.join(self.path.split('/').collect::<PathBuf>())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit {
    pub hash: String,
    pub subject: String,
    pub author: String,
    pub when: String,
    pub parents: Vec<String>,
    pub refs: Vec<String>,
}

impl Commit {
    pub fn is_head(&self) -> bool {
        self.refs
            .iter()
            .any(|name| name == "HEAD" || name.starts_with("HEAD -> "))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    pub root: PathBuf,
    pub branch: String,
    pub upstream: Option<String>,
    pub upstream_gone: bool,
    pub ahead: u32,
    pub behind: u32,
    pub staged: Vec<FileChange>,
    pub unstaged: Vec<FileChange>,
    pub ignored: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Repository {
    pub status: Status,
    pub commits: Vec<Commit>,
    pub branches: Vec<String>,
    pub stashes: Vec<manage::Stash>,
    pub worktrees: Vec<manage::Worktree>,
    pub underway: Option<combine::Underway>,
}

pub fn root(folder: &Path) -> Option<PathBuf> {
    place(folder).filter(|root| !guard::is_held_back(root))
}

pub fn held_back(folder: &Path) -> Option<PathBuf> {
    place(folder).filter(|root| guard::is_held_back(root))
}

pub fn place(folder: &Path) -> Option<PathBuf> {
    folder
        .ancestors()
        .find(|folder| folder.join(".git").exists())
        .map(Path::to_owned)
}

pub fn repositories(folders: &[PathBuf]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for folder in folders {
        let mut inside = files::entries(folder)
            .map(|entry| entry.path())
            .filter(|path| path.join(".git").exists() && !guard::is_held_back(path))
            .collect::<Vec<_>>();
        inside.sort();
        for repository in root(folder).into_iter().chain(inside) {
            if !found.contains(&repository) {
                found.push(repository);
            }
        }
    }
    found
}

pub fn command(root: &Path) -> Command {
    prepared("git".as_ref(), root)
}

pub fn without_launcher(root: &Path) -> Command {
    static GIT: OnceLock<PathBuf> = OnceLock::new();
    let git = GIT.get_or_init(|| {
        Command::new("git")
            .arg("--exec-path")
            .quietly()
            .output()
            .ok()
            .map(|found| Path::new(String::from_utf8_lossy(&found.stdout).trim()).join("git.exe"))
            .filter(|git| git.is_file())
            .unwrap_or_else(|| "git".into())
    });
    prepared(git, root)
}

fn prepared(git: &Path, root: &Path) -> Command {
    let mut command = match wsl::split(root) {
        Some((distro, inside)) => {
            let mut command = wsl::command(&distro, &inside);
            command.arg("git").env(
                "WSLENV",
                "GIT_OPTIONAL_LOCKS:GIT_TERMINAL_PROMPT:GIT_EDITOR",
            );
            command
        }
        None => {
            let mut command = Command::new(git);
            command.arg("-C").arg(root).quietly();
            command
        }
    };
    command
        .args(["-c", "core.quotepath=false"])
        .args(["-c", "core.fsmonitor=false"])
        .args(["-c", "safe.bareRepository=explicit"])
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_EDITOR", "true");
    command
}

pub fn run(root: &Path, args: &[&str]) -> Result<String, String> {
    let output = command(root)
        .args(["-c", "color.ui=false"])
        .args(args)
        .output()
        .map_err(|error| format!("git could not start: {error}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        let message = String::from_utf8_lossy(&output.stderr);
        Err(match message.trim() {
            "" => format!("git {} failed", args.first().unwrap_or(&"")),
            message => message.to_owned(),
        })
    }
}

fn fed(folder: &Path, args: &[&str], input: &[u8]) -> Result<Vec<u8>, String> {
    let mut child = command(folder)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("git could not start: {error}"))?;
    let stdin = child.stdin.take();
    let output = std::thread::scope(|scope| {
        scope.spawn(move || stdin.map(|mut stdin| stdin.write_all(input)));
        child.wait_with_output()
    })
    .map_err(|error| format!("git could not run: {error}"))?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
    }
}

fn beside(path: &Path) -> Option<(&Path, String)> {
    Some((
        path.parent()?,
        path.file_name()?.to_string_lossy().into_owned(),
    ))
}

pub fn committed(path: &Path) -> Option<Vec<u8>> {
    let (folder, name) = beside(path)?;
    root(folder)?;
    fed(folder, &["show", &format!("HEAD:./{name}")], &[]).ok()
}

pub fn indexed(path: &Path) -> Option<Vec<u8>> {
    let (folder, name) = beside(path)?;
    fed(folder, &["show", &format!(":./{name}")], &[]).ok()
}

pub fn stage_content(path: &Path, content: &[u8]) -> Result<(), String> {
    let (folder, name) = beside(path).ok_or("This file has no folder")?;
    let text = |bytes: Vec<u8>| String::from_utf8_lossy(&bytes).trim().to_owned();
    let listed = text(fed(
        folder,
        &[
            "--literal-pathspecs",
            "ls-files",
            "-s",
            "--full-name",
            "--",
            &name,
        ],
        &[],
    )?);
    let (head, full) = listed
        .split_once('\t')
        .ok_or("Git does not track this file")?;
    let mode = head.split(' ').next().unwrap_or_default();
    let written = text(fed(
        folder,
        &["hash-object", "-w", "--stdin", &format!("--path={name}")],
        content,
    )?);
    fed(
        folder,
        &[
            "update-index",
            "--cacheinfo",
            &format!("{mode},{written},{full}"),
        ],
        &[],
    )
    .map(drop)
}

pub fn blame(path: &Path, line: usize, content: &[u8]) -> Option<String> {
    let (folder, name) = beside(path)?;
    let range = format!("{line},{line}");
    let output = fed(
        folder,
        &[
            "blame",
            "--porcelain",
            "-L",
            &range,
            "--contents",
            "-",
            "--",
            &name,
        ],
        content,
    )
    .ok()?;
    Some(String::from_utf8_lossy(&output).into_owned())
}

pub fn status(root: &Path) -> Result<Status, String> {
    read_status(root, "--ignored=no")
}

pub fn status_with_ignored(root: &Path) -> Result<Status, String> {
    read_status(root, "--ignored=matching")
}

fn read_status(root: &Path, ignored: &str) -> Result<Status, String> {
    let mut status = parse_status(&run(
        root,
        &[
            "status",
            "--porcelain=v2",
            "--branch",
            "-z",
            "--untracked-files=all",
            ignored,
        ],
    )?);
    status.root = root.to_owned();
    Ok(status)
}

pub fn repository(root: &Path) -> Result<Repository, String> {
    let status = status(root)?;
    let mut log = vec![
        "log",
        "-n",
        LOG_LIMIT,
        "--topo-order",
        "--decorate=short",
        "--format=%h%x1f%s%x1f%an%x1f%cr%x1f%p%x1f%D",
        "HEAD",
    ];
    if status.upstream.is_some() && !status.upstream_gone {
        log.push("@{upstream}");
    }
    let commits = run(root, &log).unwrap_or_default();
    let branches = run(
        root,
        &[
            "for-each-ref",
            "--sort=-committerdate",
            "--format=%(refname:short)",
            "refs/heads",
        ],
    )?;
    Ok(Repository {
        status,
        commits: commits
            .lines()
            .filter_map(|line| {
                let mut fields = line.split('\u{1f}').map(str::to_owned);
                Some(Commit {
                    hash: fields.next()?,
                    subject: fields.next()?,
                    author: fields.next()?,
                    when: fields.next()?,
                    parents: fields
                        .next()?
                        .split_whitespace()
                        .map(str::to_owned)
                        .collect(),
                    refs: fields
                        .next()?
                        .split(", ")
                        .filter(|name| !name.is_empty())
                        .map(str::to_owned)
                        .collect(),
                })
            })
            .collect(),
        branches: branches.lines().map(str::to_owned).collect(),
        stashes: manage::stashes(root).unwrap_or_default(),
        worktrees: manage::worktrees(root).unwrap_or_default(),
        underway: combine::underway(root),
    })
}

fn parse_status(output: &str) -> Status {
    let mut status = Status::default();
    let mut fields = output.split('\0');
    while let Some(line) = fields.next() {
        if let Some(header) = line.strip_prefix("# branch.") {
            let (name, value) = header.split_once(' ').unwrap_or((header, ""));
            match name {
                "head" => status.branch = value.to_owned(),
                "upstream" => {
                    status.upstream = Some(value.to_owned());
                    status.upstream_gone = true;
                }
                "ab" => {
                    status.upstream_gone = false;
                    let mut counts = value
                        .split(' ')
                        .map(|count| count[1..].parse().unwrap_or_default());
                    status.ahead = counts.next().unwrap_or_default();
                    status.behind = counts.next().unwrap_or_default();
                }
                _ => {}
            }
            continue;
        }
        let (kind, rest) = line.split_once(' ').unwrap_or((line, ""));
        match kind {
            "!" => status.ignored.push(rest.to_owned()),
            "?" => status.unstaged.push(FileChange {
                path: rest.to_owned(),
                from: None,
                change: Change::Untracked,
            }),
            "u" => {
                if let Some(path) = rest.splitn(10, ' ').nth(9) {
                    status.unstaged.push(FileChange {
                        path: path.to_owned(),
                        from: None,
                        change: Change::Conflicted,
                    });
                }
            }
            "1" | "2" => {
                let renamed = kind == "2";
                let from = renamed.then(|| fields.next()).flatten();
                let count = if renamed { 9 } else { 8 };
                let mut parts = rest.splitn(count, ' ');
                let (Some(letters), Some(path)) = (parts.next(), parts.last()) else {
                    continue;
                };
                let change = |letter: char| match letter {
                    'A' => Some(Change::Added),
                    'D' => Some(Change::Deleted),
                    'R' | 'C' => Some(Change::Renamed),
                    '.' => None,
                    _ => Some(Change::Modified),
                };
                for (letter, list) in letters
                    .chars()
                    .zip([&mut status.staged, &mut status.unstaged])
                {
                    if let Some(change) = change(letter) {
                        list.push(FileChange {
                            path: path.to_owned(),
                            from: from.filter(|_| letter == 'R').map(str::to_owned),
                            change,
                        });
                    }
                }
            }
            _ => {}
        }
    }
    status
}

pub fn diff(root: &Path, file: &FileChange, staged: bool) -> Result<String, String> {
    if file.change == Change::Untracked {
        return untracked_diff(root, &file.path);
    }
    let mut args = vec![
        "--literal-pathspecs",
        "diff",
        "--no-ext-diff",
        "--find-renames",
    ];
    if staged {
        args.push("--cached");
    } else if file.change == Change::Conflicted {
        args.push("HEAD");
    }
    args.push("--");
    args.extend(file.paths());
    run(root, &args)
}

fn untracked_diff(root: &Path, path: &str) -> Result<String, String> {
    let file = root.join(path);
    let size = std::fs::metadata(&file)
        .map_err(|error| error.to_string())?
        .len();
    let bytes = if size <= UNTRACKED_PREVIEW_BYTES {
        std::fs::read(file).map_err(|error| error.to_string())?
    } else {
        Vec::new()
    };
    let text = String::from_utf8(bytes).unwrap_or_default();
    let header = format!("diff --git a/{path} b/{path}\nnew file mode 100644\n");
    if text.is_empty() || text.contains('\0') {
        return Ok(format!(
            "{header}Binary files /dev/null and b/{path} differ\n"
        ));
    }
    let lines = text.lines().map(|line| format!("+{line}\n"));
    Ok(format!(
        "{header}--- /dev/null\n+++ b/{path}\n@@ -0,0 +1,{} @@\n{}",
        text.lines().count(),
        lines.collect::<String>()
    ))
}

pub fn compare(left: &Path, right: &Path) -> Result<String, String> {
    let output = command(right.parent().unwrap_or(right))
        .args(["diff", "--no-index", "--no-ext-diff", "--no-color", "--"])
        .args([left, right])
        .output()
        .map_err(|error| format!("git could not start: {error}"))?;
    if matches!(output.status.code(), Some(0 | 1)) {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
    }
}

pub fn since_commit(file: &Path) -> Result<String, String> {
    let root = file
        .parent()
        .and_then(root)
        .ok_or_else(|| "This file is not in a Git repository".to_owned())?;
    let path = file
        .strip_prefix(&root)
        .map_err(|error| error.to_string())?
        .display()
        .to_string()
        .replace(std::path::MAIN_SEPARATOR, "/");
    let exact = format!(":(literal){path}");
    if run(&root, &["ls-files", "--error-unmatch", "--", &exact]).is_err() {
        return untracked_diff(&root, &path);
    }
    run(
        &root,
        &[
            "diff",
            "--no-ext-diff",
            "--find-renames",
            "HEAD",
            "--",
            &exact,
        ],
    )
}

pub fn commit_diff(root: &Path, hash: &str) -> Result<String, String> {
    run(
        root,
        &[
            "show",
            "--format=",
            "--no-ext-diff",
            "--find-renames",
            "--first-parent",
            hash,
        ],
    )
}

fn conflict_marked(path: &Path) -> Result<bool, String> {
    if !path.is_file() {
        return Ok(false);
    }
    let text = std::fs::read(path).map_err(|error| ops::told(path, error))?;
    Ok(text
        .split(|byte| *byte == b'\n')
        .any(|line| line.starts_with(b"<<<<<<< ")))
}

pub fn stage_files(root: &Path, files: &[FileChange]) -> Result<(), String> {
    let mut marked = Vec::new();
    for file in files
        .iter()
        .filter(|file| file.change == Change::Conflicted)
    {
        if conflict_marked(&file.on_disk(root))? {
            marked.push(file.path.as_str());
        }
    }
    if marked.is_empty() {
        stage(root, &paths(files))
    } else {
        Err(format!(
            "Solve the conflicts that are still marked in {}",
            marked.join(", ")
        ))
    }
}

pub fn stage(root: &Path, paths: &[String]) -> Result<(), String> {
    with_paths(root, &["add", "-A"], paths)
}

pub fn unstage_files(root: &Path, files: &[FileChange]) -> Result<(), String> {
    with_paths(root, &["reset", "-q"], &paths(files))
}

pub fn discard(root: &Path, file: &FileChange) -> Result<(), String> {
    if file.change == Change::Untracked {
        ops::recycle(&[file.on_disk(root)])
    } else {
        with_paths(root, &["restore"], &paths(std::slice::from_ref(file)))
    }
}

fn paths(files: &[FileChange]) -> Vec<String> {
    files
        .iter()
        .flat_map(FileChange::paths)
        .map(str::to_owned)
        .collect()
}

fn with_paths(root: &Path, args: &[&str], paths: &[String]) -> Result<(), String> {
    let mut all = vec!["--literal-pathspecs"];
    all.extend(args);
    all.extend(["--pathspec-from-file=-", "--pathspec-file-nul"]);
    fed(root, &all, paths.join("\0").as_bytes()).map(drop)
}

pub fn commit(root: &Path, message: &str) -> Result<(), String> {
    run(root, &["commit", "-m", message]).map(drop)
}

pub fn switch(root: &Path, branch: &str) -> Result<(), String> {
    run(root, &["switch", branch]).map(drop)
}

pub fn fetch(root: &Path) -> Result<(), String> {
    run(root, &["fetch", "--prune"]).map(drop)
}

pub fn pull(root: &Path) -> Result<(), String> {
    run(root, &["pull", "--ff-only"])
        .map(drop)
        .map_err(|problem| match status(root) {
            Ok(status) if status.ahead > 0 && status.behind > 0 => {
                "Both sides have new commits. Look at the numbers, then press Pull again to choose how to combine them".to_owned()
            }
            _ => problem,
        })
}

pub fn push(root: &Path, status: &Status) -> Result<(), String> {
    if status.upstream.is_some() {
        run(root, &["push"]).map(drop)
    } else {
        run(root, &["push", "-u", "origin", &status.branch]).map(drop)
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_staged_part_reaches_the_index_and_leaves_the_file_alone() {
        let folder = std::env::temp_dir().join(format!("lattice-stage-{}", std::process::id()));
        fs::create_dir_all(folder.join("inner")).unwrap();
        let path = folder.join("inner").join("a b.txt");
        fs::write(&path, "one\ntwo\n").unwrap();
        for args in [
            &["init", "-q"][..],
            &["config", "core.autocrlf", "false"],
            &["add", "."],
            &[
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "commit",
                "-qm",
                "first",
            ],
        ] {
            run(&folder, args).unwrap();
        }
        fs::write(&path, "ONE\ntwo\nthree\n").unwrap();
        stage_content(&path, b"one\ntwo\nthree\n").unwrap();
        assert_eq!(indexed(&path).unwrap(), b"one\ntwo\nthree\n");
        assert_eq!(committed(&path).unwrap(), b"one\ntwo\n");
        assert_eq!(fs::read(&path).unwrap(), b"ONE\ntwo\nthree\n");
        let told = blame(&path, 2, b"ONE\ntwo\nthree\n").unwrap();
        assert!(told.contains("author Test"));
        fs::remove_dir_all(folder).ok();
    }

    #[cfg(windows)]
    #[test]
    fn a_conflicted_file_that_cannot_be_read_does_not_count_as_solved() {
        use std::os::windows::fs::OpenOptionsExt;
        let path = std::env::temp_dir().join(format!("lattice-held-{}", std::process::id()));
        let mut held = fs::File::options();
        held.write(true).create_new(true).share_mode(0);
        let held = held.open(&path).unwrap();
        assert!(conflict_marked(&path).is_err());
        drop(held);
        fs::remove_file(&path).unwrap();
        assert_eq!(conflict_marked(&path), Ok(false));
    }

    #[test]
    fn the_status_format_is_read_with_renames_and_conflicts() {
        let status = parse_status(
            "# branch.oid abc\0# branch.head main\0# branch.upstream origin/main\0# branch.ab +2 -1\0\
             1 M. N... 100644 100644 100644 a b staged file.rs\0\
             1 .D N... 100644 100644 000000 a b gone.rs\0\
             2 R. N... 100644 100644 100644 a b R100 new name.rs\0old name.rs\0\
             u UU N... 100644 100644 100644 100644 a b c fight.rs\0\
             ? notes.txt\0",
        );
        assert_eq!(
            (status.branch.as_str(), status.ahead, status.behind),
            ("main", 2, 1)
        );
        let names = |files: &[FileChange]| {
            files
                .iter()
                .map(|file| format!("{} {}", file.change.letter(), file.path))
                .collect::<Vec<_>>()
        };
        assert_eq!(names(&status.staged), ["M staged file.rs", "R new name.rs"]);
        assert_eq!(
            names(&status.unstaged),
            ["D gone.rs", "! fight.rs", "U notes.txt"]
        );
    }

    #[test]
    fn a_folder_offers_its_repository_and_the_ones_just_inside_it() {
        let folder = std::env::temp_dir().join(format!("lattice-around-{}", std::process::id()));
        for inside in ["b/.git", "a/.git", "plain", "far/away/.git"] {
            fs::create_dir_all(folder.join(inside)).unwrap();
        }
        let [a, b] = ["a", "b"].map(|name| folder.join(name));
        let around = |folders: &[&PathBuf]| {
            repositories(&folders.iter().copied().cloned().collect::<Vec<_>>())
        };
        assert_eq!(around(&[&folder]), [a.clone(), b.clone()]);
        assert_eq!(around(&[&b, &folder]), [b, a]);
        fs::create_dir(folder.join(".git")).unwrap();
        assert_eq!(
            around(&[&folder.join("plain")]),
            std::slice::from_ref(&folder)
        );
        assert_eq!(around(&[&folder]).len(), 3);
        fs::remove_dir_all(folder).unwrap();
    }

    pub fn repository_with(name: &str, files: &[(&str, &str)]) -> PathBuf {
        let root = std::env::temp_dir().join(format!("lattice-{name}-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        for args in [
            &["init", "-q", "-b", "main"][..],
            &["config", "user.name", "Test"],
            &["config", "user.email", "test@example.com"],
            &["config", "core.autocrlf", "false"],
        ] {
            run(&root, args).unwrap();
        }
        for (name, text) in files {
            fs::write(root.join(name), text).unwrap();
        }
        run(&root, &["add", "-A"]).unwrap();
        commit(&root, "first").unwrap();
        root
    }

    #[test]
    fn a_name_with_brackets_never_reaches_the_files_it_looks_like() {
        let files = [("f[1].txt", "one\n"), ("f1.txt", "one\n")];
        let root = repository_with("brackets", &files);
        let bracketed = |list: &[FileChange]| {
            list.iter()
                .find(|file| file.path == "f[1].txt")
                .cloned()
                .unwrap()
        };
        for (name, _) in files {
            fs::write(root.join(name), "two\n").unwrap();
        }
        let file = bracketed(&status(&root).unwrap().unstaged);
        assert!(!diff(&root, &file, false).unwrap().contains("f1.txt"));
        stage_content(&root.join("f[1].txt"), b"three\n").unwrap();
        assert_eq!(indexed(&root.join("f1.txt")).unwrap(), b"one\n");
        stage_files(&root, std::slice::from_ref(&file)).unwrap();
        let read = status(&root).unwrap();
        assert_eq!((read.staged.len(), read.unstaged.len()), (1, 1));
        unstage_files(&root, &read.staged).unwrap();
        discard(&root, &file).unwrap();
        assert_eq!(fs::read_to_string(root.join("f[1].txt")).unwrap(), "one\n");
        assert_eq!(fs::read_to_string(root.join("f1.txt")).unwrap(), "two\n");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_staged_rename_is_shown_and_taken_back_as_one_change() {
        let root = repository_with("rename", &[("old name.txt", "one\ntwo\nthree\n")]);
        run(&root, &["mv", "old name.txt", "new name.txt"]).unwrap();
        let read = status(&root).unwrap();
        assert_eq!(read.staged[0].from.as_deref(), Some("old name.txt"));
        let patch = diff(&root, &read.staged[0], true).unwrap();
        assert!(patch.contains("rename from old name.txt"));
        unstage_files(&root, &read.staged).unwrap();
        assert!(status(&root).unwrap().staged.is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_marked_conflict_is_not_staged_and_is_shown() {
        let root = repository_with("conflict", &[("a.txt", "one\n")]);
        run(&root, &["switch", "-q", "-c", "side"]).unwrap();
        fs::write(root.join("a.txt"), "side\n").unwrap();
        run(&root, &["commit", "-qam", "side"]).unwrap();
        run(&root, &["switch", "-q", "main"]).unwrap();
        fs::write(root.join("a.txt"), "main\n").unwrap();
        run(&root, &["commit", "-qam", "main"]).unwrap();
        assert!(run(&root, &["merge", "-q", "side"]).is_err());
        let fight = status(&root).unwrap().unstaged;
        assert_eq!(fight[0].change, Change::Conflicted);
        assert!(diff(&root, &fight[0], false).unwrap().contains("+side"));
        assert!(stage_files(&root, &fight).unwrap_err().contains("a.txt"));
        assert_eq!(status(&root).unwrap().unstaged, fight);
        fs::write(root.join("a.txt"), "both\n").unwrap();
        stage_files(&root, &fight).unwrap();
        assert!(status(&root).unwrap().unstaged.is_empty());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_new_file_goes_to_the_recycle_bin_and_many_files_stage_at_once() {
        let root = repository_with("many", &[("a.txt", "one\n")]);
        let folder = "a folder with a long name ".repeat(3);
        fs::create_dir_all(root.join(folder.trim())).unwrap();
        for at in 0..400 {
            let name = format!("{at} {}.txt", "long name ".repeat(6).trim());
            fs::write(root.join(folder.trim()).join(name), "new\n").unwrap();
        }
        let read = status(&root).unwrap();
        assert_eq!(read.unstaged.len(), 400);
        stage_files(&root, &read.unstaged).unwrap();
        assert_eq!(status(&root).unwrap().staged.len(), 400);
        unstage_files(&root, &status(&root).unwrap().staged).unwrap();
        let dropped = &read.unstaged[0];
        discard(&root, dropped).unwrap();
        assert!(!dropped.on_disk(&root).exists());
        ops::undo(&ops::Done::Deleted(vec![dropped.on_disk(&root)])).unwrap();
        assert!(dropped.on_disk(&root).exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn commits_still_show_when_the_branch_was_deleted_at_the_other_end() {
        let root = repository_with("pruned", &[("a.txt", "one\n")]);
        run(&root, &["config", "remote.origin.url", "made-up"]).unwrap();
        run(
            &root,
            &[
                "config",
                "remote.origin.fetch",
                "+refs/heads/*:refs/remotes/origin/*",
            ],
        )
        .unwrap();
        run(&root, &["config", "branch.main.remote", "origin"]).unwrap();
        run(&root, &["config", "branch.main.merge", "refs/heads/main"]).unwrap();
        let read = repository(&root).unwrap();
        assert!(read.status.upstream.is_some() && read.status.upstream_gone);
        assert_eq!(read.commits.len(), 1);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_file_can_be_staged_committed_changed_and_put_back() {
        let root = std::env::temp_dir().join(format!("lattice-git-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        for args in [
            &["init", "-q", "-b", "main"][..],
            &["config", "user.name", "Test"],
            &["config", "user.email", "test@example.com"],
            &["config", "core.autocrlf", "false"],
        ] {
            run(&root, args).unwrap();
        }
        fs::write(root.join("a b.txt"), "one\n").unwrap();
        let before = status(&root).unwrap();
        assert_eq!(before.unstaged[0].change, Change::Untracked);
        assert!(
            diff(&root, &before.unstaged[0], false)
                .unwrap()
                .contains("@@ -0,0 +1,1 @@\n+one")
        );
        stage(&root, &["a b.txt".to_owned()]).unwrap();
        commit(&root, "first").unwrap();
        fs::write(root.join("a b.txt"), "two\n").unwrap();
        assert!(
            since_commit(&root.join("a b.txt"))
                .unwrap()
                .contains("-one\n+two")
        );
        fs::write(root.join("b.txt"), "new\n").unwrap();
        assert!(since_commit(&root.join("b.txt")).unwrap().contains("+new"));
        let patch = compare(&root.join("a b.txt"), &root.join("b.txt")).unwrap();
        let files = gpui_kit::component::diff::DiffFile::parse(&patch).unwrap();
        assert_eq!((files[0].additions(), files[0].deletions()), (1, 1));
        fs::remove_file(root.join("b.txt")).unwrap();
        let changed = repository(&root).unwrap();
        assert_eq!(changed.commits[0].subject, "first");
        assert_eq!(changed.branches, ["main"]);
        discard(&root, &changed.status.unstaged[0]).unwrap();
        assert_eq!(fs::read_to_string(root.join("a b.txt")).unwrap(), "one\n");
        assert!(status(&root).unwrap().unstaged.is_empty());
        fs::remove_dir_all(root).unwrap();
    }
}
