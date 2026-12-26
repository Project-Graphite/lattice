use super::{Hub, now_ms};
use crate::live::Live;
use gpui_kit::*;

const ENDS_WITHIN_MS: u64 = 10_000;

impl Hub {
    pub fn is_asleep(&self, id: &str) -> bool {
        self.asleep.contains_key(id)
    }

    pub(super) fn put_to_sleep(&mut self, id: &str, cx: &mut Context<Self>) {
        self.asleep.insert(id.to_owned(), now_ms());
        self.hear_again(cx);
    }

    pub(super) fn wake_up(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.asleep.remove(id).is_some() {
            if let Some(queue) = self.held.get_mut(id) {
                queue.terminal = self.terminals.get(id).cloned();
            }
            cx.notify();
        }
    }

    pub(super) fn leave_out_sleepers(&mut self, live: &mut Live) {
        self.asleep.retain(|id, since| {
            let mut known = live.sessions.iter().chain(&live.hidden);
            known.all(|session| session.id != *id || session.since_ms < *since + ENDS_WITHIN_MS)
        });
        live.sessions
            .retain(|session| !self.asleep.contains_key(&session.id));
        live.hidden
            .retain(|session| !self.asleep.contains_key(&session.id));
    }
}
