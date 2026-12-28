use super::composer::{keep, kept_in};
use super::parts::entry;
use super::saying::Piece;
use super::session::image_of;
use super::{Hub, Open};
use crate::agents::SessionRecord;
use crate::agents::steps::{Ending, Step};
use crate::agents::transcript::{self, Entry, Transcript};
use crate::ask;
use crate::wsl::{self, drive::Drive};
use beacon_core::{now_ms, redact};
use gpui_kit::Entity;
use gpui_kit::assets::IconName;
use gpui_kit::component::menu::PopupMenuItem;
use std::io;
use std::path::Path;

const LONGEST: usize = 200_000;
const LONGEST_STEP: usize = 300;

impl Hub {
    pub fn can_hand_over(&self, id: &str) -> bool {
        self.session(id).is_some_and(|session| {
            let inside = session.cwd.as_deref().and_then(wsl::split);
            let is_lost = inside.is_some_and(|(name, _)| {
                let distros = wsl::distros();
                let distro = distros.iter().find(|distro| distro.name == name);
                distro.is_some_and(|distro| matches!(distro.drive, Drive::Lost(_)))
            });
            !is_lost && self.agents().any(|agent| agent != session.agent)
        })
    }
}

pub fn continue_elsewhere(hub: &Entity<Hub>, id: String) -> PopupMenuItem {
    let label = "Resume with another agent…";
    entry(hub, label, IconName::BotMessageSquare, move |hub, _, cx| {
        hub.open(Open::HandOver(id.clone()), cx);
    })
}

pub fn hand_over(
    session: &SessionRecord,
    data: &Path,
    reader: Option<&Path>,
) -> Result<String, String> {
    let file = write_down(session, data, reader)?;
    Ok(format!(
        "The conversation so far is in the file {file}. Read it first."
    ))
}

pub fn mentioned(
    session: &SessionRecord,
    data: &Path,
    reader: Option<&Path>,
) -> Result<Piece, String> {
    let title = redact(&session.title);
    Ok(Piece {
        text: format!(
            "An earlier conversation with {}, \"{title}\", is in the file {}.",
            session.agent.name(),
            write_down(session, data, reader)?
        ),
        label: format!("Session: {title}"),
        is_own: false,
    })
}

fn write_down(
    session: &SessionRecord,
    data: &Path,
    reader: Option<&Path>,
) -> Result<String, String> {
    let shown = |path: &Path| match reader.and_then(wsl::split) {
        Some(_) => wsl::inside(path),
        None => path.display().to_string(),
    };
    let so_far = transcript::read(session.agent, &session.transcript, 0)
        .and_then(|read| so_far(session, &read, data, shown))
        .map_err(|error| format!("Couldn't read conversation: {error}"))?;
    let name = format!("{}-{}.md", now_ms(), session.agent.key());
    Ok(shown(&ask::save(data, &name, &so_far)?))
}

fn so_far(
    session: &SessionRecord,
    read: &Transcript,
    data: &Path,
    shown: impl Fn(&Path) -> String,
) -> io::Result<String> {
    let agent = session.agent.name();
    let (mut parts, mut room) = (Vec::new(), LONGEST);
    let mut is_cut = read.truncated;
    for entry in read.entries.iter().rev() {
        let (by, part) = match entry {
            Entry::User(text) => ("User", redact(text)),
            Entry::Picture(picture) => {
                let path = keep(&kept_in(data), &image_of(picture))?;
                ("User", format!("Picture: {}", shown(&path)))
            }
            Entry::Reply(text) | Entry::Note(text) | Entry::Mark(text) | Entry::Summary(text) => {
                (agent, redact(text))
            }
            Entry::Heard { text, .. } => ("Another session", redact(text)),
            Entry::Spoken { by_you, text } => {
                let by = if *by_you { "User" } else { agent };
                (by, format!("Spoken: {}", redact(text)))
            }
            Entry::Step(step) => (agent, line_of(step)),
            Entry::Thought(_) => continue,
        };
        if part.len() > room && !parts.is_empty() {
            is_cut = true;
            break;
        }
        room = room.saturating_sub(part.len());
        parts.push((by, part));
    }
    let mut text = format!(
        "# {}\n\nA conversation between a user and {agent}, with one line for each step {agent} took.",
        redact(&session.title)
    );
    if is_cut {
        text += " The oldest part is left out.";
    }
    Ok(under_names(text, parts.into_iter().rev()))
}

pub(super) fn under_names<'a>(
    mut text: String,
    parts: impl Iterator<Item = (&'a str, String)>,
) -> String {
    let mut last = None;
    for (by, part) in parts {
        if last.replace(by) != Some(by) {
            text += &format!("\n\n## {by}");
        }
        text += &format!("\n\n{part}");
    }
    text + "\n"
}

pub(super) fn line_of(step: &Step) -> String {
    let paths = step.changes.iter().map(|change| change.path.as_str());
    let paths = paths.collect::<Vec<_>>().join(", ");
    let line = if paths.is_empty() {
        step.line()
    } else {
        format!("{}: {paths}", step.name)
    };
    let mut line = redact(&line)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if line.len() > LONGEST_STEP {
        line.truncate(line.floor_char_boundary(LONGEST_STEP));
        line += " …";
    }
    let ended = match step.ending() {
        Some(Ending::Failed) => " (failed)",
        Some(Ending::Refused) => " (refused)",
        Some(Ending::Stopped) => " (stopped)",
        _ => "",
    };
    format!("- {line}{ended}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::steps::{Change, Outcome};
    use crate::agents::{Agent, Origin};
    use crate::files;
    use crate::ui::asker::{About, Asker};
    use crate::ui::desk::Desk;
    use crate::ui::palette::{Act, PaletteEvent};
    use crate::ui::session::tests::Told;
    use gpui_kit::component::input::Enter;
    use gpui_kit::{AppContext, TestAppContext};
    use serde_json::json;
    use std::cell::RefCell;
    use std::path::PathBuf;
    use std::prelude::v1::test;
    use std::rc::Rc;
    use std::sync::Arc;
    use std::{env, fs, process};

    #[test]
    fn a_conversation_is_handed_over_without_its_secrets_and_its_oldest_part() {
        let data = env::temp_dir().join(format!("lattice-so-far-{}", process::id()));
        let session = SessionRecord {
            id: "gate".to_owned(),
            agent: Agent::Claude,
            title: "The garden gate".to_owned(),
            cwd: None,
            branch: None,
            model: None,
            updated_ms: 0,
            origin: Origin::Terminal,
            archived: false,
            transcript: PathBuf::new(),
            tally: Default::default(),
        };
        let mut step = Step::new("", "Bash", &json!({ "command": "oil\n  hinge" }));
        step.outcome = Some(Outcome {
            ending: Ending::Failed,
            ..Outcome::default()
        });
        let secret = format!("ghp_{}", "a1B2".repeat(9));
        let mut read = Transcript {
            entries: vec![
                Entry::User(format!("Oil the hinge with {secret}")),
                Entry::Picture(Arc::new(b"\x89PNG".to_vec())),
                Entry::Thought("Where is it?".to_owned()),
                Entry::Step(Box::new(step)),
                Entry::Reply("It opens again".to_owned()),
            ],
            ..Transcript::default()
        };
        let told = |read: &Transcript| so_far(&session, read, &data, wsl::inside);
        let text = told(&read).unwrap();
        let picture = fs::read_dir(kept_in(&data)).unwrap().next().unwrap();
        let picture = wsl::inside(&picture.unwrap().path());
        let masked = redact(&secret);
        assert!(!masked.contains("a1B2"));
        assert_eq!(
            text,
            format!(
                "# The garden gate\n\nA conversation between a user and Claude Code, with one line for each step Claude Code took.\n\n## User\n\nOil the hinge with {masked}\n\nPicture: {picture}\n\n## Claude Code\n\n- Bash: oil hinge (failed)\n\nIt opens again\n"
            )
        );
        let mut step = Step::new("", "Edit", &json!({}));
        step.changes = vec![Change::made("/garden/API_TOKEN=plum/gate.txt", "shut")];
        assert_eq!(line_of(&step), "- Edit: /garden/API_TOKEN=***");
        read.entries.push(Entry::User("plum ".repeat(LONGEST)));
        let text = told(&read).unwrap();
        assert!(text.contains("The oldest part is left out."));
        assert!(text.len() > LONGEST && !text.contains("It opens again"));
        fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn an_earlier_conversation_is_named_by_the_file_it_is_written_to() {
        let data = env::temp_dir().join(format!("lattice-mentioned-{}", process::id()));
        fs::create_dir_all(&data).unwrap();
        let transcript = data.join("gate.jsonl");
        let said = json!({ "type": "user", "message": { "content": "Oil the hinge" } });
        fs::write(&transcript, format!("{said}\n")).unwrap();
        let mut session = SessionRecord {
            id: "gate".to_owned(),
            agent: Agent::Claude,
            title: "The garden gate".to_owned(),
            cwd: None,
            branch: None,
            model: None,
            updated_ms: 0,
            origin: Origin::Terminal,
            archived: false,
            transcript,
            tally: Default::default(),
        };
        let piece = mentioned(&session, &data, None).unwrap();
        assert_eq!(piece.label, "Session: The garden gate");
        let (about, file) = piece.text.split_once(" is in the file ").unwrap();
        assert_eq!(
            about,
            "An earlier conversation with Claude Code, \"The garden gate\","
        );
        let written = fs::read_to_string(file.strip_suffix('.').unwrap()).unwrap();
        assert!(written.contains("## User\n\nOil the hinge"));
        session.transcript = data.join("gone.jsonl");
        assert!(mentioned(&session, &data, None).is_err());
        fs::remove_dir_all(data).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn a_conversation_is_named_the_way_its_reader_finds_it() {
        let data = env::temp_dir().join(format!("lattice-its-reader-{}", process::id()));
        fs::create_dir_all(&data).unwrap();
        let transcript = data.join("gate.jsonl");
        let picture = json!({ "type": "image", "source": {
            "type": "base64", "media_type": "image/png", "data": "iVBORw0KGgo="
        }});
        let said = json!({ "type": "user", "message": { "content": [picture] } });
        fs::write(&transcript, format!("{said}\n")).unwrap();
        let inside = Path::new(r"\\wsl.localhost\Ubuntu\home\orchard");
        for (own, reader) in [
            (Path::new(r"C:\orchard"), inside),
            (inside, Path::new(r"C:\orchard")),
        ] {
            let session = SessionRecord {
                id: "gate".to_owned(),
                agent: Agent::Claude,
                title: "The garden gate".to_owned(),
                cwd: Some(own.to_owned()),
                branch: None,
                model: None,
                updated_ms: 0,
                origin: Origin::Terminal,
                archived: false,
                transcript: transcript.clone(),
                tally: Default::default(),
            };
            let shown = |path: &Path| match reader == inside {
                true => wsl::inside(path),
                false => path.display().to_string(),
            };
            let piece = mentioned(&session, &data, Some(reader)).unwrap();
            let brief = files::entries(&data.join("briefs")).next().unwrap().path();
            assert!(piece.text.ends_with(&format!("file {}.", shown(&brief))));
            let picture = files::entries(&kept_in(&data)).next().unwrap().path();
            let written = fs::read_to_string(&brief).unwrap();
            assert!(written.contains(&format!("Picture: {}\n", shown(&picture))));
            fs::remove_file(brief).unwrap();
        }
        fs::remove_dir_all(data).unwrap();
    }

    #[gpui_kit::test]
    fn another_agent_goes_on_in_the_same_folder_with_what_was_said(cx: &mut TestAppContext) {
        let mut told = Told::new("handed", cx);
        let hub = told.hub.clone();
        let data = hub.read_with(told.cx, |hub, _| hub.paths.data.clone());
        let session = hub.update(told.cx, |hub, _| {
            hub.installed = vec![Agent::Claude, Agent::Codex];
            hub.state.last_started = Some("claude".to_owned());
            assert!(hub.can_hand_over("gate"));
            hub.session("gate").unwrap().clone()
        });
        let asker = told.cx.update(|window, cx| {
            let desk = cx.new(|_| Desk::new(hub.clone()));
            let about = About {
                folder: session.cwd.clone(),
                ..About::default()
            };
            cx.new(|cx| {
                let mut asker = Asker::new(desk, about, Vec::new(), window, cx);
                asker.continues(session.clone(), window, cx);
                asker
            })
        });
        let sent = Rc::new(RefCell::new(None));
        let heard = told.cx.update(|_, cx| {
            let sent = sent.clone();
            cx.subscribe(&asker, move |_, event: &PaletteEvent, _| {
                if let PaletteEvent::Chosen(Act::Open(open)) = event {
                    *sent.borrow_mut() = Some(open.clone());
                }
            })
        });
        told.show(&asker);
        told.cx.dispatch_action(Enter {
            secondary: false,
            shift: false,
        });
        told.until(|_| sent.borrow().is_some());
        let Some(Open::Ask {
            agent, cwd, prompt, ..
        }) = sent.take()
        else {
            panic!("another agent was not asked");
        };
        assert_eq!((agent, Some(cwd)), (Agent::Codex, session.cwd));
        let briefs = files::entries(&data.join("briefs")).map(|file| file.path());
        let (said, others) =
            briefs.partition::<Vec<_>, _>(|file| file.to_string_lossy().ends_with("-claude.md"));
        let said_so_far = fs::read_to_string(&said[0]).unwrap();
        assert!(said_so_far.ends_with("Row 59 of pears\n"));
        let asked = others.iter().map(|file| fs::read_to_string(file).unwrap());
        let asked = asked.fold(prompt, |all, brief| all + &brief);
        assert!(asked.contains("Continue this work.") && asked.contains(&wsl::shown(&said[0])));
        drop((asker, hub, heard));
        told.end();
    }
}
