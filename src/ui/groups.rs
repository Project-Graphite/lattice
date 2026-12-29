use super::desk::Desk;
use super::drag::{Dragged, chip};
use super::kinds::{file_icon, folder_icon};
use super::palette::Glyph;
use super::parts::{
    HubExt, Pressed, chevron, cross, dispatches, grows, menu_item, one_line, opens, plural,
};
use super::session::SessionTab;
use super::workspace::{GroupOpenTabs, ImportGroups, NewGroup, SetUpAgents};
use super::{Hub, HubEvent, Open, dialogs, empty, heading, icon, panel_header, state_mark, tool};
use crate::agents::Agent;
use crate::files;
use crate::groups::{Group, Groups, Mark, Member, summary};
use crate::live::{Activity, InBeacon, LiveSession};
use crate::scopes::{Sight, homes, lead};
use crate::settings::Shared;
use crate::system::CHOOSE_FOLDER;
use crate::theme::{corner, ink};
use crate::ui::scroll::Scrolls;
use crate::vscode_groups::{self, Found};
use beacon_core::prompts::PromptPath;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::{Side, Sizable, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::collections::HashSet;
use std::path::PathBuf;

const SHORTCUTS: usize = 9;
const CARD: f32 = 232.;

#[derive(Default)]
pub struct Grouping {
    pub opened: Vec<Opened>,
    undo: Option<Groups>,
    missing: HashSet<PathBuf>,
    _looking: Option<Task<()>>,
}

pub struct Opened {
    pub member: Member,
    pub tab: u64,
    pub session: Option<WeakEntity<SessionTab>>,
}

impl Mark {
    pub fn icon(self) -> IconName {
        match self {
            Self::Circle => IconName::Circle,
            Self::Square => IconName::Square,
            Self::Triangle => IconName::Triangle,
            Self::Diamond => IconName::Diamond,
            Self::Star => IconName::Star,
            Self::Heart => IconName::Heart,
        }
    }
}

pub fn member_glyph(member: &Member) -> Glyph {
    Glyph::Named(match member {
        Member::Session { agent, .. } => agent.map_or(IconName::Bot, Agent::icon),
        Member::New { agent, .. } => agent.icon(),
        Member::Terminal { .. } => IconName::SquareTerminal,
        Member::File { path } => return Glyph::File(file_icon(path)),
        Member::Folder { path } => return Glyph::File(folder_icon(path, false)),
        Member::Web { .. } => IconName::Globe,
    })
}

fn items(count: usize) -> String {
    match count {
        0 => "Empty".to_owned(),
        _ => plural(count, "item"),
    }
}

impl Hub {
    pub fn tab_moved(&mut self, from: u64, to: u64) {
        for opened in &mut self.grouping.opened {
            if opened.tab == from {
                opened.tab = to;
            }
        }
    }

    pub fn group_belongs(&self, group: &Group, sight: Sight) -> bool {
        if sight.of(Shared::Groups).everything() {
            return true;
        }
        let homes = match group.space.filter(|&space| sight.knows(space)) {
            Some(space) => vec![space],
            None => group
                .members
                .iter()
                .flat_map(|member| match member {
                    Member::Session { id, .. } => homes(sight.scopes, id, self.cwd_of(id)),
                    member => homes(sight.scopes, "", member.path()),
                })
                .collect(),
        };
        homes.is_empty() || sight.root().is_some_and(|root| homes.contains(&root.space))
    }

    pub fn change_groups<T>(
        &mut self,
        change: impl FnOnce(&mut Groups) -> T,
        cx: &mut Context<Self>,
    ) -> T {
        self.grouping.undo = None;
        let changed = change(&mut self.state.groups);
        self.save_state(cx);
        self.look_for_groups(cx);
        cx.notify();
        changed
    }

    fn change_group(&mut self, id: u64, change: impl FnOnce(&mut Group), cx: &mut Context<Self>) {
        self.change_groups(|groups| groups.get_mut(id).map(change), cx);
    }

    fn take_away(
        &mut self,
        said: String,
        change: impl FnOnce(&mut Groups),
        cx: &mut Context<Self>,
    ) {
        let before = self.state.groups.clone();
        self.change_groups(change, cx);
        self.grouping.undo = Some(before);
        cx.emit(HubEvent::Undoable(said.into()));
    }

    pub fn delete_group(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(name) = self.state.groups.get(id).map(|group| group.name.clone()) {
            self.take_away(format!("Deleted {name}"), |groups| groups.delete(id), cx);
        }
    }

    pub fn remove_member(&mut self, id: u64, at: usize, cx: &mut Context<Self>) {
        let Some((group, member)) = self
            .state
            .groups
            .get(id)
            .and_then(|group| Some((group.name.clone(), group.members.get(at)?.clone())))
        else {
            return;
        };
        let said = format!("Removed {} from {group}", self.member_title(&member));
        self.take_away(said, |groups| groups.remove_member(id, at), cx);
    }

    pub fn can_undo_groups(&self) -> bool {
        self.grouping.undo.is_some()
    }

    pub fn undo_groups(&mut self, cx: &mut Context<Self>) {
        if let Some(before) = self.grouping.undo.take() {
            self.change_groups(|groups| *groups = before, cx);
            self.say("Restored", cx);
        }
    }

    pub fn create_group(
        &mut self,
        name: &str,
        members: Vec<Member>,
        cx: &mut Context<Self>,
    ) -> u64 {
        let space = self.screens.front().map(|screen| screen.saved.current);
        let space = space.map(|space| lead(&self.scopes, space));
        let id = self.change_groups(
            |groups| {
                let id = groups.create(name, members);
                if let Some(group) = groups.get_mut(id) {
                    group.space = space;
                }
                id
            },
            cx,
        );
        self.say(format!("Created {name}"), cx);
        id
    }

    pub fn import_groups(&mut self, cx: &mut Context<Self>) {
        let home = self.paths.home.clone();
        let reading = cx.background_spawn(async move { vscode_groups::read(&home) });
        cx.spawn(async move |this, cx| {
            let found = reading.await;
            this.update(cx, |this, cx| match found {
                Ok(found) => this.take_in(found, cx),
                Err(problem) => this.fail(problem, cx),
            })
            .ok();
        })
        .detach();
    }

    fn take_in(&mut self, found: Vec<Found>, cx: &mut Context<Self>) {
        let mut brought = 0;
        for Found { name, session_ids } in found {
            let mut groups = self.state.groups.all().iter();
            let known = groups.find(|group| group.name == name);
            let members = session_ids
                .iter()
                .filter_map(|id| self.session_member(id))
                .filter(|member| known.is_none_or(|group| group.place_of(member).is_none()))
                .collect::<Vec<_>>();
            if members.is_empty() {
                continue;
            }
            brought += members.len();
            match known.map(|group| group.id) {
                Some(id) => self.add_to_group(id, members, None, cx),
                None => {
                    self.create_group(&name, members, cx);
                }
            }
        }
        match brought {
            0 => self.say("No new sessions to import from VS Code groups", cx),
            1 => self.say("Imported 1 session from VS Code groups", cx),
            brought => self.say(
                format!("Imported {brought} sessions from VS Code groups"),
                cx,
            ),
        }
    }

    pub fn add_to_group(
        &mut self,
        id: u64,
        members: Vec<Member>,
        at: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let mut added = false;
        self.change_groups(
            |groups| {
                for (offset, member) in members.into_iter().enumerate() {
                    added |= groups.add(id, member, at.map(|at| at + offset));
                }
            },
            cx,
        );
        if let Some(group) = self.state.groups.get(id) {
            let said = if added { "Added to" } else { "Already in" };
            self.say(format!("{said} {}", group.name), cx);
        }
    }

    fn toggle_members(&mut self, id: u64, members: &[Member], cx: &mut Context<Self>) {
        let Some(group) = self.state.groups.get(id) else {
            return;
        };
        let places = |group: &Group| {
            let places = members.iter().filter_map(|member| group.place_of(member));
            places.collect::<Vec<_>>()
        };
        match places(group)[..] {
            [at] if members.len() == 1 => self.remove_member(id, at, cx),
            ref held if held.len() == members.len() => {
                let said = format!("Removed {} from {}", items(held.len()), group.name);
                let take_out = |groups: &mut Groups| {
                    for member in members {
                        if let Some(at) = groups.get(id).and_then(|group| group.place_of(member)) {
                            groups.remove_member(id, at);
                        }
                    }
                };
                self.take_away(said, take_out, cx);
            }
            _ => self.add_to_group(id, members.to_vec(), None, cx),
        }
    }

    pub fn add_paths(
        &mut self,
        into: u64,
        paths: Vec<PathBuf>,
        at: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let looking = cx.background_spawn(async move {
            paths
                .into_iter()
                .map(|path| {
                    if path.is_dir() {
                        Member::Folder { path }
                    } else {
                        Member::File { path }
                    }
                })
                .collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let members = looking.await;
            this.update(cx, |this, cx| this.add_to_group(into, members, at, cx))
                .ok();
        })
        .detach();
    }

    pub fn look_for_groups(&mut self, cx: &mut Context<Self>) {
        let paths = self
            .state
            .groups
            .all()
            .iter()
            .flat_map(|group| &group.members)
            .filter_map(|member| member.path().map(PathBuf::from))
            .collect::<HashSet<_>>();
        let looking = cx.background_spawn(async move {
            paths
                .into_iter()
                .filter(|path| !path.exists())
                .collect::<HashSet<_>>()
        });
        self.grouping._looking = Some(cx.spawn(async move |this, cx| {
            let missing = looking.await;
            this.update(cx, |this, cx| {
                if this.grouping.missing != missing {
                    this.grouping.missing = missing;
                    cx.notify();
                }
            })
            .ok();
        }));
    }

    pub fn member_gone(&self, member: &Member) -> bool {
        let unread = self.index.reading.is_some() || self.index.today == 0;
        member.is_gone(&self.grouping.missing, |id| {
            unread || self.session(id).is_some() || self.live_session(id).is_some()
        })
    }

    pub fn session_member(&self, id: &str) -> Option<Member> {
        let (name, agent) = match (self.session(id), self.live_session(id)) {
            (Some(record), _) => (record.title.clone(), Some(record.agent)),
            (None, Some(live)) => (live.title.clone(), live.agent),
            (None, None) => return None,
        };
        Some(Member::Session {
            id: id.to_owned(),
            name,
            agent,
        })
    }

    pub fn member_title(&self, member: &Member) -> String {
        match member {
            Member::Session { id, .. } => self
                .session(id)
                .map(|session| session.title.clone())
                .or_else(|| self.live_session(id).map(|session| session.title.clone())),
            _ => None,
        }
        .unwrap_or_else(|| member.name())
    }

    fn member_detail(&self, member: &Member) -> String {
        let folder = match member {
            Member::Session { id, .. } => self
                .session(id)
                .and_then(|session| session.cwd.as_deref())
                .or_else(|| self.live_session(id)?.cwd.as_deref())
                .map(files::name),
            Member::New { folder, .. } | Member::Terminal { folder, .. } => {
                Some(files::name(folder))
            }
            Member::File { path } | Member::Folder { path } => Some(self.beside(path)),
            Member::Web { .. } => None,
        };
        let kind = match member {
            Member::Session { agent, .. } => agent.map(Agent::name),
            Member::New { .. } => Some("starts fresh"),
            Member::Terminal { command, .. } => command.as_ref().map(|_| "Terminal"),
            Member::Folder { .. } => Some("folder"),
            Member::File { .. } => None,
            Member::Web { .. } => Some("Web page"),
        };
        [folder.as_deref(), kind]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ")
    }

    fn member_activity(&self, member: &Member, cx: &App) -> Option<Activity> {
        let live = |id: &str| self.live_session(id).map(LiveSession::shown);
        match member {
            Member::Session { id, .. } => live(id),
            Member::New { .. } | Member::Terminal { .. } => {
                let tab = self
                    .grouping
                    .opened
                    .iter()
                    .find(|opened| opened.member.same(member))?
                    .session
                    .as_ref()?
                    .upgrade()?;
                let tab = tab.read(cx);
                tab.id
                    .as_deref()
                    .and_then(live)
                    .or_else(|| tab.rang.then_some(Activity::NeedsYou))
            }
            Member::File { .. } | Member::Folder { .. } | Member::Web { .. } => None,
        }
    }

    pub fn group_state(&self, group: &Group, cx: &App) -> (Option<Activity>, String) {
        let states = group
            .members
            .iter()
            .filter_map(|member| self.member_activity(member, cx))
            .collect::<Vec<_>>();
        match summary(&states) {
            Some((strongest, text)) => (Some(strongest), text),
            None => (None, items(group.members.len())),
        }
    }

    fn listeners(&self, group: &Group) -> Vec<(InBeacon, PromptPath)> {
        group
            .members
            .iter()
            .filter_map(|member| match member {
                Member::Session { id, .. } => self.live_session(id)?.beacon.clone(),
                _ => None,
            })
            .filter_map(|beacon| {
                let path = beacon
                    .path
                    .filter(|path| matches!(path, PromptPath::AtTurnEnd | PromptPath::Wake))?;
                Some((beacon, path))
            })
            .collect()
    }

    fn sleepers<'a>(&self, group: &'a Group) -> impl Iterator<Item = &'a String> {
        group.members.iter().filter_map(|member| match member {
            Member::Session { id, .. } if self.is_asleep(id) => Some(id),
            _ => None,
        })
    }

    pub fn message_group(&mut self, id: u64, text: String, cx: &mut Context<Self>) {
        let Some(group) = self.state.groups.get(id) else {
            return;
        };
        let sending = self
            .listeners(group)
            .into_iter()
            .map(|(beacon, path)| self.message(&beacon, path, text.clone(), cx))
            .collect::<Vec<_>>();
        let sleepers = self.sleepers(group).cloned().collect::<Vec<_>>();
        let woken = sleepers.iter().map(|id| self.say_to(id, text.clone(), cx));
        let mut problem = woken.filter_map(Result::err).last();
        cx.spawn(async move |this, cx| {
            let count = sending.len() + sleepers.len();
            for sent in sending {
                problem = sent.await.err().or(problem);
            }
            this.update(cx, |this, cx| match problem {
                Some(problem) => this.fail(problem, cx),
                None if count == 1 => this.say("Sent to 1 session", cx),
                None => this.say(format!("Sent to {count} sessions"), cx),
            })
            .ok();
        })
        .detach();
    }
}

#[derive(Clone)]
struct CarriedGroup {
    id: u64,
    name: SharedString,
}

impl Render for CarriedGroup {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        chip(self.name.clone(), cx)
    }
}

fn takes<E: InteractiveElement>(
    element: E,
    hub: &Entity<Hub>,
    into: Option<u64>,
    at: Option<usize>,
    cx: &App,
) -> E {
    let shade = ink(cx).overlay;
    let line = ink(cx).text;
    let (inside, outside) = (hub.clone(), hub.clone());
    element
        .drag_over::<Dragged>(move |style, _, _, _| style.bg(shade).border_color(line))
        .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(shade).border_color(line))
        .on_drop(move |dropped: &Dragged, window, cx| {
            let Some(member) = dropped.member.clone() else {
                return;
            };
            let Some(into) = into else {
                return new_group(&inside, vec![member], |_, _, _| {}, window, cx);
            };
            inside.update(cx, |hub, cx| match dropped.from {
                Some(from) => {
                    hub.change_groups(|groups| groups.move_member(from, into, at), cx);
                }
                None => hub.add_to_group(into, vec![member], at, cx),
            });
        })
        .on_drop(move |dropped: &ExternalPaths, window, cx| {
            let paths = dropped.paths().to_vec();
            let hub = outside.clone();
            let add = move |into, cx: &mut App| {
                hub.update(cx, |hub, cx| hub.add_paths(into, paths.clone(), at, cx));
            };
            match into {
                Some(into) => add(into, cx),
                None => new_group(
                    &outside,
                    Vec::new(),
                    move |made, _, cx| add(made, cx),
                    window,
                    cx,
                ),
            }
        })
}

pub fn new_group(
    hub: &Entity<Hub>,
    members: Vec<Member>,
    made: impl Fn(u64, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let hub = hub.clone();
    dialogs::after_menu(window, cx, move |window, cx| {
        dialogs::form(
            "New group",
            &["Name"],
            "Create",
            |_| None,
            move |typed, window, cx| {
                let name = &typed[0];
                if name.is_empty() {
                    return false;
                }
                let id = hub.update(cx, |hub, cx| hub.create_group(name, members.clone(), cx));
                made(id, window, cx);
                true
            },
            window,
            cx,
        );
    });
}

pub fn add_menu(
    menu: PopupMenu,
    hub: &Entity<Hub>,
    members: Vec<Member>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    if !hub.read(cx).on("groups") {
        return menu;
    }
    let hub = hub.clone();
    let holds = |group: &Group, members: &[Member]| {
        let mut members = members.iter();
        members.all(|member| group.place_of(member).is_some())
    };
    let groups = hub.read(cx).state.groups.all().iter();
    let mut holding = groups.filter(|group| holds(group, &members));
    let label = match (holding.next(), holding.count()) {
        (None, _) => "Add to group".to_owned(),
        (Some(group), 0) => format!("In group {}", group.name),
        (Some(_), others) => format!("In {} groups", others + 1),
    };
    menu.submenu_with_icon(
        Some(icon(IconName::Boxes, 14.)),
        label,
        window,
        cx,
        move |menu, window, cx| {
            let known = hub.read(cx);
            let front = known.screens.front();
            let sight = known.sight(front.map_or(0, |screen| screen.saved.current));
            let all = known.state.groups.all().iter();
            let groups = all
                .map(|group| (group.clone(), holds(group, &members)))
                .filter(|(group, holds)| *holds || known.group_belongs(group, sight))
                .collect::<Vec<_>>();
            let menu = grows(menu.min_w(px(180.)), window).check_side(Side::Right);
            let menu = groups.iter().fold(menu, |menu, (group, holds)| {
                let (id, members) = (group.id, members.clone());
                let (name, glyph) = (group.name.clone(), group.mark.icon());
                let item = menu_item(&hub.downgrade(), name, glyph, move |hub, _, cx| {
                    hub.toggle_members(id, &members, cx);
                });
                menu.item(item.checked(*holds))
            });
            let (hub, members) = (hub.clone(), members.clone());
            menu.when(!groups.is_empty(), PopupMenu::separator).item(
                PopupMenuItem::new("New group…")
                    .icon(icon(IconName::Plus, 14.))
                    .on_click(move |_, window, cx| {
                        new_group(&hub, members.clone(), |_, _, _| {}, window, cx);
                    }),
            )
        },
    )
}

#[derive(Clone, Copy, PartialEq)]
enum Edit {
    Name(u64),
    Command(u64, usize),
    Page(u64),
    Message(u64),
}

struct Editing {
    edit: Edit,
    input: Entity<InputState>,
    _subscription: Subscription,
}

pub struct GroupsPanel {
    hub: Entity<Hub>,
    desk: Entity<Desk>,
    editing: Option<Editing>,
    _observations: [Subscription; 2],
}

pub enum GroupsEvent {
    Menu(Point<Pixels>, Entity<PopupMenu>),
}

impl EventEmitter<GroupsEvent> for GroupsPanel {}

impl GroupsPanel {
    pub fn new(desk: Entity<Desk>, cx: &mut Context<Self>) -> Self {
        let hub = desk.read(cx).hub.clone();
        Self {
            _observations: [
                cx.observe(&hub, |_, _, cx| cx.notify()),
                cx.observe(&desk, |_, _, cx| cx.notify()),
            ],
            hub,
            desk,
            editing: None,
        }
    }

    fn edit(&mut self, edit: Edit, window: &mut Window, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        let (placeholder, value) = match edit {
            Edit::Name(id) => (
                "Name",
                hub.state.groups.get(id).map(|group| group.name.clone()),
            ),
            Edit::Command(id, at) => (
                "Command to run, such as npm run dev",
                hub.state
                    .groups
                    .get(id)
                    .and_then(|group| match group.members.get(at)? {
                        Member::Terminal { command, .. } => command.clone(),
                        _ => None,
                    }),
            ),
            Edit::Page(_) => ("Page address", None),
            Edit::Message(_) => ("Message everyone, then press Enter", None),
        };
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(placeholder)
                .default_value(value.unwrap_or_default())
        });
        let subscription = cx.subscribe_in(&input, window, |this, _, event, _, cx| match event {
            InputEvent::PressEnter { .. } => this.commit(cx),
            InputEvent::Blur => {
                if this.editing.as_ref().is_some_and(|editing| {
                    matches!(editing.edit, Edit::Name(_) | Edit::Command(..))
                }) {
                    this.commit(cx);
                } else {
                    this.editing = None;
                    cx.notify();
                }
            }
            InputEvent::Change | InputEvent::Focus => {}
        });
        let focused = input.clone();
        cx.defer_in(window, move |_, window, cx| {
            cx.defer_in(window, move |_, window, cx| {
                focused.update(cx, |input, cx| input.focus(window, cx));
                window.dispatch_action(Box::new(gpui_kit::component::input::SelectAll), cx);
            });
        });
        self.editing = Some(Editing {
            edit,
            input,
            _subscription: subscription,
        });
        cx.notify();
    }

    fn commit(&mut self, cx: &mut Context<Self>) {
        let Some(editing) = self.editing.take() else {
            return;
        };
        let text = editing.input.read(cx).value().trim().to_owned();
        self.hub.update(cx, |hub, cx| match editing.edit {
            Edit::Name(id) => hub.change_groups(|groups| groups.rename(id, &text), cx),
            Edit::Command(id, at) => hub.change_group(
                id,
                |group| {
                    if let Some(Member::Terminal { command, .. }) = group.members.get_mut(at) {
                        *command = (!text.is_empty()).then_some(text);
                    }
                },
                cx,
            ),
            Edit::Page(id) => {
                if !text.is_empty() {
                    let url = if text.contains("://") {
                        text
                    } else {
                        format!("https://{text}")
                    };
                    hub.add_to_group(id, vec![Member::Web { url }], None, cx);
                }
            }
            Edit::Message(id) => {
                if !text.is_empty() {
                    hub.message_group(id, text, cx);
                }
            }
        });
        cx.notify();
    }

    fn field(&self, edit: Edit) -> Option<Input> {
        self.editing
            .as_ref()
            .filter(|editing| editing.edit == edit)
            .map(|editing| Input::new(&editing.input).small())
    }

    fn choose_paths(
        &self,
        directories: bool,
        chosen: impl FnOnce(Vec<PathBuf>, &mut Hub, &mut Context<Hub>) + 'static,
        cx: &mut Context<Self>,
    ) {
        let asked = cx.prompt_for_paths(PathPromptOptions {
            files: !directories,
            directories,
            multiple: !directories,
            prompt: Some("Add".into()),
        });
        let hub = self.hub.clone();
        cx.spawn(async move |_, cx| {
            if let Ok(Ok(Some(paths))) = asked.await {
                hub.update(cx, |hub, cx| chosen(paths, hub, cx));
            }
        })
        .detach();
    }

    fn move_to_folder(&self, id: u64, at: usize, cx: &mut Context<Self>) {
        self.choose_paths(
            true,
            move |paths, hub, cx| {
                hub.change_group(
                    id,
                    |group| {
                        if let Some(Member::New { folder, .. } | Member::Terminal { folder, .. }) =
                            group.members.get_mut(at)
                            && let Some(chosen) = paths.into_iter().next()
                        {
                            *folder = chosen;
                        }
                    },
                    cx,
                );
            },
            cx,
        );
    }

    fn adding(&self, id: u64, window: &mut Window, cx: &mut Context<Self>) -> Entity<PopupMenu> {
        let hub = self.hub.clone();
        let folder = {
            let hub = hub.read(cx);
            let folder = self.desk.read(cx).folder.clone();
            folder.unwrap_or_else(|| hub.paths.home.clone())
        };
        let panel = cx.weak_entity();
        PopupMenu::build(window, cx, move |menu, _, cx| {
            let add = |label: String, name, member: Member| {
                menu_item(&hub.downgrade(), label, name, move |hub, _, cx| {
                    hub.add_to_group(id, vec![member.clone()], None, cx);
                })
            };
            let pick = |label: &'static str, name, directories| {
                menu_item(&panel, label, name, move |this, _, cx| {
                    this.choose_paths(
                        directories,
                        move |paths, hub, cx| hub.add_paths(id, paths, None, cx),
                        cx,
                    );
                })
            };
            let place = files::name(&folder);
            let menu = menu.min_w(px(240.)).label(format!("In {place}")).item(add(
                "Terminal".to_owned(),
                IconName::SquareTerminal,
                Member::Terminal {
                    folder: folder.clone(),
                    command: None,
                },
            ));
            hub.read(cx)
                .agents()
                .fold(menu, |menu, agent| {
                    menu.item(add(
                        format!("New {} session", agent.name()),
                        agent.icon(),
                        Member::New {
                            agent,
                            folder: folder.clone(),
                        },
                    ))
                })
                .when(hub.read(cx).has_no_agent(), |menu| {
                    menu.menu("Set up your agents", Box::new(SetUpAgents))
                })
                .separator()
                .item(menu_item(
                    &panel,
                    "Web page…",
                    IconName::Globe,
                    move |this, window, cx| this.edit(Edit::Page(id), window, cx),
                ))
                .item(pick("Files…", IconName::File, false))
                .item(pick("Folder…", IconName::Folder, true))
        })
    }

    fn group_menu(
        &self,
        id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<PopupMenu> {
        let (hub, panel) = (self.hub.downgrade(), cx.weak_entity());
        let known = self.hub.read(cx);
        let group = known.state.groups.get(id);
        let (mark, listening) = group.map_or_else(Default::default, |group| {
            let listening = known.listeners(group).len() + known.sleepers(group).count();
            (group.mark, listening)
        });
        PopupMenu::build(window, cx, move |menu, window, cx| {
            let own = |label: &'static str, name, edit: Edit| {
                menu_item(&panel, label, name, move |this, window, cx| {
                    this.edit(edit, window, cx);
                })
            };
            let open = |label: &'static str, name, open: Open| {
                menu_item(&hub, label, name, move |hub, _, cx| {
                    hub.open(open.clone(), cx);
                })
            };
            let marks = hub.clone();
            menu.min_w(px(200.))
                .item(open("Switch to it", IconName::Play, Open::Group(id)))
                .item(open(
                    "Add tabs here",
                    IconName::ListPlus,
                    Open::GroupHere { id, split: false },
                ))
                .item(open(
                    "Add tabs side by side",
                    IconName::Columns2,
                    Open::GroupHere { id, split: true },
                ))
                .when(listening > 0, |menu| {
                    menu.item(own("Message everyone…", IconName::Send, Edit::Message(id)))
                })
                .separator()
                .item(own("Rename", IconName::SquarePen, Edit::Name(id)))
                .submenu_with_icon(
                    Some(icon(mark.icon(), 14.)),
                    "Mark",
                    window,
                    cx,
                    move |menu, _, _| {
                        Mark::ALL.into_iter().fold(menu, |menu, other| {
                            let (name, glyph) = (other.name(), other.icon());
                            let item = menu_item(&marks, name, glyph, move |hub, _, cx| {
                                hub.change_group(id, |group| group.mark = other, cx);
                            });
                            menu.item(item.checked(other == mark))
                        })
                    },
                )
                .item(menu_item(
                    &hub,
                    "Duplicate",
                    IconName::Copy,
                    move |hub, _, cx| {
                        hub.change_groups(|groups| groups.duplicate(id), cx);
                    },
                ))
                .separator()
                .item(menu_item(
                    &hub,
                    "Delete",
                    IconName::Trash,
                    move |hub, _, cx| hub.delete_group(id, cx),
                ))
        })
    }

    fn member_menu(
        &self,
        id: u64,
        at: usize,
        member: Member,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<PopupMenu> {
        let (hub, panel) = (self.hub.downgrade(), cx.weak_entity());
        PopupMenu::build(window, cx, move |menu, _, _| {
            let command = match &member {
                Member::Terminal { command, .. } => Some(if command.is_some() {
                    "Change the command…"
                } else {
                    "Run a command when it opens…"
                }),
                _ => None,
            };
            let starts = matches!(member, Member::Terminal { .. } | Member::New { .. });
            menu.min_w(px(200.))
                .item(menu_item(
                    &hub,
                    "Open",
                    IconName::Play,
                    move |hub, _, cx| hub.open(Open::Member(member.clone()), cx),
                ))
                .when_some(command, |menu, label| {
                    menu.item(menu_item(
                        &panel,
                        label,
                        IconName::Code,
                        move |this, window, cx| this.edit(Edit::Command(id, at), window, cx),
                    ))
                })
                .when(starts, |menu| {
                    menu.item(menu_item(
                        &panel,
                        CHOOSE_FOLDER,
                        IconName::FolderOpen,
                        move |this, _, cx| this.move_to_folder(id, at, cx),
                    ))
                })
                .separator()
                .item(menu_item(
                    &hub,
                    "Remove from group",
                    IconName::Close,
                    move |hub, _, cx| hub.remove_member(id, at, cx),
                ))
        })
    }

    fn member(
        &self,
        group: u64,
        at: usize,
        member: &Member,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let ink = ink(cx);
        let hub = self.hub.read(cx);
        let gone = hub.member_gone(member);
        let title = hub.member_title(member);
        let detail = hub.member_detail(member);
        let mark = hub
            .member_activity(member, cx)
            .map(|activity| state_mark(activity, cx));
        let menu = member.clone();
        let key = group * 10_000 + at as u64;
        let line = h_flex()
            .id(("member", key))
            .pressable(title.clone(), ink)
            .group("member")
            .relative()
            .h(px(40.))
            .pl(px(30.))
            .pr_2()
            .gap_2()
            .rounded(corner(6.))
            .border_1()
            .border_color(transparent_black())
            .cursor_pointer()
            .hover(|style| style.bg(ink.raised))
            .child(member_glyph(member).mark(13., Some(if gone { ink.faint } else { ink.muted })))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(12.5))
                            .when(gone, |this| this.text_color(ink.faint).line_through())
                            .child(title),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(11.))
                            .text_color(ink.muted)
                            .child(if gone { "Gone".to_owned() } else { detail }),
                    ),
            )
            .child(
                div()
                    .size(px(20.))
                    .flex_shrink_0()
                    .relative()
                    .children(mark.map(|mark| {
                        div()
                            .absolute()
                            .inset(px(4.))
                            .group_hover("member", |style| style.invisible())
                            .child(mark)
                    }))
                    .child(
                        cross(("remove", key), ink)
                            .absolute()
                            .inset_0()
                            .when(!gone, |this| this.invisible())
                            .group_hover("member", |style| style.visible())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.hub
                                    .update(cx, |hub, cx| hub.remove_member(group, at, cx));
                            })),
                    ),
            )
            .on_drag(
                Dragged {
                    from: Some((group, at)),
                    ..Dragged::opening(
                        match member {
                            Member::Folder { path } => Open::Shell(Some(path.clone())),
                            member => Open::Member(member.clone()),
                        },
                        member.name(),
                    )
                    .holding(Some(member.clone()))
                },
                Dragged::preview,
            )
            .on_click(opens(&self.hub, Open::Member(member.clone())))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    let menu = this.member_menu(group, at, menu.clone(), window, cx);
                    cx.emit(GroupsEvent::Menu(event.position, menu));
                }),
            );
        takes(line, &self.hub, Some(group), Some(at), cx)
    }

    fn group(&self, group: &Group, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let ink = ink(cx);
        let (strongest, state) = self.hub.read(cx).group_state(group, cx);
        let id = group.id;
        let folded = group.folded;
        let on_screen = self.desk.read(cx).group == Some(id);
        let name = group.name.clone();
        let naming = self.field(Edit::Name(id));
        let renaming = naming.is_some();
        let tools = h_flex()
            .absolute()
            .right_1()
            .top(px(10.))
            .rounded(corner(6.))
            .bg(ink.raised)
            .invisible()
            .group_hover("group", |style| style.visible())
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                tool(
                    ("open-group", id),
                    IconName::Play,
                    "Switch to group's tabs and panes",
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.hub.open(Open::Group(id), cx);
                })),
            )
            .child(
                tool(
                    ("split-group", id),
                    IconName::Columns2,
                    "Add group tabs side by side here",
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.hub.open(Open::GroupHere { id, split: true }, cx);
                })),
            )
            .child(
                tool(("add-to", id), IconName::Plus, "Add to group").on_click(cx.listener(
                    move |this, event: &ClickEvent, window, cx| {
                        cx.stop_propagation();
                        let menu = this.adding(id, window, cx);
                        cx.emit(GroupsEvent::Menu(event.position(), menu));
                    },
                )),
            )
            .child(
                tool(("group-more", id), IconName::Ellipsis, "More").on_click(cx.listener(
                    move |this, event: &ClickEvent, window, cx| {
                        cx.stop_propagation();
                        let menu = this.group_menu(id, window, cx);
                        cx.emit(GroupsEvent::Menu(event.position(), menu));
                    },
                )),
            );
        let title = h_flex()
            .id(("group", id))
            .map(|this| {
                if naming.is_some() {
                    this
                } else {
                    this.pressable(name.clone(), ink)
                }
            })
            .group("group")
            .relative()
            .h(px(46.))
            .px_2()
            .gap_2()
            .rounded(corner(6.))
            .border_1()
            .border_color(transparent_black())
            .cursor_pointer()
            .when(on_screen, |this| this.bg(ink.overlay))
            .hover(|style| style.bg(ink.raised))
            .child(chevron("folded", !folded, 12.).text_color(ink.muted))
            .child(icon(group.mark.icon(), 14.))
            .child(v_flex().flex_1().min_w_0().map(|this| {
                match naming {
                    Some(input) => this.child(input),
                    None => this
                        .child(
                            div()
                                .truncate()
                                .text_size(px(13.))
                                .font_medium()
                                .child(name.clone()),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_size(px(11.))
                                .text_color(if strongest == Some(Activity::NeedsYou) {
                                    ink.warning
                                } else {
                                    ink.muted
                                })
                                .child(state),
                        ),
                }
            }))
            .children(strongest.map(|activity| state_mark(activity, cx)))
            .when(!renaming, |this| this.child(tools))
            .on_drag(
                CarriedGroup {
                    id,
                    name: name.into(),
                },
                |carried, _, _, cx| cx.new(|_| carried.clone()),
            )
            .drag_over::<CarriedGroup>({
                let line = ink.text;
                move |style, _, _, _| style.border_color(line)
            })
            .on_drop(cx.listener(move |this, dropped: &CarriedGroup, _, cx| {
                let moved = dropped.id;
                this.hub.update(cx, |hub, cx| {
                    hub.change_groups(|groups| groups.move_group(moved, id), cx);
                });
            }))
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                if renaming {
                    return;
                }
                if event.click_count() == 2 {
                    this.edit(Edit::Name(id), window, cx);
                }
                this.hub.update(cx, |hub, cx| {
                    hub.change_group(id, |group| group.folded = !group.folded, cx);
                });
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    let menu = this.group_menu(id, window, cx);
                    cx.emit(GroupsEvent::Menu(event.position, menu));
                }),
            );
        let message = self.field(Edit::Message(id));
        let page = self.field(Edit::Page(id));
        let members = (!folded).then(|| {
            group
                .members
                .iter()
                .enumerate()
                .map(|(at, member)| {
                    let command = self.field(Edit::Command(id, at));
                    v_flex()
                        .child(self.member(id, at, member, cx))
                        .children(command.map(|input| div().pl(px(30.)).pr_2().pb_1().child(input)))
                })
                .collect::<Vec<_>>()
        });
        let bare = !folded && group.members.is_empty();
        v_flex()
            .child(takes(title, &self.hub, Some(id), None, cx))
            .children(message.map(|input| div().px_2().py_1().child(input)))
            .children(members.into_iter().flatten())
            .children(page.map(|input| div().pl(px(30.)).pr_2().py_1().child(input)))
            .when(bare, |this| {
                this.child(takes(
                    div()
                        .id(("bare", id))
                        .pressable("Add to group", ink)
                        .ml(px(30.))
                        .mr_2()
                        .mb_1()
                        .p_2()
                        .rounded(corner(6.))
                        .border_1()
                        .border_dashed()
                        .border_color(ink.outline_strong)
                        .cursor_pointer()
                        .text_size(px(11.5))
                        .text_color(ink.muted)
                        .hover(|style| style.text_color(ink.text))
                        .child("Drop a session, file or tab here, or click to add")
                        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                            let menu = this.adding(id, window, cx);
                            cx.emit(GroupsEvent::Menu(event.position(), menu));
                        })),
                    &self.hub,
                    Some(id),
                    None,
                    cx,
                ))
            })
    }
}

impl Render for GroupsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let hub = self.hub.read(cx);
        let groups = self.desk.read(cx).groups(hub).cloned().collect::<Vec<_>>();
        let new = h_flex()
            .id("new-group-here")
            .pressable("New group", ink)
            .h(px(40.))
            .flex_shrink_0()
            .mt_1()
            .justify_center()
            .gap_2()
            .rounded(corner(8.))
            .border_1()
            .border_dashed()
            .border_color(ink.outline_strong)
            .cursor_pointer()
            .text_size(px(12.5))
            .text_color(ink.muted)
            .hover(|style| style.text_color(ink.text))
            .child(icon(IconName::Plus, 13.))
            .child("New group")
            .on_click(dispatches(NewGroup));
        v_flex()
            .size_full()
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" && this.editing.take().is_some() {
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .child(panel_header(
                "Groups",
                h_flex()
                    .child(
                        tool(
                            "import-groups",
                            IconName::FolderInput,
                            "Import VS Code session groups",
                        )
                        .on_click(dispatches(ImportGroups)),
                    )
                    .child(
                        tool("group-tabs", IconName::ListPlus, "Group the open tabs")
                            .on_click(dispatches(GroupOpenTabs)),
                    )
                    .child(
                        tool("new-group", IconName::Plus, "New group")
                            .on_click(dispatches(NewGroup)),
                    ),
                cx,
            ))
            .child(
                v_flex()
                    .id("group-list")
                    .flex_1()
                    .min_h_0()
                    .scrolls()
                    .px_1()
                    .pb_2()
                    .when(groups.is_empty(), |this| {
                        this.child(
                            div().h(px(220.)).flex_shrink_0().child(empty(
                                IconName::Boxes,
                                "No groups yet",
                                "Drag sessions, terminals, files or pages here to open them together later. You can also group your open tabs.",
                                Some(
                                    Button::new("group-open-tabs")
                                        .small()
                                        .label("Group the open tabs")
                                        .on_click(dispatches(GroupOpenTabs))
                                        .into_any_element(),
                                ),
                                cx,
                            )),
                        )
                    })
                    .children(groups.iter().map(|group| self.group(group, cx)))
                    .child(takes(new, &self.hub, None, None, cx)),
            )
    }
}

pub fn cards(desk: &Entity<Desk>, cx: &App) -> Option<Div> {
    let ink = ink(cx);
    let hub = &desk.read(cx).hub;
    let known = hub.read(cx);
    let groups = desk.read(cx).groups(known).collect::<Vec<_>>();
    (!groups.is_empty()).then(|| {
        v_flex().gap_3().child(heading("Groups", cx)).child(
            div()
                .flex()
                .flex_wrap()
                .gap_2()
                .children(groups.iter().enumerate().map(|(at, group)| {
                    let id = group.id;
                    let (strongest, state) = known.group_state(group, cx);
                    let mut kinds: Vec<&Member> = Vec::new();
                    for member in &group.members {
                        if kinds.iter().all(|seen| {
                            std::mem::discriminant(*seen) != std::mem::discriminant(member)
                                || seen.agent() != member.agent()
                        }) {
                            kinds.push(member);
                        }
                    }
                    let card = v_flex()
                        .id(("group-card", id))
                        .pressable(group.name.clone(), ink)
                        .w(px(CARD))
                        .p_3()
                        .gap_2()
                        .rounded(corner(10.))
                        .border_1()
                        .border_color(ink.outline_strong)
                        .bg(ink.background)
                        .cursor_pointer()
                        .hover(|style| style.bg(ink.raised))
                        .child(
                            h_flex()
                                .gap_2()
                                .child(icon(group.mark.icon(), 14.))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(13.5))
                                        .font_medium()
                                        .child(group.name.clone()),
                                )
                                .children(strongest.map(|activity| state_mark(activity, cx))),
                        )
                        .child(
                            h_flex()
                                .h(px(14.))
                                .gap_1p5()
                                .text_color(ink.muted)
                                .children(
                                    kinds
                                        .iter()
                                        .map(|member| member_glyph(member).mark(13., None)),
                                ),
                        )
                        .child(
                            h_flex()
                                .gap_2()
                                .text_size(px(11.5))
                                .text_color(ink.muted)
                                .child(one_line(state))
                                .when(at < SHORTCUTS, |this| {
                                    this.child(
                                        div()
                                            .text_color(ink.faint)
                                            .child(format!("Ctrl+Shift+{}", at + 1)),
                                    )
                                }),
                        )
                        .on_click(opens(hub, Open::Group(id)));
                    takes(card, hub, Some(id), None, cx)
                })),
        )
    })
}
