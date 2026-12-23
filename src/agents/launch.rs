use super::{Agent, Origin, SessionRecord};
use crate::settings::Settings;
use crate::terminal::Launch;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

const EXTENSIONS: &str = r".vscode\extensions";

pub fn binary(agent: Agent, home: &Path) -> Option<PathBuf> {
    let installed = match agent {
        Agent::Claude => home.join(r".local\bin\claude.exe"),
        Agent::Codex => home.join(r".codex\bin\codex.exe"),
        Agent::Antigravity => home.join(r".gemini\bin\agy.exe"),
    };
    let name = match agent {
        Agent::Claude => "claude",
        Agent::Codex => "codex",
        Agent::Antigravity => "agy",
    };
    installed
        .is_file()
        .then_some(installed)
        .or_else(|| on_path(name))
        .or_else(|| match agent {
            Agent::Codex => codex_from_editor(home),
            _ => None,
        })
}

fn on_path(name: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .flat_map(|folder| ["exe", "cmd"].map(|end| folder.join(name).with_extension(end)))
        .find(|candidate| candidate.is_file())
}

fn codex_from_editor(home: &Path) -> Option<PathBuf> {
    fs::read_dir(home.join(EXTENSIONS))
        .ok()?
        .flatten()
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("openai.chatgpt-")
        })
        .filter_map(|entry| {
            let binary = entry.path().join(r"bin\windows-x86_64\codex.exe");
            Some((fs::metadata(&binary).ok()?.modified().ok()?, binary))
        })
        .max()
        .map(|(_, binary)| binary)
}

fn launch(
    agent: Agent,
    first: &[&str],
    cwd: Option<PathBuf>,
    account: Option<&Path>,
    settings: &Settings,
    home: &Path,
) -> Result<Launch, String> {
    let program = binary(agent, home).ok_or_else(|| {
        format!(
            "{} is not installed where Lattice looks for it",
            agent.name()
        )
    })?;
    let bundled = program.starts_with(home.join(EXTENSIONS));
    let mut args = first
        .iter()
        .copied()
        .chain(bundled.then_some("--no-daemon"))
        .map(str::to_owned)
        .chain(
            settings
                .agent_args
                .get(agent.key())
                .into_iter()
                .flatten()
                .cloned(),
        )
        .collect::<Vec<_>>();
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
        env: account
            .map(|folder| {
                (
                    "CLAUDE_CONFIG_DIR".to_owned(),
                    folder.to_string_lossy().into_owned(),
                )
            })
            .into_iter()
            .collect(),
        image_paste: match agent {
            Agent::Claude => b"\x1bv",
            Agent::Codex | Agent::Antigravity => b"\x16",
        },
    })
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
    let first: &[&str] = match agent {
        Agent::Claude | Agent::Codex => &[prompt],
        Agent::Antigravity => &["--prompt-interactive", prompt],
    };
    launch(agent, first, Some(cwd), None, settings, home)
}

pub fn can_resume(session: &SessionRecord) -> bool {
    !(session.agent == Agent::Antigravity && session.origin == Origin::App)
}

pub fn resume(session: &SessionRecord, settings: &Settings, home: &Path) -> Result<Launch, String> {
    if !can_resume(session) {
        return Err(
            "This session belongs to the Antigravity app and can only continue there".into(),
        );
    }
    let first: [&str; 2] = match session.agent {
        Agent::Claude => ["--resume", &session.id],
        Agent::Codex => ["resume", &session.id],
        Agent::Antigravity => ["--conversation", &session.id],
    };
    launch(
        session.agent,
        &first,
        session.cwd.clone(),
        None,
        settings,
        home,
    )
}

pub fn shell(cwd: Option<PathBuf>, settings: &Settings) -> Launch {
    let program = settings.shell.clone().unwrap_or_else(|| {
        on_path("pwsh").map_or_else(
            || "powershell.exe".to_owned(),
            |path| path.to_string_lossy().into_owned(),
        )
    });
    let powershell = Path::new(&program)
        .file_stem()
        .is_some_and(|name| name == "pwsh" || name == "powershell");
    Launch {
        program,
        args: if powershell {
            vec!["-NoLogo".to_owned()]
        } else {
            Vec::new()
        },
        cwd,
        env: HashMap::new(),
        image_paste: b"\x16",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn each_agent_resumes_with_its_own_arguments() {
        let home = std::env::temp_dir().join(format!("lattice-launch-{}", std::process::id()));
        for binary in [
            r".local\bin\claude.exe",
            r".codex\bin\codex.exe",
            r".gemini\bin\agy.exe",
        ] {
            let path = home.join(binary);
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
        assert!(resume(&session(Agent::Antigravity, Origin::App), &settings, &home).is_err());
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
