use super::serving::place_of;
use super::{View, Workspace};
use crate::agents::Agent;
use crate::agents::options::{Caller, Picks, mode_name};
use crate::direct::StartAsk;
use crate::files;
use crate::installing::SignIn;
use crate::tools;
use crate::ui::Open;
use crate::ui::saying::as_a_prompt;
use crate::ui::session::SessionTab;
use crate::wsl;
use gpui_kit::*;
use std::time::Duration;

const LONGEST_PROMPT: usize = 8000;
const LOOKS_AGAIN: Duration = Duration::from_millis(100);
const STARTS_WITHIN: usize = 50;
const STAYS_FOR: usize = 10;

fn names_with_an_at(prompt: &str) -> bool {
    let mut before = None::<char>;
    prompt.chars().any(|letter| {
        let before = before.replace(letter);
        let is_in_a_word = |before: char| before.is_alphanumeric() || "._%+-".contains(before);
        letter == '@' && !before.is_some_and(is_in_a_word)
    })
}

fn first_message(prompt: &str) -> Result<String, String> {
    let prompt = prompt.trim();
    if prompt.is_empty() {
        return Err("Say in prompt what the first message is".to_owned());
    }
    if prompt.starts_with(['/', '!']) {
        return Err("The first message cannot begin with / or !. Begin it with a word".to_owned());
    }
    if names_with_an_at(prompt) {
        return Err(
            "The first message cannot have an @ in front of a name, because that can load a file by itself. Leave the @ out"
                .to_owned(),
        );
    }
    if prompt.chars().count() > LONGEST_PROMPT {
        return Err(format!(
            "The first message can have {LONGEST_PROMPT} characters at most"
        ));
    }
    if prompt.contains(|letter: char| letter.is_control() && !letter.is_whitespace()) {
        return Err("The first message has characters in it that cannot be shown".to_owned());
    }
    Ok(as_a_prompt(prompt.to_owned()))
}

impl Workspace {
    pub(super) fn start_conversation(
        &mut self,
        session: &Entity<SessionTab>,
        asked: &StartAsk,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<String> {
        let (id, started) = match self.begin_conversation(session, asked, window, cx) {
            Ok(begun) => begun,
            Err(problem) => return Task::ready(problem),
        };
        cx.spawn_in(window, async move |this, cx| {
            let mut ran = 0;
            for _ in 0..STARTS_WITHIN {
                cx.background_executor().timer(LOOKS_AGAIN).await;
                let looked = this.update_in(cx, |this, window, cx| {
                    let Some(View::Session(view)) = this.view(id) else {
                        return Err("The person closed its tab".to_owned());
                    };
                    view.read(cx).has_come_up(cx).inspect_err(|_| {
                        view.update(cx, SessionTab::give_back_begun);
                        this.drop_tab(id, window, cx);
                    })
                });
                match looked {
                    Ok(Ok(is_up)) => ran += usize::from(is_up),
                    Ok(Err(problem)) => return problem,
                    Err(_) => return "Lattice is closing".to_owned(),
                }
                if ran > STAYS_FOR {
                    break;
                }
            }
            started
        })
    }

    pub fn show_begun(&mut self, number: u64, window: &mut Window, cx: &mut Context<Self>) {
        let mut tabs = self.tabs.iter();
        let is_it =
            |view: &View| matches!(view, View::Session(view) if view.read(cx).is_begun_as(number));
        match tabs.find(|tab| is_it(&tab.view)).map(|tab| tab.id) {
            Some(id) => self.activate(Some(id), window, cx),
            None => self.say("That conversation is closed".into(), false, cx),
        }
    }

    fn begin_conversation(
        &mut self,
        session: &Entity<SessionTab>,
        asked: &StartAsk,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(u64, String), String> {
        let own = self.tab_of_session(session);
        let own = own.ok_or("The tab of this conversation is closed in Lattice")?;
        let caller = session.read(cx);
        let by = caller.id.clone();
        let by = by.ok_or("Lattice does not know this conversation yet. Try again in a moment")?;
        let hub = self.hub.read(cx);
        hub.may_begin(&by)?;
        let prompt = first_message(&asked.prompt)?;
        let agent = match &asked.agent {
            Some(key) => Agent::from_key(key).ok_or_else(|| format!("There is no agent {key}"))?,
            None => caller.agent.ok_or("Say which agent")?,
        };
        let home = caller.folder(cx);
        let folder = place_of(asked.folder.as_deref(), home.clone())?;
        let folder = folder.ok_or("Say in which folder")?;
        if !wsl::is_dir(&folder) {
            return Err(format!("There is no folder {}", wsl::shown(&folder)));
        }
        hub.can_be_told(agent, Some(&folder))?;
        if wsl::split(&folder).is_none() && hub.signed[agent as usize] == Some(SignIn::Out) {
            return Err(format!("{} is not signed in", agent.name()));
        }
        let args = hub.settings.agent_args.get(agent.key());
        let mode = caller.mode(cx);
        let caller = Caller {
            agent: caller.agent,
            mode: mode.as_deref(),
            is_inside: home.is_some_and(|home| files::is_inside(&folder, &home)),
        };
        let args = args.map_or(&[][..], Vec::as_slice);
        let held = caller.holds(agent, args, &folder, &hub.paths.home)?;
        let place = wsl::shown(&folder);
        let open = Open::Kept(Box::new(Open::Ask {
            agent,
            cwd: folder,
            prompt,
            picks: Picks {
                permissions: held.map(str::to_owned),
                ..Picks::default()
            },
        }));
        let at = self.space_of(own).unwrap_or(self.shown);
        let id = self.within(at, |this| this.place(open, None, window, cx));
        let id = id.ok_or_else(|| format!("{} is switched off in Lattice", agent.name()))?;
        let Some(View::Session(view)) = self.view(id) else {
            return Err("The conversation did not open".to_owned());
        };
        let number = self.hub.update(cx, |hub, cx| hub.count_begun(&by, cx));
        view.update(cx, |view, cx| {
            view.begin_for(&by, number);
            view.begin(None, window, cx);
        });
        self.remember(cx);
        cx.notify();
        let started = tools::started(agent, id, number, &place);
        let started = match held.and_then(|mode| mode_name(agent, mode)) {
            Some(mode) => format!(
                "{started}. Its permissions are set to {mode}, because it may do no more than you"
            ),
            None => started,
        };
        Ok((id, started))
    }
}

#[cfg(test)]
mod tests {
    use super::super::spaces::tests::{Rig, pane, run, shut};
    use super::*;
    use crate::agents::back::Copied;
    use crate::settings::{self, Begun, State};
    use crate::terminal::TerminalEvent;
    use crate::ui::session::tests::install_in;
    use gpui_kit::{TestAppContext, VisualTestContext};
    use std::env::consts::EXE_SUFFIX;
    use std::prelude::v1::test;

    fn asks(prompt: &str) -> StartAsk {
        StartAsk {
            prompt: prompt.to_owned(),
            ..StartAsk::default()
        }
    }

    #[test]
    fn nothing_runs_that_reads_like_a_message() {
        for begins in ["/", "!", "@"] {
            for before in ["", " ", "\n\t", "\u{a0}"] {
                for after in ["", "clear", "clear the gate", "\nclear"] {
                    let prompt = format!("{before}{begins}{after}");
                    assert!(first_message(&prompt).is_err(), "{prompt:?}");
                }
            }
        }
        for refused in [
            "",
            " \n",
            "Oil\0 the gate",
            "Oil \u{1b}[2J",
            &"a".repeat(8001),
            "Oil the gate @noon",
            "Read @../far/gate.txt",
            "Read\n@\"the gate.txt\"",
            "Read (@gate.txt)",
            "Read \u{feff}@gate.txt",
        ] {
            assert!(first_message(refused).is_err(), "{refused:?}");
        }
        for (prompt, sent) in [
            ("Oil the gate/hinge!", "Oil the gate/hinge!"),
            (
                "Write to oak.tree+gate@example.org, or git@example.org:oak/gate",
                "Write to oak.tree+gate@example.org, or git@example.org:oak/gate",
            ),
            (
                " Oil the gate\r\n\tand paint it ",
                "Oil the gate\r\n\tand paint it",
            ),
            ("help", " help"),
            ("--help me", " --help me"),
        ] {
            assert_eq!(first_message(prompt).as_deref(), Ok(sent));
        }
    }

    #[gpui_kit::test]
    fn an_agent_starts_a_conversation_behind_the_one_in_front(cx: &mut TestAppContext) {
        let rig = Rig::new("starting", cx);
        let state = State {
            panes: pane(vec![rig.file("one/a.md")], 0),
            folder: Some(rig.at("one")),
            ..State::default()
        };
        let (workspace, mut window) = rig.open(state, cx);
        let hub = workspace.read_with(&window, |this, _| this.hub.clone());
        install_in(&hub, &mut window);
        let stands_in = rig.at(".local/bin").join(format!("claude{EXE_SUFFIX}"));
        std::fs::create_dir_all(rig.at(".codex/bin")).unwrap();
        let codex = rig.at(".codex/bin").join(format!("codex{EXE_SUFFIX}"));
        std::fs::copy(stands_in, codex).unwrap();
        hub.update(&mut window, |hub, _| {
            hub.settings.custom.off = ["claude", "codex"].map(str::to_owned).into();
        });
        let (own, session) = run(&workspace, &rig.at("one"), &mut window);
        workspace.update_in(&mut window, |this, window, cx| {
            let mut start = |asked: &StartAsk| this.begin_conversation(&session, asked, window, cx);
            assert!(
                start(&asks("Oil the gate"))
                    .unwrap_err()
                    .contains("does not know")
            );
            session.update(cx, |session, _| {
                (session.id, session.agent) = (Some("gate".to_owned()), Some(Agent::Claude));
            });
            let not_set_up = "Claude Code is not set up in Lattice".to_owned();
            let mut start = |asked: &StartAsk| this.begin_conversation(&session, asked, window, cx);
            assert_eq!(start(&asks("Oil the gate")).unwrap_err(), not_set_up);
        });
        hub.update(&mut window, |hub, _| {
            hub.settings.custom.off = ["codex".to_owned()].into();
        });
        let opened = workspace.update_in(&mut window, |this, window, cx| {
            let count = this.tabs.len();
            let nowhere = StartAsk {
                folder: Some("nowhere".to_owned()),
                ..asks("Oil the gate")
            };
            let codex = StartAsk {
                agent: Some("codex".to_owned()),
                ..asks("Oil the gate")
            };
            for (asked, why) in [
                (asks(" "), "Say in prompt"),
                (asks("/clear"), "cannot begin with"),
                (nowhere, "There is no folder"),
                (codex, "Codex is not set up"),
            ] {
                let told = this.begin_conversation(&session, &asked, window, cx);
                assert!(told.unwrap_err().contains(why), "{why}");
            }
            hub.update(cx, |hub, _| hub.signed[0] = Some(SignIn::Out));
            let told = this.begin_conversation(&session, &asks("Oil the gate"), window, cx);
            assert_eq!(told.unwrap_err(), "Claude Code is not signed in");
            hub.update(cx, |hub, _| {
                hub.signed[0] = None;
                let skips = vec!["--dangerously-skip-permissions".to_owned()];
                hub.settings.agent_args.insert("claude".to_owned(), skips);
            });
            assert_eq!(
                (this.tabs.len(), hub.read(cx).state.begun.len()),
                (count, 0)
            );
            this.open(Open::Workspace(rig.at("two")), window, cx);
            let (front, shown) = (this.active(), this.shown);
            let focused = window.focused(cx);
            let there = StartAsk {
                folder: Some("../three".to_owned()),
                ..asks("Oil the gate")
            };
            let (tab, told) = this
                .begin_conversation(&session, &there, window, cx)
                .unwrap();
            let (agent, number) = tools::started_in(&told).unwrap();
            assert!(
                agent == Agent::Claude && told.contains("set to Ask first"),
                "{told}"
            );
            assert_eq!((this.active(), this.shown), (front, shown));
            assert!(window.focused(cx) == focused);
            assert_eq!(this.space_of(tab), this.space_of(own));
            let Some(View::Session(view)) = this.view(tab) else {
                panic!("a conversation opens in a tab");
            };
            assert_eq!(view.read(cx).cwd, Some(rig.at("three")));
            assert!(view.read(cx).terminal.is_some() && !view.read(cx).was_opened_by(&session, cx));
            assert!(
                this.close_opened(&session, "terminal", Some(tab), window, cx)
                    .is_err()
            );
            for more in [true, true, false] {
                let told = this.begin_conversation(&session, &asks("Oil the gate"), window, cx);
                assert_eq!(told.is_ok(), more, "{told:?}");
            }
            this.show_begun(number, window, cx);
            assert_eq!(this.active(), Some(tab));
            assert_eq!(this.tabs.len(), count + 3);
            view
        });
        let again = settings::load::<State>(&rig.paths.state).unwrap();
        assert_eq!(again.begun["gate"].others, 3);
        hub.update(&mut window, |hub, cx| {
            hub.state.begun = again.begun;
            assert!(hub.may_begin("gate").is_err());
            hub.person_wrote("gate", cx);
            assert!(hub.may_begin("gate").is_ok() && hub.state.begun.is_empty());
            let started = Begun {
                by: Some("gate".to_owned()),
                number: Some(9),
                is_unwritten: true,
                others: 0,
            };
            hub.keep_begun("hinge", started, cx);
            hub.carry_begun("hinge", "awl");
            for (from, copy) in [("hinge", "hinge-3"), ("hinge-3", "hinge-4")] {
                let copied = Copied {
                    from: from.to_owned(),
                    ..Copied::default()
                };
                hub.know_copy(copy.to_owned(), copied);
            }
            hub.save_state(cx);
            for id in ["hinge", "awl", "hinge-3", "hinge-4"] {
                assert!(hub.may_begin(id).is_err(), "{id}");
            }
            let again = settings::load::<State>(&rig.paths.state).unwrap();
            assert_eq!(again.begun, hub.state.begun);
            assert_eq!(hub.begun_as(9), Some(&"hinge".to_owned()));
            hub.person_wrote("hinge", cx);
            assert!(hub.may_begin("hinge").is_ok());
            assert_eq!(hub.begun_as(9), Some(&"hinge".to_owned()));
        });
        workspace.update_in(&mut window, |this, window, cx| {
            let sessions = this.sessions().collect::<Vec<_>>();
            for session in sessions {
                if let Some(terminal) = session.read(cx).terminal.clone() {
                    terminal.update(cx, |terminal, cx| terminal.stop(cx));
                }
            }
            this.drop_tab(own, window, cx);
        });
        drop((workspace, session, opened, hub));
        shut(&mut window);
        rig.remove();
    }

    #[gpui_kit::test]
    fn a_start_that_fails_costs_no_turn_and_leaves_no_tab(cx: &mut TestAppContext) {
        let rig = Rig::new("failing", cx);
        let state = State {
            panes: pane(vec![rig.file("one/a.md")], 0),
            folder: Some(rig.at("one")),
            ..State::default()
        };
        let (workspace, mut window) = rig.open(state, cx);
        let hub = workspace.read_with(&window, |this, _| this.hub.clone());
        install_in(&hub, &mut window);
        let program = rig.at(".local/bin").join(format!("claude{EXE_SUFFIX}"));
        let works = std::fs::read(&program).unwrap();
        let (own, session) = run(&workspace, &rig.at("one"), &mut window);
        session.update(&mut window, |session, _| {
            (session.id, session.agent) = (Some("gate".to_owned()), Some(Agent::Claude));
        });
        let begin = |window: &mut VisualTestContext, breaks: bool| {
            let started = workspace.update_in(window, |this, window, cx| {
                let started = this.start_conversation(&session, &asks("Oil the gate"), window, cx);
                let begun = this.sessions().find(|tab| *tab != session);
                let terminal = begun.and_then(|tab| tab.read(cx).terminal.clone());
                if let Some(terminal) = terminal.filter(|_| breaks) {
                    terminal.update(cx, |_, cx| {
                        cx.emit(TerminalEvent::Failed("The gate is stuck".to_owned()));
                    });
                }
                started
            });
            while !started.is_ready() {
                window.executor().advance_clock(LOOKS_AGAIN);
                window.run_until_parked();
            }
            window.foreground_executor().block_on(started)
        };
        let left = |window: &VisualTestContext| {
            let begun = hub.read_with(window, |hub, _| {
                hub.state.begun.get("gate").map_or(0, |begun| begun.others)
            });
            (
                begun,
                workspace.read_with(window, |this, _| this.tabs.len()),
            )
        };
        let before = left(&window);
        std::fs::write(&program, "no program").unwrap();
        for _ in 0..4 {
            let told = begin(&mut window, false);
            assert!(tools::started_in(&told).is_none(), "{told}");
            assert_eq!(left(&window), before, "{told}");
        }
        std::fs::write(&program, works).unwrap();
        for _ in 0..4 {
            let told = begin(&mut window, true);
            assert!(told.contains("The gate is stuck"), "{told}");
            assert_eq!(left(&window), before);
        }
        let told = begin(&mut window, false);
        assert!(tools::started_in(&told).is_some(), "{told}");
        assert_eq!(left(&window), (1, before.1 + 1));
        let begun = workspace.read_with(&window, |this, _| {
            let mut tabs = this.sessions();
            tabs.find(|tab| *tab != session).unwrap()
        });
        let terminal = begun.read_with(&window, |tab, _| tab.terminal.clone().unwrap());
        terminal.update(&mut window, |terminal, cx| terminal.stop(cx));
        window.run_until_parked();
        let waited = std::time::Instant::now();
        while left(&window).0 > 0 {
            assert!(waited.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(20));
            window.run_until_parked();
        }
        workspace.update_in(&mut window, |this, window, cx| {
            this.drop_tab(own, window, cx)
        });
        drop((workspace, session, begun, terminal, hub));
        shut(&mut window);
        rig.remove();
    }
}
