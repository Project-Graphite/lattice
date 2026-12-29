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
    doors: Vec<(Door, Task<()>)>,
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
        if self.playwright.doors.is_empty() {
            self.open_door(0, cx);
        }
        let doors = &self.playwright.doors;
        self.playwright.sessions.retain(|key, known| {
            let is_open = *known != session && known.upgrade().is_some();
            if !is_open {
                for (door, _) in doors {
                    door.forget(key);
                }
            }
            is_open
        });
        let door = doors.first();
        if let Some(Ok((key, address))) = door.map(|(door, _)| door.key()) {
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
        let Some((port, _)) = port_and_key(address) else {
            return;
        };
        let doors = &self.playwright.doors;
        if !doors.iter().any(|(door, _)| door.port == port) {
            self.open_door(port, cx);
        }
        let mut doors = self.playwright.doors.iter();
        if let Some(key) = doors.find_map(|(door, _)| door.know(address)) {
            self.playwright.sessions.insert(key, session);
        }
    }

    fn open_door(&mut self, port: u16, cx: &mut Context<Self>) {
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
        self.playwright.doors.push((door, hears));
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::session::tests::Told;
    use gpui_kit::TestAppContext;
    use std::net::{TcpListener, TcpStream};
    use std::prelude::v1::test;

    #[gpui_kit::test]
    fn a_session_that_returns_late_finds_its_old_door(cx: &mut TestAppContext) {
        let told = Told::new("late-door", cx);
        let hub = told.hub.clone();
        let free = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = free.local_addr().unwrap().port();
        drop(free);
        let address = format!("http://127.0.0.1:{port}/quince");
        hub.update(told.cx, |hub, cx| {
            hub.open_door(0, cx);
            for _ in 0..2 {
                hub.let_playwright_back_in(WeakEntity::new_invalid(), &address, cx);
            }
            assert_eq!(hub.playwright.doors.len(), 2);
            assert!(hub.playwright.sessions.contains_key("quince"));
        });
        TcpStream::connect(("127.0.0.1", port)).unwrap();
        drop(hub);
        told.end();
    }
}
