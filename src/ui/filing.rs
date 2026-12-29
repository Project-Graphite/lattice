use super::Hub;
use crate::agents::{Agent, SessionRecord};
use crate::live::{Activity, LiveSession};
use gpui_kit::*;
use std::collections::BTreeSet;

impl Hub {
    pub(super) fn is_archived(&self, session: &SessionRecord) -> bool {
        session.archived || self.state.archived.contains(&session.id)
    }

    pub(super) fn set_archived(
        &mut self,
        ids: &BTreeSet<String>,
        is_archived: bool,
        cx: &mut Context<Self>,
    ) {
        if is_archived {
            self.state.archived.extend(ids.iter().cloned());
        } else {
            self.state.archived.retain(|id| !ids.contains(id));
        }
        self.save_state(cx);
        let theirs = self.index.sessions.iter().filter(|session| {
            session.agent == Agent::Codex
                && ids.contains(&session.id)
                && self.is_in_codex_archive(session) != is_archived
        });
        let theirs = theirs.cloned().collect::<Vec<_>>();
        let names = theirs
            .iter()
            .filter(|_| !is_archived)
            .filter_map(|session| {
                let kept = self.state.names.get(&session.id)?;
                Some((session.id.clone(), kept.name.clone()))
            });
        let names = names.collect();
        let refused = if is_archived {
            "Archived in Lattice. Codex archiving failed"
        } else {
            "Couldn't unarchive session in Codex"
        };
        self.tell_codex(theirs, Some(is_archived), names, refused, cx);
        cx.notify();
    }

    pub(super) fn leave_archive_to_codex(&mut self, cx: &mut Context<Self>) {
        let theirs = self.index.sessions.iter().filter(|known| {
            known.archived && self.state.archived.contains(&known.id) && !self.has_copies(&known.id)
        });
        let theirs = theirs.map(|known| known.id.clone()).collect::<Vec<_>>();
        for id in &theirs {
            self.state.archived.remove(id);
        }
        if !theirs.is_empty() {
            self.save_state(cx);
        }
    }

    pub(super) fn activity_of(&self, id: &str) -> Option<Activity> {
        let mut live = self.live.sessions.iter().chain(&self.live.hidden);
        live.find(|session| session.id == id)
            .map(|session| session.activity)
            .or_else(|| self.job(id).map(|job| self.job_activity(job)))
    }

    pub(super) fn shown_of(&self, id: &str) -> Option<Activity> {
        let mut live = self.live.sessions.iter().chain(&self.live.hidden);
        live.find(|session| session.id == id)
            .map(LiveSession::shown)
            .or_else(|| self.activity_of(id))
    }

    pub(super) fn kept_running(&self, id: &str) -> Option<String> {
        let is_kept = self.without_tab.contains_key(id);
        is_kept.then(|| "Runs without a tab".to_owned())
    }

    pub(super) fn is_unread(&self, id: &str, activity: Option<Activity>) -> bool {
        activity == Some(Activity::Finished) || self.state.unread.contains(id)
    }

    pub(super) fn came_to(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.state.unread.remove(id) {
            self.save_state(cx);
            cx.notify();
        }
    }

    pub(super) fn set_unread(
        &mut self,
        ids: &BTreeSet<String>,
        is_unread: bool,
        cx: &mut Context<Self>,
    ) {
        for id in ids {
            if is_unread {
                self.state.unread.insert(id.clone());
            } else {
                self.state.unread.remove(id);
                self.saw(id, cx);
            }
        }
        self.save_state(cx);
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::standing::Standing;
    use crate::ui::HubEvent;
    use crate::ui::linked::Linked;
    use crate::ui::saying::tests::live;
    use crate::ui::session::tests::Told;
    use gpui_kit::TestAppContext;
    use std::cell::RefCell;
    use std::prelude::v1::test;
    use std::rc::Rc;

    #[gpui_kit::test]
    fn an_open_codex_session_is_archived_in_lattice_only_and_says_so(cx: &mut TestAppContext) {
        let told = Told::new("filing", cx);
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
        let gate = BTreeSet::from(["gate".to_owned()]);
        hub.update(told.cx, |hub, cx| {
            hub.index.sessions[0].agent = Agent::Codex;
            let open = Linked {
                activity: Activity::Idle,
                since_ms: 0,
                has_taken_over: true,
                takes_words: true,
                needs: None,
                doing: None,
                tasks: (0, 0),
                still_runs: false,
                standing: Standing::new(Activity::Idle, 1),
            };
            hub.link("gate", open, cx);
            hub.set_archived(&gate, true, cx);
            assert!(hub.is_archived(&hub.index.sessions[0]));
            assert!(!hub.is_in_codex_archive(&hub.index.sessions[0]));
            hub.set_archived(&gate, false, cx);
            assert!(!hub.is_archived(&hub.index.sessions[0]));
        });
        told.cx.run_until_parked();
        let said = said.take();
        assert_eq!(said.len(), 1);
        assert!(said[0].starts_with("Archived in Lattice only."));
        drop(hub);
        told.end();
    }

    #[gpui_kit::test]
    fn an_archive_that_waited_leaves_out_a_session_that_went_on_meanwhile(cx: &mut TestAppContext) {
        let told = Told::new("filing-late", cx);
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
        hub.update(told.cx, |hub, cx| {
            hub.index.sessions[0].agent = Agent::Codex;
            hub.set_archived(&BTreeSet::from(["gate".to_owned()]), true, cx);
            assert!(hub.is_in_codex_archive(&hub.index.sessions[0]));
            hub.live.sessions = vec![live("gate", Activity::Working, 1)];
        });
        assert!(said.borrow().is_empty());
        told.cx.run_until_parked();
        assert_eq!(said.borrow().len(), 1);
        assert!(said.borrow()[0].starts_with("Archived in Lattice only."));
        hub.read_with(told.cx, |hub, _| {
            assert!(!hub.is_in_codex_archive(&hub.index.sessions[0]));
            assert!(hub.is_archived(&hub.index.sessions[0]));
        });
        drop(hub);
        told.end();
    }
}
