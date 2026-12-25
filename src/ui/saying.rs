use super::Hub;
use crate::agents::{Agent, launch};
use crate::live::Activity;
use crate::terminal::Terminal;
use crate::wsl;
use gpui_kit::*;
use std::collections::VecDeque;
use std::path::Path;
use std::time::Duration;

const PASTE_LANDS: Duration = Duration::from_millis(150);
const TURN_STARTS: Duration = Duration::from_secs(10);
const NOT_HERE: &str = "This session does not run in Lattice";
const NOT_READY: &str = "This agent is not ready for a message yet";

pub struct Queue {
    terminal: WeakEntity<Terminal>,
    texts: VecDeque<String>,
    typed_at: Option<u64>,
    waiting: Option<Task<()>>,
}

impl Queue {
    fn new(terminal: WeakEntity<Terminal>) -> Self {
        Self {
            terminal,
            texts: VecDeque::new(),
            typed_at: None,
            waiting: None,
        }
    }

    fn due(&mut self, state: Option<(Activity, u64)>) -> Option<String> {
        let (activity, since) = state?;
        if !rests(activity) || self.typed_at == Some(since) {
            return None;
        }
        let text = self.texts.pop_front()?;
        self.typed_at = Some(since);
        Some(text)
    }
}

fn rests(activity: Activity) -> bool {
    matches!(
        activity,
        Activity::Idle | Activity::Finished | Activity::Failed
    )
}

pub(super) fn type_into(
    terminal: &Entity<Terminal>,
    text: &str,
    cx: &mut App,
) -> Result<(), String> {
    if !terminal.read(cx).takes_a_paste() {
        return Err(NOT_READY.to_owned());
    }
    terminal.update(cx, |terminal, cx| terminal.paste_text(text, cx));
    let pasted = terminal.downgrade();
    cx.spawn(async move |cx| {
        cx.background_executor().timer(PASTE_LANDS).await;
        pasted.update(cx, |terminal, _| terminal.write(b"\r")).ok();
    })
    .detach();
    Ok(())
}

pub fn as_a_prompt(text: String) -> String {
    let one_word = !text.contains(char::is_whitespace) && !text.starts_with('/');
    if one_word || text.starts_with('-') {
        format!(" {text}")
    } else {
        text
    }
}

impl Hub {
    pub fn terminal_of(&self, id: &str, cx: &App) -> Option<Entity<Terminal>> {
        self.terminals
            .get(id)?
            .upgrade()
            .filter(|terminal| terminal.read(cx).exit_code().is_none())
    }

    fn state_of(&self, id: &str) -> Option<(Activity, u64)> {
        self.live
            .sessions
            .iter()
            .chain(&self.live.hidden)
            .find(|session| session.id == id)
            .map(|session| (session.turn(), session.since_ms))
    }

    fn known_state(&self, id: &str) -> Result<Activity, String> {
        self.state_of(id)
            .map(|(activity, _)| activity)
            .ok_or_else(|| "Lattice cannot tell yet what this session is doing".to_owned())
    }

    pub(super) fn say_to(
        &mut self,
        id: &str,
        text: String,
        cx: &mut Context<Self>,
    ) -> Result<bool, String> {
        let terminal = self.terminal_of(id, cx).ok_or(NOT_HERE)?;
        if rests(self.known_state(id)?) && !terminal.read(cx).takes_a_paste() {
            return Err(NOT_READY.to_owned());
        }
        let queue = self
            .held
            .entry(id.to_owned())
            .or_insert_with(|| Queue::new(terminal.downgrade()));
        if queue.terminal.entity_id() != terminal.entity_id() {
            *queue = Queue::new(terminal.downgrade());
        }
        queue.texts.push_back(text);
        self.type_held(cx);
        Ok(self
            .held
            .get(id)
            .is_some_and(|queue| !queue.texts.is_empty()))
    }

    pub(super) fn waiting_for(&self, id: &str) -> impl Iterator<Item = &String> {
        self.held.get(id).into_iter().flat_map(|queue| &queue.texts)
    }

    pub(super) fn unsay(&mut self, id: &str, at: usize, cx: &mut Context<Self>) {
        if let Some(queue) = self.held.get_mut(id) {
            queue.texts.remove(at);
            cx.notify();
        }
    }

    pub(super) fn type_held(&mut self, cx: &mut Context<Self>) {
        for id in self.held.keys().cloned().collect::<Vec<_>>() {
            let state = self.state_of(&id);
            let Some(queue) = self.held.get_mut(&id) else {
                continue;
            };
            let Some(terminal) = queue
                .terminal
                .upgrade()
                .filter(|terminal| terminal.read(cx).exit_code().is_none())
            else {
                self.held.remove(&id);
                continue;
            };
            if terminal.read(cx).takes_a_paste()
                && let Some(text) = queue.due(state)
                && type_into(&terminal, &text, cx).is_ok()
            {
                let session = id.clone();
                queue.waiting = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(TURN_STARTS).await;
                    this.update(cx, |this, cx| {
                        if let Some(queue) = this.held.get_mut(&session) {
                            queue.typed_at = None;
                        }
                        this.type_held(cx);
                    })
                    .ok();
                }));
            }
        }
        self.held
            .retain(|_, queue| !queue.texts.is_empty() || queue.typed_at.is_some());
    }

    pub(super) fn interrupt(&mut self, id: &str, cx: &mut Context<Self>) -> Result<(), String> {
        let terminal = self.terminal_of(id, cx).ok_or(NOT_HERE)?;
        match self.known_state(id)? {
            Activity::Working | Activity::Stalled => {
                terminal.read(cx).write(b"\x1b");
                Ok(())
            }
            Activity::NeedsYou => {
                Err("This session is waiting for your answer, so it was not interrupted".to_owned())
            }
            _ => Err("No turn is running in this session".to_owned()),
        }
    }

    pub(super) fn can_be_told(&self, agent: Agent, folder: Option<&Path>) -> Result<(), String> {
        let inside_wsl = folder.and_then(wsl::split).is_some();
        if !self.on(agent.key()) || !(inside_wsl || self.is_installed(agent)) {
            return Err(format!("{} is not set up in Lattice", agent.name()));
        }
        let through_cmd = !inside_wsl
            && launch::binary(agent, &self.paths.home)
                .is_some_and(|program| program.extension().is_some_and(|end| end == "cmd"));
        if through_cmd {
            return Err(format!(
                "Lattice cannot hand {} a message as it starts. Start it without one",
                agent.name()
            ));
        }
        Ok(())
    }

    pub(super) fn continue_with(
        &mut self,
        id: &str,
        text: String,
        cx: &mut Context<Self>,
    ) -> Result<bool, String> {
        if self.terminal_of(id, cx).is_some() {
            return self.say_to(id, text, cx);
        }
        let session = self
            .session(id)
            .ok_or("Lattice has not read this session's history yet")?;
        if self.job(id).is_some() {
            return Err("This session runs in the background. Open it first".to_owned());
        }
        if self.live_session(id).is_some() {
            return Err("This session is running outside Lattice".to_owned());
        }
        if !launch::can_resume(session) {
            return Err("This session can only continue in the Antigravity app".to_owned());
        }
        self.can_be_told(session.agent, session.cwd.as_deref())?;
        self.first_words.insert(id.to_owned(), as_a_prompt(text));
        Ok(false)
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::live::LiveSession;
    use crate::terminal::Launch;
    use crate::ui::session::tests::Told;
    use gpui_kit::TestAppContext;
    use std::collections::HashMap;
    use std::prelude::v1::test;

    pub fn echoing() -> Launch {
        let (program, args): (&str, &[&str]) = if cfg!(windows) {
            (
                "powershell.exe",
                &[
                    "-NoProfile",
                    "-Command",
                    "[Console]::Write([string][char]27 + '[?2004h'); \
                     while ($true) { 'heard ' + [Console]::ReadLine() }",
                ],
            )
        } else {
            ("sh", &["-c", "printf '\\033[?2004h'; exec cat"])
        };
        Launch {
            program: program.to_owned(),
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
            cwd: None,
            env: HashMap::new(),
            image_paste: b"",
        }
    }

    pub fn live(id: &str, activity: Activity, since_ms: u64) -> LiveSession {
        LiveSession {
            id: id.to_owned(),
            agent: Some(Agent::Claude),
            activity,
            title: String::new(),
            cwd: None,
            branch: None,
            doing: None,
            model: None,
            account: None,
            since_ms,
            context_tokens: None,
            tasks: (0, 0),
            headless: false,
            beacon: None,
            wsl: None,
        }
    }

    fn now(told: &mut Told, activity: Activity, since_ms: u64) {
        told.hub.clone().update(told.cx, |hub, cx| {
            hub.live.sessions = vec![live("a", activity, since_ms)];
            hub.type_held(cx);
        });
    }

    fn say(told: &mut Told, text: &str) -> Result<bool, String> {
        told.hub
            .clone()
            .update(told.cx, |hub, cx| hub.say_to("a", text.to_owned(), cx))
    }

    fn interrupt(told: &mut Told) -> Result<(), String> {
        told.hub
            .clone()
            .update(told.cx, |hub, cx| hub.interrupt("a", cx))
    }

    fn waiting(told: &mut Told) -> usize {
        told.hub.read_with(told.cx, |hub, _| {
            hub.held.get("a").map_or(0, |queue| queue.texts.len())
        })
    }

    #[gpui_kit::test]
    fn a_message_waits_for_the_turn_to_end(cx: &mut TestAppContext) {
        let mut told = Told::new("saying", cx);
        assert_eq!(say(&mut told, "early"), Err(NOT_HERE.to_owned()));
        let terminal = told.cx.update(|_, cx| {
            let settings = told.hub.read(cx).settings.clone();
            Terminal::open(echoing(), &settings, cx).unwrap()
        });
        told.hub.clone().update(told.cx, |hub, _| {
            hub.terminals.insert("a".to_owned(), terminal.downgrade());
        });
        told.until(|cx| terminal.read_with(cx, |terminal, _| terminal.takes_a_paste()));
        assert!(say(&mut told, "unknown").is_err());

        now(&mut told, Activity::Working, 1);
        assert_eq!(say(&mut told, "first"), Ok(true));
        assert_eq!(say(&mut told, "second"), Ok(true));
        assert_eq!(interrupt(&mut told), Ok(()));
        now(&mut told, Activity::NeedsYou, 2);
        assert!(interrupt(&mut told).is_err());
        assert_eq!(waiting(&mut told), 2);

        now(&mut told, Activity::Finished, 3);
        assert_eq!(waiting(&mut told), 1);
        now(&mut told, Activity::Finished, 3);
        assert_eq!(waiting(&mut told), 1);
        assert!(interrupt(&mut told).is_err());
        told.until(|cx| {
            terminal.read_with(cx, |terminal, _| terminal.last_lines(20).contains("first"))
        });
        now(&mut told, Activity::Working, 4);
        now(&mut told, Activity::Finished, 5);
        assert_eq!(waiting(&mut told), 0);

        now(&mut told, Activity::Working, 6);
        assert_eq!(say(&mut told, "never"), Ok(true));
        terminal.update(told.cx, |terminal, cx| terminal.stop(cx));
        now(&mut told, Activity::Finished, 7);
        assert_eq!(waiting(&mut told), 0);
        assert_eq!(say(&mut told, "late"), Err(NOT_HERE.to_owned()));
    }

    #[test]
    fn a_word_that_could_be_a_command_is_kept_a_message() {
        assert_eq!(as_a_prompt("update".to_owned()), " update");
        assert_eq!(as_a_prompt("--help me".to_owned()), " --help me");
        assert_eq!(as_a_prompt("/compact".to_owned()), "/compact");
        assert_eq!(as_a_prompt("fix it".to_owned()), "fix it");
    }
}
