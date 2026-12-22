use super::{Panel, View, Workspace};
use crate::groups::Member;
use crate::settings::SavedTab;
use crate::ui::groups::{Carried, Opened, add_menu};
use crate::ui::session::{SessionEvent, SessionTab};
use crate::ui::{Hub, Open, icon};
use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

use super::Dragged;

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
            Self::Web(view) => Some(Member::Web {
                url: view.read(cx).url.clone(),
            }),
            Self::Strata(_)
            | Self::Changes(_)
            | Self::Log(_)
            | Self::Usage(_)
            | Self::Preferences(_) => None,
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

    fn mind(&mut self, view: &Entity<SessionTab>, cx: &mut Context<Self>) {
        cx.subscribe(view, |this, _, event, cx| {
            if matches!(event, SessionEvent::Changed) {
                this.hub.update(cx, |_, cx| cx.notify());
            }
        })
        .detach();
    }

    pub(super) fn member_tab(
        &mut self,
        member: Member,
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
            .find(|opened| opened.member.same(&member) && self.view(opened.tab).is_some())
            .map(|opened| opened.tab)
        {
            return Some(tab);
        }
        let mut session = None;
        let tab = match &member {
            Member::Session { id, .. } => self.session_tab(id.clone(), window, cx),
            Member::New { agent, folder } => {
                let (agent, folder) = (*agent, folder.clone());
                let view = cx.new(|cx| {
                    SessionTab::start(self.hub.clone(), agent, folder, None, window, cx)
                });
                view.update(cx, |view, cx| view.begin(None, window, cx));
                self.mind(&view, cx);
                session = Some(view.downgrade());
                self.add_session(view, window, cx)
            }
            Member::Terminal { folder, command } => {
                let open = command.is_none().then(|| {
                    self.tabs.iter().find_map(|tab| match &tab.view {
                        View::Session(view) => {
                            let shell = view.read(cx);
                            (shell.agent.is_none()
                                && shell.id.is_none()
                                && shell.cwd.as_ref() == Some(folder))
                            .then(|| (tab.id, view.clone()))
                        }
                        _ => None,
                    })
                });
                let (tab, view) = match open.flatten() {
                    Some(found) => found,
                    None => {
                        let folder = Some(folder.clone());
                        let view = cx.new(|cx| {
                            SessionTab::shell(self.hub.clone(), folder, window, cx)
                        });
                        view.update(cx, |view, cx| view.begin(command.as_deref(), window, cx));
                        self.mind(&view, cx);
                        (self.add_session(view.clone(), window, cx), view)
                    }
                };
                session = Some(view.downgrade());
                tab
            }
            Member::File { path } => {
                self.open(Open::File(path.clone()), window, cx);
                self.active?
            }
            Member::Web { url } => {
                match self.find(
                    |view| matches!(view, View::Web(tab) if tab.read(cx).url.trim_end_matches('/') == url.trim_end_matches('/')),
                ) {
                    Some(tab) => tab,
                    None => self.restore(SavedTab::Web { url: url.clone() }, window, cx),
                }
            }
            Member::Folder { path } => {
                let path = path.clone();
                self.hub.update(cx, |hub, cx| hub.set_folder(path, cx));
                self.show_panel(Some(Panel::Files), window, cx);
                return None;
            }
        };
        self.hub.update(cx, |hub, cx| {
            let opened = &mut hub.grouping.opened;
            opened.retain(|opened| !opened.member.same(&member));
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
        let (folders, tabs): (Vec<_>, Vec<_>) = group
            .members
            .iter()
            .filter(|member| !hub.member_gone(member))
            .cloned()
            .partition(|member| matches!(member, Member::Folder { .. }));
        if let Some(Member::Folder { path }) = folders.into_iter().next() {
            if tabs.is_empty() {
                self.member_tab(Member::Folder { path }, window, cx);
                return;
            }
            self.hub.update(cx, |hub, cx| hub.set_folder(path, cx));
        } else if tabs.is_empty() {
            self.hub.update(cx, |hub, cx| {
                hub.say(format!("{name} has nothing to open"), cx)
            });
            return;
        }
        let tabs = tabs.into_iter().map(Open::Member).collect();
        self.open_all(tabs, split, window, cx);
    }

    fn open_all(&mut self, tabs: Vec<Open>, _: bool, window: &mut Window, cx: &mut Context<Self>) {
        let mut first = None;
        for open in tabs {
            self.open(open, window, cx);
            first = first.or(self.active);
        }
        if first.is_some() {
            self.activate(first, window, cx);
        }
    }

    pub(super) fn open_group_at(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self
            .hub
            .read(cx)
            .state
            .groups
            .all()
            .get(at - 1)
            .map(|group| group.id)
        {
            self.open_group(id, false, window, cx);
        }
    }

    pub(super) fn new_group(
        &mut self,
        members: Vec<Member>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_panel(Some(Panel::Groups), window, cx);
        self.groups
            .update(cx, |groups, cx| groups.create(members, window, cx));
    }

    pub(super) fn group_open_tabs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let members = self
            .tabs
            .iter()
            .filter_map(|tab| self.tab_member(tab.id, cx))
            .collect::<Vec<_>>();
        if members.is_empty() {
            self.hub
                .update(cx, |hub, cx| hub.say("Nothing open can go in a group", cx));
            return;
        }
        self.new_group(members, window, cx);
    }

    pub(super) fn tab_menu(
        &mut self,
        id: u64,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let member = self.tab_member(id, cx);
        let hub = self.hub.clone();
        let this = cx.entity();
        let menu = PopupMenu::build(window, cx, move |menu, window, cx| {
            menu.min_w(px(190.))
                .map(|menu| match member {
                    Some(member) => add_menu(menu, &hub, member, window, cx),
                    None => menu,
                })
                .item(
                    PopupMenuItem::new("Close tab")
                        .icon(icon(IconName::Close, 14.))
                        .on_click(move |_, window, cx| {
                            this.update(cx, |this, cx| this.close(id, window, cx));
                        }),
                )
        });
        self.show_menu(at, menu, window, cx);
    }

    pub(super) fn groups_button(
        &self,
        button: Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        button
            .on_drag_move(
                cx.listener(|this, event: &DragMoveEvent<Carried>, window, cx| {
                    this.spring_open(event.bounds, event.event.position, window, cx);
                }),
            )
            .on_drag_move(
                cx.listener(|this, event: &DragMoveEvent<Dragged>, window, cx| {
                    this.spring_open(event.bounds, event.event.position, window, cx);
                }),
            )
    }

    fn spring_open(
        &mut self,
        button: Bounds<Pixels>,
        pointer: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if button.contains(&pointer) && self.panel != Some(Panel::Groups) {
            self.show_panel(Some(Panel::Groups), window, cx);
        }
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
        state.groups.create(files.to_vec());
        let mut workspace = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let hub = cx.new(|cx| Hub::new(paths, Settings::default(), state, cx));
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
            assert_eq!(this.active, Some(this.tabs[0].id));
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
