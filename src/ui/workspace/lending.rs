use super::saved::SavedSpace;
use super::{View, Workspace};
use crate::docks::Docks;
use crate::playwright::Page;
use crate::ui::session::SessionTab;
use crate::ui::web::{Driven, START, WebTab};
use gpui_kit::*;

const NAME: &str = "Playwright";

impl Workspace {
    fn lent<'a>(
        &'a self,
        cx: &'a App,
    ) -> impl Iterator<Item = (u64, &'a Entity<WebTab>, &'a Driven)> {
        self.tabs.iter().filter_map(|tab| match &tab.view {
            View::Web(view) => Some((tab.id, view, view.read(cx).driven.as_ref()?)),
            _ => None,
        })
    }

    pub fn lent_page(&self, target: &str, cx: &App) -> Option<u64> {
        let mut lent = self.lent(cx);
        let found = lent.find(|(.., driven)| driven.target.as_deref() == Some(target));
        found.map(|(id, ..)| id)
    }

    pub fn lend_page(
        &mut self,
        session: &Entity<SessionTab>,
        url: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Task<Result<Page, String>> {
        let first = self
            .lent(cx)
            .find(|(.., driven)| driven.session == session.downgrade())
            .map(|(_, view, _)| view.clone());
        let page = match first.filter(|_| url.is_none()) {
            Some(page) => page,
            None => match self.open_lent(session, url, window, cx) {
                Ok(page) => page,
                Err(problem) => return Task::ready(Err(problem)),
            },
        };
        page.update(cx, |page, cx| page.lend(window, cx))
    }

    fn open_lent(
        &mut self,
        session: &Entity<SessionTab>,
        url: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Entity<WebTab>, String> {
        let own = self.tab_of_session(session);
        let own = own.ok_or("The tab of this conversation is closed in Lattice")?;
        let lead = self.lead_of(self.space_of(own).unwrap_or(self.shown));
        let lead_id = self.spaces[lead].id;
        let known = self
            .lent(cx)
            .find(|(.., driven)| driven.session == session.downgrade())
            .map(|(.., driven)| driven.folder.clone());
        let folder = known.unwrap_or_else(|| {
            let kept = self.hub.read(cx).paths.data.join("playwright");
            let free = (1..).map(|number| kept.join(format!("{lead_id}-{number}")));
            let is_taken = |folder: &_| self.lent(cx).any(|(.., driven)| driven.folder == *folder);
            free.into_iter()
                .find(|folder| !is_taken(folder))
                .unwrap_or_else(|| kept.clone())
        });
        let driven = Driven {
            folder,
            session: session.downgrade(),
            agent: session.read(cx).agent,
            target: None,
        };
        let known =
            (0..self.spaces.len()).find(|&at| self.spaces[at].passing && self.lead_of(at) == lead);
        let at = match known {
            Some(at) => at,
            None => {
                let saved = SavedSpace {
                    id: self.free_id(cx),
                    name: Some(NAME.to_owned()),
                    folders: self.spaces[lead].folders.clone(),
                    parent: Some(lead_id),
                    arranged: true,
                    docks: Some(Docks::default()),
                    ..SavedSpace::default()
                };
                let mut space = self.build_space(saved.into(), window, cx);
                space.passing = true;
                self.spaces.push(space);
                self.spaces.len() - 1
            }
        };
        let url = url.filter(|url| !url.is_empty());
        let url = url.unwrap_or_else(|| START.to_owned());
        let (view, subscription) = self.web_view(url, false, true, window, cx);
        let View::Web(page) = &view else {
            unreachable!()
        };
        let page = page.clone();
        page.update(cx, |page, _| page.driven = Some(driven));
        let is_shown = at == self.shown;
        let id = self.within(at, |this| {
            let pane = this.editor_pane();
            let id = this.insert(pane, view, subscription, None, cx);
            if !is_shown {
                this.pane_mut(pane).active = Some(id);
            }
            id
        });
        if is_shown {
            self.activate(Some(id), window, cx);
        }
        cx.notify();
        Ok(page)
    }

    pub fn take_back(
        &mut self,
        session: &WeakEntity<SessionTab>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let lent = self
            .lent(cx)
            .filter(|(.., driven)| driven.session == *session)
            .map(|(id, ..)| id)
            .collect::<Vec<_>>();
        for id in lent {
            self.drop_tab(id, window, cx);
        }
    }

    pub(super) fn leave_empty(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let left = self
            .lent(cx)
            .filter(|(.., driven)| driven.session.upgrade().is_none())
            .map(|(id, ..)| id)
            .collect::<Vec<_>>();
        for id in left {
            self.drop_tab(id, window, cx);
        }
        let empty = (0..self.spaces.len())
            .filter(|&at| self.spaces[at].passing && self.tabs_of(at).is_empty())
            .map(|at| self.spaces[at].id)
            .collect::<Vec<_>>();
        for id in empty {
            self.drop_space(id, window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::spaces::tests::{Rig, names, pane, run, shut};
    use crate::settings::State;
    use gpui_kit::TestAppContext;
    use std::prelude::v1::test;

    #[gpui_kit::test]
    fn pages_of_playwright_stand_in_a_layout_that_goes_with_them(cx: &mut TestAppContext) {
        let rig = Rig::new("lending", cx);
        let state = State {
            panes: pane(vec![rig.file("one/a.md")], 0),
            folder: Some(rig.at("one")),
            ..State::default()
        };
        let (workspace, mut window) = rig.open(state, cx);
        let (_, session) = run(&workspace, &rig.at("one"), &mut window);
        let (_, other) = run(&workspace, &rig.at("one"), &mut window);
        workspace.update_in(&mut window, |this, window, cx| {
            let (before, shown) = (this.tabs.len(), this.shown);
            let mut lend = |session| {
                let page = this.open_lent(session, None, window, cx).unwrap();
                page.read(cx).driven.as_ref().unwrap().folder.clone()
            };
            let folders = [&session, &session, &other].map(&mut lend);
            assert_eq!(folders[0], folders[1]);
            assert_ne!(folders[0], folders[2]);
            assert_eq!((this.shown, this.tabs.len()), (shown, before + 3));
            assert_eq!(names(this).last().unwrap(), "Playwright");
            assert_eq!(this.tabs_of(1).len(), 3);
            assert!(this.pages_beside(this.tabs[0].id, cx).is_empty());
            this.remember_spaces(cx);
            let saved = &this.hub.read(cx).screens.all()[0].saved;
            assert_eq!(saved.open.len(), 1);
            for id in this.tabs_of(1) {
                this.drop_tab(id, window, cx);
            }
        });
        window.run_until_parked();
        workspace.read_with(&window, |this, _| assert_eq!(this.spaces.len(), 1));
        drop((workspace, session, other));
        shut(&mut window);
        rig.remove();
    }

    #[gpui_kit::test]
    fn only_the_pages_of_the_session_that_is_done_go(cx: &mut TestAppContext) {
        let rig = Rig::new("returning", cx);
        let state = State {
            panes: pane(vec![rig.file("one/a.md")], 0),
            folder: Some(rig.at("one")),
            ..State::default()
        };
        let (workspace, mut window) = rig.open(state, cx);
        let (_, session) = run(&workspace, &rig.at("one"), &mut window);
        let (_, other) = run(&workspace, &rig.at("one"), &mut window);
        let before = workspace.update_in(&mut window, |this, window, cx| {
            for session in [&session, &session, &other] {
                this.open_lent(session, None, window, cx).unwrap();
            }
            this.take_back(&session.downgrade(), window, cx);
            this.tabs.len()
        });
        window.run_until_parked();
        workspace.update_in(&mut window, |this, window, cx| {
            assert_eq!((this.spaces.len(), this.tabs_of(1).len()), (2, 1));
            let left = this.lent(cx).map(|(.., driven)| driven.session.clone());
            assert_eq!(left.collect::<Vec<_>>(), [other.downgrade()]);
            this.take_back(&other.downgrade(), window, cx);
        });
        window.run_until_parked();
        workspace.read_with(&window, |this, _| {
            assert_eq!((this.spaces.len(), this.tabs.len()), (1, before - 1));
        });
        drop((workspace, session, other));
        shut(&mut window);
        rig.remove();
    }
}
