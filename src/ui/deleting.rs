use super::{Hub, HubEvent, background, dialogs};
use crate::agents::deleting::{self, Fate, fate};
use crate::agents::{Agent, SessionRecord};
use crate::live::Activity;
use crate::system::BIN;
use gpui_kit::*;

impl Hub {
    fn held_open(&self, session: &SessionRecord, cx: &App) -> Option<&'static str> {
        let id = &session.id;
        if self.job(id).is_some_and(|job| job.running) {
            return Some("It runs in the background. Stop it first, then delete it");
        }
        let in_a_terminal = self
            .terminals
            .get(id)
            .and_then(WeakEntity::upgrade)
            .is_some_and(|terminal| terminal.read(cx).exit_code().is_none());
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
        (in_a_terminal || in_use).then_some("It is still open. Close it first, then delete it")
    }

    pub(super) fn delete_session(&mut self, session: SessionRecord, cx: &mut Context<Self>) {
        if let Some(problem) = self.held_open(&session, cx) {
            return self.fail(problem, cx);
        }
        self.say(format!("Deleting {}", session.title), cx);
        let (home, deleted) = (self.paths.home.clone(), session.clone());
        let deleting = cx.background_spawn(async move { deleting::delete(&deleted, &home) });
        cx.spawn(async move |this, cx| {
            let deleted = deleting.await;
            this.update(cx, |this, cx| match deleted {
                Ok(()) => {
                    this.forget_session(&session, cx);
                    this.say(format!("Deleted {}", session.title), cx);
                }
                Err(problem) => this.fail(problem, cx),
            })
            .ok();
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
        for order in [&mut self.state.pinned_order, &mut self.state.session_order] {
            order.retain(|known| known != id);
        }
        self.index.sessions.retain(|known| known.id != id);
        self.live.sessions.retain(|known| known.id != id);
        self.live.hidden.retain(|known| known.id != id);
        self.jobs.retain(|job| job.session_id != id);
        self.first_words.remove(id);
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
            format!("The conversation is deleted for good, and {agent} can no longer continue it.")
        }
        Fate::LeftInItsApp => {
            return format!(
                "{title}\n\nIt leaves Lattice for good. The conversation itself stays in the {agent} app, the only place that can delete it."
            );
        }
    };
    let job = if in_background {
        " It also leaves the background sessions, together with its worktree if it has one."
    } else {
        ""
    };
    format!("{title}\n\n{what}{job} Files it changed stay as they are.")
}

pub fn confirm(hub: &Entity<Hub>, session: SessionRecord, window: &mut Window, cx: &mut App) {
    if let Some(problem) = hub.read(cx).held_open(&session, cx) {
        return hub.update(cx, |hub, cx| hub.fail(problem, cx));
    }
    let job = hub.read(cx).job(&session.id).cloned();
    let text = told(&session, job.is_some());
    let hub = hub.clone();
    dialogs::after_menu(window, cx, move |window, cx| {
        background::ask(
            hub,
            "Delete this session?",
            text,
            "Delete",
            move |hub, window, cx| match job.clone() {
                Some(job) => hub.remove_job(job, None, Some(session.clone()), window, cx),
                None => hub.delete_session(session.clone(), cx),
            },
            window,
            cx,
        );
    });
}
