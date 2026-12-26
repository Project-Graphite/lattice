use super::parts::afterwards;
use super::{Hub, HubEvent};
use crate::agents::background::Job;
use crate::agents::{Agent, SessionRecord, launch};
use crate::direct::order::{self, Order};
use crate::live::Live;
use crate::settings::Named;
use crate::terminal::Launch;
use crate::wsl;
use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::*;
use serde_json::json;
use std::collections::{BTreeMap, HashSet};

pub(super) fn rename_entry<T: 'static>(
    this: &Entity<T>,
    run: impl Fn(&mut T, &mut Window, &mut Context<T>) + Clone + 'static,
) -> PopupMenuItem {
    afterwards(this, "Rename…", IconName::SquarePen, run)
}

impl Hub {
    pub(super) fn rename(&mut self, id: &str, typed: &str, cx: &mut Context<Self>) {
        let Some(session) = self.session(id).cloned() else {
            return;
        };
        let kept = self.state.names.get(id);
        let theirs = kept.map_or(&session.title, |kept| &kept.theirs).clone();
        let words = typed.split(|letter: char| letter.is_whitespace() || letter.is_control());
        let words = words.filter(|word| !word.is_empty());
        let mut name = words.collect::<Vec<_>>().join(" ");
        if name.is_empty() {
            let own = session.tally.own_title.as_ref();
            name.clone_from(own.unwrap_or(&theirs));
        }
        if name == session.title {
            return;
        }
        if name == theirs {
            self.state.names.remove(id);
        } else {
            let name = name.clone();
            let named = Named { name, theirs };
            self.state.names.insert(id.to_owned(), named);
        }
        self.save_state(cx);
        let known = self.index.sessions.iter_mut();
        for known in known.filter(|known| known.id == id) {
            known.title.clone_from(&name);
        }
        let live = self.live.sessions.iter_mut().chain(&mut self.live.hidden);
        for live in live.filter(|live| live.id == id) {
            live.title.clone_from(&name);
        }
        match session.agent {
            Agent::Claude => cx.emit(HubEvent::Named(id.to_owned(), name)),
            Agent::Codex if !self.is_in_codex_archive(&session) => self.tell_codex(
                vec![session],
                None,
                BTreeMap::from([(id.to_owned(), name)]),
                "Lattice keeps the name, but Codex did not take it",
                cx,
            ),
            _ => {}
        }
        self.publish(cx);
        cx.notify();
    }

    pub(super) fn keep_names(&mut self, cx: &mut Context<Self>) {
        let copied = self.state.names.keys().filter(|id| self.has_copies(id));
        let copied = copied.cloned().collect::<HashSet<_>>();
        let names = &mut self.state.names;
        let before = names.len();
        for session in &mut self.index.sessions {
            let Some(kept) = names.get(&session.id) else {
                continue;
            };
            let is_named_again = session.tally.own_title.is_some()
                && session.title != kept.theirs
                && !self.to_codex.has(&session.id);
            let is_settled = session.title == kept.name || is_named_again;
            if is_settled && !copied.contains(&session.id) {
                names.remove(&session.id);
            } else {
                session.title.clone_from(&kept.name);
            }
        }
        if names.len() < before {
            self.save_state(cx);
        }
        let mut live = std::mem::take(&mut self.live);
        self.show_names(&mut live);
        self.live = live;
    }

    pub(super) fn chosen_name(&self, id: &str) -> Option<&String> {
        self.session(id)
            .filter(|session| {
                session.tally.own_title.is_some() || self.state.names.contains_key(id)
            })
            .map(|session| &session.title)
    }

    pub(super) fn job_name<'a>(&'a self, job: &'a Job) -> &'a String {
        let kept = self.state.names.get(&job.session_id);
        kept.map_or(&job.name, |kept| &kept.name)
    }

    pub(super) fn show_names(&self, live: &mut Live) {
        for session in live.sessions.iter_mut().chain(&mut live.hidden) {
            if let Some(name) = self.chosen_name(&session.id) {
                session.title.clone_from(name);
            }
        }
    }

    pub(super) fn give_name(&self, id: &str, launch: &mut Launch) {
        let is_claude = |session: &SessionRecord| session.agent == Agent::Claude;
        if let Some(kept) = self.state.names.get(id)
            && self.session(id).is_some_and(is_claude)
            && self.job(id).is_none()
        {
            launch::give_name(launch, kept.name.clone());
        }
    }

    pub(super) fn is_in_codex_archive(&self, session: &SessionRecord) -> bool {
        let asked = self.to_codex.archives(&session.id);
        asked.unwrap_or(session.archived)
    }

    fn within_reach(
        &mut self,
        mut sessions: Vec<SessionRecord>,
        archives: Option<bool>,
        cx: &mut Context<Self>,
    ) -> Vec<SessionRecord> {
        let asked = sessions.len();
        sessions.retain(|session| !self.has_copies(&session.id));
        let alone = sessions.len();
        if alone < asked {
            self.fail(
                "Codex was not told about a session that it has more than one copy of",
                cx,
            );
        }
        sessions.retain(|session| archives != Some(true) || !self.is_open(session, cx));
        if sessions.len() < alone {
            self.fail(
                "Archived in Lattice only. Codex can archive a session only while it is closed",
                cx,
            );
        }
        sessions
    }

    fn codex_took(
        &mut self,
        sessions: &[SessionRecord],
        archives: Option<bool>,
        names: &BTreeMap<String, String>,
        cx: &mut Context<Self>,
    ) {
        let told = sessions.iter().map(|session| &session.id);
        let told = told.collect::<HashSet<_>>();
        for session in &mut self.index.sessions {
            if told.contains(&session.id) {
                session.archived = archives.unwrap_or(session.archived);
            }
        }
        let mut is_newer_name_waiting = false;
        for (id, name) in names {
            if let Some(kept) = self.state.names.get_mut(id)
                && told.contains(id)
                && kept.name != *name
            {
                kept.theirs.clone_from(name);
                is_newer_name_waiting = true;
            }
        }
        if is_newer_name_waiting {
            self.save_state(cx);
        }
        cx.notify();
    }

    pub(super) fn tell_codex(
        &mut self,
        sessions: Vec<SessionRecord>,
        archives: Option<bool>,
        names: BTreeMap<String, String>,
        refused: &'static str,
        cx: &mut Context<Self>,
    ) {
        let sessions = self.within_reach(sessions, archives, cx);
        if sessions.is_empty() {
            return;
        }
        let home = self.paths.home.clone();
        let count = sessions.len();
        let asked = sessions
            .iter()
            .map(|session| (session.id.clone(), archives));
        self.to_codex.asked.extend(asked);
        let before = self.to_codex.last.take();
        self.to_codex.last = Some(cx.spawn(async move |this, cx| {
            if let Some(before) = before {
                before.await;
            }
            let sessions = this.update(cx, |this, cx| this.within_reach(sessions, archives, cx));
            let Ok(sessions) = sessions else {
                return;
            };
            let mut places = BTreeMap::<_, Vec<Order>>::new();
            for session in &sessions {
                let id = &session.id;
                let filed = archives.map(|is_archived| {
                    let order = if is_archived {
                        "thread/archive"
                    } else {
                        "thread/unarchive"
                    };
                    (order, json!({"threadId": id}))
                });
                let named = names.get(id);
                let named =
                    named.map(|name| ("thread/name/set", json!({"threadId": id, "name": name})));
                let distro = wsl::split(&session.transcript);
                let place = distro.map_or_else(|| home.clone(), |(name, _)| wsl::unc(&name, "/"));
                let orders = places.entry(place).or_default();
                orders.extend(filed.into_iter().chain(named));
            }
            let mut told = Ok(());
            for (place, orders) in places {
                let home = home.clone();
                let server = vec!["app-server".to_owned()];
                let telling = cx.background_spawn(async move {
                    let launch = launch::call(Agent::Codex, server, Some(place), &home)?;
                    order::carry_out(launch, orders).await
                });
                told = told.and(telling.await);
            }
            this.update(cx, |this, cx| {
                this.to_codex.asked.drain(..count);
                match told {
                    Ok(()) => this.codex_took(&sessions, archives, &names, cx),
                    Err(problem) => this.fail(format!("{refused}: {problem}"), cx),
                }
                this.indexer.refresh();
                wsl::nudge();
            })
            .ok();
        }));
    }
}

#[derive(Default)]
pub(super) struct ToCodex {
    asked: Vec<(String, Option<bool>)>,
    last: Option<Task<()>>,
}

impl ToCodex {
    fn has(&self, id: &str) -> bool {
        self.asked.iter().any(|(asked, _)| asked == id)
    }

    fn archives(&self, id: &str) -> Option<bool> {
        let mut asked = self.asked.iter().rev().filter(|(asked, _)| asked == id);
        asked.find_map(|(_, archives)| *archives)
    }
}

pub(super) struct Naming {
    pub id: String,
    input: Entity<InputState>,
    _typed: Subscription,
}

impl Naming {
    pub fn new<T: 'static>(
        hub: &Entity<Hub>,
        id: String,
        done: impl Fn(&mut T, bool, &mut Window, &mut Context<T>) + 'static,
        window: &mut Window,
        cx: &mut Context<T>,
    ) -> Option<Self> {
        let session = hub.read(cx).session(&id)?;
        let title = session.title.clone();
        let kept = hub.read(cx).state.names.get(&id);
        let theirs = kept.map_or(&title, |kept| &kept.theirs);
        let own = session.tally.own_title.as_ref().unwrap_or(theirs).clone();
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(own)
                .default_value(title.clone())
        });
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.set_selected_range(0..title.len(), cx);
        });
        let (hub, named) = (hub.clone(), id.clone());
        let typed = cx.subscribe_in(&input, window, move |this, input, event, window, cx| {
            let is_entered = matches!(event, InputEvent::PressEnter { .. });
            if is_entered || matches!(event, InputEvent::Blur) {
                let typed = input.read(cx).value();
                hub.update(cx, |hub, cx| hub.rename(&named, &typed, cx));
                done(this, is_entered, window, cx);
            }
        });
        Some(Self {
            id,
            input,
            _typed: typed,
        })
    }

    pub fn field<T: 'static>(
        &self,
        done: impl Fn(&mut T, bool, &mut Window, &mut Context<T>) + 'static,
        cx: &Context<T>,
    ) -> Div {
        div()
            .flex_1()
            .min_w_0()
            .capture_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    done(this, true, window, cx);
                }
            }))
            .child(Input::new(&self.input).xsmall())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::session::tests::Told;
    use gpui_kit::TestAppContext;
    use std::cell::RefCell;
    use std::prelude::v1::test;
    use std::rc::Rc;

    #[gpui_kit::test]
    fn what_codex_was_asked_counts_until_it_has_answered(cx: &mut TestAppContext) {
        let told = Told::new("asked-of-codex", cx);
        let hub = told.hub.clone();
        hub.update(told.cx, |hub, cx| {
            let named = Named {
                name: "The near gate".to_owned(),
                theirs: "The gate".to_owned(),
            };
            hub.state.names.insert("gate".to_owned(), named);
            hub.state.archived.insert("gate".to_owned());
            let session = &mut hub.index.sessions[0];
            session.title = "The far gate".to_owned();
            session.tally.own_title = Some("The gate".to_owned());
            let shown = hub.index.sessions.clone();

            hub.to_codex.asked = vec![("gate".to_owned(), Some(true)), ("gate".to_owned(), None)];
            assert!(hub.is_in_codex_archive(&shown[0]));
            hub.keep_names(cx);
            hub.leave_archive_to_codex(cx);
            assert_eq!(hub.session("gate").unwrap().title, "The near gate");
            assert!(hub.state.archived.contains("gate"));

            hub.to_codex.asked.clear();
            hub.index.sessions = shown;
            hub.index.sessions[0].archived = true;
            hub.keep_names(cx);
            hub.leave_archive_to_codex(cx);
            assert_eq!(hub.session("gate").unwrap().title, "The far gate");
            assert!(hub.state.names.is_empty());
            assert!(hub.state.archived.is_empty());
        });
        drop(hub);
        told.end();
    }

    #[gpui_kit::test]
    fn the_last_name_is_kept_when_codex_took_only_the_one_before(cx: &mut TestAppContext) {
        let told = Told::new("last-name", cx);
        let hub = told.hub.clone();
        hub.update(told.cx, |hub, cx| {
            let waits = cx.spawn(async |_, _| std::future::pending().await);
            hub.to_codex.last = Some(waits);
            let session = &mut hub.index.sessions[0];
            session.agent = Agent::Codex;
            let mut shown = session.clone();
            hub.rename("gate", "The near gate", cx);
            hub.rename("gate", "The far gate", cx);

            let names = BTreeMap::from([("gate".to_owned(), "The near gate".to_owned())]);
            hub.codex_took(&[shown.clone()], None, &names, cx);
            hub.to_codex.asked.clear();
            shown.tally.own_title = Some(shown.title.clone());
            shown.title = "The near gate".to_owned();
            hub.index.sessions = vec![shown.clone()];
            hub.keep_names(cx);
            assert_eq!(hub.session("gate").unwrap().title, "The far gate");

            shown.title = "The old gate".to_owned();
            hub.index.sessions = vec![shown];
            hub.keep_names(cx);
            assert_eq!(hub.session("gate").unwrap().title, "The old gate");
        });
        drop(hub);
        told.end();
    }

    #[gpui_kit::test]
    fn a_name_stays_on_every_copy_of_a_session(cx: &mut TestAppContext) {
        let told = Told::new("copied-name", cx);
        let hub = told.hub.clone();
        hub.update(told.cx, |hub, cx| {
            let session = &mut hub.index.sessions[0];
            session.agent = Agent::Codex;
            let mut copy = session.clone();
            copy.tally.own_title = Some(copy.title.clone());
            copy.title = "The old gate".to_owned();
            let copies = [session.clone(), copy];
            hub.index.sessions = copies.to_vec();
            hub.rename("gate", "The far gate", cx);
            assert!(hub.to_codex.asked.is_empty());
            for _ in 0..3 {
                let mut titles = hub.index.sessions.iter().map(|session| &session.title);
                assert!(titles.all(|title| title == "The far gate"));
                hub.index.sessions = copies.to_vec();
                hub.keep_names(cx);
            }
        });
        drop(hub);
        told.end();
    }

    #[gpui_kit::test]
    fn a_name_is_kept_until_the_agent_shows_it_too_and_gives_way_to_a_newer_one(
        cx: &mut TestAppContext,
    ) {
        let told = Told::new("names", cx);
        let hub = told.hub.clone();
        let named = Rc::new(RefCell::new(Vec::new()));
        let _heard = told.cx.update(|_, cx| {
            let named = named.clone();
            cx.subscribe(&hub, move |_, event: &HubEvent, _| {
                if let HubEvent::Named(id, name) = event {
                    named.borrow_mut().push(format!("{id}: {name}"));
                }
            })
        });
        hub.update(told.cx, |hub, cx| {
            let saved = hub.index.sessions.clone();
            let own = saved[0].title.clone();
            let title = |hub: &Hub| hub.session("gate").unwrap().title.clone();
            let mut launch = Launch::default();

            hub.rename("gate", "  The far\tgate\u{1b} ", cx);
            assert_eq!(title(hub), "The far gate");
            hub.give_name("gate", &mut launch);
            assert_eq!(launch.args, ["--name", "The far gate"]);

            hub.index.sessions.clone_from(&saved);
            hub.keep_names(cx);
            assert_eq!(title(hub), "The far gate");
            hub.rename("gate", "", cx);
            assert_eq!(title(hub), own);
            assert!(hub.state.names.is_empty());

            hub.rename("gate", "The far gate", cx);
            let mut taken = saved.clone();
            taken[0].title = "The far gate".to_owned();
            taken[0].tally.own_title = Some(own.clone());
            hub.index.sessions.clone_from(&taken);
            hub.keep_names(cx);
            assert!(hub.state.names.is_empty());

            hub.rename("gate", "The near gate", cx);
            hub.index.sessions.clone_from(&taken);
            hub.keep_names(cx);
            assert_eq!(title(hub), "The near gate");
            taken[0].title = "The old gate".to_owned();
            hub.index.sessions.clone_from(&taken);
            hub.keep_names(cx);
            assert_eq!(title(hub), "The old gate");
            assert!(hub.state.names.is_empty());
            hub.rename("gate", "", cx);
            assert_eq!(title(hub), own);
        });
        told.cx.run_until_parked();
        let named = named.take();
        assert_eq!(named.len(), 5);
        assert_eq!(named[0], "gate: The far gate");
        drop(hub);
        told.end();
    }
}
