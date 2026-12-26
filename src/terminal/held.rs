use super::{Terminal, TerminalEvent, keys};
use crate::agents::Agent;
use gpui_kit::{Context, Keystroke, Task};
use std::time::Duration;

const LANDS: Duration = Duration::from_millis(150);

impl Terminal {
    pub fn hold(&mut self, agent: Agent, held: String) {
        self.held = Some((agent, held));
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
        let has_text = self.held().is_some_and(|held| !held.is_empty());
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
