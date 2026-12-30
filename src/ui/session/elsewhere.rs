use super::sleep::in_its_window;
use super::{SessionEvent, SessionTab};
use crate::agents::{Origin, launch};
use crate::live::{self, LiveSession};
use crate::ui::composer::Act;
use crate::ui::parts::after;
use crate::ui::workspace::SetUp;
use crate::{keeper, system};
use gpui_kit::*;
use std::path::Path;
use std::time::Duration;

const LOOKS_AGAIN: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Place {
    Editor,
    App,
    Lattice,
    Terminal,
    Alone,
}

impl Place {
    fn words(self) -> [&'static str; 3] {
        match self {
            Self::Editor => [
                "Open in VS Code",
                "This session is open in VS Code",
                "Close it in VS Code and it opens here",
            ],
            Self::App => [
                "Open in its app",
                "This session is open in its app",
                "Close it in its app and it opens here",
            ],
            Self::Lattice => [
                "Open in another Lattice",
                "This session is open in another Lattice",
                "Close it in the other Lattice and it opens here",
            ],
            Self::Terminal => [
                "Open in another terminal",
                "This session is open in another terminal",
                "Close it in the other terminal and it opens here",
            ],
            Self::Alone => [
                "Runs without a window",
                "This session runs without a window",
                "It opens here once it is done",
            ],
        }
    }

    pub(super) fn label(self) -> &'static str {
        self.words()[0]
    }
}

#[derive(Default)]
pub(super) struct Away {
    found: Option<Place>,
    _looking: Option<Task<()>>,
    coming: Option<(Place, Task<()>)>,
}

fn place_of(entry: Option<&str>, lineage: &[(u32, String)], own: &[u32]) -> Option<Place> {
    let is_lattice = |name: &str| {
        let name = name.to_lowercase();
        name.trim_end_matches(".exe") == "lattice"
    };
    match entry {
        Some("claude-vscode") => Some(Place::Editor),
        Some("claude-desktop") => Some(Place::App),
        _ if lineage.iter().any(|(_, name)| is_lattice(name))
            && !lineage.iter().any(|(pid, _)| own.contains(pid)) =>
        {
            Some(Place::Lattice)
        }
        entry => entry.map(|_| Place::Terminal),
    }
}

fn find(home: &Path, id: &str, pid: Option<u32>) -> Option<Place> {
    let (told, entry) = live::runner_of(home, id).unzip();
    let lineage = pid.or(told).map(system::lineage).unwrap_or_default();
    let own = keeper::pids().into_iter().chain([std::process::id()]);
    place_of(
        entry.flatten().as_deref(),
        &lineage,
        &own.collect::<Vec<_>>(),
    )
}

impl SessionTab {
    pub(super) fn elsewhere<'a>(&self, cx: &'a App) -> Option<&'a LiveSession> {
        let there = self.hub.read(cx).elsewhere(self.id.as_ref()?, cx);
        there.filter(|_| !self.is_running(cx) && !self.is_held_back())
    }

    pub(super) fn place_elsewhere(&self, cx: &App) -> Option<Place> {
        let Some(live) = self.elsewhere(cx) else {
            return self.away.coming.as_ref().map(|(place, _)| *place);
        };
        let begun = || match self.record(cx).map(|record| record.origin) {
            Some(Origin::Editor) => Place::Editor,
            Some(Origin::App) => Place::App,
            _ => Place::Terminal,
        };
        Some(if live.headless {
            Place::Alone
        } else {
            self.away.found.unwrap_or_else(begun)
        })
    }

    pub(super) fn told_elsewhere(&self, cx: &App) -> Option<(&'static str, Vec<Act>)> {
        let place = self
            .place_elsewhere(cx)
            .filter(|_| self.record(cx).is_some_and(launch::can_resume))?;
        let [_, open, awaited] = place.words();
        let shows = self.elsewhere(cx).is_some_and(|live| live.beacon.is_some());
        let (words, act) = match self.away.coming {
            Some(_) => (awaited, Act::Stay),
            None => (open, Act::Bring),
        };
        let acts = shows.then_some(Act::Show).into_iter().chain([act]);
        Some((words, acts.collect()))
    }

    pub(super) fn look_elsewhere(&mut self, cx: &mut Context<Self>) {
        let Some(pid) = self.elsewhere(cx).map(LiveSession::pid) else {
            (self.away.found, self.away._looking) = (None, None);
            return;
        };
        let Some(id) = self.id.clone().filter(|_| self.away._looking.is_none()) else {
            return;
        };
        let home = self.hub.read(cx).paths.home.clone();
        let looking = cx.background_spawn(async move { find(&home, &id, pid) });
        self.away._looking = Some(after(looking, cx, |this, found, cx| {
            this.away.found = found;
            cx.notify();
        }));
    }

    pub fn act(&mut self, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        match act {
            Act::GoOn => self.pick_up(false, window, cx),
            Act::SignIn(agent) => window.dispatch_action(Box::new(SetUp(agent)), cx),
            Act::Show => {
                let id = self.id.as_ref();
                let live = id.and_then(|id| self.hub.read(cx).listed(id));
                let key = live.and_then(|live| Some(live.beacon.as_ref()?.key.clone()));
                if let Some(key) = key {
                    self.hub.update(cx, |hub, cx| hub.show_window(key, cx));
                }
            }
            Act::Bring => self.bring_here(cx),
            Act::Stay => {
                self.stay_away();
                cx.notify();
            }
            Act::Terminal => self.go_to_terminal(window, cx),
        }
    }

    pub(super) fn is_awaited(&self) -> bool {
        self.away.coming.is_some()
    }

    pub(super) fn stay_away(&mut self) {
        self.away.coming = None;
    }

    fn bring_here(&mut self, cx: &mut Context<Self>) {
        let place = self.place_elsewhere(cx).unwrap_or(Place::Terminal);
        let waiting = cx.spawn(async move |this, cx| {
            loop {
                let asked = this.read_with(cx, |this, cx| {
                    let id = this.id.as_ref();
                    let id = id.filter(|_| this.elsewhere(cx).is_none())?;
                    let hub = this.hub.read(cx);
                    hub.can_tell_who_runs(id).then(|| hub.may_still_run(id, cx))
                });
                let is_free = match asked {
                    Err(_) => return,
                    Ok(Some(asked)) => asked.await.is_none(),
                    Ok(None) => false,
                };
                if is_free && in_its_window(&this, cx, Self::come_here).unwrap_or(true) {
                    return;
                }
                cx.background_executor().timer(LOOKS_AGAIN).await;
            }
        });
        self.away.coming = Some((place, waiting));
        cx.notify();
    }

    fn come_here(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.elsewhere(cx).is_some() {
            return false;
        }
        self.stay_away();
        if !self.is_running(cx) {
            self.terminal = None;
            self.proven(window, cx, Self::launch);
            cx.emit(SessionEvent::Changed);
        }
        cx.notify();
        true
    }

    fn go_to_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_open_here() {
            if self.reading {
                self.turn(window, cx);
            }
            return self.focus(window, cx);
        }
        self.once_asked(window, cx, |this, is_free, window, cx| {
            if is_free {
                this.launch(window, cx);
            }
            if this.terminal.is_some() {
                this.reading = false;
                cx.emit(SessionEvent::Changed);
            }
            this.focus(window, cx);
            cx.notify();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::beacon::Source;
    use crate::live::{Activity, Live};
    use crate::ui::resuming::{Cannot, MESSAGE};
    use crate::ui::saying::tests::live;
    use crate::ui::session::sleep::tests::install_an_agent;
    use crate::ui::session::tests::Told;
    use gpui_kit::{TestAppContext, VisualTestContext};
    use serde_json::json;
    use std::fs;
    use std::path::PathBuf;
    use std::prelude::v1::test;

    fn opened(told: &mut Told) -> Entity<SessionTab> {
        install_an_agent(told);
        let hub = told.hub.clone();
        hub.read_with(told.cx, |hub, _| hub.watcher.set_active(false));
        let tab = told
            .cx
            .update(|window, cx| cx.new(|cx| SessionTab::past(hub, "gate".to_owned(), window, cx)));
        told.show(&tab);
        told.cx
            .update(|window, cx| tab.update(cx, |tab, cx| tab.show(true, window, cx)));
        told.until(|cx| tab.read_with(cx, |tab, _| !tab.conversation.entries.is_empty()));
        tab
    }

    fn offered(
        tab: &Entity<SessionTab>,
        cx: &VisualTestContext,
    ) -> (Option<&'static str>, Vec<Act>) {
        tab.read_with(cx, |tab, cx| {
            let now = tab.situation(cx).unwrap();
            (now.says, now.acts)
        })
    }

    fn press(told: &mut Told, tab: &Entity<SessionTab>, keys: &str) {
        told.cx.update(|window, cx| {
            let composer = tab.read(cx).composer.clone();
            composer.update(cx, |composer, cx| composer.focus(window, cx));
        });
        told.cx.run_until_parked();
        told.cx.simulate_keystrokes(keys);
        told.cx.run_until_parked();
    }

    fn runs(tab: &Entity<SessionTab>, cx: &VisualTestContext) -> bool {
        tab.read_with(cx, |tab, _| tab.terminal.is_some())
    }

    fn act(told: &mut Told, tab: &Entity<SessionTab>, act: Act) {
        told.cx
            .update(|window, cx| tab.update(cx, |tab, cx| tab.act(act, window, cx)));
    }

    fn stop(told: Told, tab: Entity<SessionTab>) {
        tab.update(told.cx, |tab, cx| tab.stop(cx));
        told.cx.run_until_parked();
        drop(tab);
        told.end();
    }

    fn hears(told: &mut Told, sessions: Vec<LiveSession>, hidden: Vec<LiveSession>) {
        told.hub.clone().update(told.cx, |hub, cx| {
            let next = Live {
                sessions,
                hidden,
                ..Live::default()
            };
            hub.hear(next, cx);
        });
        told.cx.run_until_parked();
    }

    fn waits(told: &mut Told, seconds: u64) {
        for _ in 0..seconds * 5 {
            told.cx.executor().advance_clock(Duration::from_millis(200));
            told.cx.run_until_parked();
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn open_by_this_program(told: &Told) -> PathBuf {
        let sessions = told.hub.read_with(told.cx, |hub, _| {
            hub.paths.home.join(".claude").join("sessions")
        });
        fs::create_dir_all(&sessions).unwrap();
        let file = sessions.join("gate.json");
        let running = json!({
            "pid": std::process::id(), "sessionId": "gate", "entrypoint": "claude-vscode"
        });
        fs::write(&file, running.to_string()).unwrap();
        file
    }

    #[test]
    fn a_session_is_open_where_its_program_runs() {
        let lineage = |names: &[&str]| {
            let names = names.iter().zip(1..);
            names
                .map(|(name, pid)| (pid, (*name).to_owned()))
                .collect::<Vec<_>>()
        };
        let there = lineage(&["claude.exe", "Lattice.exe", "explorer.exe"]);
        let shell = lineage(&["claude.exe", "pwsh.exe", "WindowsTerminal.exe"]);
        for (entry, lineage, own, place) in [
            (Some("claude-vscode"), &shell, 9, Some(Place::Editor)),
            (Some("claude-desktop"), &shell, 9, Some(Place::App)),
            (Some("cli"), &there, 9, Some(Place::Lattice)),
            (Some("cli"), &there, 2, Some(Place::Terminal)),
            (Some("cli"), &shell, 9, Some(Place::Terminal)),
            (None, &there, 9, Some(Place::Lattice)),
            (None, &shell, 9, None),
        ] {
            assert_eq!(place_of(entry, lineage, &[own]), place, "{entry:?} {own}");
        }
    }

    #[gpui_kit::test]
    fn an_older_session_says_to_write_and_opens_in_its_terminal_when_asked(
        cx: &mut TestAppContext,
    ) {
        let mut told = Told::new("older-box", cx);
        let tab = opened(&mut told);
        let says = Some("Write to go on where you left off");
        assert_eq!(offered(&tab, told.cx), (says, Vec::new()));
        for keys in ["enter", "ctrl-enter"] {
            press(&mut told, &tab, keys);
            assert!(!runs(&tab, told.cx));
        }
        told.hub.clone().update(told.cx, |hub, _| {
            hub.settings.conversation_first = true;
        });
        act(&mut told, &tab, Act::Terminal);
        tab.read_with(told.cx, |tab, _| {
            let terminal = tab.terminal.as_ref().unwrap();
            assert!(!tab.reading, "{:?}", terminal.entity_id());
        });
        tab.update(told.cx, |tab, cx| tab.stop(cx));
        told.until(|cx| tab.read_with(cx, |tab, cx| !tab.is_running(cx)));
        tab.update(told.cx, |tab, _| tab.reading = true);
        assert_eq!(offered(&tab, told.cx), (says, Vec::new()));
        let ended = tab.read_with(told.cx, |tab, cx| tab.how_it_rests(cx));
        assert_eq!(ended.as_deref(), Some("Stopped by you"));
        stop(told, tab);
    }

    #[gpui_kit::test]
    fn a_session_cut_off_goes_on_by_its_button_and_never_by_an_empty_enter(
        cx: &mut TestAppContext,
    ) {
        let mut told = Told::new("cut-box", cx);
        let hub = told.hub.clone();
        let tab = opened(&mut told);
        let cut = |told: &mut Told| {
            hub.update(told.cx, |hub, cx| {
                hub.cut_short.insert("gate".to_owned());
                cx.notify();
            });
            told.cx.run_until_parked();
        };
        let finishes = Some("Write something new, or let it finish");
        cut(&mut told);
        assert_eq!(offered(&tab, told.cx), (finishes, vec![Act::GoOn]));
        let rests = |told: &Told| tab.read_with(told.cx, |tab, cx| tab.how_it_rests(cx).unwrap());
        assert_eq!(rests(&told), "Stopped in the middle of its work just now");
        hub.update(told.cx, |hub, cx| {
            hub.cannot_resume("gate", Cannot::Folder, cx);
        });
        assert!(rests(&told).ends_with(" · Folder unavailable"));

        tab.update(told.cx, |tab, cx| tab.forget_cut(cx));
        assert_eq!(offered(&tab, told.cx).1, []);
        assert!(rests(&told).starts_with("Ended "));

        cut(&mut told);
        press(&mut told, &tab, "enter");
        assert!(!runs(&tab, told.cx));
        press(&mut told, &tab, "ctrl-enter");
        assert!(runs(&tab, told.cx));
        tab.read_with(told.cx, |tab, cx| {
            let terminal = tab.terminal.as_ref().unwrap().read(cx);
            assert!(terminal.args().iter().any(|arg| arg == MESSAGE));
            assert!(tab.reading);
        });
        drop(hub);
        stop(told, tab);
    }

    #[gpui_kit::test]
    fn what_you_write_to_a_session_cut_off_is_sent_in_place_of_going_on(cx: &mut TestAppContext) {
        let mut told = Told::new("cut-write", cx);
        let tab = opened(&mut told);
        told.hub.clone().update(told.cx, |hub, cx| {
            hub.cut_short.insert("gate".to_owned());
            cx.notify();
        });
        told.cx.run_until_parked();
        press(&mut told, &tab, "o i l enter");
        tab.read_with(told.cx, |tab, cx| {
            let args = tab.terminal.as_ref().unwrap().read(cx).args().join(" ");
            assert!(args.contains("oil") && !args.contains(MESSAGE), "{args}");
        });
        stop(told, tab);
    }

    #[gpui_kit::test]
    fn a_session_open_elsewhere_comes_here_only_once_it_is_let_go(cx: &mut TestAppContext) {
        let mut told = Told::new("elsewhere-box", cx);
        let tab = opened(&mut told);
        let file = open_by_this_program(&told);
        hears(&mut told, vec![live("gate", Activity::Idle, 1)], Vec::new());
        told.until(|cx| tab.read_with(cx, |tab, _| tab.away.found.is_some()));
        let open = Some("This session is open in VS Code");
        assert_eq!(offered(&tab, told.cx), (open, vec![Act::Bring]));

        told.cx.update(|window, cx| {
            tab.update(cx, |tab, cx| {
                assert!(!tab.has_box(cx) && !tab.can_add(cx));
                tab.composer
                    .update(cx, |composer, cx| composer.write("Oil it", window, cx));
                tab.send(false, window, cx);
                tab.resume(window, cx);
            });
        });
        waits(&mut told, 2);
        tab.read_with(told.cx, |tab, cx| {
            assert!(tab.terminal.is_none());
            assert_eq!(tab.direct.failed.as_deref(), Some(Cannot::Elsewhere.told()));
            assert_eq!(tab.composer.read(cx).text(cx), "Oil it");
        });

        let awaited = Some("Close it in VS Code and it opens here");
        act(&mut told, &tab, Act::Bring);
        assert_eq!(offered(&tab, told.cx), (awaited, vec![Act::Stay]));
        act(&mut told, &tab, Act::Stay);
        assert_eq!(offered(&tab, told.cx), (open, vec![Act::Bring]));
        act(&mut told, &tab, Act::Bring);
        waits(&mut told, 5);
        assert!(!runs(&tab, told.cx));

        hears(&mut told, Vec::new(), Vec::new());
        waits(&mut told, 3);
        assert_eq!(offered(&tab, told.cx), (awaited, vec![Act::Stay]));
        assert!(!runs(&tab, told.cx));
        act(&mut told, &tab, Act::Stay);
        told.cx
            .update(|window, cx| tab.update(cx, |tab, cx| tab.send(false, window, cx)));
        waits(&mut told, 2);
        tab.read_with(told.cx, |tab, cx| {
            assert!(tab.terminal.is_none());
            assert_eq!(tab.composer.read(cx).text(cx), "Oil it");
        });
        act(&mut told, &tab, Act::Bring);
        fs::remove_file(&file).unwrap();
        told.until(|cx| runs(&tab, cx));
        tab.read_with(told.cx, |tab, cx| {
            assert!(tab.reading && tab.away.coming.is_none());
            assert_eq!(tab.composer.read(cx).text(cx), "Oil it");
        });
        let first = tab.read_with(told.cx, |tab, _| tab.terminal.as_ref().unwrap().entity_id());
        waits(&mut told, 3);
        let now = tab.read_with(told.cx, |tab, _| tab.terminal.as_ref().unwrap().entity_id());
        assert_eq!(first, now);
        stop(told, tab);
    }

    #[gpui_kit::test]
    fn a_session_that_ended_here_and_went_on_elsewhere_comes_back(cx: &mut TestAppContext) {
        let mut told = Told::new("elsewhere-ended", cx);
        let tab = opened(&mut told);
        act(&mut told, &tab, Act::Terminal);
        tab.update(told.cx, |tab, cx| tab.stop(cx));
        told.until(|cx| tab.read_with(cx, |tab, cx| !tab.is_running(cx)));
        tab.update(told.cx, |tab, _| tab.reading = true);
        let ended = tab.read_with(told.cx, |tab, _| tab.terminal.as_ref().unwrap().entity_id());

        let file = open_by_this_program(&told);
        hears(&mut told, vec![live("gate", Activity::Idle, 1)], Vec::new());
        told.until(|cx| tab.read_with(cx, |tab, _| tab.away.found.is_some()));
        press(&mut told, &tab, "ctrl-enter");
        let awaited = Some("Close it in VS Code and it opens here");
        assert_eq!(offered(&tab, told.cx), (awaited, vec![Act::Stay]));
        fs::remove_file(&file).unwrap();
        hears(&mut told, Vec::new(), Vec::new());
        told.until(|cx| tab.read_with(cx, |tab, cx| tab.is_running(cx)));
        let now = tab.read_with(told.cx, |tab, _| tab.terminal.as_ref().unwrap().entity_id());
        assert_ne!(ended, now);
        stop(told, tab);
    }

    #[gpui_kit::test]
    fn who_runs_a_session_is_unknown_without_beacon_unless_claude_code_tells(
        cx: &mut TestAppContext,
    ) {
        let told = Told::new("elsewhere-unknown", cx);
        told.hub.clone().update(told.cx, |hub, _| {
            hub.live.source = Source::Files;
            assert!(hub.can_tell_who_runs("gate"));
            assert!(!hub.can_tell_who_runs("another"));
            hub.live.source = Source::Elsewhere;
            assert!(hub.can_tell_who_runs("another"));
        });
        told.end();
    }

    #[gpui_kit::test]
    fn a_session_cut_off_keeps_its_way_on_when_it_cannot_start_with_words(cx: &mut TestAppContext) {
        let mut told = Told::new("cut-wordless", cx);
        let tab = opened(&mut told);
        told.hub.clone().update(told.cx, |hub, cx| {
            hub.installed = Vec::new();
            hub.cut_short.insert("gate".to_owned());
            hub.cannot_resume("gate", Cannot::Limit, cx);
        });
        told.cx.run_until_parked();
        let first = Some("Let it finish before you write");
        assert_eq!(offered(&tab, told.cx), (first, vec![Act::GoOn]));
        tab.read_with(told.cx, |tab, cx| {
            assert!(tab.situation(cx).unwrap().is_shut);
            assert!(
                tab.how_it_rests(cx)
                    .unwrap()
                    .contains(Cannot::Limit.label())
            );
        });
        tab.update(told.cx, |tab, cx| tab.forget_cut(cx));
        tab.read_with(told.cx, |tab, cx| assert!(tab.situation(cx).is_none()));
        drop(tab);
        told.end();
    }

    #[gpui_kit::test]
    fn a_session_hidden_in_beacon_is_not_opened_twice(cx: &mut TestAppContext) {
        let mut told = Told::new("elsewhere-hidden", cx);
        let tab = opened(&mut told);
        let file = open_by_this_program(&told);
        hears(&mut told, Vec::new(), vec![live("gate", Activity::Idle, 1)]);
        tab.read_with(told.cx, |tab, cx| {
            assert!(!tab.can_go_on(cx) && tab.told_elsewhere(cx).is_some());
        });
        act(&mut told, &tab, Act::Terminal);
        waits(&mut told, 2);
        assert!(!runs(&tab, told.cx));
        fs::remove_file(&file).unwrap();
        hears(&mut told, Vec::new(), Vec::new());
        act(&mut told, &tab, Act::Terminal);
        told.until(|cx| runs(&tab, cx));
        stop(told, tab);
    }
}
