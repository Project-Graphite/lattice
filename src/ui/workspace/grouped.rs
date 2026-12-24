use super::{Dragged, Panel, View, Workspace};
use crate::groups::Member;
use crate::ui::groups::{Opened, new_group};
use crate::ui::session::{SessionEvent, SessionTab};
use crate::ui::{Hub, Open};
use gpui_kit::*;

impl View {
    pub(super) fn member(&self, hub: &Hub, cx: &App) -> Option<Member> {
        match self {
            Self::Session(view) => {
                let view = view.read(cx);
                match (&view.id, view.agent) {
                    (Some(id), _) => hub.session_member(id),
                    (None, Some(agent)) => Some(Member::New {
                        agent,
                        folder: view.cwd.clone()?,
                    }),
                    (None, None) => Some(Member::Terminal {
                        folder: view.cwd.clone()?,
                        command: None,
                    }),
                }
            }
            Self::File(view) => Some(Member::File {
                path: view.read(cx).path.clone(),
            }),
            Self::Web(view) => {
                let page = view.read(cx);
                (!page.private).then(|| Member::Web {
                    url: page.url.clone(),
                })
            }
            Self::Strata(_)
            | Self::Changes(_)
            | Self::History(_)
            | Self::Usage(_)
            | Self::Table(_)
            | Self::Preferences(_)
            | Self::Customise(_) => None,
        }
    }
}

impl Workspace {
    pub(super) fn tab_member(&self, id: u64, cx: &App) -> Option<Member> {
        let hub = self.hub.read(cx);
        let shown = self.view(id)?.member(hub, cx)?;
        let kept = hub.grouping.opened.iter().find(|opened| {
            opened.tab == id
                && matches!(opened.member, Member::Terminal { .. })
                && matches!(shown, Member::Terminal { .. })
        });
        Some(kept.map_or(shown, |opened| opened.member.clone()))
    }

    fn begin(
        &mut self,
        view: Entity<SessionTab>,
        command: Option<&str>,
        target: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> u64 {
        view.update(cx, |view, cx| view.begin(command, window, cx));
        cx.subscribe(&view, |this, _, event, cx| {
            if matches!(event, SessionEvent::Changed) {
                this.hub.update(cx, |_, cx| cx.notify());
            }
        })
        .detach();
        let (view, subscription) = self.session_view(view, window, cx);
        self.insert(
            target.unwrap_or_else(|| self.editor_pane()),
            view,
            subscription,
            None,
        )
    }

    pub(super) fn member_tab(
        &mut self,
        member: Member,
        target: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<u64> {
        let hub = self.hub.clone();
        let known = hub.read(cx);
        if known.member_gone(&member) {
            let title = known.member_title(&member);
            hub.update(cx, |hub, cx| hub.fail(format!("{title} is gone"), cx));
            return None;
        }
        if let Some(tab) = known
            .grouping
            .opened
            .iter()
            .find(|opened| opened.member.same(&member) && self.holder(opened.tab).is_some())
            .map(|opened| opened.tab)
        {
            return Some(tab);
        }
        let kept = |open| Open::Kept(Box::new(open));
        let mut session = None;
        let tab = match &member {
            Member::Session { id, .. } => {
                self.fetch(kept(Open::Session(id.clone())), target, window, cx)
            }
            Member::New { agent, folder } => {
                let (agent, folder) = (*agent, folder.clone());
                let view = cx
                    .new(|cx| SessionTab::start(self.hub.clone(), agent, folder, None, window, cx));
                session = Some(view.downgrade());
                self.begin(view, None, target, window, cx)
            }
            Member::Terminal { folder, command } => {
                let open = self.tabs.iter().find_map(|tab| match &tab.view {
                    View::Session(view) if command.is_none() && self.holder(tab.id).is_some() => {
                        let shell = view.read(cx);
                        (shell.agent.is_none()
                            && shell.id.is_none()
                            && !shell.runs_a_program()
                            && shell.cwd.as_ref() == Some(folder))
                        .then(|| (tab.id, view.downgrade()))
                    }
                    _ => None,
                });
                match open {
                    Some((tab, view)) => {
                        session = Some(view);
                        tab
                    }
                    None => {
                        let folder = Some(folder.clone());
                        let view =
                            cx.new(|cx| SessionTab::shell(self.hub.clone(), folder, window, cx));
                        session = Some(view.downgrade());
                        self.begin(view, command.as_deref(), target, window, cx)
                    }
                }
            }
            Member::File { path } => {
                let open = Open::File(path.clone());
                (!self.turned_off(&open, cx)).then(|| self.fetch(kept(open), target, window, cx))?
            }
            Member::Web { url } => {
                let open = Open::Web(url.clone());
                (!self.turned_off(&open, cx)).then(|| self.fetch(kept(open), target, window, cx))?
            }
            Member::Folder { path } => {
                let path = path.clone();
                self.desk.update(cx, |desk, cx| desk.set_folder(path, cx));
                self.show_panel(Some(Panel::Files), window, cx);
                return None;
            }
        };
        let parked = self
            .tabs
            .iter()
            .map(|tab| tab.id)
            .filter(|&tab| self.holder(tab).is_none())
            .collect::<Vec<_>>();
        self.hub.update(cx, |hub, cx| {
            let opened = &mut hub.grouping.opened;
            opened.retain(|opened| !opened.member.same(&member) || parked.contains(&opened.tab));
            opened.push(Opened {
                member,
                tab,
                session,
            });
            cx.notify();
        });
        Some(tab)
    }

    pub(super) fn open_group(
        &mut self,
        id: u64,
        split: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let hub = self.hub.read(cx);
        let Some(group) = hub.state.groups.get(id) else {
            return;
        };
        let name = group.name.clone();
        let elsewhere = |member: &&Member| match member {
            Member::Session { id, .. } => self.parked_session(id, cx).is_some(),
            _ => false,
        };
        let (parked, here): (Vec<_>, Vec<_>) = group
            .members
            .iter()
            .filter(|member| !hub.member_gone(member))
            .partition(elsewhere);
        let parked = parked.len();
        let (folders, tabs): (Vec<_>, Vec<_>) = here
            .into_iter()
            .cloned()
            .partition(|member| matches!(member, Member::Folder { .. }));
        if parked > 0 {
            let said = if parked == 1 {
                "1 session of the group is open in another workspace".to_owned()
            } else {
                format!("{parked} sessions of the group are open in other workspaces")
            };
            self.say(said.into(), false, cx);
        }
        if let Some(Member::Folder { path }) = folders.into_iter().next() {
            if tabs.is_empty() {
                self.member_tab(Member::Folder { path }, None, window, cx);
                return;
            }
            self.desk.update(cx, |desk, cx| desk.set_folder(path, cx));
        } else if tabs.is_empty() && parked == 0 {
            self.hub.update(cx, |hub, cx| {
                hub.say(format!("{name} has nothing to open"), cx)
            });
            return;
        }
        let tabs = tabs.into_iter().map(Open::Member).collect();
        self.open_all(tabs, split, window, cx);
    }

    pub(super) fn open_group_at(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let id = self
            .desk
            .read(cx)
            .groups(self.hub.read(cx))
            .nth(at - 1)
            .map(|group| group.id);
        if let Some(id) = id {
            self.show_group(id, window, cx);
        }
    }

    pub(super) fn new_group(
        &mut self,
        members: Vec<Member>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (this, held) = (cx.entity(), members.clone());
        let space = self.spaces[self.shown].id;
        let made = move |id, window: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| {
                this.show_panel(Some(Panel::Groups), window, cx);
                let at = this.space_at(space).filter(|_| !held.is_empty());
                if let Some(at) = at
                    && this.spaces[at].group.is_none()
                {
                    this.spaces[at].group = Some(id);
                    this.spaces[at].members = held.clone();
                }
            });
        };
        new_group(&self.hub, members, made, window, cx);
    }

    pub(super) fn group_open_tabs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let members = self
            .tabs
            .iter()
            .filter(|tab| self.holder(tab.id).is_some())
            .filter_map(|tab| self.tab_member(tab.id, cx))
            .collect::<Vec<_>>();
        if members.is_empty() {
            self.hub
                .update(cx, |hub, cx| hub.say("Nothing open can go in a group", cx));
            return;
        }
        self.new_group(members, window, cx);
    }

    pub(super) fn groups_button(
        &self,
        button: Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        button.on_drag_move(
            cx.listener(|this, event: &DragMoveEvent<Dragged>, window, cx| {
                if event.bounds.contains(&event.event.position)
                    && !this.shows(Panel::Groups.key(), window, cx)
                {
                    this.show_panel(Some(Panel::Groups), window, cx);
                }
            }),
        )
    }

    pub(super) fn undo_button(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let shown = self.undoable && self.message.is_some() && self.hub.read(cx).can_undo_groups();
        shown.then(|| {
            div()
                .id("undo")
                .flex_shrink_0()
                .px_2()
                .cursor_pointer()
                .underline()
                .child("Undo")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.hub.update(cx, |hub, cx| hub.undo_groups(cx));
                }))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{Settings, State};
    use crate::theme;
    use crate::ui::Paths;
    use gpui_kit::TestAppContext;
    use gpui_kit::component::Root;
    use std::prelude::v1::test;

    #[gpui_kit::test]
    fn a_group_opens_each_member_once_and_a_delete_can_be_undone(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let folder = std::env::temp_dir().join(format!("lattice-grouped-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let files = ["a.md", "b.md"].map(|name| {
            let path = folder.join(name);
            std::fs::write(&path, "# Title").unwrap();
            Member::File { path }
        });
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::init(Default::default(), cx);
            crate::ui::bind_keys(cx);
        });
        let paths = Paths {
            home: folder.clone(),
            beacon: folder.join("beacon"),
            data: folder.clone(),
            settings: folder.join("settings.json"),
            state: folder.join("state.json"),
        };
        let mut state = State::default();
        state.groups.create("Notes", files.to_vec());
        let mut workspace = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let hub = cx.new(|cx| {
                Hub::new(
                    paths,
                    Settings {
                        strata_url: "none".to_owned(),
                        ..Settings::default()
                    },
                    state,
                    false,
                    false,
                    cx,
                )
            });
            let view = cx.new(|cx| Workspace::new(hub, window, cx));
            workspace = Some(view.clone());
            Root::new(view, window, cx)
        });
        let workspace = workspace.unwrap();
        cx.run_until_parked();
        for keys in ["ctrl-shift-u", "ctrl-shift-1", "ctrl-shift-1"] {
            cx.simulate_keystrokes(keys);
        }
        workspace.read_with(cx, |this, cx| {
            assert_eq!(this.tabs.len(), 2);
            assert_eq!(this.active(), Some(this.tabs[0].id));
            assert_eq!(
                this.tab_member(this.tabs[1].id, cx).as_ref(),
                Some(&files[1])
            );
        });
        let hub = workspace.read_with(cx, |this, _| this.hub.clone());
        hub.update(cx, |hub, cx| hub.delete_group(1, cx));
        cx.run_until_parked();
        workspace.read_with(cx, |this, cx| {
            assert!(this.hub.read(cx).state.groups.all().is_empty());
            assert!(this.undoable);
        });
        hub.update(cx, |hub, cx| hub.undo_groups(cx));
        hub.read_with(cx, |hub, _| {
            assert_eq!(hub.state.groups.all()[0].members, files);
        });
        hub.update(cx, |hub, _| {
            hub.settings.custom.off.insert("web".to_owned());
        });
        let opened = workspace.update_in(cx, |this, window, cx| {
            let url = "https://example.test/".to_owned();
            this.member_tab(Member::Web { url }, None, window, cx)
        });
        assert_eq!(opened, None);
        workspace.read_with(cx, |this, _| assert_eq!(this.tabs.len(), 2));
        drop((workspace, hub));
        cx.update(|window, _| window.remove_window());
        cx.run_until_parked();
        let started = std::time::Instant::now();
        while std::fs::remove_dir_all(&folder).is_err() {
            assert!(started.elapsed() < std::time::Duration::from_secs(10));
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
}
