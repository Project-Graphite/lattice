use super::Hub;
use crate::live::Activity;
use crate::system;
use gpui_kit::*;
use std::collections::BTreeSet;
use std::mem;

impl Hub {
    pub(super) fn note_work(&mut self, cx: &mut Context<Self>) {
        let known = || self.live.sessions.iter().chain(&self.live.hidden);
        let is_at_work = known().any(|session| session.turn() == Activity::Working)
            || self.links.values().any(|link| link.still_runs);
        let is_awake = self.settings.keep_awake && is_at_work;
        if mem::replace(&mut self.is_awake, is_awake) != is_awake {
            system::stay_awake(is_awake);
        }
        if self.screens.leaving {
            return;
        }
        let busy = known().filter(|session| {
            matches!(
                session.turn(),
                Activity::Working | Activity::Stalled | Activity::NeedsYou
            ) && self.runs_here(&session.id, cx)
        });
        let cut = self.cut_short.iter();
        let cut = cut
            .filter(|id| !self.runs_here(id, cx) && !self.state.deleted.contains(*id))
            .cloned()
            .collect::<BTreeSet<_>>();
        let at_work = busy
            .map(|session| session.id.clone())
            .chain(cut.iter().cloned())
            .collect();
        if self.state.at_work != at_work {
            self.state.at_work = at_work;
            self.save_state(cx);
        }
        self.cut_short = cut;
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
