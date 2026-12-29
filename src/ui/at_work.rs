use super::Hub;
use crate::direct::Status;
use crate::keeper::Program;
use crate::live::{Activity, LiveSession};
use crate::settings::Interrupted;
use crate::system;
use gpui_kit::*;
use std::collections::{BTreeMap, BTreeSet};
use std::mem;

impl Hub {
    pub(super) fn note_work(&mut self, cx: &mut Context<Self>) {
        let known = || self.live.sessions.iter().chain(&self.live.hidden);
        let waits = |session: &LiveSession| {
            session.activity == Activity::Waiting && !self.links.contains_key(&session.id)
        };
        let is_at_work = known()
            .any(|session| session.turn() == Activity::Working || waits(session))
            || self.links.values().any(|link| link.still_runs);
        let is_awake = self.settings.keep_awake && is_at_work;
        if mem::replace(&mut self.is_awake, is_awake) != is_awake {
            system::stay_awake(is_awake);
        }
        if self.screens.leaving || system::is_ending() {
            return;
        }
        let busy = known().filter(|session| {
            let is_busy = matches!(
                session.turn(),
                Activity::Working | Activity::Stalled | Activity::NeedsYou
            );
            (is_busy || waits(session))
                && self.runs_here(&session.id, cx)
                && self.job(&session.id).is_none()
        });
        let busy = busy
            .map(|session| (session.id.clone(), session.turn() != Activity::NeedsYou))
            .collect::<BTreeMap<_, _>>();
        let cut = self.cut_short.iter();
        let cut = cut
            .filter(|id| !self.runs_here(id, cx) && !self.state.deleted.contains(*id))
            .cloned()
            .collect::<BTreeSet<_>>();
        let at_work = busy
            .keys()
            .chain(&cut)
            .chain(self.resuming.coming_up())
            .cloned()
            .collect::<BTreeSet<_>>();
        let interrupted = at_work.iter().map(|id| {
            let known = self.state.interrupted.get(id).cloned().unwrap_or_default();
            let status = self.settings_of.get(id).filter(|_| busy.contains_key(id));
            let known = match status.cloned() {
                Some(status) => Interrupted {
                    model: status.model,
                    effort: status.effort,
                    speed: status.speed,
                    mode: status.mode,
                    ..known
                },
                None => known,
            };
            let worked = busy.get(id).copied().or(known.worked);
            (id.clone(), Interrupted { worked, ..known })
        });
        let interrupted = interrupted.collect::<BTreeMap<_, _>>();
        let running = self.terminals.iter().filter_map(|(id, terminal)| {
            let terminal = terminal.upgrade()?;
            let terminal = terminal.read(cx);
            terminal.kept_id()?;
            let pid = terminal.pid().filter(|_| terminal.exit_code().is_none())?;
            Some((id.clone(), Program::of(pid)?))
        });
        let left = self.state.running.iter();
        let left = left.filter(|(_, program)| program.lives());
        let left = left.map(|(id, program)| (id.clone(), program.clone()));
        let running = left.chain(running).collect::<BTreeMap<_, _>>();
        if self.state.running != running {
            self.state.running = running;
            self.save_state(cx);
        }
        if self.state.at_work != at_work || self.state.interrupted != interrupted {
            self.state.at_work = at_work;
            self.state.interrupted = interrupted;
            self.save_state(cx);
        }
        self.cut_short = cut;
    }

    pub(super) fn know_settings(&mut self, id: &str, status: Status, cx: &mut Context<Self>) {
        if self.settings_of.get(id) != Some(&status) {
            self.settings_of.insert(id.to_owned(), status);
            self.note_work(cx);
        }
    }

    pub(super) fn was_cut_short(&self, id: &str) -> bool {
        self.cut_short.contains(id)
    }

    pub(super) fn forget_cut(&mut self, id: &str, cx: &mut Context<Self>) {
        self.cut_short.remove(id);
        self.note_work(cx);
        cx.notify();
    }
}
