use super::background::plain;
use super::{Agent, SessionRecord, launch};
use crate::files::ops;
use crate::system::Quietly;
use crate::wsl;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const BESIDE_PROJECTS: [&str; 3] = ["file-history", "session-env", "tasks"];
const TERMINAL_HOME: &str = "antigravity-cli";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fate {
    Recycled,
    Destroyed,
    LeftInItsApp,
}

pub fn fate(session: &SessionRecord) -> Fate {
    match session.agent {
        Agent::Claude if wsl::split(&session.transcript).is_none() => Fate::Recycled,
        Agent::Antigravity
            if antigravity_home(session).is_none_or(|home| !home.ends_with(TERMINAL_HOME)) =>
        {
            Fate::LeftInItsApp
        }
        _ => Fate::Destroyed,
    }
}

fn antigravity_home(session: &SessionRecord) -> Option<&Path> {
    session.transcript.ancestors().nth(5)
}

fn claude_files(session: &SessionRecord) -> Vec<PathBuf> {
    let transcript = &session.transcript;
    let beside = transcript
        .ancestors()
        .nth(3)
        .into_iter()
        .flat_map(|claude| BESIDE_PROJECTS.map(|kind| claude.join(kind).join(&session.id)));
    [transcript.clone(), transcript.with_extension("")]
        .into_iter()
        .chain(beside)
        .filter(|path| path.exists())
        .collect()
}

fn is_already_gone(session: &SessionRecord) -> bool {
    antigravity_home(session).is_some_and(|home| {
        let conversation = format!("{}.db", session.id);
        !home.join("brain").join(&session.id).exists()
            && !home.join("conversations").join(conversation).exists()
    })
}

fn own_command(session: &SessionRecord) -> Vec<String> {
    let words: &[&str] = match session.agent {
        Agent::Codex => &["delete", "--force"],
        _ => &["conversations", "clean", "--yes"],
    };
    words
        .iter()
        .copied()
        .chain([session.id.as_str()])
        .map(str::to_owned)
        .collect()
}

pub fn delete(session: &SessionRecord, home: &Path) -> Result<(), String> {
    if session.id.is_empty() {
        return Err(format!("{} gave this session no ID", session.agent.name()));
    }
    match (session.agent, fate(session)) {
        (_, Fate::LeftInItsApp) => Ok(()),
        (Agent::Claude, fate) => {
            let files = claude_files(session);
            if fate == Fate::Recycled && !files.is_empty() {
                return ops::recycle(&files);
            }
            files.iter().try_for_each(|path| {
                let removed = if path.is_dir() {
                    fs::remove_dir_all(path)
                } else {
                    fs::remove_file(path)
                };
                removed.map_err(|error| ops::told(path, error))
            })
        }
        (Agent::Antigravity, _) if is_already_gone(session) => Ok(()),
        (agent, _) => {
            let distro = wsl::split(&session.transcript).map(|(name, _)| wsl::unc(&name, "/"));
            let launch = launch::call(agent, own_command(session), distro, home)?;
            let output = Command::new(launch.program)
                .args(launch.args)
                .current_dir(home)
                .quietly()
                .output()
                .map_err(|error| format!("{} could not start: {error}", agent.name()))?;
            if output.status.success() {
                return Ok(());
            }
            let said = [output.stdout, output.stderr].concat();
            Err(format!(
                "{} did not delete it. {}",
                agent.name(),
                plain(&String::from_utf8_lossy(&said))
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::Origin;

    fn session(agent: Agent, id: &str, transcript: PathBuf) -> SessionRecord {
        SessionRecord {
            id: id.to_owned(),
            agent,
            title: String::new(),
            cwd: None,
            branch: None,
            model: None,
            updated_ms: 0,
            origin: Origin::Terminal,
            archived: false,
            transcript,
            tally: Default::default(),
        }
    }

    #[test]
    fn a_claude_session_goes_with_everything_kept_beside_it_and_no_other_session_does() {
        let home = std::env::temp_dir().join(format!("lattice-deleting-{}", std::process::id()));
        let claude = home.join(".claude");
        let project = claude.join("projects").join("C--work");
        let put = |path: PathBuf| {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, "{}").unwrap();
            path
        };
        let of = |id: &str| {
            [
                project.join(format!("{id}.jsonl")),
                project.join(id).join("subagents").join("a.jsonl"),
                claude.join("file-history").join(id).join("1@v1"),
                claude.join("session-env").join(id).join("env.sh"),
            ]
            .map(put)
        };
        let (gone, kept) = (of("one"), of("one-more"));
        let prompts = put(claude.join("history.jsonl"));
        let session = session(Agent::Claude, "one", gone[0].clone());
        assert_eq!(fate(&session), Fate::Recycled);
        let files = claude_files(&session);
        assert_eq!(files.len(), 4);
        delete(&session, &home).unwrap();
        assert!(gone.iter().all(|path| !path.exists()));
        assert!(!project.join("one").exists());
        assert!(kept.iter().chain([&prompts]).all(|path| path.exists()));
        delete(&session, &home).unwrap();
        ops::undo(&ops::Done::Deleted(files)).unwrap();
        assert!(gone.iter().all(|path| path.exists()));
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn the_other_agents_delete_with_their_own_command() {
        let home = std::env::temp_dir().join(format!("lattice-cleaning-{}", std::process::id()));
        let codex = session(Agent::Codex, "abc", home.join("rollout.jsonl"));
        assert_eq!(fate(&codex), Fate::Destroyed);
        assert_eq!(own_command(&codex), ["delete", "--force", "abc"]);
        let of = |folder| {
            let transcript = crate::agents::antigravity::transcript(&home, folder, "abc");
            session(Agent::Antigravity, "abc", transcript)
        };
        let terminal = of(TERMINAL_HOME);
        assert_eq!(fate(&terminal), Fate::Destroyed);
        assert_eq!(
            own_command(&terminal),
            ["conversations", "clean", "--yes", "abc"]
        );
        assert!(is_already_gone(&terminal));
        delete(&terminal, &home).unwrap();
        fs::create_dir_all(terminal.transcript.parent().unwrap()).unwrap();
        assert!(!is_already_gone(&terminal));
        let nameless = session(Agent::Codex, "", codex.transcript.clone());
        assert!(delete(&nameless, &home).is_err());
        let in_the_app = of("antigravity");
        assert_eq!(fate(&in_the_app), Fate::LeftInItsApp);
        delete(&in_the_app, &home).unwrap();
        fs::remove_dir_all(home).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn a_claude_session_inside_wsl_has_no_recycle_bin() {
        let transcript =
            PathBuf::from(r"\\wsl.localhost\Ubuntu\home\me\.claude\projects\p\a.jsonl");
        assert_eq!(
            fate(&session(Agent::Claude, "a", transcript)),
            Fate::Destroyed
        );
    }
}
