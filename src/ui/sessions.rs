use super::background;
use super::changes::review;
use super::deleting;
use super::desk::{Desk, elsewhere};
use super::drag::{Dragged, Load};
use super::groups::add_menu;
use super::{
    Hub, Open, agent_icon, ago, context, empty, heading, icon, panel_header, row, state_mark, tool,
    until,
};
use crate::agents::background::{attach, logs};
use crate::agents::launch::{self, attach_command, can_resume, resume_command, windows_terminal};
use crate::agents::said::{self, Found, Hit, Within};
use crate::agents::{Agent, Origin, SessionRecord};
use crate::custom;
use crate::files;
use crate::handed::SESSION;
use crate::live::{Activity, LiveSession};
use crate::settings::State;
use crate::terminal::Launch;
use crate::theme::ink;
use crate::wsl;
use beacon_core::Request;
use gpui_kit::assets::IconName;
use gpui_kit::base::{VirtualListScrollHandle, v_virtual_list};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::{Selectable, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

const HEADER_HEIGHT: Pixels = px(30.);
const SESSION_HEIGHT: Pixels = px(46.);
const SAID_HEIGHT: Pixels = px(80.);
const TYPING_RESTS: Duration = Duration::from_millis(120);
const LETTERS_NEEDED: usize = 2;
const DAY_MS: u64 = 86_400_000;
const FOLDED: [&str; 2] = ["Hidden", "Archived"];

#[derive(Clone, Copy, PartialEq)]
enum List {
    Pinned,
    Own,
}

fn list_of(state: &State, session: &SessionRecord) -> Option<List> {
    if session.archived || state.archived.contains(&session.id) {
        None
    } else if state.pinned.contains(&session.id) {
        Some(List::Pinned)
    } else {
        state.own_order.then_some(List::Own)
    }
}

impl Hub {
    pub(super) fn leave_deleted_folder(
        &mut self,
        launch: &mut Launch,
        agent: Agent,
        cx: &mut Context<Self>,
    ) {
        if let Some(told) = launch::leave_deleted_folder(launch, agent, &self.paths.home) {
            self.say(told, cx);
        }
    }

    pub(super) fn open_in_windows_terminal(
        &mut self,
        wt: &Path,
        launch: Result<Launch, String>,
        cx: &mut Context<Self>,
    ) {
        match launch.and_then(|launch| launch::open_in_windows_terminal(wt, launch)) {
            Ok(()) => wsl::expect_a_session(),
            Err(problem) => self.fail(problem, cx),
        }
    }

    pub(super) fn arrange_session(&mut self, id: &str, onto: &str, cx: &mut Context<Self>) {
        let list = self
            .session(onto)
            .and_then(|session| list_of(&self.state, session));
        let Some(list) = list else {
            return;
        };
        let ids = self
            .index
            .sessions
            .iter()
            .filter(|session| list_of(&self.state, session) == Some(list))
            .map(|session| session.id.as_str())
            .collect::<Vec<_>>();
        let saved = match list {
            List::Pinned => &self.state.pinned_order,
            List::Own => &self.state.session_order,
        };
        let order = custom::moved(&custom::arranged(ids, saved), id, onto);
        match list {
            List::Pinned => self.state.pinned_order = order,
            List::Own => self.state.session_order = order,
        }
        self.save_state(cx);
        cx.notify();
    }
}

type HubAct = Box<dyn Fn(&mut Hub, &mut Context<Hub>)>;

#[derive(Clone, PartialEq)]
enum Line {
    Header(&'static str, usize),
    Live(usize),
    Hidden(usize),
    Past(usize),
    Job(usize),
    Said(usize),
}

pub struct SessionsPanel {
    hub: Entity<Hub>,
    desk: Entity<Desk>,
    search: Entity<InputState>,
    away: usize,
    headless: bool,
    agent: Option<Agent>,
    unfolded: HashSet<&'static str>,
    alerts_open: bool,
    stale: bool,
    lines: Vec<Line>,
    sizes: Rc<Vec<Size<Pixels>>>,
    scroll: VirtualListScrollHandle,
    pub selected: Option<String>,
    asked: Option<(String, u64, Vec<Within>)>,
    found: Found,
    _searching: Option<Task<()>>,
    _subscriptions: [Subscription; 3],
}

pub enum SessionsEvent {
    Menu(Point<Pixels>, Entity<PopupMenu>),
}

impl EventEmitter<SessionsEvent> for SessionsPanel {}

impl SessionsPanel {
    pub fn new(desk: Entity<Desk>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hub = desk.read(cx).hub.clone();
        let search =
            cx.new(|cx| InputState::new(window, cx).placeholder("Search titles and messages"));
        Self {
            _subscriptions: [
                cx.observe(&hub, |this, _, cx| this.changed(cx)),
                cx.observe(&desk, |this, _, cx| this.changed(cx)),
                cx.subscribe(&search, |this, _, event, cx| {
                    if matches!(event, InputEvent::Change) {
                        this.changed(cx);
                    }
                }),
            ],
            hub,
            desk,
            search,
            away: 0,
            headless: false,
            agent: None,
            unfolded: HashSet::new(),
            alerts_open: false,
            stale: true,
            lines: Vec::new(),
            sizes: Rc::default(),
            scroll: VirtualListScrollHandle::new(),
            selected: None,
            asked: None,
            found: Found::default(),
            _searching: None,
        }
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.stale = true;
        cx.notify();
    }

    fn listen(&mut self, cx: &mut Context<Self>) {
        let query = self.search.read(cx).value().trim().to_owned();
        if query.chars().count() < LETTERS_NEEDED {
            self.asked = None;
            self.found = Found::default();
            self._searching = None;
            return;
        }
        let hub = self.hub.read(cx);
        let sight = self.desk.read(cx).sight(hub);
        let sessions = hub
            .index
            .sessions
            .iter()
            .filter(|session| self.agent.is_none_or(|agent| agent == session.agent))
            .filter(|session| self.headless || session.origin != Origin::Headless)
            .map(|session| Within {
                session: session.id.clone(),
                agent: session.agent,
                transcript: session.transcript.clone(),
                here: sight.has(&session.id, session.cwd.as_deref()),
            })
            .collect::<Vec<_>>();
        let asked = (query, hub.index.said.edition, sessions);
        if self.asked.as_ref() == Some(&asked) {
            return;
        }
        self.asked = Some(asked.clone());
        let (database, (query, _, sessions)) = (hub.paths.index(), asked);
        self._searching = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TYPING_RESTS).await;
            let found = cx
                .background_spawn(async move { said::search(&database, &query, sessions) })
                .await;
            this.update(cx, |this, cx| {
                match found {
                    Ok(found) => this.found = found,
                    Err(error) => this.hub.update(cx, |hub, cx| {
                        hub.fail(format!("Could not search the messages: {error}"), cx);
                    }),
                }
                this.changed(cx);
            })
            .ok();
        }));
    }

    fn arrange(&mut self, cx: &App) {
        let hub = self.hub.read(cx);
        self.agent = self.agent.filter(|agent| hub.on(agent.key()));
        let search = self.search.read(cx).value().to_lowercase();
        let sight = self.desk.read(cx).sight(hub);
        let away = RefCell::new(self.found.elsewhere.iter().cloned().collect::<HashSet<_>>());
        let matches = |id: &str, title: &str, cwd: Option<&Path>, agent: Option<Agent>| {
            let wanted = self.agent.is_none_or(|wanted| agent == Some(wanted))
                && (search.is_empty()
                    || title.to_lowercase().contains(&search)
                    || cwd
                        .is_some_and(|cwd| cwd.to_string_lossy().to_lowercase().contains(&search)));
            let here = sight.has(id, cwd);
            if wanted && !here {
                away.borrow_mut().insert(id.to_owned());
            }
            wanted && here
        };
        let of = |sessions: &[LiveSession], line: fn(usize) -> Line| {
            sessions
                .iter()
                .enumerate()
                .filter(|(_, session)| {
                    (self.headless || !session.headless)
                        && matches(
                            &session.id,
                            &session.title,
                            session.cwd.as_deref(),
                            session.agent,
                        )
                })
                .map(|(index, _)| line(index))
                .collect::<Vec<_>>()
        };
        let live = of(&hub.live.sessions, Line::Live);
        let hidden = of(&hub.live.hidden, Line::Hidden);
        let running = hub
            .live
            .sessions
            .iter()
            .chain(&hub.live.hidden)
            .map(|session| session.id.as_str())
            .collect::<HashSet<_>>();
        let now = super::now_ms();
        let mut groups = [
            ("Now", live),
            ("Hidden", hidden),
            ("Pinned", Vec::new()),
            ("Last 24 hours", Vec::new()),
            ("Last 7 days", Vec::new()),
            ("Last 30 days", Vec::new()),
            ("Older", Vec::new()),
            ("My order", Vec::new()),
            ("Archived", Vec::new()),
        ];
        let jobs = hub
            .jobs
            .iter()
            .enumerate()
            .filter(|(_, job)| {
                !running.contains(job.session_id.as_str())
                    && !hub.state.archived.contains(&job.session_id)
                    && matches(
                        &job.session_id,
                        &job.name,
                        Some(&job.cwd),
                        Some(Agent::Claude),
                    )
            })
            .map(|(index, _)| Line::Job(index))
            .collect::<Vec<_>>();
        for (index, session) in hub.index.sessions.iter().enumerate() {
            if running.contains(session.id.as_str())
                || (hub.job(&session.id).is_some() && !hub.state.archived.contains(&session.id))
                || (!self.headless && session.origin == Origin::Headless)
                || !matches(
                    &session.id,
                    &session.title,
                    session.cwd.as_deref(),
                    Some(session.agent),
                )
            {
                continue;
            }
            let age = now.saturating_sub(session.updated_ms);
            let group = if session.archived || hub.state.archived.contains(&session.id) {
                8
            } else if hub.state.pinned.contains(&session.id) {
                2
            } else if hub.state.own_order {
                7
            } else if age < DAY_MS {
                3
            } else if age < 7 * DAY_MS {
                4
            } else if age < 30 * DAY_MS {
                5
            } else {
                6
            };
            groups[group].1.push(Line::Past(index));
        }
        for (group, saved) in [(2, &hub.state.pinned_order), (7, &hub.state.session_order)] {
            let lines = &mut groups[group].1;
            let id = |line: &Line| match line {
                Line::Past(at) => hub.index.sessions[*at].id.as_str(),
                _ => "",
            };
            let order = custom::arranged(lines.iter().map(id).collect(), saved)
                .into_iter()
                .enumerate()
                .map(|(at, id)| (id, at))
                .collect::<HashMap<_, _>>();
            lines.sort_by_key(|line| order.get(id(line)).copied());
        }
        self.away = away.into_inner().len();
        self.lines.clear();
        let mut groups = Vec::from(groups);
        groups.insert(2, ("Background", jobs));
        for (name, lines) in groups {
            if !lines.is_empty() {
                self.lines.push(Line::Header(name, lines.len()));
                if !FOLDED.contains(&name) || self.unfolded.contains(name) || !search.is_empty() {
                    self.lines.extend(lines);
                }
            }
        }
        if !self.found.hits.is_empty() {
            self.lines
                .push(Line::Header("In conversations", self.found.count));
            self.lines
                .extend((0..self.found.hits.len()).map(Line::Said));
        }
        self.sizes = Rc::new(
            self.lines
                .iter()
                .map(|line| {
                    size(
                        px(0.),
                        match line {
                            Line::Header(..) => HEADER_HEIGHT,
                            Line::Said(_) => SAID_HEIGHT,
                            _ => SESSION_HEIGHT,
                        },
                    )
                })
                .collect(),
        );
    }

    fn line(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let hub = self.hub.read(cx);
        match self.lines[index].clone() {
            Line::Header(name, count) => h_flex()
                .id(name)
                .h(HEADER_HEIGHT)
                .px_3()
                .pt_1()
                .gap_2()
                .child(heading(name, cx))
                .child(
                    div()
                        .text_size(px(11.5))
                        .text_color(ink(cx).muted)
                        .child(count.to_string()),
                )
                .when(FOLDED.contains(&name), |this| {
                    this.cursor_pointer()
                        .child(
                            icon(
                                if self.unfolded.contains(name) {
                                    IconName::ChevronDown
                                } else {
                                    IconName::ChevronRight
                                },
                                12.,
                            )
                            .text_color(ink(cx).muted),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !this.unfolded.remove(name) {
                                this.unfolded.insert(name);
                            }
                            this.changed(cx);
                        }))
                })
                .into_any_element(),
            line @ (Line::Live(at) | Line::Hidden(at)) => {
                let sessions = if matches!(line, Line::Live(_)) {
                    &hub.live.sessions
                } else {
                    &hub.live.hidden
                };
                let Some(session) = sessions.get(at) else {
                    return div().into_any_element();
                };
                let snoozed = session
                    .beacon
                    .as_ref()
                    .and_then(|beacon| beacon.snoozed_until_ms);
                let detail = [
                    hub.job(&session.id).map(|_| "Background".to_owned()),
                    snoozed.map(|until_ms| format!("Quiet for {}", until(until_ms))),
                    session.cwd.as_deref().map(files::name),
                    session
                        .cwd
                        .as_deref()
                        .and_then(wsl::split)
                        .map(|(distro, _)| distro),
                    session.doing.clone(),
                ]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" · ");
                self.session_row(
                    session.id.clone(),
                    state_mark(session.activity, cx),
                    session.title.clone(),
                    session.agent,
                    detail,
                    ago(session.since_ms),
                    cx,
                )
            }
            Line::Said(at) => match self.found.hits.get(at) {
                Some(hit) => self.said_row(hit, cx),
                None => div().into_any_element(),
            },
            Line::Job(at) => {
                let Some(job) = hub.jobs.get(at) else {
                    return div().into_any_element();
                };
                self.session_row(
                    job.session_id.clone(),
                    state_mark(hub.job_activity(job), cx),
                    job.name.clone(),
                    Some(Agent::Claude),
                    format!(
                        "Background · {} · {}",
                        job.state.label(),
                        files::name(&job.cwd)
                    ),
                    ago(job.updated_ms),
                    cx,
                )
            }
            Line::Past(at) => {
                let Some(session) = hub.index.sessions.get(at) else {
                    return div().into_any_element();
                };
                let detail = [
                    session.cwd.as_deref().map(files::name),
                    session
                        .cwd
                        .as_deref()
                        .and_then(wsl::split)
                        .map(|(distro, _)| distro),
                    session.branch.clone(),
                ]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" · ");
                self.session_row(
                    session.id.clone(),
                    div().into_any_element(),
                    session.title.clone(),
                    Some(session.agent),
                    detail,
                    ago(session.updated_ms),
                    cx,
                )
            }
        }
    }

    fn said_row(&self, hit: &Hit, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        let Some(session) = self.hub.read(cx).session(&hit.session) else {
            return div().into_any_element();
        };
        let open = Open::Message {
            session: hit.session.clone(),
            query: self.search.read(cx).value().trim().to_owned(),
            place: hit.place,
        };
        let marked = HighlightStyle {
            color: Some(ink.text),
            font_weight: Some(FontWeight::BOLD),
            ..HighlightStyle::default()
        };
        let who = if hit.by_you {
            "You"
        } else {
            session.agent.name()
        };
        row(
            SharedString::from(format!("said-{}", hit.session)),
            false,
            cx,
        )
        .h(SAID_HEIGHT)
        .items_start()
        .pt(px(5.))
        .cursor_pointer()
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap(px(1.))
                .child(
                    div()
                        .truncate()
                        .text_size(px(13.))
                        .child(session.title.clone()),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .line_height(px(16.))
                        .line_clamp(2)
                        .text_color(ink.muted)
                        .child(
                            StyledText::new(hit.excerpt.clone()).with_highlights(
                                hit.marks.iter().map(|mark| (mark.clone(), marked)),
                            ),
                        ),
                )
                .child(
                    h_flex()
                        .gap_1p5()
                        .text_size(px(11.5))
                        .text_color(ink.muted)
                        .child(agent_icon(Some(session.agent), 12.))
                        .child(div().flex_1().min_w_0().truncate().child(if hit.times > 1 {
                            format!("{who} · {} messages", hit.times)
                        } else {
                            who.to_owned()
                        }))
                        .children(hit.at_ms.map(ago)),
                ),
        )
        .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
            let open = if event.modifiers().control || event.click_count() > 1 {
                Open::Kept(Box::new(open.clone()))
            } else {
                open.clone()
            };
            this.hub.update(cx, |hub, cx| hub.open(open, cx));
        }))
        .into_any_element()
    }

    fn place_of(&self, id: &str, cx: &App) -> Option<usize> {
        let sessions = &self.hub.read(cx).index.sessions;
        self.lines.iter().position(|line| {
            matches!(line, Line::Past(at) if sessions.get(*at).is_some_and(|known| known.id == id))
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn session_row(
        &self,
        id: String,
        mark: AnyElement,
        title: String,
        agent: Option<Agent>,
        detail: String,
        when: String,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ink = ink(cx);
        let selected = self.selected.as_ref() == Some(&id);
        let opened = id.clone();
        let kept = id.clone();
        let menu = id.clone();
        let dragged = Dragged::opening(Open::Session(id.clone()), title.clone())
            .holding(self.hub.read(cx).session_member(&id));
        let hub = self.hub.read(cx);
        let fill = hub.fill(&id);
        let list = hub
            .session(&id)
            .and_then(|session| list_of(&hub.state, session));
        let (hub, panel, onto, over) = (self.hub.clone(), cx.entity(), id.clone(), id.clone());
        let line = ink.text;
        let takes = move |dragged: &Dragged, onto: &str, cx: &App| match &dragged.load {
            Load::Open(Open::Session(carried)) if list.is_some() && carried != onto => {
                let hub = hub.read(cx);
                let theirs = hub
                    .session(carried)
                    .and_then(|session| list_of(&hub.state, session));
                (theirs == list).then(|| carried.clone())
            }
            _ => None,
        };
        let marks = takes.clone();
        row(SharedString::from(id), selected, cx)
            .h(SESSION_HEIGHT)
            .drag_over::<Dragged>(move |style, dragged, _, cx| {
                let Some(carried) = marks(dragged, &over, cx) else {
                    return style;
                };
                let panel = panel.read(cx);
                let style = style.border_color(line);
                if panel.place_of(&carried, cx) < panel.place_of(&over, cx) {
                    style.border_b_2()
                } else {
                    style.border_t_2()
                }
            })
            .on_drop(cx.listener(move |this, dragged: &Dragged, _, cx| {
                if let Some(carried) = takes(dragged, &onto, cx) {
                    this.hub
                        .update(cx, |hub, cx| hub.arrange_session(&carried, &onto, cx));
                }
            }))
            .cursor_pointer()
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(1.))
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(13.))
                                    .child(title),
                            )
                            .child(mark),
                    )
                    .child(
                        h_flex()
                            .gap_1p5()
                            .text_size(px(11.5))
                            .text_color(ink.muted)
                            .child(agent_icon(agent, 12.))
                            .child(div().flex_1().min_w_0().truncate().child(detail))
                            .children(fill.map(|fill| context::mark(fill, "row-context", cx)))
                            .child(when),
                    ),
            )
            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                let open = Open::Session(opened.clone());
                let open = if event.modifiers().control || event.click_count() > 1 {
                    Open::Kept(Box::new(open))
                } else {
                    open
                };
                this.hub.update(cx, |hub, cx| hub.open(open, cx));
            }))
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |this, _, _, cx| {
                    let open = Open::Kept(Box::new(Open::Session(kept.clone())));
                    this.hub.update(cx, |hub, cx| hub.open(open, cx));
                }),
            )
            .on_drag(dragged, Dragged::preview)
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    let menu = this.menu(&menu, window, cx);
                    cx.emit(SessionsEvent::Menu(event.position, menu));
                }),
            )
            .into_any_element()
    }

    fn menu(&self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> Entity<PopupMenu> {
        let hub = self.hub.clone();
        let record: Option<SessionRecord> = hub.read(cx).session(id).cloned();
        let id = id.to_owned();
        let pinned = hub.read(cx).state.pinned.contains(&id);
        let archived = hub.read(cx).state.archived.contains(&id);
        let known = &hub.read(cx).live;
        let hidden = known.hidden.iter().find(|session| session.id == id);
        let live = hidden.or_else(|| hub.read(cx).live_session(&id));
        let waits = live.is_some_and(|live| live.activity == Activity::NeedsYou);
        let hidden = hidden.is_some();
        let finished = live.is_some_and(|live| live.activity == Activity::Finished);
        let beacon = live.and_then(|live| live.beacon.clone());
        let member = hub.read(cx).session_member(&id);
        let job = hub.read(cx).job(&id).cloned();
        let idle = job.is_none() && live.is_none();
        let desk = self.desk.clone();
        PopupMenu::build(window, cx, move |menu, window, cx| {
            let item = |label: &str, name, act: HubAct| {
                let hub = hub.clone();
                PopupMenuItem::new(label.to_owned())
                    .icon(icon(name, 14.))
                    .on_click(move |_, _, cx| hub.update(cx, |hub, cx| act(hub, cx)))
            };
            let mut menu = menu.min_w(px(190.));
            if job.is_some() || record.as_ref().is_some_and(can_resume) {
                let id = id.clone();
                menu = menu.item(item(
                    if job.is_some() {
                        "Attach"
                    } else {
                        "Continue session"
                    },
                    IconName::Play,
                    Box::new(move |hub, cx| hub.open(Open::Resume(id.clone()), cx)),
                ));
            }
            if record.is_some() {
                let id = id.clone();
                menu = menu.item(item(
                    "Review its changes",
                    IconName::GitCompare,
                    Box::new(move |hub, cx| hub.open(review(hub, &id), cx)),
                ));
            }
            if let Some(record) = record.clone().filter(|record| idle && can_resume(record))
                && let Some(wt) = windows_terminal()
            {
                menu = menu.item(item(
                    "Open in Windows Terminal",
                    IconName::SquareTerminal,
                    Box::new(move |hub, cx| {
                        let launch = launch::resume(&record, &hub.settings, &hub.paths.home);
                        let launch = launch.map(|mut launch| {
                            hub.leave_deleted_folder(&mut launch, record.agent, cx);
                            launch
                        });
                        hub.open_in_windows_terminal(&wt, launch, cx);
                    }),
                ));
            }
            if let Some(job) = job.clone() {
                if let Some(wt) = windows_terminal() {
                    let job = job.clone();
                    menu = menu.item(item(
                        "Attach in Windows Terminal",
                        IconName::SquareTerminal,
                        Box::new(move |hub, cx| {
                            let launch = attach(&hub.paths.home, &job);
                            hub.open_in_windows_terminal(&wt, launch, cx);
                        }),
                    ));
                }
                menu = menu.item(item(
                    "Show its output",
                    IconName::ScrollText,
                    Box::new(move |hub, cx| match logs(&hub.paths.home, &job) {
                        Ok(launch) => {
                            let title = format!("Output of {}", job.name);
                            hub.open(Open::Run { title, launch }, cx);
                        }
                        Err(problem) => hub.fail(problem, cx),
                    }),
                ));
            }
            if let Some(record) = record
                .clone()
                .filter(|record| idle && record.agent == Agent::Claude)
            {
                menu = menu.item(item("Continue in the background", IconName::Layers, {
                    let desk = desk.clone();
                    Box::new(move |hub, cx| hub.continue_in_background(&record, desk.clone(), cx))
                }));
            }
            if let Some(job) = job.clone() {
                if job.running {
                    let job = job.clone();
                    menu = menu.item(item(
                        "Stop it",
                        IconName::CircleStop,
                        Box::new(move |hub, cx| hub.stop_job(job.clone(), cx)),
                    ));
                }
                let hub = hub.clone();
                menu = menu.item(
                    PopupMenuItem::new("Remove from background sessions")
                        .icon(icon(IconName::Trash, 14.))
                        .on_click(move |_, window, cx| {
                            background::confirm_removal(&hub, job.clone(), window, cx);
                        }),
                );
            }
            if let Some(cwd) = record
                .as_ref()
                .and_then(|record| record.cwd.clone())
                .filter(|cwd| wsl::is_dir(cwd))
            {
                let shell = cwd.clone();
                menu = menu
                    .item(item(
                        "Open its folder",
                        IconName::FolderTree,
                        Box::new(move |hub, cx| {
                            hub.set_folder(
                                crate::git::root(&cwd).unwrap_or_else(|| cwd.clone()),
                                cx,
                            );
                        }),
                    ))
                    .item(item(
                        "Terminal here",
                        IconName::SquareTerminal,
                        Box::new(move |hub, cx| hub.open(Open::Shell(Some(shell.clone())), cx)),
                    ));
            }
            if let Some(beacon) = beacon {
                menu = menu.separator().item(item(
                    "Show its window",
                    IconName::AppWindow,
                    Box::new({
                        let key = beacon.key.clone();
                        move |hub, cx| hub.show_window(key.clone(), cx)
                    }),
                ));
                let session = beacon.key;
                let choices = if beacon.snoozed_until_ms.is_some() {
                    vec![(
                        "Alert me again",
                        IconName::Bell,
                        Request::Unsnooze {
                            session_id: Some(session.clone()),
                        },
                    )]
                } else {
                    [("Quiet for 15 minutes", 15), ("Quiet for an hour", 60)]
                        .map(|(label, minutes)| {
                            (
                                label,
                                IconName::BellOff,
                                Request::Snooze {
                                    session_id: Some(session.clone()),
                                    minutes,
                                },
                            )
                        })
                        .to_vec()
                };
                let seen = finished.then_some((
                    "Mark as seen",
                    IconName::Check,
                    Request::Acknowledge {
                        session_id: session.clone(),
                    },
                ));
                let hide = if hidden {
                    Some((
                        "Show it again",
                        IconName::Eye,
                        Request::Undismiss {
                            session_id: session,
                        },
                    ))
                } else {
                    (!waits).then_some((
                        "Hide until it moves again",
                        IconName::EyeOff,
                        Request::Dismiss {
                            session_id: session,
                        },
                    ))
                };
                for (label, name, request) in seen.into_iter().chain(choices).chain(hide) {
                    menu = menu.item(item(
                        label,
                        name,
                        Box::new(move |hub, cx| hub.tell_beacon(request.clone(), cx)),
                    ));
                }
            }
            if let Some(member) = member {
                menu = add_menu(menu.separator(), &hub, member, window, cx);
            }
            let opens_it = format!("lattice {SESSION}{id}");
            let (pin, archive, copied) = (id.clone(), id.clone(), id);
            let delete = record.clone().map(|record| (hub.clone(), record));
            let command = match &job {
                Some(job) if job.running => job
                    .account
                    .is_none()
                    .then(|| ("Copy attach command", attach_command(job))),
                _ => record
                    .as_ref()
                    .filter(|record| can_resume(record))
                    .map(|record| ("Copy resume command", resume_command(record))),
            };
            menu.separator()
                .item(item(
                    if pinned { "Unpin" } else { "Pin" },
                    if pinned {
                        IconName::PinOff
                    } else {
                        IconName::Pin
                    },
                    Box::new(move |hub, cx| hub.toggle_pinned(&pin, cx)),
                ))
                .item(item(
                    if archived {
                        "Move out of archive"
                    } else {
                        "Archive"
                    },
                    if archived {
                        IconName::ArchiveRestore
                    } else {
                        IconName::Archive
                    },
                    Box::new(move |hub, cx| hub.toggle_archived(&archive, cx)),
                ))
                .item(item(
                    "Copy session ID",
                    IconName::Copy,
                    Box::new(move |_, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(copied.clone()));
                    }),
                ))
                .item(item(
                    "Copy the command that opens it here",
                    IconName::Copy,
                    Box::new(move |_, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(opens_it.clone()));
                    }),
                ))
                .when_some(command, |menu, (label, command)| {
                    menu.item(item(
                        label,
                        IconName::Copy,
                        Box::new(move |_, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(command.clone()));
                        }),
                    ))
                })
                .when_some(delete, |menu, (hub, record)| {
                    menu.separator().item(
                        PopupMenuItem::new("Delete session…")
                            .icon(icon(IconName::Trash, 14.))
                            .danger()
                            .on_click(move |_, window, cx| {
                                deleting::confirm(&hub, record.clone(), window, cx);
                            }),
                    )
                })
        })
    }
}

impl SessionsPanel {
    fn alert_menu(&self, window: &mut Window, cx: &mut Context<Self>) -> Entity<PopupMenu> {
        let hub = self.hub.clone();
        let known = hub.read(cx);
        let quiet = known.live.quiet_until_ms;
        let sight = self.desk.read(cx).sight(known);
        let sessions = known.live.sessions.iter();
        let finished = sessions
            .filter(|session| session.activity == Activity::Finished)
            .filter(|session| sight.calls(&session.id, session.cwd.as_deref()))
            .filter(|session| session.beacon.is_some() || session.wsl.is_some())
            .map(|session| session.id.clone())
            .collect::<Vec<_>>();
        let (panel, alerts_open) = (cx.entity(), self.alerts_open);
        PopupMenu::build(window, cx, move |menu, _, _| {
            let tell = |label: String, name, request: Request| {
                let hub = hub.clone();
                PopupMenuItem::new(label)
                    .icon(icon(name, 14.))
                    .on_click(move |_, _, cx| {
                        hub.update(cx, |hub, cx| hub.tell_beacon(request.clone(), cx));
                    })
            };
            let mut menu = menu.min_w(px(220.));
            if let Some(until_ms) = quiet {
                menu = menu.item(tell(
                    format!("Alert me again, quiet for {}", until(until_ms)),
                    IconName::Bell,
                    Request::Unsnooze { session_id: None },
                ));
            }
            for (label, minutes) in [
                ("Keep everything quiet for 5 minutes", 5),
                ("Keep everything quiet for 15 minutes", 15),
                ("Keep everything quiet for an hour", 60),
            ] {
                menu = menu.item(tell(
                    label.to_owned(),
                    IconName::BellOff,
                    Request::Snooze {
                        session_id: None,
                        minutes,
                    },
                ));
            }
            menu = menu.separator();
            if !finished.is_empty() {
                let (hub, finished) = (hub.clone(), finished.clone());
                menu = menu.item(
                    PopupMenuItem::new("Mark all finished as seen")
                        .icon(icon(IconName::Check, 14.))
                        .on_click(move |_, _, cx| {
                            hub.update(cx, |hub, cx| {
                                for id in &finished {
                                    hub.saw(id, cx);
                                }
                            });
                        }),
                );
            }
            let panel = panel.clone();
            menu.item(
                PopupMenuItem::new(if alerts_open {
                    "Back to the sessions"
                } else {
                    "Recent alerts"
                })
                .icon(icon(IconName::Clock, 14.))
                .on_click(move |_, _, cx| {
                    panel.update(cx, |panel, cx| {
                        panel.alerts_open = !panel.alerts_open;
                        cx.notify();
                    });
                }),
            )
        })
    }

    fn alerts(&self, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let hub = self.hub.read(cx);
        let entries = hub.alerts(self.desk.read(cx).sight(hub));
        let known = |id: &str| hub.session(id).is_some() || hub.live_session(id).is_some();
        let rows = entries
            .iter()
            .enumerate()
            .map(|(at, entry)| {
                let session = entry.session.clone().filter(|id| known(id));
                row(("alert", at), false, cx)
                    .py_2()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .text_size(px(13.))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .child(entry.title.clone()),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .text_size(px(11.5))
                                            .text_color(ink.muted)
                                            .child(ago(entry.at_ms)),
                                    ),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(11.5))
                                    .text_color(ink.muted)
                                    .child(
                                        [&entry.what, &entry.detail]
                                            .into_iter()
                                            .filter(|text| !text.is_empty())
                                            .cloned()
                                            .collect::<Vec<_>>()
                                            .join(" · "),
                                    ),
                            ),
                    )
                    .when_some(session, |this, id| {
                        this.cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let id = id.clone();
                                this.hub
                                    .update(cx, |hub, cx| hub.open(Open::Session(id), cx));
                            }))
                    })
            })
            .collect::<Vec<_>>();
        let none = rows.is_empty();
        v_flex()
            .flex_1()
            .min_h_0()
            .child(
                h_flex()
                    .px_3()
                    .pb_2()
                    .gap_2()
                    .border_b_1()
                    .border_color(ink.outline)
                    .child(heading("Recent alerts", cx).flex_1())
                    .when(!none, |this| {
                        this.child(
                            tool("clear-alerts", IconName::Trash, "Clear the list").on_click(
                                cx.listener(move |this, _, _, cx| {
                                    this.hub
                                        .update(cx, |hub, cx| hub.clear_alerts(&entries, cx));
                                }),
                            ),
                        )
                    })
                    .child(
                        tool("back", IconName::Close, "Back to the sessions").on_click(
                            cx.listener(|this, _, _, cx| {
                                this.alerts_open = false;
                                cx.notify();
                            }),
                        ),
                    ),
            )
            .child(if none {
                empty(
                    IconName::Bell,
                    "No alerts yet",
                    "Sessions that need you, finish or fail are listed here.",
                    None,
                    cx,
                )
                .into_any_element()
            } else {
                div()
                    .id("alerts")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(rows)
                    .into_any_element()
            })
    }
}

impl Render for SessionsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.stale) {
            self.listen(cx);
            self.arrange(cx);
        }
        let ink = ink(cx);
        let hub = self.hub.read(cx);
        let sight = self.desk.read(cx).sight(hub);
        let everything = sight.everything();
        let own = sight
            .root()
            .filter(|root| !root.folders.is_empty())
            .map(|root| root.name.clone());
        let reading = hub.index.reading;
        let unread = hub.index.said.unread;
        let searching = self.asked.is_some();
        let looking = !self.search.read(cx).value().is_empty();
        let own_order = hub.state.own_order;
        let agents = Agent::ALL
            .into_iter()
            .filter(|agent| hub.on(agent.key()))
            .collect::<Vec<_>>();
        let filter = |id: &'static str, on: bool| {
            h_flex()
                .id(id)
                .h(px(24.))
                .px_2()
                .gap_1()
                .rounded(px(6.))
                .cursor_pointer()
                .text_size(px(12.))
                .text_color(if on { ink.text } else { ink.muted })
                .when(on, |this| this.bg(ink.overlay))
                .hover(|style| style.text_color(ink.text))
        };
        v_flex()
            .size_full()
            .child(panel_header(
                "Sessions",
                h_flex()
                    .gap_1()
                    .when(hub.live.config.is_some(), |this| {
                        let quiet = hub.live.quiet_until_ms.is_some();
                        this.child(
                            tool(
                                "alert-menu",
                                if quiet {
                                    IconName::BellOff
                                } else {
                                    IconName::Bell
                                },
                                "Quiet time and recent alerts",
                            )
                            .selected(quiet || self.alerts_open)
                            .on_click(cx.listener(
                                |this, event: &ClickEvent, window, cx| {
                                    let menu = this.alert_menu(window, cx);
                                    cx.emit(SessionsEvent::Menu(event.position(), menu));
                                },
                            )),
                        )
                    })
                    .child(tool("new-session", IconName::Plus, "New session").on_click(
                        cx.listener(|_, _, window, cx| {
                            window.dispatch_action(Box::new(super::workspace::NewSession), cx);
                        }),
                    )),
                cx,
            ))
            .when(self.alerts_open, |this| this.child(self.alerts(cx)))
            .when(!self.alerts_open, |this| {
                this.child(
                    div().px_3().pb_2().child(
                        Input::new(&self.search)
                            .small()
                            .cleanable(true)
                            .prefix(icon(IconName::Search, 13.).text_color(ink.muted)),
                    ),
                )
                .child(
                    h_flex()
                        .px_2()
                        .pb_2()
                        .gap_1()
                        .border_b_1()
                        .border_color(ink.outline)
                        .children(agents.into_iter().map(|agent| {
                            filter(agent.key(), self.agent == Some(agent))
                                .child(icon(agent.icon(), 13.))
                                .tooltip(move |window, cx| {
                                    gpui_kit::component::tooltip::Tooltip::new(agent.name())
                                        .build(window, cx)
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.agent = (this.agent != Some(agent)).then_some(agent);
                                    this.changed(cx);
                                }))
                        }))
                        .child(div().flex_1())
                        .when_some(own, |this, own| {
                            let tip = format!("Only the sessions of {own}");
                            this.child(
                                filter("here", !everything)
                                    .max_w(px(120.))
                                    .child(div().truncate().child(own))
                                    .tooltip(move |window, cx| {
                                        gpui_kit::component::tooltip::Tooltip::new(tip.clone())
                                            .build(window, cx)
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.desk.update(cx, |desk, cx| {
                                            desk.show_everything(!everything, cx);
                                        });
                                    })),
                            )
                        })
                        .child(
                            filter("own-order", own_order)
                                .child(icon(IconName::ListOrdered, 13.))
                                .tooltip(|window, cx| {
                                    gpui_kit::component::tooltip::Tooltip::new(
                                        "My own order, drag sessions to arrange them",
                                    )
                                    .build(window, cx)
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.hub.update(cx, |hub, cx| {
                                        hub.state.own_order = !hub.state.own_order;
                                        hub.save_state(cx);
                                        cx.notify();
                                    });
                                })),
                        )
                        .child(
                            filter("headless", self.headless)
                                .child(icon(IconName::Bot, 13.))
                                .tooltip(|window, cx| {
                                    gpui_kit::component::tooltip::Tooltip::new(
                                        "Include delegated and headless runs",
                                    )
                                    .build(window, cx)
                                })
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.headless = !this.headless;
                                    this.changed(cx);
                                })),
                        ),
                )
                .child(if self.lines.is_empty() {
                    empty(
                        IconName::MessageSquareText,
                        if reading.is_some() {
                            "Reading your sessions"
                        } else {
                            "No sessions here"
                        },
                        if reading.is_some() {
                            "This happens once. After that only new messages are read."
                        } else {
                            "Change the filters above, or start a new session."
                        },
                        None,
                        cx,
                    )
                    .into_any_element()
                } else {
                    v_virtual_list(
                        cx.entity(),
                        "session-list",
                        self.sizes.clone(),
                        |this, range: Range<usize>, _, cx| {
                            range.map(|index| this.line(index, cx)).collect()
                        },
                    )
                    .track_scroll(&self.scroll)
                    .flex_1()
                    .into_any_element()
                })
            })
            .when(!self.alerts_open && looking, |this| {
                this.children(elsewhere(self.away, &self.desk, cx))
            })
            .when_some(reading, |this, (done, total)| {
                this.child(
                    div()
                        .px_3()
                        .py_1p5()
                        .border_t_1()
                        .border_color(ink.outline)
                        .text_size(px(11.5))
                        .text_color(ink.muted)
                        .child(format!("Reading history, {done} of {total} files")),
                )
            })
            .when(searching && unread > 0, |this| {
                this.child(
                    div()
                        .px_3()
                        .py_1p5()
                        .border_t_1()
                        .border_color(ink.outline)
                        .text_size(px(11.5))
                        .text_color(ink.muted)
                        .child(if unread == 1 {
                            "One conversation is still being read".to_owned()
                        } else {
                            format!("{unread} conversations are still being read")
                        }),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::HubEvent;
    use crate::ui::session::tests::Told;
    use gpui_kit::TestAppContext;
    use std::prelude::v1::test;

    #[gpui_kit::test]
    fn what_was_said_is_listed_and_opens_at_the_message(cx: &mut TestAppContext) {
        let mut told = Told::new("found-list", cx);
        let hub = told.hub.clone();
        let panel = told.cx.update(|window, cx| {
            let desk = cx.new(|_| Desk::new(hub.clone()));
            cx.new(|cx| SessionsPanel::new(desk, window, cx))
        });
        told.show(&panel);
        let search = panel.read_with(told.cx, |panel, _| panel.search.clone());
        let look_for = |told: &mut Told, query: &str| {
            told.cx.update(|window, cx| {
                search.update(cx, |search, cx| {
                    search.set_value(query.to_owned(), window, cx);
                });
                panel.update(cx, |panel, cx| panel.changed(cx));
            });
        };
        look_for(&mut told, "paint");
        told.until(|cx| panel.read_with(cx, |panel, _| panel.lines.len() == 2));
        let place = panel.read_with(told.cx, |panel, _| {
            assert!(matches!(
                panel.lines[..],
                [Line::Header("In conversations", 1), Line::Said(0)]
            ));
            assert!(panel.found.hits[0].by_you);
            panel.found.hits[0].place
        });

        let opened = Rc::new(RefCell::new(None));
        let _heard = told.cx.update(|_, cx| {
            let opened = opened.clone();
            cx.subscribe(&hub, move |_, event: &HubEvent, _| {
                if let HubEvent::Open(open) = event {
                    *opened.borrow_mut() = Some(open.clone());
                }
            })
        });
        let row = panel.read_with(told.cx, |panel, _| {
            panel.scroll.base_handle().bounds().origin + point(px(60.), HEADER_HEIGHT + px(20.))
        });
        told.cx.simulate_click(row, Modifiers::default());
        assert!(matches!(
            opened.take(),
            Some(Open::Message { session, query, place: at })
                if session == "gate" && query == "paint" && at == place
        ));

        look_for(&mut told, "p");
        told.until(|cx| panel.read_with(cx, |panel, _| panel.found == Found::default()));
        drop((panel, search, hub));
        told.end();
    }
}
