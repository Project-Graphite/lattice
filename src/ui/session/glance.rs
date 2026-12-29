use super::SessionTab;
use crate::agents::Agent;
use crate::agents::accounts;
use crate::agents::limits::Limits;
use crate::direct::Offer;
use crate::files;
use crate::setup::{Kind, Place};
use crate::theme::{corner, ink};
use crate::ui::context;
use crate::ui::controls::columns;
use crate::ui::parts::{HubExt, picks, quiet, small_button};
use crate::ui::saying::Message;
use crate::ui::scroll::Scrolls;
use crate::ui::{Open, heading, motion, segments, tokens, tool, usage};
use crate::worktime::dollars;
use crate::wsl;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::cmp::Reverse;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Glance {
    Usage,
    Context,
    Status,
}

const OWN: [(&str, &str); 12] = [
    ("usage", "Remaining plan limits"),
    ("context", "Context usage"),
    ("status", "Model, folder, account and servers"),
    ("model", "Change model"),
    ("effort", "Reasoning effort"),
    ("mcp", "MCP servers"),
    ("plugins", "Plugins"),
    ("skills", "Skills"),
    ("hooks", "Hooks"),
    ("permissions", "Actions allowed without asking"),
    ("memory", "Agent instructions"),
    ("sandbox", "Sandbox access"),
];

const PICKED: [&str; 2] = ["model", "effort"];

impl Glance {
    pub fn of(command: &str) -> Option<Self> {
        Some(match command {
            "usage" | "cost" => Self::Usage,
            "context" => Self::Context,
            "status" => Self::Status,
            _ => return None,
        })
    }
}

fn is_answered_here(command: &str) -> bool {
    Glance::of(command).is_some() || Kind::of(command).is_some() || PICKED.contains(&command)
}

pub fn with_own(
    agent: Option<Agent>,
    commands: Option<&Vec<Offer>>,
    can_pick: bool,
) -> Option<Vec<Offer>> {
    let has_own = agent.is_some_and(|agent| agent != Agent::Claude);
    if commands.is_none() && !has_own {
        return None;
    }
    let commands = commands.into_iter().flatten();
    let is_open = |name: &str| can_pick || !PICKED.contains(&name);
    let own = OWN.iter().filter(|(name, _)| has_own && is_open(name));
    let own = own.filter(|(name, _)| commands.clone().all(|known| known.key != *name));
    let own = own.map(|(name, about)| Offer {
        key: (*name).to_owned(),
        name: format!("/{name}"),
        about: (*about).to_owned(),
        opens_terminal: false,
    });
    let own = own.collect::<Vec<_>>();
    let known = commands.map(|command| Offer {
        opens_terminal: command.opens_terminal && !is_answered_here(&command.key),
        ..command.clone()
    });
    Some(known.chain(own).collect())
}

pub fn standing(state: &str) -> &'static str {
    match state {
        "connected" => "Connected",
        "pending" => "Connecting",
        "failed" => "Did not connect",
        "needs-auth" => "Sign-in required",
        "disabled" => "Off",
        _ => "",
    }
}

fn shares(fills: &[(String, u64)]) -> Vec<(String, String)> {
    let all = fills.iter().map(|(_, count)| count).sum::<u64>();
    let mut fills = fills.iter().collect::<Vec<_>>();
    fills.sort_by_key(|(_, count)| Reverse(*count));
    let shares = fills.into_iter().map(|(name, count)| {
        let share = match (count * 100 + all / 2).checked_div(all) {
            Some(share) if share > 0 => format!(" · {share}%"),
            _ => String::new(),
        };
        (name.clone(), tokens(*count) + &share)
    });
    shares.collect()
}

fn named(server: &str) -> String {
    let own = server.strip_prefix("plugin:");
    match own.and_then(|own| own.split_once(':')) {
        Some((plugin, name)) => format!("{name}, from {plugin}"),
        None => server.to_owned(),
    }
}

fn facts(id: &'static str, rows: Vec<(String, String)>, cx: &App) -> impl IntoElement {
    let rows = rows.into_iter().map(|(name, value)| {
        h_flex()
            .gap_3()
            .child(div().flex_shrink_0().text_color(ink(cx).muted).child(name))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_right()
                    .child(value),
            )
    });
    columns(id, 280., size(px(40.), px(6.)), rows)
}

impl SessionTab {
    pub(super) fn glance_at(&mut self, glance: Glance, cx: &mut Context<Self>) {
        self.direct.glance = Some(glance);
        self.look_for_glance();
        cx.notify();
    }

    pub(super) fn look_for_glance(&mut self) {
        if matches!(self.direct.glance, Some(Glance::Context | Glance::Status)) {
            self.look();
        }
    }

    pub(super) fn turn_glance(&mut self, glance: Glance, cx: &mut Context<Self>) {
        if self.direct.glance == Some(glance) {
            self.direct.glance = None;
            cx.notify();
        } else {
            self.glance_at(glance, cx);
        }
    }

    pub(super) fn answer_here(
        &mut self,
        message: &Message,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let is_bare = message.pictures.is_empty() && message.pieces.is_empty();
        let command = message.text.strip_prefix('/').filter(|_| is_bare);
        let mut commands = self.direct.offers.commands.iter().flatten();
        let Some(command) = command
            .filter(|command| commands.all(|known| known.key != *command || known.opens_terminal))
        else {
            return false;
        };
        if let Some(glance) = Glance::of(command) {
            self.glance_at(glance, cx);
        } else if let Some(kind) = Kind::of(command).filter(|kind| self.has(*kind)) {
            self.open_setup(kind, cx);
        } else if !self
            .composer
            .update(cx, |composer, cx| composer.open_list(command, window, cx))
        {
            return false;
        }
        self.clear_box(window, cx);
        true
    }

    fn has(&self, kind: Kind) -> bool {
        kind != Kind::Styles || self.agent != Some(Agent::Antigravity)
    }

    fn open_setup(&self, kind: Kind, cx: &mut Context<Self>) {
        let Some(agent) = self.agent else {
            return;
        };
        let home = self.hub.read(cx).paths.home.clone();
        let named = self.account_name(cx).filter(|_| agent == Agent::Claude);
        let accounts = accounts::claude(&home).into_iter();
        let mut accounts = accounts.filter(|account| account.name.is_some());
        let running = accounts.find(|account| account.name == named);
        let place = Place {
            agent,
            folder: self.cwd.clone().unwrap_or(home.clone()),
            account: self.account.clone().or_else(|| Some(running?.folder)),
            home,
        };
        let session = self.id.clone();
        self.hub.open(
            Open::Setup {
                place,
                kind,
                session,
            },
            cx,
        );
    }

    fn account_name(&self, cx: &App) -> Option<String> {
        let chosen = self.account.as_deref().map(files::name);
        chosen
            .or_else(|| self.live(cx)?.account.clone())
            .or_else(|| wsl::split(self.cwd.as_deref()?).map(|(distro, _)| distro))
    }

    pub(super) fn plan(&self, cx: &App) -> Option<Limits> {
        let account = self.account_name(cx);
        self.hub.read(cx).plan_of(self.agent?, account.as_deref())
    }

    fn usage(&self, cx: &App) -> Div {
        let plan = self.plan(cx);
        let unknown = plan.is_none().then(|| {
            let words = "Remaining plan limits unavailable";
            quiet(12.5, words, cx)
        });
        let cost = self.cost(cx).map(|cost| {
            let cost = ("This session at list price".to_owned(), dollars(cost));
            facts("glance-cost", vec![cost], cx)
        });
        v_flex()
            .gap_3()
            .children(unknown)
            .children(usage::limits(plan.into_iter().collect(), cx))
            .children(cost)
    }

    fn filling(&self, cx: &mut Context<Self>) -> Div {
        let Some(fill) = self.fill(cx) else {
            return quiet(12.5, "No context yet", cx);
        };
        let kinds = shares(&self.direct.fills);
        let kinds = Some(kinds).filter(|kinds| !kinds.is_empty());
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .gap_3()
                    .child(div().flex_1().child(fill.words()))
                    .children(self.compact(cx)),
            )
            .children(fill.percent().map(|full| context::bar(fill, full, cx)))
            .children(kinds.map(|kinds| facts("glance-context", kinds, cx)))
    }

    fn whole_status(&self, cx: &App) -> Div {
        let hub = self.hub.read(cx);
        let branch = self.live(cx).and_then(|live| live.branch.clone());
        let branch = branch.or_else(|| self.record(cx)?.branch.clone());
        let own = [
            ("Folder", self.cwd.as_deref().map(|cwd| hub.short(cwd))),
            ("Branch", branch),
            ("Account", self.account_name(cx)),
            ("Session", self.id.clone()),
        ];
        let own = own
            .into_iter()
            .filter_map(|(name, value)| Some((name.to_owned(), value?)));
        let picked = self.composer.read(cx).picked().into_iter();
        let picked = picked.map(|(name, value)| (name.to_owned(), value));
        let servers = self.direct.servers.iter();
        let servers = servers.map(|(name, state)| (named(name), standing(state).to_owned()));
        let servers = Some(servers.collect::<Vec<_>>()).filter(|servers| !servers.is_empty());
        v_flex()
            .gap_3()
            .child(facts("glance-status", picked.chain(own).collect(), cx))
            .children(servers.map(|servers| {
                v_flex()
                    .gap_1p5()
                    .child(heading(Kind::Servers.name(), cx))
                    .child(facts("glance-servers", servers, cx))
            }))
    }

    pub(super) fn glance(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
        let is_open = self.direct.glance.is_some() && self.agent.is_some();
        if is_open {
            self.glanced = self.direct.glance;
        }
        let card = self.glanced.zip(self.agent);
        let card = card.map(|(glance, agent)| self.glance_card(glance, agent, cx))?;
        let shown = motion::while_here(
            "glance",
            is_open,
            || card.when(is_open, |card| card.occlude()),
            window,
            cx,
        );
        if shown.is_none() {
            self.glanced = None;
        }
        Some(
            v_flex()
                .absolute()
                .bottom_2()
                .left_4()
                .right_4()
                .max_h_full()
                .child(shown?.min_h_0()),
        )
    }

    fn glance_card(&self, glance: Glance, agent: Agent, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let inside = match glance {
            Glance::Usage => self.usage(cx),
            Glance::Context => self.filling(cx),
            Glance::Status => self.whole_status(cx),
        };
        let kinds = [
            ("Usage", Glance::Usage),
            ("Context", Glance::Context),
            ("Status", Glance::Status),
        ];
        let settings = small_button("glance-settings", format!("{} settings", agent.name()))
            .ghost()
            .on_click(cx.listener(|this, _, _, cx| this.open_setup(Kind::Account, cx)));
        v_flex()
            .p_3()
            .gap_3()
            .rounded(corner(10.))
            .border_1()
            .border_color(ink.outline_strong)
            .bg(ink.surface)
            .shadow_md()
            .text_size(px(12.5))
            .child(
                h_flex()
                    .gap_1()
                    .child(segments(
                        &kinds,
                        glance,
                        cx,
                        picks(cx, |this, glance, cx| this.glance_at(glance, cx)),
                    ))
                    .child(div().flex_1())
                    .child(settings)
                    .child(
                        tool("glance-close", IconName::Close, "Close (Esc)").on_click(cx.listener(
                            |this, _, _, cx| {
                                this.direct.glance = None;
                                cx.notify();
                            },
                        )),
                    ),
            )
            .child(
                div()
                    .id("glance-inside")
                    .min_h_0()
                    .scrolls()
                    .in_the_edge()
                    .child(inside),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::steps::Ending;
    use crate::direct::{Event, Offers, Status};
    use crate::terminal::Terminal;
    use crate::ui::HubEvent;
    use crate::ui::saying::tests::echoing;
    use crate::ui::session::link::tests::Wire;
    use crate::ui::session::tests::Told;
    use gpui_kit::TestAppContext;
    use std::cell::RefCell;
    use std::prelude::v1::test;
    use std::rc::Rc;

    fn offer(key: &str, opens_terminal: bool) -> Offer {
        Offer {
            key: key.to_owned(),
            name: format!("/{key}"),
            about: String::new(),
            opens_terminal,
        }
    }

    #[test]
    fn the_list_of_commands_names_what_lattice_answers() {
        let known = vec![offer("status", true), offer("doctor", true)];
        let claude = with_own(Some(Agent::Claude), Some(&known), true).unwrap();
        let terminal = claude.iter().map(|command| command.opens_terminal);
        assert_eq!(terminal.collect::<Vec<_>>(), [false, true]);
        let codex = |can_pick| with_own(Some(Agent::Codex), Some(&known), can_pick).unwrap();
        assert_eq!(codex(true).len(), OWN.len() + 1);
        assert_eq!(codex(false).len(), OWN.len() + 1 - PICKED.len());
        assert!(with_own(Some(Agent::Claude), None, true).is_none());
        assert!(OWN.iter().all(|(command, _)| is_answered_here(command)));
    }

    #[test]
    fn the_largest_part_of_the_context_comes_first() {
        let fills = [("Files", 12), ("Skills", 900), ("Messages", 2_100)];
        let fills = fills.map(|(name, count)| (name.to_owned(), count));
        let shown = shares(&fills).into_iter();
        let shown = shown.map(|(name, share)| format!("{name} {share}"));
        assert_eq!(
            shown.collect::<Vec<_>>(),
            ["Messages 2.1K · 70%", "Skills 900 · 30%", "Files 12"]
        );
        assert_eq!(shares(&[("Files".to_owned(), 0)])[0].1, "0");
        assert_eq!(named("plugin:gates:latch"), "latch, from gates");
        assert_eq!(named("garden"), "garden");
    }

    #[gpui_kit::test]
    fn a_command_that_only_shows_something_is_answered_in_the_conversation(
        cx: &mut TestAppContext,
    ) {
        let mut told = Told::new("glance", cx);
        let terminal = told.cx.update(|_, cx| {
            let settings = told.hub.read(cx).settings.clone();
            Terminal::open(echoing(), &settings, cx).unwrap()
        });
        let wire = Wire::new(&mut told, Some(terminal.clone()));
        let offers = Offers {
            commands: Some(vec![offer("context", true), offer("status", false)]),
            ..Offers::default()
        };
        wire.say(&mut told, [Event::Ready, Event::Offers(offers)]);
        wire.tab.update(told.cx, |tab, _| tab.reading = true);
        let glance = |told: &mut Told| wire.tab.read_with(told.cx, |tab, _| tab.direct.glance);

        wire.send(&mut told, "/context");
        assert_eq!(glance(&mut told), Some(Glance::Context));
        assert_eq!((wire.looked(), &*wire.written(&mut told)), (1, ""));
        let fills = Event::Fills(vec![
            ("Messages".to_owned(), 300),
            ("Skills".to_owned(), 100),
        ]);
        let used = Status {
            used: Some(400),
            window: Some(1_000),
            ..Status::default()
        };
        wire.say(
            &mut told,
            [fills, Event::Status(used), Event::Over(Ending::Done)],
        );
        assert_eq!(wire.looked(), 2);
        wire.tab.read_with(told.cx, |tab, cx| {
            assert_eq!(tab.fill(cx).and_then(|fill| fill.percent()), Some(40));
            assert_eq!(tab.direct.fills.len(), 2);
        });
        told.cx
            .update(|window, cx| wire.tab.update(cx, |tab, cx| tab.focus(window, cx)));
        told.cx.simulate_keystrokes("escape");
        assert_eq!(glance(&mut told), None);
        wire.send(&mut told, "/usage");
        assert_eq!(glance(&mut told), Some(Glance::Usage));
        assert_eq!(wire.looked(), 2, "Lattice knows the plan itself");

        let opened = Rc::<RefCell<Vec<_>>>::default();
        let heard = opened.clone();
        let _hearing = told.cx.update(|_, cx| {
            cx.subscribe(&told.hub, move |_, event, _| {
                if let HubEvent::Open(Open::Setup { kind, session, .. }) = event {
                    heard.borrow_mut().push((*kind, session.clone()));
                }
            })
        });
        wire.send(&mut told, "/mcp");
        assert_eq!(
            opened.borrow()[..],
            [(Kind::Servers, Some("gate".to_owned()))]
        );
        assert_eq!(wire.written(&mut told), "");

        for own in ["/status", "/context now", "/doctor", "Usage"] {
            let is_answered = told.cx.update(|window, cx| {
                wire.tab.update(cx, |tab, cx| {
                    let message = Message::new(own.to_owned(), Vec::new());
                    tab.answer_here(&message, window, cx)
                })
            });
            assert!(!is_answered, "{own} is for Claude Code");
        }
        terminal.update(told.cx, |terminal, cx| terminal.stop(cx));
        drop((wire, terminal));
        told.end();
    }
}
