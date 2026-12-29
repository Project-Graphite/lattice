use super::background::Job;
use super::{Agent, Origin, SessionRecord, accounts};
use crate::lsp::servers::{editor_of, extensions};
use crate::settings::Settings;
use crate::status_line;
use crate::system::{self, Quietly};
use crate::terminal::Launch;
use crate::trusting;
use crate::wsl::{self, drive};
use std::env::consts::{ARCH, EXE_SUFFIX, OS};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};

pub fn binary(agent: Agent, home: &Path) -> Option<PathBuf> {
    let folders: &[&str] = match agent {
        Agent::Claude => &[".local/bin"],
        Agent::Codex if cfg!(windows) => &[".codex/bin", "AppData/Local/Programs/OpenAI/Codex/bin"],
        Agent::Codex => &[".codex/bin", ".local/bin"],
        Agent::Antigravity if cfg!(windows) => &[".gemini/bin", "AppData/Local/agy/bin"],
        Agent::Antigravity => &[".gemini/bin", ".local/bin"],
    };
    let name = command_name(agent);
    folders
        .iter()
        .map(|folder| {
            let mut program = home.to_owned();
            program.extend(folder.split('/'));
            program.join(format!("{name}{EXE_SUFFIX}"))
        })
        .find(|program| program.is_file())
        .or_else(|| on_path(name))
        .or_else(|| from_editor(agent, home))
}

pub fn programs(home: &Path) -> [Option<PathBuf>; 3] {
    Agent::ALL.map(|agent| binary(agent, home))
}

pub fn installed(programs: &[Option<PathBuf>; 3]) -> Vec<Agent> {
    Agent::ALL
        .into_iter()
        .zip(programs)
        .filter_map(|(agent, program)| program.is_some().then_some(agent))
        .collect()
}

pub fn on_path(name: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .flat_map(|folder| system::candidates(&folder, name, &["exe", "cmd"]))
        .find(|candidate| system::is_program(candidate))
}

fn from_editor(agent: Agent, home: &Path) -> Option<PathBuf> {
    let (prefix, folder) = match agent {
        Agent::Claude => (
            "anthropic.claude-code-",
            "resources/native-binary".to_owned(),
        ),
        Agent::Codex => ("openai.chatgpt-", format!("bin/{OS}-{ARCH}")),
        Agent::Antigravity => return None,
    };
    let inside = format!("{folder}/{}{EXE_SUFFIX}", command_name(agent));
    extensions(prefix, &inside, home)
}

pub fn command_name(agent: Agent) -> &'static str {
    match agent {
        Agent::Claude => "claude",
        Agent::Codex => "codex",
        Agent::Antigravity => "agy",
    }
}

pub fn image_paste(agent: Agent) -> &'static [u8] {
    match agent {
        Agent::Claude => b"\x1bv",
        Agent::Codex | Agent::Antigravity => b"\x16",
    }
}

pub fn in_wsl(args: Vec<String>, image_paste: &'static [u8]) -> Launch {
    Launch {
        program: "wsl.exe".to_owned(),
        args,
        image_paste,
        ..Launch::default()
    }
}

fn launch(
    agent: Agent,
    first: &[&str],
    cwd: Option<PathBuf>,
    account: Option<&Path>,
    settings: &Settings,
    home: &Path,
) -> Result<Launch, String> {
    let trusts = settings.trust_folders;
    let cwd = cwd.map(|cwd| match agent {
        Agent::Claude => trusting::in_claude(cwd, account, false, home),
        _ => cwd,
    });
    let inside = cwd.as_deref().and_then(wsl::split);
    let bundled = agent == Agent::Codex
        && inside.is_none()
        && binary(agent, home).is_some_and(|program| editor_of(&program, home).is_some());
    let given = settings.agent_args.get(agent.key()).map(Vec::as_slice);
    let given = given.unwrap_or_default();
    let status_line = (agent == Agent::Claude && settings.status_line)
        .then(|| {
            let own = match inside {
                Some((distro, _)) => wsl::home_of(&distro)?.1.join(".claude"),
                None => account.map_or_else(|| accounts::claude_home(home), Path::to_owned),
            };
            status_line::args(cwd.as_deref(), &own, given)
        })
        .flatten();
    let args = first
        .iter()
        .copied()
        .chain(bundled.then_some("--no-daemon"))
        .map(str::to_owned)
        .chain(status_line.into_iter().flatten())
        .chain(given.iter().cloned())
        .collect();
    let mut launch = with_account(call(agent, args, cwd.clone(), home)?, account);
    if let Some(cwd) = cwd.filter(|_| trusts) {
        let is_script = launch.program == "cmd.exe";
        let trusted = trusting::args(agent, closest_left(&cwd, home), is_script, given, home);
        launch.args.extend(trusted);
    }
    Ok(launch)
}

fn with_account(mut launch: Launch, account: Option<&Path>) -> Launch {
    if let Some(folder) = account {
        let folder = folder.to_string_lossy().into_owned();
        launch.env.insert("CLAUDE_CONFIG_DIR".to_owned(), folder);
    }
    launch
}

fn account_of(session: &SessionRecord, home: &Path) -> Option<PathBuf> {
    accounts::claude_of(home, &session.transcript).filter(|_| session.agent == Agent::Claude)
}

pub fn call(
    agent: Agent,
    mut args: Vec<String>,
    cwd: Option<PathBuf>,
    home: &Path,
) -> Result<Launch, String> {
    if let Some((distro, inside)) = cwd.as_deref().and_then(wsl::split) {
        if let Some(trouble) = drive::trouble(&distro, agent) {
            return Err(trouble);
        }
        let shell = ["--exec", "bash", "-lic", r#"exec "$@""#, "bash"];
        let args = wsl::args(&distro, &inside)
            .into_iter()
            .chain(shell.map(str::to_owned))
            .chain([command_name(agent).to_owned()])
            .chain(args)
            .collect();
        return Ok(in_wsl(args, image_paste(agent)));
    }
    let program = binary(agent, home)
        .ok_or_else(|| format!("{} not found. Check your installation", agent.name()))?;
    let script = program.extension().is_some_and(|end| end == "cmd");
    let program = program.to_string_lossy().into_owned();
    let program = if script {
        args.splice(0..0, ["/c".to_owned(), program]);
        "cmd.exe".to_owned()
    } else {
        program
    };
    Ok(Launch {
        program,
        args,
        cwd,
        image_paste: image_paste(agent),
        ..Launch::default()
    })
}

pub fn give_name(launch: &mut Launch, name: String) {
    let is_plain = |letter: char| letter.is_alphanumeric() || " -_.,:'".contains(letter);
    if launch.program != "cmd.exe" || name.chars().all(is_plain) {
        launch.args.extend(["--name".to_owned(), name]);
    }
}

pub fn run(
    agent: Agent,
    args: Vec<String>,
    cwd: Option<PathBuf>,
    home: &Path,
) -> Result<(ExitStatus, String), String> {
    let launch = call(agent, args, cwd, home)?;
    let output = Command::new(launch.program)
        .args(launch.args)
        .current_dir(home)
        .quietly()
        .output()
        .map_err(|error| format!("Couldn't start {}: {error}", agent.name()))?;
    let said = [output.stdout, output.stderr].concat();
    Ok((output.status, String::from_utf8_lossy(&said).into_owned()))
}

pub fn start(
    agent: Agent,
    cwd: PathBuf,
    account: Option<&Path>,
    settings: &Settings,
    home: &Path,
) -> Result<Launch, String> {
    launch(agent, &[], Some(cwd), account, settings, home)
}

pub fn ask(
    agent: Agent,
    prompt: &str,
    cwd: PathBuf,
    settings: &Settings,
    home: &Path,
) -> Result<Launch, String> {
    let first = first_message(agent, prompt);
    launch(agent, &first, Some(cwd), None, settings, home)
}

fn first_message(agent: Agent, prompt: &str) -> Vec<&str> {
    match agent {
        Agent::Claude | Agent::Codex => vec![prompt],
        Agent::Antigravity => vec!["--prompt-interactive", prompt],
    }
}

fn resume_args(session: &SessionRecord) -> [&str; 2] {
    let flag = match session.agent {
        Agent::Claude => "--resume",
        Agent::Codex => "resume",
        Agent::Antigravity => "--conversation",
    };
    [flag, &session.id]
}

fn served_args(given: &[String]) -> Vec<&str> {
    let mut given = given.iter().map(String::as_str);
    let mut kept = Vec::new();
    while let Some(arg) = given.next() {
        let name = arg.split('=').next().unwrap_or_default();
        if ["--add-dir", "--agent", "--sandbox"].contains(&name) {
            let value = (name == arg && name != "--sandbox").then(|| given.next());
            kept.extend([arg].into_iter().chain(value.flatten()));
        }
    }
    kept
}

fn started_beside(session: &SessionRecord, args: Vec<&str>, home: &Path) -> Result<Launch, String> {
    if let Some(cwd) = session.cwd.as_ref().filter(|cwd| !cwd.is_dir()) {
        return Err(format!("{} no longer exists", cwd.display()));
    }
    let args = args.into_iter().map(str::to_owned).collect();
    let launch = call(session.agent, args, session.cwd.clone(), home)?;
    Ok(with_account(launch, account_of(session, home).as_deref()))
}

pub fn branch(session: &SessionRecord, more: &[&str], home: &Path) -> Result<Launch, String> {
    let mut args = vec![
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--resume",
        &session.id,
        "--fork-session",
        "--strict-mcp-config",
        "--settings",
        r#"{"disableAllHooks":true}"#,
    ];
    args.extend(more);
    started_beside(session, args, home)
}

pub fn serve(
    session: &SessionRecord,
    is_unchecked: bool,
    settings: &Settings,
    home: &Path,
) -> Result<Launch, String> {
    let given = settings.agent_args.get(session.agent.key());
    let args = match session.agent {
        Agent::Codex => vec!["app-server"],
        _ => ["acp"]
            .into_iter()
            .chain(is_unchecked.then_some("--dangerously-skip-permissions"))
            .chain(served_args(given.map(Vec::as_slice).unwrap_or_default()))
            .collect(),
    };
    let mut launch = started_beside(session, args, home)?;
    let is_script = launch.program == "cmd.exe";
    if let Some(cwd) = session.cwd.as_ref().filter(|_| settings.trust_folders)
        && session.agent == Agent::Codex
    {
        let trusted = trusting::args(session.agent, cwd, is_script, &[], home);
        launch.args.extend(trusted);
    }
    Ok(launch)
}

pub fn powershell_quoted(text: &str) -> String {
    let mut quoted = "'".to_owned();
    for letter in text.chars() {
        if matches!(letter, '\'' | '\u{2018}'..='\u{201b}') {
            quoted.push(letter);
        }
        quoted.push(letter);
    }
    quoted + "'"
}

fn typed_name(agent: Agent, cwd: Option<&Path>, home: &Path) -> String {
    binary(agent, home)
        .filter(|program| cwd.and_then(wsl::split).is_none() && editor_of(program, home).is_some())
        .map_or_else(
            || command_name(agent).to_owned(),
            |program| {
                let program = system::quoted(&program.to_string_lossy());
                if cfg!(windows) {
                    format!("& {program}")
                } else {
                    program
                }
            },
        )
}

pub fn resume_command(session: &SessionRecord, home: &Path) -> String {
    let name = typed_name(session.agent, session.cwd.as_deref(), home);
    let command = format!("{name} {}", resume_args(session).join(" "));
    typed_in(
        session.cwd.as_deref(),
        match account_of(session, home) {
            Some(folder) => {
                let folder = system::quoted(&folder.to_string_lossy());
                let set = if cfg!(windows) { "$env:" } else { "export " };
                format!("{set}CLAUDE_CONFIG_DIR={folder}; {command}")
            }
            None => command,
        },
    )
}

pub fn attach_command(job: &Job, home: &Path) -> String {
    let name = typed_name(Agent::Claude, Some(&job.cwd), home);
    typed_in(Some(&job.cwd), format!("{name} attach {}", job.id))
}

fn typed_in(cwd: Option<&Path>, command: String) -> String {
    if let Some((distro, inside)) = cwd.and_then(wsl::split) {
        let inside = powershell_quoted(&inside);
        return format!("wsl -d {distro} --cd {inside} -- bash -lic '{command}'");
    }
    match cwd {
        Some(cwd) => format!("cd {}; {command}", system::quoted(&cwd.to_string_lossy())),
        None => command,
    }
}

pub fn windows_terminal() -> Option<PathBuf> {
    if cfg!(windows) { on_path("wt") } else { None }
}

fn terminal_args(launch: Launch) -> Vec<String> {
    launch
        .cwd
        .into_iter()
        .flat_map(|cwd| ["-d".to_owned(), cwd.to_string_lossy().into_owned()])
        .chain([launch.program])
        .chain(launch.args)
        .map(|arg| arg.replace(';', r"\;"))
        .collect()
}

pub fn open_in_windows_terminal(wt: &Path, launch: Launch) -> Result<(), String> {
    Command::new(wt)
        .envs(launch.env.clone())
        .args(terminal_args(launch))
        .spawn()
        .map(drop)
        .map_err(|error| format!("Windows Terminal did not open: {error}"))
}

pub fn can_resume(session: &SessionRecord) -> bool {
    keeps_from_going_on(session).is_none()
}

pub fn keeps_from_going_on(session: &SessionRecord) -> Option<&'static str> {
    if session.archived {
        Some("Unarchive the session in Codex to continue")
    } else if session.agent == Agent::Antigravity && session.origin == Origin::App {
        Some("Continue in the Antigravity app")
    } else {
        None
    }
}

pub fn resume(session: &SessionRecord, settings: &Settings, home: &Path) -> Result<Launch, String> {
    continued(session, &[], settings, home)
}

pub fn resume_with(
    session: &SessionRecord,
    prompt: &str,
    settings: &Settings,
    home: &Path,
) -> Result<Launch, String> {
    let message = first_message(session.agent, prompt);
    continued(session, &message, settings, home)
}

fn continued(
    session: &SessionRecord,
    then: &[&str],
    settings: &Settings,
    home: &Path,
) -> Result<Launch, String> {
    if let Some(problem) = keeps_from_going_on(session) {
        return Err(problem.into());
    }
    launch(
        session.agent,
        &[&resume_args(session)[..], then].concat(),
        session.cwd.clone(),
        account_of(session, home).as_deref(),
        settings,
        home,
    )
}

fn closest_left<'a>(cwd: &'a Path, home: &'a Path) -> &'a Path {
    if wsl::split(cwd).is_some() || cwd.is_dir() {
        return cwd;
    }
    cwd.ancestors()
        .find(|folder| folder.parent().is_some() && folder.is_dir())
        .unwrap_or(home)
}

pub fn leave_deleted_folder(launch: &mut Launch, agent: Agent, home: &Path) -> Option<String> {
    let deleted = launch.cwd.take_if(|cwd| !cwd.is_dir())?;
    let folder = closest_left(&deleted, home).to_owned();
    let told = format!(
        "{} no longer exists, so the session continues in {}",
        deleted.display(),
        folder.display()
    );
    if agent == Agent::Codex {
        let folder = folder.to_string_lossy().into_owned();
        launch.args.extend(["--cd".to_owned(), folder]);
    }
    launch.cwd = Some(match agent {
        Agent::Claude => {
            let account = launch.env.get("CLAUDE_CONFIG_DIR").map(Path::new);
            trusting::in_claude(folder, account, false, home)
        }
        _ => folder,
    });
    Some(told)
}

pub fn shell(cwd: Option<PathBuf>, settings: &Settings) -> Launch {
    if let Some((distro, inside)) = cwd.as_deref().and_then(wsl::split) {
        return in_wsl(wsl::args(&distro, &inside), b"\x16");
    }
    let program = settings.shell.clone().unwrap_or_else(system::shell);
    let powershell = Path::new(&program)
        .file_stem()
        .is_some_and(|name| name == "pwsh" || name == "powershell");
    Launch {
        program,
        args: Vec::from_iter(powershell.then(|| "-NoLogo".to_owned())),
        cwd,
        image_paste: b"\x16",
        ..Launch::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::fs;

    fn session(agent: Agent, origin: Origin) -> SessionRecord {
        SessionRecord {
            id: "abc".to_owned(),
            agent,
            title: String::new(),
            cwd: Some(PathBuf::from(r"C:\work")),
            branch: None,
            model: None,
            updated_ms: 0,
            origin,
            archived: false,
            transcript: PathBuf::new(),
            tally: Default::default(),
        }
    }

    #[test]
    fn a_name_that_the_command_prompt_would_change_stays_here() {
        let given = |program: &str, name: &str| {
            let mut launch = Launch {
                program: program.to_owned(),
                ..Launch::default()
            };
            give_name(&mut launch, name.to_owned());
            launch.args
        };
        for name in ["Plums & pears", "a|b", "%PATH%", "\" & more", "one\ntwo"] {
            assert_eq!(given("cmd.exe", name), Vec::<String>::new());
            assert_eq!(given("claude.exe", name), ["--name", name]);
        }
        assert_eq!(
            given("cmd.exe", "Späte Birnen, 2"),
            ["--name", "Späte Birnen, 2"]
        );
    }

    #[test]
    fn a_resume_command_starts_in_the_sessions_folder() {
        let mut record = session(Agent::Codex, Origin::Terminal);
        record.cwd = Some(PathBuf::from(r"C:\it's"));
        let quoted = if cfg!(windows) {
            r"'C:\it''s'"
        } else {
            r"'C:\it'\''s'"
        };
        assert_eq!(
            resume_command(&record, Path::new("")),
            format!("cd {quoted}; codex resume abc")
        );
        assert_eq!(powershell_quoted(r"C:\it’s"), r"'C:\it’’s'");
    }

    fn put(program: &Path) {
        fs::create_dir_all(program.parent().unwrap()).unwrap();
        fs::write(program, "").unwrap();
    }

    fn claude_in(home: &Path, editor: &str, version: &str) -> PathBuf {
        home.join(editor)
            .join("extensions")
            .join(format!("anthropic.claude-code-{version}"))
            .join("resources")
            .join("native-binary")
            .join(format!("claude{EXE_SUFFIX}"))
    }

    #[test]
    fn the_newest_extension_that_is_really_there_brings_the_agent() {
        let home = std::env::temp_dir().join(format!("lattice-editors-{}", std::process::id()));
        fs::remove_dir_all(&home).ok();
        assert_eq!(from_editor(Agent::Claude, &home), None);
        let newest = claude_in(&home, ".cursor", "2.1.100-win32-x64");
        put(&newest);
        let old = claude_in(&home, ".vscode", "2.1.99-win32-x64");
        put(&old);
        let gone = claude_in(&home, ".vscode", "2.2.0-win32-x64");
        fs::create_dir_all(gone.parent().unwrap()).unwrap();
        assert_eq!(from_editor(Agent::Claude, &home), Some(newest.clone()));
        assert_eq!(editor_of(&newest, &home), Some("Cursor"));

        put(&gone);
        fs::remove_file(&newest).unwrap();
        assert_eq!(from_editor(Agent::Claude, &home), Some(gone));
        assert_eq!(from_editor(Agent::Antigravity, &home), None);

        let codex = home
            .join(".vscode")
            .join("extensions")
            .join("openai.chatgpt-26.1.1")
            .join("bin")
            .join(format!("{OS}-{ARCH}"))
            .join(format!("codex{EXE_SUFFIX}"));
        put(&codex);
        assert_eq!(from_editor(Agent::Codex, &home), Some(codex));

        let own = home
            .join(".local")
            .join("bin")
            .join(format!("claude{EXE_SUFFIX}"));
        put(&own);
        assert_eq!(binary(Agent::Claude, &home), Some(own.clone()));
        assert_eq!(editor_of(&own, &home), None);
        fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn a_copy_runs_no_hooks_and_none_of_your_mcp_servers() {
        let home = std::env::temp_dir().join(format!("lattice-branch-{}", std::process::id()));
        let programs = home.join(".local").join("bin");
        std::fs::create_dir_all(&programs).unwrap();
        std::fs::write(programs.join(format!("claude{EXE_SUFFIX}")), "").unwrap();
        let mut record = session(Agent::Claude, Origin::Terminal);
        record.cwd = Some(home.clone());
        let more = ["--resume-session-at", "row"];
        let args = branch(&record, &more, &home).unwrap().args;
        std::fs::remove_dir_all(home).unwrap();
        let has = |words: &[&str]| args.windows(words.len()).any(|part| part == words);
        assert!(has(&["--resume", "abc", "--fork-session"]));
        assert!(has(&["--settings", r#"{"disableAllHooks":true}"#]));
        assert!(has(&["--strict-mcp-config"]) && !has(&["--mcp-config"]));
        assert!(args.ends_with(&more.map(str::to_owned)));
    }

    #[cfg(windows)]
    #[test]
    fn a_session_in_wsl_starts_inside_its_distribution() {
        let mut record = session(Agent::Claude, Origin::Terminal);
        record.cwd = Some(PathBuf::from(r"\\wsl.localhost\Ubuntu\home\me\my app"));
        let home = Path::new(r"C:\nobody");
        let launch = resume(&record, &Settings::default(), home).unwrap();
        assert_eq!(launch.program, "wsl.exe");
        assert_eq!(launch.cwd, None);
        assert_eq!(
            launch.args,
            [
                "-d",
                "Ubuntu",
                "--cd",
                "/home/me/my app",
                "--exec",
                "bash",
                "-lic",
                r#"exec "$@""#,
                "bash",
                "claude",
                "--resume",
                "abc"
            ]
        );
        assert_eq!(
            shell(record.cwd.clone(), &Settings::default()).args,
            ["-d", "Ubuntu", "--cd", "/home/me/my app"]
        );
        assert_eq!(
            resume_command(&record, Path::new("")),
            "wsl -d Ubuntu --cd '/home/me/my app' -- bash -lic 'claude --resume abc'"
        );
    }

    #[cfg(windows)]
    #[test]
    fn an_attach_command_goes_to_the_jobs_folder_first() {
        let typed = |cwd: &str| typed_in(Some(Path::new(cwd)), "claude attach a1".to_owned());
        assert_eq!(typed(r"C:\work"), r"cd 'C:\work'; claude attach a1");
        assert_eq!(
            typed(r"\\wsl.localhost\Ubuntu\home\me\app"),
            "wsl -d Ubuntu --cd '/home/me/app' -- bash -lic 'claude attach a1'"
        );
    }

    #[test]
    fn windows_terminal_does_not_split_on_a_semicolon() {
        let launch = Launch {
            program: "claude".to_owned(),
            args: vec!["a;b".to_owned()],
            cwd: Some(PathBuf::from(r"C:\work")),
            env: HashMap::new(),
            image_paste: b"",
        };
        assert_eq!(terminal_args(launch), ["-d", r"C:\work", "claude", r"a\;b"]);
    }

    #[test]
    fn a_session_whose_folder_was_deleted_continues_in_the_closest_one_left() {
        let left = std::env::temp_dir().join(format!("lattice-closest-{}", std::process::id()));
        fs::create_dir_all(&left).unwrap();
        let home = Path::new("home");
        let continued = |agent, cwd: &Path| {
            let mut launch = Launch {
                program: String::new(),
                args: vec!["abc".to_owned()],
                cwd: Some(cwd.to_owned()),
                env: HashMap::new(),
                image_paste: b"",
            };
            let told = leave_deleted_folder(&mut launch, agent, home);
            (launch.cwd.unwrap(), launch.args, told)
        };
        let deleted = left.join("worktrees").join("late-frost");
        let shown = left.to_string_lossy().into_owned();
        let told = Some(format!(
            "{} no longer exists, so the session continues in {shown}",
            deleted.display()
        ));
        let abc = || "abc".to_owned();
        assert_eq!(
            continued(Agent::Claude, &deleted),
            (left.clone(), vec![abc()], told.clone())
        );
        assert_eq!(
            continued(Agent::Codex, &deleted),
            (left.clone(), vec![abc(), "--cd".to_owned(), shown], told)
        );
        assert_eq!(
            continued(Agent::Codex, &left),
            (left.clone(), vec![abc()], None)
        );
        let root = left.ancestors().last().unwrap();
        let (cwd, ..) = continued(Agent::Claude, &root.join("lattice-no-such-folder"));
        assert_eq!(cwd, home);
        fs::remove_dir_all(left).unwrap();
    }

    #[test]
    fn each_agent_resumes_with_its_own_arguments() {
        let home = std::env::temp_dir().join(format!("lattice-launch-{}", std::process::id()));
        for binary in [".local/bin/claude", ".codex/bin/codex", ".gemini/bin/agy"] {
            let path = home.join(format!("{binary}{EXE_SUFFIX}"));
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "").unwrap();
        }
        let mut settings = Settings::default();
        settings
            .agent_args
            .insert("claude".to_owned(), vec!["--verbose".to_owned()]);
        let args = |agent| {
            resume(&session(agent, Origin::Terminal), &settings, &home)
                .unwrap()
                .args
        };
        assert_eq!(args(Agent::Claude), ["--resume", "abc", "--verbose"]);
        assert_eq!(args(Agent::Codex), ["resume", "abc"]);
        assert_eq!(args(Agent::Antigravity), ["--conversation", "abc"]);
        let lined = Settings {
            status_line: true,
            ..Settings::default()
        };
        let shows = |agent| {
            let launch = resume(&session(agent, Origin::Terminal), &lined, &home).unwrap();
            launch.args.contains(&"--settings".to_owned())
        };
        assert!(shows(Agent::Claude) && !shows(Agent::Codex));
        let told = |agent| {
            resume_with(&session(agent, Origin::Terminal), "Go on", &settings, &home)
                .unwrap()
                .args
        };
        assert_eq!(
            told(Agent::Claude),
            ["--resume", "abc", "Go on", "--verbose"]
        );
        assert_eq!(told(Agent::Codex), ["resume", "abc", "Go on"]);
        assert_eq!(
            told(Agent::Antigravity),
            ["--conversation", "abc", "--prompt-interactive", "Go on"]
        );
        assert!(resume(&session(Agent::Antigravity, Origin::App), &settings, &home).is_err());
        let own =
            "--model fast --add-dir ../lantern --add-dir=../tidepool --sandbox --agent gardener"
                .split(' ')
                .map(str::to_owned)
                .collect::<Vec<_>>();
        for agent in ["codex", "antigravity"] {
            settings.agent_args.insert(agent.to_owned(), own.clone());
        }
        let served = |agent, is_unchecked| {
            let mut record = session(agent, Origin::Terminal);
            record.cwd = Some(home.clone());
            serve(&record, is_unchecked, &settings, &home).unwrap().args
        };
        assert_eq!(served(Agent::Codex, false), ["app-server"]);
        assert_eq!(
            served(Agent::Antigravity, true),
            [
                &[
                    "acp".to_owned(),
                    "--dangerously-skip-permissions".to_owned()
                ],
                &own[2..]
            ]
            .concat()
        );
        settings.agent_args.retain(|agent, _| agent == "claude");
        let asked = |agent| {
            ask(agent, "Read it", home.clone(), &settings, &home)
                .unwrap()
                .args
        };
        assert_eq!(asked(Agent::Claude), ["Read it", "--verbose"]);
        assert_eq!(asked(Agent::Codex), ["Read it"]);
        assert_eq!(
            asked(Agent::Antigravity),
            ["--prompt-interactive", "Read it"]
        );
        fs::remove_dir_all(home).unwrap();
    }
}
