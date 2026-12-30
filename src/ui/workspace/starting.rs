use super::serving::place_of;
use super::{View, Workspace};
use crate::agents::Agent;
use crate::agents::options::{Picks, held_to, mode_name};
use crate::direct::StartAsk;
use crate::installing::SignIn;
use crate::tools;
use crate::ui::Open;
use crate::ui::saying::as_a_prompt;
use crate::ui::session::SessionTab;
use crate::wsl;
use gpui_kit::*;

const LONGEST_PROMPT: usize = 8000;

fn first_message(prompt: &str) -> Result<String, String> {
    let prompt = prompt.trim();
    if prompt.is_empty() {
        return Err("Say in prompt what the first message is".to_owned());
    }
    if prompt.starts_with(['/', '!', '@']) {
        return Err(
            "The first message cannot begin with /, ! or @. Begin it with a word".to_owned(),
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
    ) -> Result<String, String> {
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
        let folder = place_of(asked.folder.as_deref(), caller.folder(cx))?;
        let folder = folder.ok_or("Say in which folder")?;
        if !wsl::is_dir(&folder) {
            return Err(format!("There is no folder {}", wsl::shown(&folder)));
        }
        hub.can_be_told(agent, Some(&folder))?;
        if wsl::split(&folder).is_none() && hub.signed[agent as usize] == Some(SignIn::Out) {
            return Err(format!("{} is not signed in", agent.name()));
        }
        let args = hub.settings.agent_args.get(agent.key());
        let held = held_to(
            caller.mode(cx).as_deref(),
            agent,
            args.map_or(&[], Vec::as_slice),
            &folder,
            &hub.paths.home,
        );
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
        view.update(cx, |view, cx| {
            view.begin_for(&by, id);
            view.begin(None, window, cx);
        });
        self.remember(cx);
        cx.notify();
        self.hub.update(cx, |hub, cx| hub.count_begun(&by, cx));
        if let Some(problem) = view.read(cx).why_not_started() {
            return Err(problem.clone());
        }
        let started = tools::started(agent, id, &place);
        Ok(match held.and_then(|mode| mode_name(agent, mode)) {
            Some(mode) => format!(
                "{started}. Its permissions are set to {mode}, because it may do no more than you"
            ),
            None => started,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::spaces::tests::{Rig, pane, run, shut};
    use super::*;
    use crate::settings::{self, Begun, State};
    use crate::ui::session::tests::install_in;
    use gpui_kit::TestAppContext;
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
        ] {
            assert!(first_message(refused).is_err(), "{refused:?}");
        }
        for (prompt, sent) in [
            ("Oil the gate/hinge @noon!", "Oil the gate/hinge @noon!"),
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
            let mut start = |asked: &StartAsk| this.start_conversation(&session, asked, window, cx);
            assert!(
                start(&asks("Oil the gate"))
                    .unwrap_err()
                    .contains("does not know")
            );
            session.update(cx, |session, _| {
                (session.id, session.agent) = (Some("gate".to_owned()), Some(Agent::Claude));
            });
            let not_set_up = "Claude Code is not set up in Lattice".to_owned();
            let mut start = |asked: &StartAsk| this.start_conversation(&session, asked, window, cx);
            assert_eq!(start(&asks("Oil the gate")), Err(not_set_up));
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
                let told = this.start_conversation(&session, &asked, window, cx);
                assert!(told.unwrap_err().contains(why), "{why}");
            }
            hub.update(cx, |hub, _| hub.signed[0] = Some(SignIn::Out));
            let told = this.start_conversation(&session, &asks("Oil the gate"), window, cx);
            assert_eq!(told, Err("Claude Code is not signed in".to_owned()));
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
            let told = this
                .start_conversation(&session, &there, window, cx)
                .unwrap();
            let (agent, tab) = tools::started_in(&told).unwrap();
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
                let told = this.start_conversation(&session, &asks("Oil the gate"), window, cx);
                assert_eq!(told.is_ok(), more, "{told:?}");
            }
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
                tab: Some(9),
                is_unwritten: true,
                others: 0,
            };
            hub.keep_begun("hinge", started, cx);
            hub.carry_begun("hinge", "hinge-2", cx);
            for id in ["hinge", "hinge-2"] {
                assert!(hub.may_begin(id).is_err());
            }
            let again = settings::load::<State>(&rig.paths.state).unwrap();
            assert_eq!(again.begun, hub.state.begun);
            assert_eq!(hub.begun_in("gate", 9), Some(&"hinge".to_owned()));
            hub.person_wrote("hinge", cx);
            assert!(hub.may_begin("hinge").is_ok());
            assert_eq!(hub.begun_in("gate", 9), Some(&"hinge".to_owned()));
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
}
