use super::SessionTab;
use crate::agents::Agent;
use crate::direct::{Command, Connection, Event, bridge};
use crate::terminal::{Launch, Reached};
use crate::tools::Offer;
use crate::versions::program;
use gpui_kit::*;

pub struct Desk {
    connection: Connection,
    _hears: Task<()>,
}

impl SessionTab {
    pub(super) fn offer_tools(
        &mut self,
        launch: &mut Launch,
        cx: &mut Context<Self>,
    ) -> Option<Offer> {
        self.direct.desk = None;
        let hub = self.hub.read(cx);
        let is_wanted = hub.settings.live_view
            && matches!(self.agent, Some(Agent::Codex | Agent::Antigravity))
            && self.program.is_none();
        if !is_wanted {
            return None;
        }
        let (address, connection) = bridge::open(&hub.paths.data, hub.keeper.is_some()).ok()?;
        let offer = Offer::new(&program().ok()?, &address, launch.program == "wsl.exe");
        if self.agent == Some(Agent::Codex) {
            launch.args.extend(offer.for_codex());
        }
        self.noted.tools = Some(Reached {
            address,
            ..Reached::default()
        });
        self.hear_tools(connection, cx);
        Some(offer)
    }

    pub(super) fn hear_tools(&mut self, connection: Connection, cx: &mut Context<Self>) {
        let told = connection.told.clone();
        let hears = cx.spawn(async move |this, cx| {
            loop {
                let events = told.receive().await;
                let heard = this.update(cx, |this, cx| {
                    for event in events {
                        this.hear_from_tools(event, cx);
                    }
                });
                if heard.is_err() {
                    break;
                }
            }
        });
        self.direct.desk = Some(Desk {
            connection,
            _hears: hears,
        });
    }

    fn hear_from_tools(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::Meets { key, until } => {
                self.note_key(|noted| &mut noted.tools, &key, &until, cx);
            }
            Event::Sees { key, surrounding } => self.tell_surrounding(key, surrounding, cx),
            Event::Draws { key, mut said } => {
                let is_recalled = said["action"] == "recall";
                let Some(id) = &self.id else {
                    let seen = match is_recalled {
                        true => "",
                        false => "This conversation has just begun. Draw the board in a moment",
                    };
                    return self.tell_agent(Command::Seen {
                        key,
                        seen: seen.to_owned(),
                        picture: None,
                    });
                };
                said["session"] = id.as_str().into();
                self.draw_board(key, &said, cx);
            }
            _ => {}
        }
    }
}

impl Desk {
    pub fn tell(&self, command: Command) {
        self.connection.tell(command);
    }
}
