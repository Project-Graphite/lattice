use super::Hub;
use super::session::SessionTab;
use super::windows::Screen;
use crate::engine;
use crate::playwright::{Door, VARIABLE, Wish, port_and_key};
use crate::terminal::Launch;
use crate::wsl;
use gpui_kit::*;
use std::collections::HashMap;
use std::env;

#[derive(Default)]
pub struct Playwright {
    door: Option<(Door, Task<()>)>,
    sessions: HashMap<String, WeakEntity<SessionTab>>,
}

impl Hub {
    pub fn screen_of(&self, tab: &Entity<SessionTab>, cx: &App) -> Option<&Screen> {
        self.screens.all().iter().find(|screen| {
            let workspace = screen.workspace.upgrade();
            workspace.is_some_and(|workspace| workspace.read(cx).has(tab))
        })
    }

    pub fn let_playwright_in(
        &mut self,
        session: WeakEntity<SessionTab>,
        launch: &mut Launch,
        cx: &mut Context<Self>,
    ) {
        let is_wanted = engine::TAKES_PLAYWRIGHT
            && self.settings.playwright_in_tabs
            && self.settings.custom.on("web")
            && env::var_os(VARIABLE).is_none()
            && launch.cwd.as_deref().and_then(wsl::split).is_none();
        if !is_wanted {
            return;
        }
        self.open_door(0, cx);
        let Some((door, _)) = &self.playwright.door else {
            return;
        };
        self.playwright.sessions.retain(|key, known| {
            let is_open = *known != session && known.upgrade().is_some();
            if !is_open {
                door.forget(key);
            }
            is_open
        });
        if let Ok((key, address)) = door.key() {
            self.playwright.sessions.insert(key, session);
            launch.env.insert(VARIABLE.to_owned(), address);
        }
    }

    pub fn let_playwright_back_in(
        &mut self,
        session: WeakEntity<SessionTab>,
        address: &str,
        cx: &mut Context<Self>,
    ) {
        if let Some((port, _)) = port_and_key(address) {
            self.open_door(port, cx);
        }
        let door = self.playwright.door.as_ref();
        if let Some(key) = door.and_then(|(door, _)| door.know(address)) {
            self.playwright.sessions.insert(key, session);
        }
    }

    fn open_door(&mut self, port: u16, cx: &mut Context<Self>) {
        if self.playwright.door.is_none() {
            let Ok(door) = Door::open(port) else {
                return;
            };
            let wishes = door.wishes.clone();
            let hears = cx.spawn(async move |this, cx| {
                loop {
                    let heard = wishes.receive().await;
                    let granted = this.update(cx, |hub, cx| {
                        for wish in heard {
                            hub.grant(wish, cx);
                        }
                    });
                    if granted.is_err() {
                        break;
                    }
                }
            });
            self.playwright.door = Some((door, hears));
        }
    }

    fn grant(&mut self, wish: Wish, cx: &mut Context<Self>) {
        match wish {
            Wish::Open { key, url, opened } => {
                let tab = self.playwright.sessions.get(&key);
                let tab = tab.and_then(WeakEntity::upgrade);
                let screen = tab.as_ref().and_then(|tab| self.screen_of(tab, cx));
                let Some((tab, screen)) = tab.as_ref().zip(screen) else {
                    let problem = "The tab of this conversation is closed in Lattice";
                    let _ = opened.send(Err(problem.to_owned()));
                    return;
                };
                let tab = tab.clone();
                screen.update(cx, move |workspace, window, cx| {
                    let page = workspace.lend_page(&tab, url, window, cx);
                    cx.background_spawn(async move {
                        let _ = opened.send(page.await);
                    })
                    .detach();
                });
            }
            Wish::Close { target, closed } => {
                let found = self.screens.all().iter().find_map(|screen| {
                    let workspace = screen.workspace.upgrade()?;
                    Some((screen, workspace.read(cx).lent_page(&target, cx)?))
                });
                let Some((screen, tab)) = found else {
                    let _ = closed.send(false);
                    return;
                };
                screen.update(cx, move |workspace, window, cx| {
                    workspace.drop_tab(tab, window, cx);
                    let _ = closed.send(true);
                });
            }
            Wish::Left { key } => {
                let Some(session) = self.playwright.sessions.get(&key) else {
                    return;
                };
                for screen in self.screens.all() {
                    let session = session.clone();
                    screen.update(cx, move |workspace, window, cx| {
                        workspace.take_back(&session, window, cx);
                    });
                }
            }
        }
    }
}
