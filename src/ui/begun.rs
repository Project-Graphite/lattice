use super::Hub;
use crate::settings::Begun;
use gpui_kit::Context;

const MOST_BEGUN: u8 = 3;

impl Hub {
    pub(super) fn may_begin(&self, id: &str) -> Result<(), String> {
        match self.state.begun.get(id) {
            Some(own) if own.is_unwritten => Err("An agent started this conversation, so it can start another one only after the person has written in it".to_owned()),
            Some(own) if own.others >= MOST_BEGUN => Err(format!(
                "This conversation has started {MOST_BEGUN} others since the person last wrote in it. It can start more after their next message"
            )),
            _ => Ok(()),
        }
    }

    pub(super) fn count_begun(&mut self, id: &str, cx: &mut Context<Self>) {
        self.state.begun.entry(id.to_owned()).or_default().others += 1;
        self.save_state(cx);
    }

    pub(super) fn keep_begun(&mut self, id: &str, begun: Begun, cx: &mut Context<Self>) {
        self.state.begun.entry(id.to_owned()).or_insert(begun);
        self.save_state(cx);
    }

    pub(super) fn carry_begun(&mut self, old: &str, new: &str, cx: &mut Context<Self>) {
        if let Some(begun) = self.state.begun.get(old).cloned() {
            self.keep_begun(new, begun, cx);
        }
    }

    pub(super) fn person_wrote(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(begun) = self.state.begun.get_mut(id) else {
            return;
        };
        if !std::mem::take(&mut begun.is_unwritten) & (std::mem::take(&mut begun.others) == 0) {
            return;
        }
        if begun.by.is_none() {
            self.state.begun.remove(id);
        }
        self.save_state(cx);
    }

    pub(super) fn begun_in(&self, by: &str, tab: u64) -> Option<&String> {
        let mut known = self.state.begun.iter();
        let is_it = |begun: &Begun| begun.by.as_deref() == Some(by) && begun.tab == Some(tab);
        known.find(|(_, begun)| is_it(begun)).map(|(id, _)| id)
    }
}
