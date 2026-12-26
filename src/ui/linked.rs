use super::Hub;
use crate::live::{Activity, Live, LiveSession};
use gpui_kit::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Linked {
    pub activity: Activity,
    pub since_ms: u64,
    pub has_taken_over: bool,
    pub takes_words: bool,
}

impl Hub {
    pub(super) fn has_taken_over(&self, id: &str) -> bool {
        self.links.get(id).is_some_and(|link| link.has_taken_over)
    }

    pub(super) fn runs_here(&self, id: &str, cx: &App) -> bool {
        self.has_taken_over(id) || self.terminal_of(id, cx).is_some()
    }

    pub(super) fn link(&mut self, id: &str, link: Linked, cx: &mut Context<Self>) {
        let before = self.links.insert(id.to_owned(), link);
        if before == Some(link) {
            return;
        }
        if before.is_some_and(|before| before.activity == Activity::NeedsYou) {
            self.stop_asking(id, link.activity);
        }
        self.hear_again(cx);
    }

    fn stop_asking(&mut self, id: &str, activity: Activity) {
        let live = &mut self.live;
        let mut known = live.sessions.iter_mut().chain(&mut live.hidden);
        if let Some(session) = known.find(|session| session.id == id) {
            session.activity = activity;
        }
    }

    pub(super) fn hear_again(&self, cx: &mut Context<Self>) {
        let hub = cx.entity();
        cx.defer(move |cx| hub.update(cx, |hub, cx| hub.hear(hub.live.clone(), cx)));
    }

    pub(super) fn unlink(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(link) = self.links.remove(id) else {
            return;
        };
        if link.activity == Activity::NeedsYou {
            self.stop_asking(id, Activity::Idle);
        }
        if link.has_taken_over {
            self.live
                .sessions
                .retain(|session| session.id != id || session.beacon.is_some());
        }
        self.hear_again(cx);
    }

    pub(super) fn show_links(&self, live: &mut Live) {
        for (id, link) in &self.links {
            let known = live
                .sessions
                .iter_mut()
                .chain(&mut live.hidden)
                .find(|session| session.id == *id);
            match known {
                Some(session) if link.has_taken_over || link.activity == Activity::NeedsYou => {
                    (session.activity, session.since_ms) = (link.activity, link.since_ms);
                }
                None if link.has_taken_over => live.sessions.extend(self.linked_session(id, link)),
                _ => {}
            }
        }
    }

    fn linked_session(&self, id: &str, link: &Linked) -> Option<LiveSession> {
        let record = self.session(id)?;
        Some(LiveSession {
            id: id.to_owned(),
            agent: Some(record.agent),
            activity: link.activity,
            title: record.title.clone(),
            cwd: record.cwd.clone(),
            branch: record.branch.clone(),
            doing: None,
            model: record.model.clone(),
            account: None,
            since_ms: link.since_ms,
            context_tokens: None,
            tasks: (0, 0),
            headless: false,
            beacon: None,
            wsl: None,
        })
    }
}
