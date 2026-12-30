use super::Hub;
use super::parts::{after, spawn_then};
use super::restarting::every_session;
use super::session::SessionTab;
use crate::agents::transcript::{self, Entry, STOPPED};
use crate::agents::{Agent, accounts, launch};
use crate::files;
use crate::installing::{self, SignIn};
use crate::keeper::{Keeper, Program};
use crate::live::{self, Activity, LiveSession};
use crate::settings::Interrupted;
use crate::terminal::holds;
use crate::wsl;
use gpui_kit::*;
use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::time::Duration;

pub const MESSAGE: &str = "Lattice restarted and interrupted your last turn. Commands and helper agents that were running have stopped. First check what is already done: the files, and the results of your last commands. If a step may have succeeded, verify it before trying again. Then continue where you stopped, within my earlier instructions. Ask me before repeating anything you can't verify.";
const BEGINS: &str = "Lattice restarted and interrupted your last turn.";
const SETTLES: Duration = Duration::from_secs(3);
const LOOKS_AGAIN: Duration = Duration::from_secs(1);
const COMES_UP_WITHIN: Duration = Duration::from_secs(60);
const AT_ONCE: usize = 2;
const MOST: u8 = 2;

pub fn is_ours(text: &str) -> bool {
    text.trim_start().starts_with(BEGINS)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Cannot {
    SignIn,
    Folder,
    Limit,
    Session,
    Elsewhere,
    NoAnswer,
}

impl Cannot {
    pub fn label(self) -> &'static str {
        match self {
            Self::SignIn => "Sign-in required",
            Self::Folder => "Folder unavailable",
            Self::Limit => "Plan limit reached",
            Self::Session => "Session unavailable",
            Self::Elsewhere => "Open elsewhere",
            Self::NoAnswer => "No response",
        }
    }

    pub fn told(self) -> &'static str {
        match self {
            Self::Elsewhere => "Session open elsewhere. Close it there first",
            Self::NoAnswer => "No response from the session. It may still be running",
            _ => self.label(),
        }
    }
}

#[derive(Default)]
pub struct Resuming {
    has_begun: bool,
    waiting: VecDeque<String>,
    missing: Vec<String>,
    looking: BTreeMap<String, Task<()>>,
    coming: BTreeMap<String, Task<()>>,
    cannot: BTreeMap<String, Cannot>,
}

impl Resuming {
    pub(super) fn coming_up(&self) -> impl Iterator<Item = &String> {
        self.coming.keys()
    }
}

impl Hub {
    pub(super) fn begin_resuming(&mut self, cx: &mut Context<Self>) {
        if self.plain {
            return;
        }
        if std::mem::replace(&mut self.resuming.has_begun, true) {
            let missing = std::mem::take(&mut self.resuming.missing).into_iter();
            let (found, missing) = missing.partition(|id| self.session(id).is_some());
            self.resuming.missing = missing;
            let found: Vec<_> = found;
            if !found.is_empty() {
                self.resuming.waiting.extend(found);
                self.resume_next(cx);
            }
            return;
        }
        let known = &self.state.interrupted;
        let goes_on = |id: &&String| {
            let known = known.get(*id);
            known.is_some_and(|known| known.worked == Some(true) && known.times < MOST)
        };
        self.resuming.waiting = self.cut_short.iter().filter(goes_on).cloned().collect();
        if !self.resuming.waiting.is_empty() {
            let settled = cx.background_executor().timer(SETTLES);
            after(settled, cx, |this, (), cx| this.resume_next(cx)).detach();
        }
    }

    fn resume_next(&mut self, cx: &mut Context<Self>) {
        while self.resuming.looking.len() + self.resuming.coming.len() < AT_ONCE
            && let Some(id) = self.resuming.waiting.pop_front()
        {
            let is_due = self.was_cut_short(&id)
                && self.live_session(&id).is_none()
                && !self.runs_here(&id, cx);
            if !is_due {
                continue;
            }
            if !self.needs_proof(&id, cx) {
                self.look_and_resume(id, cx);
                continue;
            }
            let (asked, session) = (self.may_still_run(&id, cx), id.clone());
            let proving = after(asked, cx, move |this, why, cx| {
                this.resuming.looking.remove(&session);
                match why {
                    None => this.look_and_resume(session, cx),
                    Some(Cannot::NoAnswer) => {
                        this.resuming
                            .cannot
                            .insert(session.clone(), Cannot::NoAnswer);
                        let waited = cx.background_executor().timer(LOOKS_AGAIN);
                        after(waited, cx, |this, (), cx| {
                            this.resuming.waiting.push_back(session);
                            this.resume_next(cx);
                        })
                        .detach();
                    }
                    Some(why) => this.cannot_resume(&session, why, cx),
                }
            });
            self.resuming.looking.insert(id, proving);
        }
        cx.notify();
    }

    pub fn needs_proof(&self, session: &str, cx: &App) -> bool {
        self.keeper.is_some()
            || self.state.running.contains_key(session)
            || self.let_go.contains(session)
            || self.elsewhere(session, cx).is_some()
    }

    pub fn may_still_run(&self, id: &str, cx: &App) -> Task<Option<Cannot>> {
        let (keeper, program) = (self.keeper.clone(), self.state.running.get(id).cloned());
        let (id, session) = (id.to_owned(), self.session(id).cloned());
        let home = self.paths.home.clone();
        let pid = self.elsewhere(&id, cx).and_then(LiveSession::pid);
        cx.background_spawn(async move {
            let runs = |keeper: &Keeper| {
                let session = session.as_ref();
                Ok(holds(keeper, &id)?
                    || session.map_or(Ok(false), |session| keeper.runs(session, &home))?)
            };
            match keeper.as_ref().map_or(io::Result::Ok(false), runs) {
                Ok(true) => Some(Cannot::Elsewhere),
                Ok(false) if program.as_ref().is_some_and(Program::lives) => Some(Cannot::NoAnswer),
                Ok(false) => live::is_open(&home, &id, pid).then_some(Cannot::Elsewhere),
                Err(_) => Some(Cannot::NoAnswer),
            }
        })
    }

    pub(super) fn was_lost(&mut self, id: String, cx: &mut Context<Self>) {
        let known = self.state.interrupted.get(&id);
        let goes_on = known.is_some_and(|known| known.worked == Some(true) && known.times < MOST);
        if known.is_some() {
            self.cut_short.insert(id.clone());
        }
        if goes_on {
            self.resuming.waiting.push_back(id);
            self.resume_next(cx);
        }
    }

    fn look_and_resume(&mut self, id: String, cx: &mut Context<Self>) {
        let record = self.session(&id).cloned();
        let record =
            record.filter(|record| launch::can_resume(record) && self.on(record.agent.key()));
        let Some(record) = record else {
            if self.session(&id).is_none() {
                self.resuming.missing.push(id.clone());
            }
            return self.cannot_resume(&id, Cannot::Session, cx);
        };
        let (agent, home) = (record.agent, self.paths.home.clone());
        let at = agent as usize;
        let account = accounts::claude_of(&home, &record.transcript);
        let inside = record.cwd.as_deref().and_then(wsl::split);
        let is_usual = account.is_none() && inside.is_none();
        let program = self.programs[at].clone();
        let program = program.filter(|_| is_usual && self.signed[at] != Some(SignIn::In));
        let looking = async move {
            let is_there = record.cwd.as_deref().is_none_or(wsl::is_dir);
            let read = transcript::read(agent, &record.transcript, 0);
            let signed = program.map(|program| installing::look(agent, &program, &home));
            (
                is_there,
                read.map(|read| read.entries.last().cloned()),
                signed,
            )
        };
        let session = id.clone();
        let looking = spawn_then(cx, looking, move |this, (is_there, last, signed), cx| {
            this.resuming.looking.remove(&session);
            if signed.is_some() {
                this.signed[at] = signed;
            }
            let account = account.as_deref().map(files::name);
            let account = account.or(inside.map(|(distro, _)| distro));
            let kept = this.state.interrupted.get(&session);
            let model = kept.and_then(|kept| kept.model.clone());
            let model = model.or_else(|| this.session(&session)?.model.clone());
            let is_over = |last: &Entry| match last {
                Entry::Reply(_) => true,
                Entry::Mark(mark) => mark == STOPPED,
                _ => false,
            };
            match last {
                _ if !this.was_cut_short(&session) => this.resume_next(cx),
                _ if !is_there => this.cannot_resume(&session, Cannot::Folder, cx),
                Ok(Some(last)) if is_over(&last) => {
                    this.forget_cut(&session, cx);
                    this.resume_next(cx);
                }
                Err(_) | Ok(None) => this.cannot_resume(&session, Cannot::Session, cx),
                _ if signed == Some(SignIn::Out) => {
                    this.cannot_resume(&session, Cannot::SignIn, cx);
                }
                _ if this.is_used_up(agent, account.as_deref(), &model.unwrap_or_default()) => {
                    this.cannot_resume(&session, Cannot::Limit, cx);
                }
                _ => {
                    let hub = cx.entity();
                    cx.defer(move |cx| go_on(&hub, session, cx));
                }
            }
        });
        self.resuming.looking.insert(id, looking);
    }

    pub(super) fn take_up(
        &mut self,
        id: &str,
        by_itself: bool,
        cx: &mut Context<Self>,
    ) -> Interrupted {
        self.cut_short.remove(id);
        self.resuming.cannot.remove(id);
        let kept = self.state.interrupted.entry(id.to_owned()).or_default();
        kept.worked = Some(true);
        kept.times = if by_itself { kept.times + 1 } else { 0 };
        let kept = kept.clone();
        self.state.at_work.insert(id.to_owned());
        self.save_state(cx);
        let session = id.to_owned();
        let waited = cx.background_executor().timer(COMES_UP_WITHIN);
        let waiting = after(waited, cx, move |this, (), cx| {
            this.has_come_up(&session, cx)
        });
        self.resuming.coming.insert(id.to_owned(), waiting);
        cx.notify();
        kept
    }

    fn has_come_up(&mut self, id: &str, cx: &mut Context<Self>) {
        self.resuming.coming.remove(id);
        self.note_work(cx);
        self.resume_next(cx);
    }

    pub(super) fn follow_resumed(&mut self, cx: &mut Context<Self>) {
        let coming = self.resuming.coming.keys();
        let is_up = |id: &&String| {
            let state = self.state_of(id);
            state.is_some_and(|(activity, _)| activity != Activity::Idle)
        };
        for id in coming.filter(is_up).cloned().collect::<Vec<_>>() {
            self.has_come_up(&id, cx);
        }
    }

    pub(super) fn cannot_resume(&mut self, id: &str, why: Cannot, cx: &mut Context<Self>) {
        self.resuming.coming.remove(id);
        self.resuming.cannot.insert(id.to_owned(), why);
        self.cut_short.insert(id.to_owned());
        self.resume_next(cx);
    }

    pub(super) fn is_coming_back(&self, id: &str) -> bool {
        self.resuming.coming.contains_key(id)
    }

    pub(super) fn waited_for_you(&self, id: &str) -> bool {
        let known = self.state.interrupted.get(id);
        known.is_some_and(|known| known.worked == Some(false))
    }

    pub(super) fn is_signed_out(&self, agent: Agent) -> bool {
        self.signed[agent as usize] == Some(SignIn::Out)
    }

    pub(super) fn why_not(&self, id: &str) -> Option<Cannot> {
        self.resuming.cannot.get(id).copied()
    }
}

fn go_on(hub: &Entity<Hub>, id: String, cx: &mut App) {
    let open = every_session(hub, cx);
    let open = open
        .into_iter()
        .find(|tab| tab.read(cx).id.as_ref() == Some(&id));
    let front = hub.read(cx).screens.front().map(|screen| screen.window);
    let window = open.as_ref().map(|tab| tab.read(cx).window()).or(front);
    let resumed = window.and_then(|window| {
        window
            .update(cx, |_, window, cx| {
                let is_open = open.is_some();
                let tab = open.unwrap_or_else(|| {
                    cx.new(|cx| SessionTab::past(hub.clone(), id.clone(), window, cx))
                });
                tab.update(cx, |tab, cx| tab.pick_up(true, window, cx));
                if !is_open {
                    hub.update(cx, |hub, _| hub.without_tab.insert(id.clone(), tab));
                }
            })
            .ok()
    });
    if resumed.is_none() {
        hub.update(cx, |hub, cx| hub.cannot_resume(&id, Cannot::Session, cx));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::limits::{Limits, Window as Counted};
    use crate::direct::Status;
    use crate::settings::{Settings, State};
    use crate::terminal::Terminal;
    use crate::ui::saying::tests::{echoing, live};
    use crate::ui::session::tests::Told;
    use crate::ui::{Paths, now_ms};
    use gpui_kit::TestAppContext;
    use std::fs;
    use std::path::PathBuf;
    use std::prelude::v1::test;

    fn worked(times: u8) -> Interrupted {
        Interrupted {
            worked: Some(true),
            times,
            ..Interrupted::default()
        }
    }

    #[gpui_kit::test]
    fn only_what_worked_goes_on_and_never_a_third_time(cx: &mut TestAppContext) {
        let told = Told::new("goes-on-twice", cx);
        told.hub.clone().update(told.cx, |hub, cx| {
            let asked = Interrupted {
                worked: Some(false),
                ..Interrupted::default()
            };
            let known = [
                ("first", worked(0)),
                ("second", worked(1)),
                ("third", worked(2)),
                ("asked", asked),
                ("older", Interrupted::default()),
            ];
            hub.resuming = Resuming::default();
            hub.cut_short = known.iter().map(|(id, _)| (*id).to_owned()).collect();
            hub.state.interrupted = known.map(|(id, known)| (id.to_owned(), known)).into();
            hub.plain = true;
            hub.begin_resuming(cx);
            assert!(hub.resuming.waiting.is_empty());
            hub.plain = false;
            hub.begin_resuming(cx);
            assert_eq!(hub.resuming.waiting, ["first", "second"]);
            assert!(hub.waited_for_you("asked"));
            assert!(!hub.waited_for_you("older") && !hub.waited_for_you("first"));

            assert_eq!(hub.take_up("second", true, cx).times, 2);
            assert_eq!(hub.take_up("third", false, cx).times, 0);
            let saved = fs::read_to_string(&hub.paths.state).unwrap();
            let saved = serde_json::from_str::<State>(&saved).unwrap();
            assert_eq!(saved.interrupted["second"], worked(2));
            hub.note_work(cx);
            assert!(hub.state.at_work.contains("second") && hub.is_coming_back("second"));
            hub.live.sessions = vec![live("second", Activity::Finished, 1)];
            hub.follow_resumed(cx);
            assert!(!hub.is_coming_back("second") && !hub.state.at_work.contains("second"));
            assert!(!hub.state.interrupted.contains_key("second"));
        });
        told.end();
    }

    #[gpui_kit::test]
    fn a_session_at_work_is_kept_with_its_settings(cx: &mut TestAppContext) {
        let told = Told::new("kept-settings", cx);
        let hub = told.hub.clone();
        let terminal = told.cx.update(|_, cx| {
            let settings = hub.read(cx).settings.clone();
            Terminal::open(echoing(), &settings, cx).unwrap()
        });
        hub.update(told.cx, |hub, cx| {
            let known = terminal.downgrade();
            hub.terminals.insert("gate".to_owned(), known);
            hub.live.sessions = vec![live("gate", Activity::Working, 1)];
            let status = Status {
                model: Some("plum-1".to_owned()),
                mode: Some("plan".to_owned()),
                ..Status::default()
            };
            hub.know_settings("gate", status, cx);
            let kept = hub.state.interrupted["gate"].clone();
            assert_eq!(kept.worked, Some(true));
            assert_eq!(kept.model.as_deref(), Some("plum-1"));
            assert_eq!(kept.mode.as_deref(), Some("plan"));
            hub.live.sessions = vec![live("gate", Activity::NeedsYou, 1)];
            hub.note_work(cx);
            assert_eq!(hub.state.interrupted["gate"].worked, Some(false));
            hub.live.sessions = vec![live("gate", Activity::Idle, 1)];
            hub.note_work(cx);
            assert!(hub.state.interrupted.is_empty() && hub.state.at_work.is_empty());
        });
        terminal.update(told.cx, |terminal, cx| terminal.stop(cx));
        drop((terminal, hub));
        told.end();
    }

    #[gpui_kit::test]
    fn a_session_that_cannot_go_on_says_why(cx: &mut TestAppContext) {
        let mut told = Told::new("says-why", cx);
        let hub = told.hub.clone();
        let look = |told: &mut Told, change: &dyn Fn(&mut Hub)| {
            hub.update(told.cx, |hub, cx| {
                hub.signed = [Some(SignIn::In); 3];
                hub.cut_short.insert("gate".to_owned());
                change(hub);
                hub.look_and_resume("gate".to_owned(), cx);
            });
            told.until(|cx| {
                hub.read_with(cx, |hub, _| {
                    hub.why_not("gate").is_some() || !hub.was_cut_short("gate")
                })
            });
            hub.update(told.cx, |hub, _| hub.resuming.cannot.remove("gate"))
        };
        let (cwd, transcript) = hub.read_with(told.cx, |hub, _| {
            let record = hub.session("gate").unwrap();
            (record.cwd.clone(), record.transcript.clone())
        });
        let set = |hub: &mut Hub, cwd: Option<PathBuf>, transcript: PathBuf| {
            let records = hub.index.sessions.iter_mut();
            for record in records.filter(|record| record.id == "gate") {
                (record.cwd, record.transcript) = (cwd.clone(), transcript.clone());
            }
        };
        let gone = transcript.with_file_name("gone");
        let without_folder = look(&mut told, &|hub| {
            set(hub, Some(gone.clone()), transcript.clone());
        });
        assert_eq!(without_folder, Some(Cannot::Folder));
        let without_record = look(&mut told, &|hub| set(hub, cwd.clone(), gone.clone()));
        assert_eq!(without_record, Some(Cannot::Session));
        let signed_out = look(&mut told, &|hub| {
            set(hub, cwd.clone(), transcript.clone());
            hub.signed = [None; 3];
            hub.programs[0] = Some(PathBuf::from(if cfg!(windows) {
                "C:/Windows/System32/where.exe"
            } else {
                "/bin/false"
            }));
        });
        assert_eq!(signed_out, Some(Cannot::SignIn));
        let used_up = look(&mut told, &|hub| {
            hub.claude_limits = vec![Limits {
                agent: Agent::Claude,
                account: None,
                owner: None,
                at_ms: now_ms(),
                windows: vec![Counted {
                    minutes: 300,
                    used_percent: 100.,
                    resets_ms: None,
                    scope: None,
                }],
                spend: None,
            }];
        });
        assert_eq!(used_up, Some(Cannot::Limit));
        let stopped = transcript.with_file_name("stopped.jsonl");
        let line = serde_json::json!({
            "type": "user",
            "message": { "content": "[Request interrupted by user]" }
        });
        fs::write(&stopped, format!("{line}\n")).unwrap();
        let after_a_stop = look(&mut told, &|hub| set(hub, cwd.clone(), stopped.clone()));
        assert_eq!(after_a_stop, None);
        assert!(!hub.read_with(told.cx, |hub, _| hub.was_cut_short("gate")));
        drop(hub);
        told.end();
    }

    #[cfg(windows)]
    #[gpui_kit::test]
    fn a_session_that_may_still_run_starts_no_second_time(cx: &mut TestAppContext) {
        let mut told = Told::new("no-second-time", cx);
        let hub = told.hub.clone();
        let own = Program::of(std::process::id()).unwrap();
        hub.update(told.cx, |hub, _| {
            hub.state.running.insert("gate".to_owned(), own);
        });
        let tab = told.cx.update(|window, cx| {
            cx.new(|cx| SessionTab::past(hub.clone(), "gate".to_owned(), window, cx))
        });
        told.cx.update(|window, cx| {
            tab.update(cx, |tab, cx| tab.begin(None, window, cx));
        });
        told.until(|cx| tab.read_with(cx, |tab, _| tab.is_held_back()));
        tab.read_with(told.cx, |tab, cx| {
            assert!(!tab.is_running(cx) && tab.terminal_that_runs().is_none());
        });
        hub.update(told.cx, |hub, _| hub.state.running.clear());
        told.until(|cx| tab.read_with(cx, |tab, _| !tab.is_held_back()));
        drop((tab, hub));
        told.end();
    }

    #[gpui_kit::test]
    fn messages_that_waited_come_back_before_the_draft(cx: &mut TestAppContext) {
        let told = Told::new("waited-back", cx);
        let state = State {
            unsent: [("gate", "Oil it"), ("fence", "Paint it")]
                .map(|(id, text)| (id.to_owned(), text.to_owned()))
                .into(),
            drafts: [("gate".to_owned(), "Half a".to_owned())].into(),
            ..State::default()
        };
        let paths = told.hub.read_with(told.cx, |hub, _| Paths {
            home: hub.paths.home.join("other"),
            beacon: hub.paths.beacon.join("other"),
            data: hub.paths.data.join("other"),
            settings: hub.paths.data.join("other-settings.json"),
            state: hub.paths.data.join("other-state.json"),
        });
        let other = told.cx.update(|_, cx| {
            cx.new(|cx| Hub::new(paths, Settings::default(), state, false, true, cx))
        });
        other.read_with(told.cx, |hub, _| {
            assert_eq!(hub.state.drafts["gate"], "Oil it\n\nHalf a");
            assert_eq!(hub.state.drafts["fence"], "Paint it");
            assert!(hub.state.unsent.is_empty());
        });
        drop(other);
        told.end();
    }
}
