use super::{Terminal, TerminalEvent, keys};
use crate::agents::Agent;
use gpui_kit::{Context, Keystroke, Task};
use std::time::Duration;

const LANDS: Duration = Duration::from_millis(150);

impl Terminal {
    pub fn hold(&mut self, agent: Agent, held: String) {
        self.held = Some((agent, held));
        self.drafted = false;
    }

    pub fn held(&self) -> Option<&str> {
        self.held.as_ref().map(|(_, held)| held.as_str())
    }

    pub fn take_held(&mut self) -> Option<String> {
        self.held.take().map(|(_, held)| held)
    }

    pub(super) fn keep(&mut self, text: &str, cx: &mut Context<Self>) -> bool {
        let agent = self.held.as_ref().map(|(agent, _)| *agent);
        let question = agent.and_then(|agent| self.question(agent));
        let is_asked = self.exit_code.is_none() && question.is_some();
        let Some((_, held)) = self.held.as_mut().filter(|_| !is_asked) else {
            return false;
        };
        held.push_str(text);
        cx.emit(TerminalEvent::Held);
        cx.notify();
        true
    }

    pub(super) fn keep_key(&mut self, keystroke: &Keystroke, cx: &mut Context<Self>) -> bool {
        let Some(bytes) = keys::escape_sequence(keystroke, self.mode()) else {
            return false;
        };
        let has_text = self.drafted || self.held().is_some_and(|held| !held.is_empty());
        if self.drafted && self.held() == Some("") && *bytes != *b"\r" {
            return false;
        }
        let kept = self.keep(
            match &*bytes {
                b"\r" if has_text => "\r",
                b"\n" | b"\x1b\r" if has_text => "\n",
                _ => "",
            },
            cx,
        );
        if let Some((_, held)) = self.held.as_mut().filter(|_| kept && *bytes == *b"\x7f") {
            held.pop();
        }
        kept
    }

    pub fn let_go(&mut self, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            while let Ok(Some(is_sent)) = this.update(cx, Self::type_held) {
                cx.background_executor().timer(LANDS).await;
                if is_sent {
                    this.update(cx, |this, _| this.send()).ok();
                    cx.background_executor().timer(LANDS).await;
                }
            }
        })
    }

    fn type_held(&mut self, cx: &mut Context<Self>) -> Option<bool> {
        let (agent, held) = self.held.take().filter(|(_, held)| !held.is_empty())?;
        let (line, rest) = held.split_once('\r').unwrap_or((&held, ""));
        if !line.is_empty() {
            self.paste_text(line, cx);
        }
        self.held = Some((agent, rest.to_owned()));
        Some(line.len() < held.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;
    use gpui_kit::TestAppContext;

    #[gpui_kit::test]
    fn keys_pressed_while_the_held_words_go_in_still_count(cx: &mut TestAppContext) {
        let terminal = cx.update(|cx| Terminal::replay((120, 32), &Settings::default(), cx));
        let is_kept = |key: &'static str, cx: &mut TestAppContext| {
            terminal.update(cx, |terminal, cx| {
                terminal.keep_key(&Keystroke::parse(key).unwrap(), cx)
            })
        };
        let held = |cx: &mut TestAppContext| {
            terminal.read_with(cx, |terminal, _| terminal.held().map(str::to_owned))
        };
        let hold = |words: &'static str, cx: &mut TestAppContext| {
            terminal.update(cx, |terminal, _| {
                terminal.hold(Agent::Claude, words.to_owned());
            });
        };
        hold("", cx);
        assert!(is_kept("enter", cx) && is_kept("backspace", cx));
        assert_eq!(held(cx).as_deref(), Some(""));
        hold("plum", cx);
        let typing = terminal.update(cx, |terminal, cx| terminal.let_go(cx));
        cx.run_until_parked();
        assert!(!is_kept("backspace", cx) && is_kept("enter", cx));
        assert_eq!(held(cx).as_deref(), Some("\r"));
        for _ in 0..4 {
            cx.executor().advance_clock(LANDS);
            cx.run_until_parked();
        }
        assert!(terminal.read_with(cx, |terminal, _| terminal.sent));
        assert_eq!(held(cx), None);
        drop(typing);
    }
}
