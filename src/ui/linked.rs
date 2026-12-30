use super::Hub;
use crate::agents::Agent;
use crate::beacon::Source;
use crate::live::{self, Activity, InLattice, Live, LiveSession};
use crate::standing::Standing;
use gpui_kit::*;
use std::collections::HashSet;

#[derive(Clone, Debug, PartialEq)]
pub struct Linked {
    pub activity: Activity,
    pub since_ms: u64,
    pub has_taken_over: bool,
    pub takes_words: bool,
    pub needs: Option<&'static str>,
    pub doing: Option<String>,
    pub tasks: (u32, u32),
    pub still_runs: bool,
    pub standing: Standing,
}

impl Linked {
    fn told(&self, quiet_until_ms: Option<u64>, is_alone: bool) -> InLattice {
        InLattice {
            standing: Some(self.standing.clone()),
            needs: self.needs.filter(|_| quiet_until_ms.is_none()),
            about: self.doing.clone(),
            is_alone,
        }
    }
}

impl Hub {
    pub(super) fn has_taken_over(&self, id: &str) -> bool {
        self.links.get(id).is_some_and(|link| link.has_taken_over)
    }

    pub(super) fn runs_here(&self, id: &str, cx: &App) -> bool {
        self.has_taken_over(id) || self.terminal_of(id, cx).is_some()
    }

    pub(super) fn listed(&self, id: &str) -> Option<&LiveSession> {
        let mut known = self.live.sessions.iter().chain(&self.live.hidden);
        known.find(|session| session.id == id)
    }

    pub(super) fn note_let_go(&mut self, next: &Live, cx: &App) {
        let stays = |id: &str| {
            let mut now = next.sessions.iter().chain(&next.hidden);
            now.any(|session| session.id == id)
        };
        let known = self.live.sessions.iter().chain(&self.live.hidden);
        let gone = known
            .map(|session| &session.id)
            .filter(|id| !stays(id) && self.elsewhere(id, cx).is_some())
            .cloned()
            .collect::<Vec<_>>();
        self.let_go.extend(gone);
    }

    pub(super) fn can_tell_who_runs(&self, id: &str) -> bool {
        self.keeper.is_some()
            || self.live.source != Source::Files
            || self
                .session(id)
                .is_some_and(|session| session.agent == Agent::Claude)
    }

    pub(super) fn elsewhere(&self, id: &str, cx: &App) -> Option<&LiveSession> {
        self.listed(id)
            .filter(|_| !self.runs_here(id, cx) && !self.is_asleep(id) && self.job(id).is_none())
    }

    pub(super) fn link(&mut self, id: &str, link: Linked, cx: &mut Context<Self>) {
        let activity = link.activity;
        let before = self.links.insert(id.to_owned(), link.clone());
        let only_words = before.as_ref().is_some_and(|before| {
            let standing = link.standing.clone();
            before.standing.doing.activity() == standing.doing.activity()
                && Linked {
                    standing,
                    ..before.clone()
                } == link
        });
        let mut live = self.live.sessions.iter_mut();
        let here = live
            .find(|session| session.id == id)
            .and_then(|session| session.lattice.as_mut());
        if only_words && let Some(here) = here {
            here.standing = Some(link.standing);
            return self.words_changed(cx);
        }
        if before.is_some_and(|before| before.activity == Activity::NeedsYou) {
            self.stop_asking(id, activity);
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

    pub(super) fn meet_linked(&self, cx: &mut Context<Self>) {
        let listed = self.live.sessions.iter().chain(&self.live.hidden);
        let listed = listed.map(|session| &session.id).collect::<HashSet<_>>();
        let mut links = self.links.keys();
        if links.any(|id| !listed.contains(id) && self.session(id).is_some()) {
            self.hear_again(cx);
        }
    }

    pub(super) fn unlink(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(link) = self.links.remove(id) else {
            return;
        };
        if link.activity == Activity::NeedsYou {
            self.stop_asking(id, Activity::Idle);
        }
        self.live.sessions.retain(|session| {
            session.id != id || session.lattice.as_ref().is_none_or(|told| !told.is_alone)
        });
        self.hear_again(cx);
    }

    pub(super) fn saw_link(&mut self, id: &str) {
        let link = self.links.get_mut(id);
        if let Some(link) = link.filter(|link| link.activity == Activity::Finished) {
            (link.activity, link.needs) = (Activity::Idle, None);
        }
    }

    pub(super) fn leave_out_what_went_on(&self, live: &mut Live, cx: &App) {
        live.sessions.retain(|session| {
            let beacon = session.beacon.as_ref();
            beacon.and_then(|beacon| beacon.pid).is_none_or(|pid| {
                !self.links.keys().any(|id| {
                    *id != session.id
                        && self.session(id).is_some()
                        && self
                            .terminal_of(id, cx)
                            .is_some_and(|terminal| terminal.read(cx).pid() == Some(pid))
                        && live::session_of(&self.paths.home, pid).as_ref() == Some(id)
                })
            })
        });
    }

    pub(super) fn show_links(&self, live: &mut Live) {
        for session in live.sessions.iter_mut().chain(&mut live.hidden) {
            session
                .lattice
                .take_if(|_| !self.links.contains_key(&session.id));
        }
        let quiet = live.quiet_until_ms;
        for (id, link) in &self.links {
            let known = live
                .sessions
                .iter_mut()
                .chain(&mut live.hidden)
                .find(|session| session.id == *id);
            match known {
                Some(session) => {
                    let told = session.lattice.take();
                    let beacon = session.beacon.as_ref();
                    let is_told_here = link.has_taken_over || !session.is_told_by_beacon();
                    if is_told_here || link.activity == Activity::NeedsYou {
                        (session.activity, session.since_ms) = (link.activity, link.since_ms);
                    }
                    if is_told_here {
                        let snoozed = beacon.and_then(|beacon| beacon.snoozed_until_ms);
                        session.lattice = Some(
                            link.told(quiet.or(snoozed), told.is_some_and(|told| told.is_alone)),
                        );
                    }
                    if session.beacon.is_none() {
                        session.doing.clone_from(&link.doing);
                    }
                    if link.tasks.1 > 0 {
                        session.tasks = link.tasks;
                    }
                }
                None => live.sessions.extend(self.linked_session(id, link, quiet)),
            }
        }
    }

    fn linked_session(&self, id: &str, link: &Linked, quiet: Option<u64>) -> Option<LiveSession> {
        let record = self.session(id)?;
        Some(LiveSession {
            id: id.to_owned(),
            agent: Some(record.agent),
            activity: link.activity,
            title: record.title.clone(),
            cwd: record.cwd.clone(),
            branch: record.branch.clone(),
            doing: link.doing.clone(),
            model: record.model.clone(),
            account: None,
            since_ms: link.since_ms,
            context_tokens: None,
            tasks: link.tasks,
            headless: false,
            beacon: None,
            wsl: None,
            lattice: Some(link.told(quiet, true)),
        })
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::live::live_session;
    use crate::ui::session::tests::Told;
    use beacon_core::session::Session;
    use beacon_core::state::SessionState;
    use gpui_kit::TestAppContext;
    use std::prelude::v1::test;

    pub fn ended() -> Linked {
        Linked {
            activity: Activity::Finished,
            since_ms: 0,
            has_taken_over: false,
            takes_words: false,
            needs: None,
            doing: None,
            tasks: (0, 0),
            still_runs: false,
            standing: Standing::new(Activity::Finished, 1),
        }
    }

    #[gpui_kit::test]
    fn a_session_that_beacon_only_found_listed_stands_as_lattice_heard(cx: &mut TestAppContext) {
        let told = Told::new("only-listed", cx);
        let hub = told.hub.clone();
        hub.update(told.cx, |hub, cx| {
            hub.link("gate", ended(), cx);
            for (limited, activity) in [(true, Activity::Finished), (false, Activity::Working)] {
                let mut session = Session::new("gate", 1);
                (session.state, session.limited) = (SessionState::Working, limited);
                let mut live = Live {
                    sessions: vec![live_session(&session, None)],
                    ..Live::default()
                };
                hub.show_links(&mut live);
                assert_eq!(live.sessions[0].activity, activity);
                assert_eq!(live.sessions[0].is_told_by_beacon(), !limited);
            }
        });
        drop(hub);
        told.end();
    }
}
