use super::parts::{HubExt, plural};
use super::{Hub, HubEvent, background, dialogs};
use crate::agents::deleting::{self, Fate, fate};
use crate::agents::{Agent, SessionRecord};
use crate::board;
use crate::live::Activity;
use crate::system::BIN;
use gpui_kit::*;

impl Hub {
    pub(super) fn has_copies(&self, id: &str) -> bool {
        let copies = self.index.sessions.iter().filter(|known| known.id == id);
        copies.count() > 1
    }

    pub(super) fn is_open(&self, session: &SessionRecord, cx: &App) -> bool {
        let id = &session.id;
        let in_use = self
            .live
            .sessions
            .iter()
            .chain(&self.live.hidden)
            .filter(|live| live.id == *id)
            .any(|live| {
                session.agent == Agent::Claude
                    || matches!(live.activity, Activity::Working | Activity::NeedsYou)
            });
        self.runs_here(id, cx) || in_use
    }

    fn held_open(&self, session: &SessionRecord, cx: &App) -> Option<&'static str> {
        if self.has_copies(&session.id) {
            return Some("There is more than one copy of this session, so Lattice deletes none");
        }
        if self.job(&session.id).is_some_and(|job| job.running) {
            return Some("Stop the background session before deleting it");
        }
        self.is_open(session, cx)
            .then_some("It is still open. Close it first, then delete it")
    }

    pub(super) fn delete_session(&mut self, session: SessionRecord, cx: &mut Context<Self>) {
        self.delete_sessions(vec![session], cx);
    }

    fn delete_sessions(&mut self, sessions: Vec<SessionRecord>, cx: &mut Context<Self>) {
        let asked = sessions.len();
        let what = match &sessions[..] {
            [session] => session.title.clone(),
            _ => plural(asked, "session"),
        };
        self.say(format!("Deleting {what}"), cx);
        let home = self.paths.home.clone();
        cx.spawn(async move |this, cx| {
            let (mut deleted, mut problem) = (0, None);
            for session in sessions {
                let held = this.update(cx, |this, cx| this.held_open(&session, cx))?;
                let told = match held {
                    Some(held) => Err(held.to_owned()),
                    None => {
                        let (session, home) = (session.clone(), home.clone());
                        cx.background_spawn(async move { deleting::delete(&session, &home) })
                            .await
                    }
                };
                match told {
                    Ok(()) => {
                        deleted += 1;
                        this.update(cx, |this, cx| this.forget_session(&session, cx))?;
                    }
                    Err(told) => {
                        problem.get_or_insert(told);
                    }
                }
            }
            this.update(cx, |this, cx| match problem {
                None => this.say(format!("Deleted {what}"), cx),
                Some(problem) if asked == 1 => this.fail(problem, cx),
                Some(problem) => {
                    this.fail(format!("Deleted {deleted} of {what}. {problem}"), cx);
                }
            })
        })
        .detach();
    }

    fn forget_session(&mut self, session: &SessionRecord, cx: &mut Context<Self>) {
        let id = session.id.as_str();
        if session.agent != Agent::Claude {
            self.state.deleted.insert(id.to_owned());
        }
        self.state.pinned.remove(id);
        self.state.archived.remove(id);
        self.state.kept.remove(id);
        self.state.drafts.remove(id);
        self.state.names.remove(id);
        self.state.unread.remove(id);
        self.state.copies.remove(id);
        for order in [&mut self.state.pinned_order, &mut self.state.session_order] {
            order.retain(|known| known != id);
        }
        self.index.sessions.retain(|known| known.id != id);
        self.live.sessions.retain(|known| known.id != id);
        self.live.hidden.retain(|known| known.id != id);
        self.jobs.retain(|job| job.session_id != id);
        self.first_words.remove(id);
        if let Err(problem) = board::forget(&self.paths.data, id) {
            self.fail(format!("Could not delete its board: {problem}"), cx);
        }
        let about_it = self.log.entries.iter();
        let about_it = about_it
            .filter(|entry| entry.session.as_deref() == Some(id))
            .cloned()
            .collect::<Vec<_>>();
        if !about_it.is_empty() {
            self.clear_alerts(&about_it, cx);
        }
        let waiting = self.screens.waiting.iter_mut();
        for space in waiting
            .flat_map(|window| &mut window.open)
            .chain(&mut self.screens.recent)
        {
            space.forget_session(id);
        }
        self.write_screens(cx);
        self.change_groups(|groups| groups.forget_session(id), cx);
        cx.emit(HubEvent::SessionDeleted(id.to_owned()));
        self.indexer.refresh();
        self.publish(cx);
    }

    pub(super) fn leave_out_deleted(&mut self) {
        let deleted = &self.state.deleted;
        self.index
            .sessions
            .retain(|session| !deleted.contains(&session.id));
    }
}

fn told(session: &SessionRecord, in_background: bool) -> String {
    let (title, agent) = (&session.title, session.agent.name());
    let what = match fate(session) {
        Fate::Recycled => {
            format!("The conversation goes to the {BIN}, and {agent} can no longer continue it.")
        }
        Fate::Destroyed => {
            format!(
                "This permanently deletes the conversation. {agent} won't be able to resume it."
            )
        }
        Fate::LeftInItsApp => {
            return format!(
                "{title}\n\nThis permanently removes the session from Lattice. The conversation stays in the {agent} app. Only that app can delete it."
            );
        }
    };
    let job = if in_background {
        " This also removes the background session and its worktree, if present."
    } else {
        ""
    };
    format!("{title}\n\n{what}{job} Changes to files remain.")
}

fn told_of(sessions: &[SessionRecord], held: usize, copied: usize) -> String {
    let counted = |wanted: Fate| {
        let fates = sessions.iter().map(fate);
        fates.filter(|fate| *fate == wanted).count()
    };
    let lines = [
        (format!("To the {BIN}"), counted(Fate::Recycled)),
        ("Deleted permanently".to_owned(), counted(Fate::Destroyed)),
        (
            "Only out of Lattice, they stay in their app".to_owned(),
            counted(Fate::LeftInItsApp),
        ),
        (
            "Still open or in the background, so they stay".to_owned(),
            held,
        ),
        ("Skipped because multiple copies exist".to_owned(), copied),
    ];
    let lines = lines.iter().filter(|(_, count)| *count > 0);
    let lines = lines.map(|(what, count)| format!("{what}: {count}\n"));
    format!(
        "{}\nNo agent can continue a deleted conversation. Files they changed stay as they are.",
        lines.collect::<String>()
    )
}

pub fn confirm(
    hub: &Entity<Hub>,
    mut sessions: Vec<SessionRecord>,
    window: &mut Window,
    cx: &mut App,
) {
    let known = hub.read(cx);
    if let [session] = &sessions[..] {
        if let Some(problem) = known.held_open(session, cx) {
            return hub.fail(problem, cx);
        }
        let session = session.clone();
        let job = known.job(&session.id).cloned();
        let text = told(&session, job.is_some());
        let delete =
            move |hub: &mut Hub, window: &mut Window, cx: &mut Context<Hub>| match job.clone() {
                Some(job) => hub.remove_job(job, None, Some(session.clone()), window, cx),
                None => hub.delete_session(session.clone(), cx),
            };
        return ask(hub, "Delete this session?", text, delete, window, cx);
    }
    let asked = sessions.len();
    sessions.retain(|session| !known.has_copies(&session.id));
    let alone = sessions.len();
    sessions.retain(|session| {
        known.held_open(session, cx).is_none() && known.job(&session.id).is_none()
    });
    if sessions.is_empty() {
        if asked > 0 {
            hub.fail(
                "No sessions can be deleted. All are open, in the background or have multiple copies",
                cx,
            );
        }
        return;
    }
    let text = told_of(&sessions, alone - sessions.len(), asked - alone);
    let delete = move |hub: &mut Hub, _: &mut Window, cx: &mut Context<Hub>| {
        hub.delete_sessions(sessions.clone(), cx);
    };
    ask(hub, "Delete these sessions?", text, delete, window, cx);
}

fn ask(
    hub: &Entity<Hub>,
    title: &'static str,
    text: String,
    delete: impl Fn(&mut Hub, &mut Window, &mut Context<Hub>) + Clone + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let hub = hub.clone();
    dialogs::after_menu(window, cx, move |window, cx| {
        background::ask(hub, title, text, "Delete", delete, window, cx);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::Origin;
    use crate::ui::saying::tests::live;
    use crate::ui::session::tests::Told;
    use gpui_kit::TestAppContext;
    use std::cell::RefCell;
    use std::path::PathBuf;
    use std::prelude::v1::test;
    use std::rc::Rc;

    fn record(id: &str, origin: Origin) -> SessionRecord {
        SessionRecord {
            id: id.to_owned(),
            agent: Agent::Antigravity,
            title: format!("Row {id}"),
            cwd: None,
            branch: None,
            model: None,
            updated_ms: 0,
            origin,
            archived: false,
            transcript: PathBuf::from(
                "antigravity/brain/row/.system_generated/logs/transcript.jsonl",
            ),
            tally: Default::default(),
        }
    }

    #[gpui_kit::test]
    fn several_sessions_are_deleted_together_and_an_open_one_stays(cx: &mut TestAppContext) {
        let mut told = Told::new("delete-several", cx);
        let hub = told.hub.clone();
        let said = Rc::new(RefCell::new(Vec::new()));
        let _heard = told.cx.update(|_, cx| {
            let said = said.clone();
            cx.subscribe(&hub, move |_, event: &HubEvent, _| {
                if let HubEvent::Said(text, _) = event {
                    said.borrow_mut().push(text.to_string());
                }
            })
        });
        let rows = ["a", "b", "c", "d"].map(|id| record(id, Origin::App));
        hub.update(told.cx, |hub, cx| {
            hub.index.sessions = rows.to_vec();
            hub.live.sessions = vec![live("c", Activity::Working, 1)];
            hub.state.unread.extend(["a", "c"].map(str::to_owned));
            hub.delete_sessions(rows[..3].to_vec(), cx);
        });
        told.until(|_| said.borrow().len() == 2);
        let held = "It is still open. Close it first, then delete it";
        assert_eq!(
            *said.borrow(),
            [
                "Deleting 3 sessions".to_owned(),
                format!("Deleted 2 of 3 sessions. {held}")
            ]
        );
        hub.read_with(told.cx, |hub, _| {
            let left = hub.index.sessions.iter().map(|session| &session.id);
            assert_eq!(left.collect::<Vec<_>>(), ["c", "d"]);
            assert_eq!(hub.state.deleted, ["a", "b"].map(str::to_owned).into());
            assert_eq!(hub.state.unread, ["c".to_owned()].into());
        });
        drop(hub);
        told.end();
    }

    #[gpui_kit::test]
    fn a_session_with_a_copy_is_neither_deleted_nor_archived_in_codex(cx: &mut TestAppContext) {
        let mut told = Told::new("delete-copies", cx);
        let hub = told.hub.clone();
        let said = Rc::new(RefCell::new(Vec::new()));
        let _heard = told.cx.update(|_, cx| {
            let said = said.clone();
            cx.subscribe(&hub, move |_, event: &HubEvent, _| {
                if let HubEvent::Said(text, true) = event {
                    said.borrow_mut().push(text.to_string());
                }
            })
        });
        let copies = ["Orchard", "Tidepool"].map(|distro| SessionRecord {
            agent: Agent::Codex,
            transcript: PathBuf::from(format!(r"\\wsl.localhost\{distro}\home\a.jsonl")),
            ..record("a", Origin::Terminal)
        });
        hub.update(told.cx, |hub, cx| {
            hub.index.sessions = copies.to_vec();
            hub.delete_sessions(vec![copies[1].clone()], cx);
        });
        told.until(|_| said.borrow().len() == 1);
        hub.update(told.cx, |hub, cx| {
            assert_eq!(hub.index.sessions, copies);
            assert!(hub.state.deleted.is_empty());
            hub.set_archived(&["a".to_owned()].into(), true, cx);
            assert!(!hub.is_in_codex_archive(&copies[0]));
            hub.index.sessions[0].archived = true;
            hub.leave_archive_to_codex(cx);
            assert!(copies.iter().all(|copy| hub.is_archived(copy)));
        });
        told.cx.run_until_parked();
        assert_eq!(
            *said.borrow(),
            [
                "There is more than one copy of this session, so Lattice deletes none",
                "Codex was not told about a session that it has more than one copy of",
            ]
        );
        drop(hub);
        told.end();
    }

    #[test]
    fn what_becomes_of_several_sessions_is_said_before_they_are_deleted() {
        let mut claude = record("a", Origin::Terminal);
        claude.agent = Agent::Claude;
        let said = told_of(&[claude.clone(), claude, record("b", Origin::App)], 1, 0);
        assert_eq!(
            said,
            format!(
                "To the {BIN}: 2\nOnly out of Lattice, they stay in their app: 1\nStill open or in the background, so they stay: 1\n\nNo agent can continue a deleted conversation. Files they changed stay as they are."
            )
        );
    }
}
