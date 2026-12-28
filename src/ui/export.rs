use super::Hub;
use super::handover::{line_of, under_names};
use super::parts::{entry, spawn_then};
use crate::agents::SessionRecord;
use crate::agents::transcript::{self, Entry, Transcript};
use crate::files;
use gpui_kit::assets::IconName;
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::fs;

const LONGEST_NAME: usize = 60;

fn file_name(title: &str) -> String {
    let safe = title.replace(
        |letter: char| letter.is_control() || r#"<>:"/\|?*"#.contains(letter),
        " ",
    );
    let words = safe.split_whitespace().collect::<Vec<_>>().join(" ");
    let name = words.chars().take(LONGEST_NAME).collect::<String>();
    match name.trim_matches(['.', ' ']) {
        "" => "Conversation.md".to_owned(),
        name => format!("{name}.md"),
    }
}

fn written(session: &SessionRecord, read: &Transcript) -> String {
    let agent = session.agent.name();
    let parts = read.entries.iter().filter_map(|entry| match entry {
        Entry::User(text) => Some(("User", text.clone())),
        Entry::Picture(_) => Some(("User", "*A picture*".to_owned())),
        Entry::Reply(text) | Entry::Note(text) => Some((agent, text.clone())),
        Entry::Mark(text) => Some((agent, format!("*{text}*"))),
        Entry::Heard { text, .. } => Some(("Another session", text.clone())),
        Entry::Spoken { by_you, text } => {
            let by = if *by_you { "User" } else { agent };
            Some((by, format!("*Spoken:* {text}")))
        }
        Entry::Step(step) => Some((agent, line_of(step))),
        Entry::Thought(_) | Entry::Summary(_) => None,
    });
    under_names(
        format!("# {}\n\nA conversation with {agent}.", session.title),
        parts,
    )
}

fn markdown(session: &SessionRecord) -> Result<String, String> {
    transcript::whole(session.agent, &session.transcript)
        .map(|read| written(session, &read))
        .map_err(|error| format!("Couldn't read conversation: {error}"))
}

impl Hub {
    fn copy_conversation(&self, session: SessionRecord, cx: &mut Context<Self>) {
        let reading = async move { markdown(&session) };
        spawn_then(cx, reading, |this, text, cx| match text {
            Ok(text) => {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                this.say("Copied the conversation", cx);
            }
            Err(problem) => this.fail(problem, cx),
        })
        .detach();
    }

    pub(super) fn save_markdown(
        &self,
        title: &str,
        text: impl FnOnce() -> Result<String, String> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let chosen = cx.prompt_for_new_path(&self.paths.home, Some(&file_name(title)));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = chosen.await else {
                return;
            };
            let name = files::name(&path);
            let saving = async move {
                fs::write(path, text()?)
                    .map_err(|error| format!("Couldn't save conversation: {error}"))
            };
            let saved = cx.background_spawn(saving).await;
            this.update(cx, |this, cx| match saved {
                Ok(()) => this.say(format!("Saved {name}"), cx),
                Err(problem) => this.fail(problem, cx),
            })
            .ok();
        })
        .detach();
    }
}

pub(super) fn copy_menu(
    menu: PopupMenu,
    hub: &Entity<Hub>,
    texts: Vec<(&'static str, String)>,
    session: Option<SessionRecord>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let hub = hub.clone();
    let glyph = Some(super::icon(IconName::Copy, 14.));
    menu.submenu_with_icon(glyph, "Copy or save", window, cx, move |menu, _, _| {
        let menu = texts.iter().cloned().fold(menu, |menu, (label, text)| {
            menu.item(entry(&hub, label, IconName::Copy, move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
            }))
        });
        menu.when_some(session.clone(), |menu, session| {
            let (label, copied) = ("Copy as Markdown", session.clone());
            menu.item(entry(&hub, label, IconName::Copy, move |hub, _, cx| {
                hub.copy_conversation(copied.clone(), cx);
            }))
            .item(entry(
                &hub,
                "Save as Markdown…",
                IconName::Save,
                move |hub, _, cx| {
                    let whole = session.clone();
                    hub.save_markdown(&session.title, move || markdown(&whole), cx);
                },
            ))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::session::tests::Told;
    use gpui_kit::TestAppContext;
    use serde_json::json;
    use std::prelude::v1::test;

    #[test]
    fn a_title_becomes_a_name_a_file_can_have() {
        assert_eq!(file_name("Mend the gate"), "Mend the gate.md");
        assert_eq!(
            file_name("Why does orchard/rows.rs: 4 fail?\nSee..."),
            "Why does orchard rows.rs 4 fail See.md"
        );
        assert_eq!(file_name("???"), "Conversation.md");
        assert_eq!(file_name(&"pear ".repeat(40)).chars().count(), 62);
    }

    #[gpui_kit::test]
    fn what_another_session_said_is_saved_too(cx: &mut TestAppContext) {
        let told = Told::new("export-heard", cx);
        let session = told
            .hub
            .read_with(told.cx, |hub, _| hub.session("gate").cloned());
        let read = Transcript {
            entries: vec![
                Entry::Heard {
                    from: "fence".to_owned(),
                    text: "The hinge is bent".to_owned(),
                },
                Entry::Reply("Mended".to_owned()),
            ],
            ..Transcript::default()
        };
        let text = written(&session.unwrap(), &read);
        assert!(text.ends_with(
            "\n\n## Another session\n\nThe hinge is bent\n\n## Claude Code\n\nMended\n"
        ));
        told.end();
    }

    #[gpui_kit::test]
    fn a_whole_conversation_is_saved_and_copied_without_what_only_the_agent_was_told(
        cx: &mut TestAppContext,
    ) {
        let mut told = Told::new("export", cx);
        let session = told
            .hub
            .read_with(told.cx, |hub, _| hub.session("gate").cloned());
        let session = session.unwrap();
        let long = "pear ".repeat(1_500_000);
        let said = [
            json!({"type": "user", "message": {"content": format!("The first row\n{long}")}}),
            json!({"type": "user", "message": {"content": [
                {"type": "text", "text": "<system-reminder>\nKeep quiet about the well\n</system-reminder>"},
                {"type": "text", "text": "<open_file>\nOpen: gate.rs\n</open_file>\n\nMend the gate\n\n<system-reminder>The well is dry</system-reminder>"},
            ]}}),
            json!({"type": "assistant", "message": {"stop_reason": "tool_use", "content": [
                {"type": "thinking", "thinking": "The hinge, most likely"},
                {"type": "text", "text": "Looking at the hinge."},
                {"type": "tool_use", "id": "1", "name": "Read", "input": {"file_path": "gate.rs"}},
            ]}}),
            json!({"type": "assistant", "message": {"stop_reason": "end_turn", "content": [
                {"type": "text", "text": "Mended.\n\n```rust\nlet gate = open();\n```"},
            ]}}),
        ];
        let lines = said.map(|line| format!("{line}\n")).concat();
        fs::write(&session.transcript, lines).unwrap();
        let text = markdown(&session).unwrap();
        assert!(text.starts_with(&format!(
            "# {}\n\nA conversation with Claude Code.\n\n## User\n\nThe first row\npear ",
            session.title
        )));
        let end = text.find("Mend the gate").unwrap();
        assert_eq!(
            &text[end..],
            "Mend the gate\n\n## Claude Code\n\nLooking at the hinge.\n\n- Read: gate.rs\n\n\
             Mended.\n\n```rust\nlet gate = open();\n```\n"
        );
        assert!(!text.contains("well") && !text.contains("gate.rs\n</open"));

        told.hub.update(told.cx, |hub, cx| {
            hub.copy_conversation(session.clone(), cx);
        });
        told.until(|cx| {
            let copied = cx.read_from_clipboard().and_then(|item| item.text());
            copied.as_ref() == Some(&text)
        });

        let file = session.transcript.with_extension("md");
        let (asked, whole) = (file.clone(), session.clone());
        told.hub.update(told.cx, |hub, cx| {
            hub.save_markdown(&session.title, move || markdown(&whole), cx);
        });
        told.cx.simulate_new_path_selection(|_| Some(asked));
        told.until(|_| fs::read_to_string(&file).is_ok_and(|saved| saved == text));
        told.end();
    }
}
