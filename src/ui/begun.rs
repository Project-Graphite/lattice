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

    pub(super) fn count_begun(&mut self, id: &str, cx: &mut Context<Self>) -> u64 {
        self.state.begun.entry(id.to_owned()).or_default().others += 1;
        self.state.last_begun += 1;
        self.save_state(cx);
        self.state.last_begun
    }

    pub(super) fn give_back_begun(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(begun) = self.state.begun.get_mut(id) else {
            return;
        };
        begun.others = begun.others.saturating_sub(1);
        if *begun == Begun::default() {
            self.state.begun.remove(id);
        }
        self.save_state(cx);
    }

    pub(super) fn keep_begun(&mut self, id: &str, begun: Begun, cx: &mut Context<Self>) {
        self.state.begun.entry(id.to_owned()).or_insert(begun);
        self.save_state(cx);
    }

    pub(super) fn carry_begun(&mut self, old: &str, new: &str) {
        if let Some(begun) = self.state.begun.get(old).cloned() {
            let begun = Begun {
                number: None,
                ..begun
            };
            self.state.begun.entry(new.to_owned()).or_insert(begun);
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

    pub(super) fn begun_as(&self, number: u64) -> Option<&String> {
        let mut known = self.state.begun.iter();
        let found = known.find(|(_, begun)| begun.number == Some(number));
        found.map(|(id, _)| id)
    }
}
