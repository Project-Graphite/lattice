use super::beside::{NewScratch, ShowWorkspace};
use super::saved::{self, SavedSpace};
use super::spaces::NewWorkspace;
use super::{NewSession, NewTerminal, Pane, View, Workspace, fresh};
use crate::agents::Origin;
use crate::groups::{Group, Member};
use crate::live::Activity;
use crate::panes::{Rect, Tree};
use crate::scopes::lead;
use crate::theme::{Ink, corner, ink};
use crate::ui::palette::{Act, Glyph, PaletteEvent};
use crate::ui::parts::{Pressed, one_line, plural};
use crate::ui::{Open, agent_icon, ago, heading, icon, state_mark};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::{Sizable, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

const CARD: f32 = 196.;
const MOST_PANES: usize = 4;
const LISTED: f32 = 6.;
const LINE: f32 = 30.;

actions!(lattice, [SwitchWorkspace]);

#[derive(Clone, PartialEq, Action)]
#[action(namespace = lattice, no_json)]
pub struct NewLayout(pub Shape);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    One,
    Columns,
    Rows,
    Large,
    Three,
    Four,
}

impl Shape {
    const ALL: [(Self, &'static str); 6] = [
        (Self::One, "One pane"),
        (Self::Columns, "Side by side"),
        (Self::Rows, "Stacked"),
        (Self::Large, "One large, two small"),
        (Self::Three, "Three columns"),
        (Self::Four, "Four panes"),
    ];

    fn holding(piles: usize) -> Self {
        match piles {
            0 | 1 => Self::One,
            2 => Self::Columns,
            3 => Self::Large,
            _ => Self::Four,
        }
    }

    fn tree(self) -> Tree<()> {
        let pane = || Tree::Pane(());
        let split = |across, parts: Vec<(f32, Tree<()>)>| Tree::Split {
            across,
            parts,
            turned: None,
        };
        let halves = |across| split(across, vec![(0.5, pane()), (0.5, pane())]);
        match self {
            Self::One => pane(),
            Self::Columns => halves(true),
            Self::Rows => halves(false),
            Self::Large => split(true, vec![(0.6, pane()), (0.4, halves(false))]),
            Self::Three => split(true, (0..3).map(|_| (1. / 3., pane())).collect()),
            Self::Four => split(false, vec![(0.5, halves(true)), (0.5, halves(true))]),
        }
    }

    fn tall_tree(self, width: f32) -> Tree<()> {
        let mut tree = self.tree();
        if self != Self::Columns {
            tree.suit(true, width);
        }
        tree
    }
}

fn runs(member: &Member) -> bool {
    matches!(
        member,
        Member::Session { .. } | Member::New { .. } | Member::Terminal { .. }
    )
}

fn piles(members: Vec<Member>, split: bool) -> Vec<Vec<Member>> {
    if !split {
        return vec![members];
    }
    let (running, read): (Vec<_>, Vec<_>) = members.into_iter().partition(runs);
    let mut piles = Vec::<Vec<Member>>::new();
    for (at, member) in running.into_iter().enumerate() {
        match piles.get_mut(at % MOST_PANES) {
            Some(pile) => pile.push(member),
            None => piles.push(vec![member]),
        }
    }
    if piles.len() == MOST_PANES {
        piles[MOST_PANES - 1].extend(read);
    } else if !read.is_empty() {
        piles.push(read);
    }
    piles
}

pub(super) fn free_name(base: &str, taken: &[String]) -> String {
    (2..)
        .map(|number| format!("{base} {number}"))
        .find(|name| !taken.contains(name))
        .unwrap_or_default()
}

fn sketch<L>(
    tree: &Tree<L>,
    (width, height): (f32, f32),
    ink: &Ink,
    inside: impl Fn(&L, Rect) -> Div,
) -> Div {
    let area = Rect {
        w: width * 2.,
        h: height * 2.,
        ..Rect::default()
    };
    div()
        .relative()
        .flex_shrink_0()
        .w(px(width))
        .h(px(height))
        .children(tree.rects(area).into_iter().map(|(leaf, rect)| {
            let rect = Rect {
                x: rect.x / 2.,
                y: rect.y / 2.,
                w: rect.w / 2.,
                h: rect.h / 2.,
            };
            inside(leaf, rect)
                .absolute()
                .left(px(rect.x))
                .top(px(rect.y))
                .w(px(rect.w))
                .h(px(rect.h))
                .overflow_hidden()
                .border_1()
                .border_color(ink.outline_strong)
        }))
}

pub(super) fn outline(tree: &Tree<Pane>, color: Hsla, ink: &Ink) -> Div {
    sketch(tree, (16., 11.), ink, |_, _| {
        div().rounded(px(1.5)).border_color(color)
    })
}

impl Workspace {
    pub(super) fn vacancy(&self) -> Option<u64> {
        let order = self.order();
        if order.len() == 1 {
            return None;
        }
        std::iter::once(self.focused)
            .chain(order.iter().copied())
            .find(|pane| order.contains(pane) && self.pane(*pane).tabs.is_empty())
    }

    pub(super) fn is_vacant(&self, pane: u64) -> bool {
        let order = self.order();
        order.len() > 1 && order.contains(&pane) && self.pane(pane).tabs.is_empty()
    }

    pub(super) fn close_vacant(&mut self, pane: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.prune(pane);
        self.normalize();
        self.settle(window, cx);
        self.focus_active(window, cx);
        self.remember(cx);
        cx.notify();
    }

    fn arranged_space(
        &mut self,
        name: String,
        group: Option<&Group>,
        tree: &Tree<()>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<u64> {
        let folder = group.and_then(|group| {
            group.members.iter().find_map(|member| match member {
                Member::Folder { path } if path.is_dir() => Some(path.clone()),
                _ => None,
            })
        });
        let mut docks = self.docks.clone();
        docks.bottom.open &= docks.bottom.shows.is_some();
        let saved = SavedSpace {
            id: self.free_id(cx),
            name: Some(name),
            arranged: true,
            group: group.map(|group| group.id),
            members: group.map(|group| group.members.clone()).unwrap_or_default(),
            folders: match &folder {
                Some(folder) => vec![folder.clone()],
                None => self.spaces[self.shown].folders.clone(),
            },
            folder: folder.or_else(|| self.desk.read(cx).folder.clone()),
            parent: Some(
                self.spaces[self.shown]
                    .parent
                    .unwrap_or(self.spaces[self.shown].id),
            ),
            docks: Some(docks),
            ..SavedSpace::default()
        };
        self.add_spaces([saved], window, cx);
        if let Some(panes) = tree.filter_map(&mut |()| Some(Pane::new(fresh()))) {
            self.panes = panes;
        }
        let order = self.order();
        self.visited.clear();
        self.visit(order[0]);
        self.focus_active(window, cx);
        self.remember(cx);
        cx.notify();
        order
    }

    pub(super) fn new_layout(&mut self, shape: Shape, window: &mut Window, cx: &mut Context<Self>) {
        let taken = self
            .spaces
            .iter()
            .map(|space| space.name())
            .collect::<Vec<_>>();
        let base = saved::name(None, &self.spaces[self.shown].folders);
        let tree = if self.is_tall(cx) {
            shape.tall_tree(self.area.w)
        } else {
            shape.tree()
        };
        self.arranged_space(free_name(&base, &taken), None, &tree, window, cx);
    }

    fn running_elsewhere(&self, member: &Member, cx: &App) -> Option<u64> {
        if !runs(member) {
            return None;
        }
        let hub = self.hub.read(cx);
        let elsewhere = |tab: u64| self.space_of(tab).is_some_and(|at| at != self.shown);
        hub.grouping
            .opened
            .iter()
            .filter(|opened| opened.member.same(member))
            .map(|opened| opened.tab)
            .chain(self.tabs_where(|tab| {
                matches!(member, Member::Session { id, .. } if tab.view.session_id(cx) == Some(id.as_str()))
            }))
            .find(|&tab| elsewhere(tab))
    }

    pub(super) fn bring(&mut self, what: u64, pane: u64) -> Option<String> {
        let from = self.space_of(what)?;
        let lifted = self.within(from, |this| {
            let (left, lifted) = this.detach(what)?;
            this.tidy(left);
            Some(lifted)
        })?;
        for &tab in &lifted.tabs {
            self.entry_mut(tab).preview = false;
        }
        let known = self.pane_mut(pane);
        let active = known.active;
        known.put(lifted, None);
        known.active = active;
        Some(self.spaces[from].name())
    }

    pub(super) fn show_group(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        let Some(group) = hub.state.groups.get(id).cloned() else {
            return;
        };
        let split = hub.on("panes");
        let open = self.spaces.iter().position(|space| space.group == Some(id));
        let kept = hub
            .screens
            .recent
            .iter()
            .find(|space| space.group == Some(id))
            .map(|space| (space.id, space.members.clone()));
        let known = match (open, &kept) {
            (Some(at), _) => self.spaces[at].members.as_slice(),
            (None, Some((_, known))) => known,
            (None, None) => &[],
        };
        let waiting = group
            .members
            .iter()
            .filter(|member| !matches!(member, Member::Folder { .. }))
            .filter(|member| !hub.member_gone(member))
            .filter(|member| !known.iter().any(|known| known.same(member)))
            .cloned()
            .collect::<Vec<_>>();
        let placed = match (open, kept) {
            (Some(at), _) => {
                self.show_space(at, window, cx);
                waiting.into_iter().map(|member| (None, member)).collect()
            }
            (None, Some((kept, _))) => {
                self.reopen_space(kept, window, cx);
                waiting.into_iter().map(|member| (None, member)).collect()
            }
            (None, None) if waiting.is_empty() => {
                return self.open_group(id, false, window, cx);
            }
            (None, None) => {
                let piles = piles(waiting, split);
                let mut tree = Shape::holding(piles.len()).tree();
                if self.is_tall(cx) {
                    tree.suit(true, self.area.w);
                }
                let panes =
                    self.arranged_space(group.name.clone(), Some(&group), &tree, window, cx);
                panes
                    .into_iter()
                    .zip(piles)
                    .flat_map(|(pane, pile)| {
                        pile.into_iter().map(move |member| (Some(pane), member))
                    })
                    .collect::<Vec<_>>()
            }
        };
        self.spaces[self.shown].members = group.members;
        let mut moved = Vec::new();
        let mut first = None;
        for (pane, member) in placed {
            let pane = pane
                .or_else(|| self.vacancy())
                .unwrap_or_else(|| self.editor_pane());
            if let Some(tab) = self.running_elsewhere(&member, cx) {
                moved.extend(self.bring(tab, pane));
            }
            let Some(tab) = self.member_tab(member, Some(pane), window, cx) else {
                continue;
            };
            first = first.or(Some(tab));
            let holder = self.pane_mut(pane);
            if holder.tabs.contains(&tab) && holder.active.is_none() {
                holder.active = Some(tab);
            }
        }
        if let Some(first) = first {
            for pane in self.order() {
                if self.is_vacant(pane) && open.is_none() {
                    self.prune(pane);
                }
            }
            self.activate(Some(first), window, cx);
        }
        moved.sort();
        moved.dedup_by(|a, b| a == b);
        if !moved.is_empty() {
            self.say(
                format!("Moved what was running here from {}", moved.join(" and ")).into(),
                false,
                cx,
            );
        }
    }

    pub(super) fn follow_groups(&mut self, cx: &mut Context<Self>) {
        let groups = &self.hub.read(cx).state.groups;
        for space in &mut self.spaces {
            if let Some(id) = space.group {
                match groups.get(id) {
                    Some(group) => space.name = Some(group.name.clone()),
                    None => space.group = None,
                }
            }
        }
        let shown = self.spaces[self.shown].group;
        self.hub.update(cx, |hub, _| {
            for space in &mut hub.screens.recent {
                space.group = space.group.filter(|&id| hub.state.groups.get(id).is_some());
            }
        });
        self.desk.update(cx, |desk, _| desk.group = shown);
    }

    pub(super) fn vacant(
        &self,
        pane: u64,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let ink = ink(cx);
        let hub = self.hub.read(cx);
        let sight = self.desk.read(cx).sight(hub);
        let height = self.rect_of(pane, window).h;
        let open = self.tabs.iter().filter_map(|tab| tab.view.session_id(cx));
        let open = open.collect::<Vec<_>>();
        let sessions = hub
            .index
            .sessions
            .iter()
            .filter(|session| {
                session.origin != Origin::Headless
                    && !session.archived
                    && !hub.state.archived.contains(&session.id)
                    && !open.contains(&session.id.as_str())
                    && sight.has(&session.id, session.cwd.as_deref())
            })
            .take(((height - 170.) / LINE).clamp(0., LISTED) as usize)
            .map(|session| {
                (
                    session.id.clone(),
                    session.agent,
                    session.title.clone(),
                    ago(session.updated_ms),
                )
            })
            .collect::<Vec<_>>();
        let start = |id: &'static str, glyph, label: &'static str, action: &'static dyn Action| {
            Button::new((id, pane))
                .small()
                .icon(icon(glyph, 13.))
                .label(label)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.focus_pane(pane, cx);
                    window.dispatch_action(action.boxed_clone(), cx);
                }))
        };
        v_flex()
            .size_full()
            .bg(ink.background)
            .items_center()
            .justify_center()
            .gap_3()
            .p_4()
            .text_size(px(13.))
            .text_color(ink.muted)
            .child("Drop a tab here or open a new one")
            .child(
                h_flex()
                    .flex_wrap()
                    .justify_center()
                    .gap_2()
                    .child(start("vacant-new", IconName::Plus, "New tab", &NewSession))
                    .child(start(
                        "vacant-terminal",
                        IconName::SquareTerminal,
                        "Terminal",
                        &NewTerminal,
                    ))
                    .child(
                        Button::new(("vacant-close", pane))
                            .small()
                            .icon(icon(IconName::Close, 13.))
                            .label("Close pane")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.close_vacant(pane, window, cx);
                            })),
                    ),
            )
            .child(
                v_flex()
                    .w_full()
                    .max_w(px(420.))
                    .children(sessions.into_iter().enumerate().map(
                        |(at, (id, agent, title, when))| {
                            h_flex()
                                .id(("vacant-session", at))
                                .pressable(title.clone(), ink)
                                .h(px(LINE))
                                .px_2()
                                .gap_2()
                                .rounded(corner(6.))
                                .cursor_pointer()
                                .hover(|style| style.bg(ink.raised).text_color(ink.text))
                                .child(agent_icon(Some(agent), 14.))
                                .child(one_line(title))
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .text_size(px(11.5))
                                        .text_color(ink.faint)
                                        .child(when),
                                )
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    let open = Open::Session(id.clone());
                                    if let Some(id) = this.place(open, Some(pane), window, cx) {
                                        this.activate(Some(id), window, cx);
                                    }
                                }))
                        },
                    )),
            )
    }

    fn picture(&self, at: usize, cx: &App) -> Choice {
        let hub = self.hub.read(cx);
        let space = &self.spaces[at];
        let pictured = |pane: &Pane| {
            let active = pane.active.map(|id| self.entry(id));
            Some(Pictured {
                glyph: match active {
                    Some(tab) => Some(tab.view.glyph(cx)),
                    None => (!pane.tabs.is_empty()).then_some(Glyph::Named(IconName::House)),
                },
                title: active
                    .map(|tab| tab.view.title(cx).into())
                    .unwrap_or_default(),
                more: pane.tabs.len().saturating_sub(1),
                state: pane
                    .tabs
                    .iter()
                    .filter_map(|&id| match &self.entry(id).view {
                        View::Session(view) => view.read(cx).activity(cx),
                        _ => None,
                    })
                    .find(|state| *state != Activity::Idle),
            })
        };
        let tabs = self.tabs_of(at).len();
        let group = space.group.and_then(|id| hub.state.groups.get(id));
        let detail = match self.space_activity(at, cx) {
            Some((_, said)) => said,
            None => plural(tabs, "tab"),
        };
        Choice {
            shown: at == self.shown,
            tree: self.panes_of(at).filter_map(&mut |pane| pictured(pane)),
            ..Choice::new(
                Section::Open,
                group.map_or(IconName::AppWindow, |group| group.mark.icon()),
                space.name(),
                detail,
                Act::Dispatch(Box::new(ShowWorkspace(space.id))),
            )
        }
    }

    pub(super) fn show_layouts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.is_some() {
            self.hide_palette(window, cx);
            return;
        }
        let hub = self.hub.read(cx);
        let mut choices = self
            .family()
            .into_iter()
            .map(|at| self.picture(at, cx))
            .collect::<Vec<_>>();
        let here = lead(&hub.scopes, self.spaces[self.shown].id);
        for scope in &hub.scopes {
            if !scope.closed && scope.space != here && lead(&hub.scopes, scope.space) == scope.space
            {
                let folder = scope.folders.first().map(|folder| hub.short(folder));
                choices.push(Choice::new(
                    Section::Beside,
                    IconName::AppWindow,
                    scope.name.clone(),
                    folder.unwrap_or_default(),
                    Act::Dispatch(Box::new(ShowWorkspace(scope.space))),
                ));
            }
        }
        let is_tall = self.is_tall(cx);
        for (shape, name) in Shape::ALL {
            if shape == Shape::One || hub.on("panes") {
                let act = Act::Dispatch(Box::new(NewLayout(shape)));
                let (tree, name) = match shape {
                    _ if !is_tall => (shape.tree(), name),
                    Shape::Three => (shape.tall_tree(self.area.w), "Three rows"),
                    _ => (shape.tall_tree(self.area.w), name),
                };
                choices.push(Choice {
                    tree: tree.filter_map(&mut |()| Some(Pictured::default())),
                    ..Choice::new(Section::New, IconName::Plus, name, "", act)
                });
            }
        }
        let bound = self
            .spaces
            .iter()
            .filter_map(|space| space.group)
            .collect::<Vec<_>>();
        if hub.on("groups") {
            let groups = self.desk.read(cx).groups(hub);
            choices.extend(
                groups
                    .filter(|group| !bound.contains(&group.id) && !group.members.is_empty())
                    .map(|group| {
                        Choice::new(
                            Section::Other,
                            group.mark.icon(),
                            group.name.clone(),
                            hub.group_state(group, cx).1,
                            Act::Open(Open::Group(group.id)),
                        )
                    }),
            );
        }
        choices.push(Choice::new(
            Section::Other,
            IconName::FolderOpen,
            "Open a workspace…",
            "A folder or a closed workspace",
            Act::Dispatch(Box::new(NewWorkspace)),
        ));
        choices.push(Choice::new(
            Section::Other,
            IconName::FlaskConical,
            "Scratch",
            "An empty folder for temporary work",
            Act::Dispatch(Box::new(NewScratch)),
        ));
        let aimed = choices
            .iter()
            .position(|choice| choice.shown)
            .unwrap_or_default();
        let picker = cx.new(|cx| Picker {
            focus: cx.focus_handle(),
            choices,
            aimed,
            is_tall,
        });
        window.focus(&picker.focus_handle(cx), cx);
        self.raise(picker, false, window, cx);
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Section {
    Open,
    Beside,
    New,
    Other,
}

impl Section {
    const ALL: [(Self, &'static str); 4] = [
        (Self::Open, "This workspace"),
        (Self::Beside, "Other workspaces"),
        (Self::New, "New layout in this workspace"),
        (Self::Other, "Open from a group or folder"),
    ];
}

#[derive(Clone, Default)]
struct Pictured {
    glyph: Option<Glyph>,
    title: SharedString,
    more: usize,
    state: Option<Activity>,
}

struct Choice {
    section: Section,
    glyph: IconName,
    name: SharedString,
    detail: SharedString,
    shown: bool,
    tree: Option<Tree<Pictured>>,
    act: Act,
}

impl Choice {
    fn new(
        section: Section,
        glyph: IconName,
        name: impl Into<SharedString>,
        detail: impl Into<SharedString>,
        act: Act,
    ) -> Self {
        Self {
            section,
            glyph,
            name: name.into(),
            detail: detail.into(),
            shown: false,
            tree: None,
            act,
        }
    }
}

struct Picker {
    focus: FocusHandle,
    choices: Vec<Choice>,
    aimed: usize,
    is_tall: bool,
}

impl EventEmitter<PaletteEvent> for Picker {}

impl Focusable for Picker {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Picker {
    fn choose(&mut self, at: usize, cx: &mut Context<Self>) {
        let choice = &self.choices[at];
        cx.emit(if choice.shown {
            PaletteEvent::Closed
        } else {
            PaletteEvent::Chosen(choice.act.clone())
        });
    }

    fn pressed(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let keys = &event.keystroke;
        if keys.modifiers.modified() {
            return;
        }
        let count = self.choices.len();
        let section = self.choices[self.aimed].section;
        let starts = |wanted: &dyn Fn(Section) -> bool| {
            (0..count).find(|&at| wanted(self.choices[at].section))
        };
        self.aimed = match keys.key.as_str() {
            "escape" => return cx.emit(PaletteEvent::Closed),
            "enter" | "space" => return self.choose(self.aimed, cx),
            "right" => (self.aimed + 1) % count,
            "left" => (self.aimed + count - 1) % count,
            "down" => (self.aimed..count)
                .find(|&at| self.choices[at].section != section)
                .unwrap_or(0),
            "up" => {
                let above = (0..self.aimed)
                    .rev()
                    .map(|at| self.choices[at].section)
                    .find(|&known| known != section)
                    .unwrap_or(Section::Other);
                starts(&|known| known == above).unwrap_or(0)
            }
            key => match key.parse::<usize>() {
                Ok(at)
                    if at > 0
                        && self
                            .choices
                            .get(at - 1)
                            .is_some_and(|c| c.section == Section::Open) =>
                {
                    return self.choose(at - 1, cx);
                }
                _ => return,
            },
        };
        cx.stop_propagation();
        cx.notify();
    }

    fn card(&self, at: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let ink = ink(cx);
        let choice = &self.choices[at];
        let aimed = at == self.aimed;
        let small = choice.section != Section::Open;
        let picture = choice.tree.as_ref().map(|tree| {
            let size = match (small, self.is_tall) {
                (true, false) => (84., 54.),
                (true, true) => (54., 84.),
                (false, false) => (CARD - 24., 104.),
                (false, true) => (CARD - 24., 208.),
            };
            sketch(tree, size, ink, |pane, rect| {
                let titled = rect.w >= 60. && rect.h >= 40. && !pane.title.is_empty();
                v_flex()
                    .relative()
                    .rounded(px(if small { 3. } else { 5. }))
                    .bg(ink.raised)
                    .items_center()
                    .justify_center()
                    .gap_1()
                    .children(
                        pane.glyph
                            .map(|glyph| glyph.icon(14.).text_color(ink.muted)),
                    )
                    .when(titled, |this| {
                        this.child(
                            div()
                                .w_full()
                                .px_1()
                                .text_center()
                                .truncate()
                                .text_size(px(11.))
                                .text_color(ink.muted)
                                .child(pane.title.clone()),
                        )
                    })
                    .children(pane.state.map(|state| {
                        div()
                            .absolute()
                            .top(px(3.))
                            .right(px(3.))
                            .child(state_mark(state, cx))
                    }))
                    .when(pane.more > 0 && titled, |this| {
                        this.child(
                            div()
                                .absolute()
                                .bottom(px(1.))
                                .right(px(4.))
                                .text_size(px(11.))
                                .text_color(ink.muted)
                                .child(format!("+{}", pane.more)),
                        )
                    })
            })
        });
        let keys = (choice.section == Section::Open && at < 9).then(|| format!("{}", at + 1));
        v_flex()
            .id(("layout", at))
            .named(choice.name.clone())
            .p_3()
            .gap_2()
            .rounded(corner(10.))
            .border_1()
            .border_color(if aimed {
                ink.muted
            } else if choice.shown {
                ink.outline_strong
            } else {
                ink.outline
            })
            .when(choice.shown || aimed, |this| {
                this.bg(ink.overlay.opacity(0.6))
            })
            .cursor_pointer()
            .hover(|style| style.bg(ink.overlay))
            .map(|this| match choice.section {
                Section::New => this.w(px(110.)).items_center(),
                _ => this.w(px(CARD)),
            })
            .children(picture)
            .map(|this| match choice.section {
                Section::New => this.child(
                    div()
                        .text_center()
                        .text_size(px(11.5))
                        .text_color(ink.muted)
                        .child(choice.name.clone()),
                ),
                _ => this.child(
                    v_flex()
                        .gap_0p5()
                        .child(
                            h_flex()
                                .gap_1p5()
                                .child(icon(choice.glyph, 13.))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .font_medium()
                                        .child(choice.name.clone()),
                                )
                                .children(keys.map(|keys| {
                                    div()
                                        .flex_shrink_0()
                                        .text_size(px(11.))
                                        .text_color(ink.faint)
                                        .child(keys)
                                })),
                        )
                        .child(
                            div()
                                .truncate()
                                .text_size(px(11.5))
                                .text_color(ink.muted)
                                .child(if choice.shown {
                                    format!("On screen, {}", choice.detail).into()
                                } else {
                                    choice.detail.clone()
                                }),
                        ),
                ),
            })
            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                if this.aimed != at {
                    this.aimed = at;
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, _, _, cx| this.choose(at, cx)))
    }
}

impl Render for Picker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let room = window.viewport_size();
        let used = Section::ALL
            .into_iter()
            .filter(|(section, _)| self.choices.iter().any(|choice| choice.section == *section))
            .collect::<Vec<_>>();
        let sections = used.into_iter().map(|(section, title)| {
            let cards = (0..self.choices.len())
                .filter(|&at| self.choices[at].section == section)
                .map(|at| self.card(at, cx))
                .collect::<Vec<_>>();
            v_flex()
                .gap_2()
                .child(heading(title, cx))
                .child(div().flex().flex_wrap().gap_2().children(cards))
        });
        let sections = sections.collect::<Vec<_>>();
        v_flex()
            .id("layouts")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event, _, cx| this.pressed(event, cx)))
            .w(px(864_f32.min(f32::from(room.width) - 48.)))
            .max_h(px(f32::from(room.height) - 130.))
            .overflow_y_scroll()
            .p_4()
            .gap_4()
            .rounded(corner(14.))
            .border_1()
            .border_color(ink.outline_strong)
            .bg(ink.surface)
            .text_size(px(13.))
            .shadow_lg()
            .children(sections)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    fn session(id: usize) -> Member {
        Member::Session {
            id: id.to_string(),
            name: String::new(),
            agent: None,
        }
    }

    fn page(url: &str) -> Member {
        Member::Web {
            url: url.to_owned(),
        }
    }

    #[test]
    fn what_runs_gets_its_own_pane_and_what_is_read_shares_one() {
        let sizes = |running: usize, read: usize, split| {
            let members = (0..running)
                .map(session)
                .chain((0..read).map(|at| page(&at.to_string())));
            piles(members.collect(), split)
                .iter()
                .map(Vec::len)
                .collect::<Vec<_>>()
        };
        assert_eq!(sizes(4, 0, true), [1, 1, 1, 1]);
        assert_eq!(sizes(2, 3, true), [1, 1, 3]);
        assert_eq!(sizes(4, 2, true), [1, 1, 1, 3]);
        assert_eq!(sizes(6, 0, true), [2, 2, 1, 1]);
        assert_eq!(sizes(0, 3, true), [3]);
        assert_eq!(sizes(4, 2, false), [6]);
    }

    #[test]
    fn every_shape_has_a_pane_for_each_pile() {
        for count in 1..=6 {
            let panes = Shape::holding(count).tree().leaves().len();
            assert_eq!(panes, count.min(MOST_PANES));
        }
        let panes = Shape::ALL.map(|(shape, _)| shape.tree().leaves().len());
        assert_eq!(panes, [1, 2, 2, 3, 3, 4]);
        assert_eq!(
            free_name("app", &["app".to_owned(), "app 2".to_owned()]),
            "app 3"
        );
    }
}
