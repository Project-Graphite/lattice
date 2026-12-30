mod picking;
mod tree;

use super::background;
use super::changes::review;
use super::composer::Act;
use super::copies::copy_item;
use super::deleting;
use super::desk::{Desk, elsewhere};
use super::drag::{Dragged, Load};
use super::export::copy_menu;
use super::groups::add_menu;
use super::handover::continue_elsewhere;
use super::motion::glide;
use super::naming::{Naming, rename_entry};
use super::parts::{
    HubExt, Pressed, chevron, choice_button, entry, grows, one_line, plural, quiet, tip,
};
use super::session::call_item;
use super::standing::{self, Look, Words, drawn_mark};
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
use crate::live::Activity;
use crate::settings::State;
use crate::standing::{Mark, Standing};
use crate::terminal::Launch;
use crate::theme::ink;
use crate::trusting::Answers;
use crate::ui::parts::{after, spawn_then};
use crate::ui::scroll::Scrolls;
use crate::wsl;
use beacon_core::Request;
use gpui_kit::assets::IconName;
use gpui_kit::base::{VirtualListScrollHandle, v_virtual_list};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::{Selectable, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use picking::{ARCHIVED, Picking, Show, UNREAD, both_ways};
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;
use tree::{Folds, Jobs, Kin, Node, Tree, branches, indent, marks};

const HEADER_HEIGHT: Pixels = px(30.);
const SESSION_HEIGHT: Pixels = px(46.);
const COMPACT_HEIGHT: Pixels = px(30.);
const SAID_HEIGHT: Pixels = px(80.);
const MORE_HEIGHT: Pixels = px(26.);
const TYPING_RESTS: Duration = Duration::from_millis(120);
const LETTERS_NEEDED: usize = 2;
const DAY_MS: u64 = 86_400_000;
const OTHER_JOBS: &str = "Other jobs";
const FOLDED: [&str; 3] = ["Hidden", "Archived", OTHER_JOBS];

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
        (state.own_order && session.origin != Origin::Headless).then_some(List::Own)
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

    fn once_over(
        &self,
        id: &str,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
    ) {
        after(self.may_still_run(id, cx), cx, |hub, why, cx| match why {
            Some(why) => hub.fail(why.told(), cx),
            None => then(hub, cx),
        })
        .detach();
    }

    pub(super) fn answers(&self, agent: Agent, cwd: &Path, launch: &Launch) -> Option<Answers> {
        let cwd = launch.cwd.as_deref().unwrap_or(cwd);
        Answers::missing(agent, cwd, launch, &self.settings, &self.paths.home)
    }

    pub(super) fn open_in_windows_terminal(
        &mut self,
        wt: PathBuf,
        launch: Result<Launch, String>,
        answers: Option<Answers>,
        cx: &mut Context<Self>,
    ) {
        let opening = async move {
            let launch = launch?;
            if let Some(answers) = answers {
                answers.save();
            }
            launch::open_in_windows_terminal(&wt, launch)
        };
        spawn_then(cx, opening, |this, opened, cx| match opened {
            Ok(()) => wsl::expect_a_session(),
            Err(problem) => this.fail(problem, cx),
        })
        .detach();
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

fn place(cwd: Option<&Path>) -> Option<String> {
    let cwd = cwd?;
    let distro = wsl::split(cwd).map(|(distro, _)| distro);
    Some(detail([Some(files::name(cwd)), distro]))
}

fn detail<const N: usize>(parts: [Option<String>; N]) -> String {
    let parts = parts.into_iter().flatten().collect::<Vec<_>>();
    parts.join(" · ")
}

fn tell(
    hub: &Entity<Hub>,
    label: impl Into<SharedString>,
    glyph: IconName,
    request: Request,
) -> PopupMenuItem {
    entry(hub, label, glyph, move |hub, _, cx| {
        hub.tell_beacon(request.clone(), cx);
    })
}

fn alert_again(
    hub: &Entity<Hub>,
    label: impl Into<SharedString>,
    session_id: Option<String>,
) -> PopupMenuItem {
    tell(hub, label, IconName::Bell, Request::Unsnooze { session_id })
}

fn keep_quiet<const N: usize>(
    menu: PopupMenu,
    hub: &Entity<Hub>,
    choices: [(&'static str, u64); N],
    session_id: Option<String>,
) -> PopupMenu {
    choices.into_iter().fold(menu, |menu, (label, minutes)| {
        let session_id = session_id.clone();
        let request = Request::Snooze {
            session_id,
            minutes,
        };
        menu.item(tell(hub, label, IconName::BellOff, request))
    })
}

#[derive(Clone, PartialEq)]
enum Line {
    Header(&'static str, usize),
    Live(usize),
    Hidden(usize),
    Past(usize),
    Job(usize),
    Said(usize),
    More(usize),
}

pub struct SessionsPanel {
    hub: Entity<Hub>,
    desk: Entity<Desk>,
    search: Entity<InputState>,
    away: usize,
    agent: Option<Agent>,
    unfolded: HashSet<&'static str>,
    alerts_open: bool,
    stale: bool,
    lines: Vec<Line>,
    kin: Vec<Kin>,
    folds: Folds,
    sizes: Rc<Vec<Size<Pixels>>>,
    tops: Vec<Pixels>,
    row_height: Pixels,
    scroll: VirtualListScrollHandle,
    focus: FocusHandle,
    pub selected: Option<String>,
    picking: Picking,
    naming: Option<Naming>,
    shows: Option<Show>,
    asked: Option<(String, u64, Vec<Within>)>,
    found: Found,
    _searching: Option<Task<()>>,
    _subscriptions: [Subscription; 3],
}

pub enum SessionsEvent {
    Menu(Point<Pixels>, Entity<PopupMenu>),
}

impl EventEmitter<SessionsEvent> for SessionsPanel {}

impl Focusable for SessionsPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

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
            agent: None,
            unfolded: HashSet::new(),
            alerts_open: false,
            stale: true,
            lines: Vec::new(),
            kin: Vec::new(),
            folds: Folds::default(),
            sizes: Rc::default(),
            tops: Vec::new(),
            row_height: SESSION_HEIGHT,
            scroll: VirtualListScrollHandle::new(),
            focus: cx.focus_handle(),
            selected: None,
            picking: Picking::default(),
            naming: None,
            shows: None,
            asked: None,
            found: Found::default(),
            _searching: None,
        }
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.stale = true;
        cx.notify();
    }

    fn is_looking(&self, cx: &App) -> bool {
        self.shows.is_some() || !self.search.read(cx).value().is_empty()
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
        let records = hub.records();
        let sessions = hub
            .index
            .sessions
            .iter()
            .filter(|session| self.agent.is_none_or(|agent| agent == session.agent))
            .filter(|session| !hub.state.hides_jobs || session.origin != Origin::Headless)
            .filter(|session| {
                let id = &session.id;
                self.shows
                    .is_none_or(|show| show.takes(hub, id, hub.shown_of(id)))
            })
            .map(|session| {
                let lead = hub.lead_of(session, &records);
                Within {
                    session: session.id.clone(),
                    agent: session.agent,
                    transcript: session.transcript.clone(),
                    here: sight.has(&lead.id, lead.cwd.as_deref()),
                }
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
                    Err(error) => this
                        .hub
                        .fail(format!("Couldn't search messages: {error}"), cx),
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
        let mut away = self.found.elsewhere.iter().cloned().collect::<HashSet<_>>();
        let matches = |id: &str,
                       title: &str,
                       cwd: Option<&Path>,
                       agent: Option<Agent>,
                       activity: Option<Activity>| {
            self.agent.is_none_or(|wanted| agent == Some(wanted))
                && self.shows.is_none_or(|show| show.takes(hub, id, activity))
                && (search.is_empty()
                    || title.to_lowercase().contains(&search)
                    || cwd
                        .is_some_and(|cwd| cwd.to_string_lossy().to_lowercase().contains(&search)))
        };
        let records = hub.records();
        let mut nodes = Vec::new();
        for (group, sessions, line) in [
            (0, &hub.live.sessions, Line::Live as fn(usize) -> Line),
            (1, &hub.live.hidden, Line::Hidden),
        ] {
            nodes.extend(sessions.iter().enumerate().map(|(at, session)| {
                let id = session.id.as_str();
                let record = records.get(id).copied();
                let is_job = session.headless
                    || record.is_some_and(|record| record.origin == Origin::Headless)
                        && !hub.runs_here(id, cx);
                let cwd = session.cwd.as_deref();
                let (agent, activity) = (session.agent, Some(session.activity));
                Node {
                    line: line(at),
                    id,
                    cwd,
                    activity,
                    is_job,
                    starter: record.and_then(|record| record.tally.started_by.as_deref()),
                    is_hit: matches(id, &session.title, cwd, agent, activity),
                    group,
                }
            }));
        }
        let running = nodes.iter().map(|node| node.id).collect::<HashSet<_>>();
        let jobs = hub.jobs.iter().enumerate().filter(|(_, job)| {
            !running.contains(job.session_id.as_str())
                && !hub.state.archived.contains(&job.session_id)
        });
        nodes.extend(jobs.map(|(at, job)| {
            let (id, cwd) = (job.session_id.as_str(), Some(job.cwd.as_path()));
            let (agent, activity) = (Some(Agent::Claude), Some(hub.job_activity(job)));
            Node {
                line: Line::Job(at),
                id,
                cwd,
                activity,
                is_job: false,
                starter: None,
                is_hit: matches(id, hub.job_name(job), cwd, agent, activity),
                group: 2,
            }
        }));
        let now = super::now_ms();
        for (index, session) in hub.index.sessions.iter().enumerate() {
            let id = session.id.as_str();
            if running.contains(id) || (hub.job(id).is_some() && !hub.state.archived.contains(id)) {
                continue;
            }
            let age = now.saturating_sub(session.updated_ms);
            let group = if hub.is_archived(session) {
                9
            } else if hub.state.pinned.contains(id) {
                3
            } else if hub.state.own_order {
                8
            } else if age < DAY_MS {
                4
            } else if age < 7 * DAY_MS {
                5
            } else if age < 30 * DAY_MS {
                6
            } else {
                7
            };
            let (cwd, agent) = (session.cwd.as_deref(), Some(session.agent));
            nodes.push(Node {
                line: Line::Past(index),
                id,
                cwd,
                activity: None,
                is_job: session.origin == Origin::Headless,
                starter: session.tally.started_by.as_deref(),
                is_hit: matches(id, &session.title, cwd, agent, None),
                group,
            });
        }
        if hub.state.hides_jobs {
            nodes.retain(|node| !node.is_job);
        }
        for node in &mut nodes {
            let record = records.get(node.id);
            let is_archived = record.is_some_and(|record| hub.is_archived(record));
            if !node.is_job || is_archived || hub.state.pinned.contains(node.id) {
                node.starter = None;
            } else {
                node.group = 10;
            }
        }
        let looks = !search.is_empty() || self.shows.is_some();
        let tree = Tree::grow(nodes, looks);
        let mut groups = [
            "Now",
            "Hidden",
            "Background",
            "Pinned",
            "Last 24 hours",
            "Last 7 days",
            "Last 30 days",
            "Older",
            "My order",
            "Archived",
            OTHER_JOBS,
        ]
        .map(|name| (name, Vec::new()));
        for top in tree.tops() {
            let node = &tree.nodes[top];
            if sight.has(node.id, node.cwd) {
                groups[node.group].1.push(top);
            } else {
                away.insert(node.id.to_owned());
            }
        }
        for (group, saved) in [(3, &hub.state.pinned_order), (8, &hub.state.session_order)] {
            let tops = &mut groups[group].1;
            let ids = tops.iter().map(|top| tree.nodes[*top].id);
            let order = custom::arranged(ids.collect(), saved)
                .into_iter()
                .enumerate()
                .map(|(at, id)| (id, at))
                .collect::<HashMap<_, _>>();
            tops.sort_by_key(|top| order.get(tree.nodes[*top].id).copied());
        }
        self.away = away.len();
        self.lines.clear();
        self.kin.clear();
        for (name, tops) in groups {
            if tops.is_empty() {
                continue;
            }
            let open = !FOLDED.contains(&name) || self.unfolded.contains(name) || looks;
            self.lines.push(Line::Header(name, tops.len()));
            self.kin.push(Kin {
                jobs: if name == OTHER_JOBS {
                    tree.gathered(&tops)
                } else {
                    Jobs::default()
                },
                open,
                ..Kin::default()
            });
            if open {
                for top in tops {
                    tree.list(top, 0, &self.folds, &mut self.lines, &mut self.kin);
                }
            }
        }
        if !self.found.hits.is_empty() {
            self.lines
                .push(Line::Header("In conversations", self.found.count));
            self.lines
                .extend((0..self.found.hits.len()).map(Line::Said));
        }
        self.kin.resize_with(self.lines.len(), Kin::default);
        self.row_height = if hub.look().compact == Some(true) {
            COMPACT_HEIGHT
        } else {
            SESSION_HEIGHT
        };
        let heights = self
            .lines
            .iter()
            .zip(&self.kin)
            .map(|(line, kin)| match line {
                Line::Header(..) => HEADER_HEIGHT,
                Line::Said(_) => SAID_HEIGHT,
                Line::More(_) => MORE_HEIGHT,
                _ if kin.depth > 0 => COMPACT_HEIGHT,
                _ => self.row_height,
            });
        self.tops = heights
            .clone()
            .scan(px(0.), |bottom, height| {
                let top = *bottom;
                *bottom += height;
                Some(top)
            })
            .collect();
        self.sizes = Rc::new(heights.map(|height| size(px(0.), height)).collect());
        let listed = self.lines.iter().filter_map(|line| Self::id_of(line, hub));
        self.picking.keep(listed);
    }

    fn id_of<'a>(line: &Line, hub: &'a Hub) -> Option<&'a String> {
        match *line {
            Line::Live(at) => Some(&hub.live.sessions.get(at)?.id),
            Line::Hidden(at) => Some(&hub.live.hidden.get(at)?.id),
            Line::Job(at) => Some(&hub.jobs.get(at)?.session_id),
            Line::Past(at) => Some(&hub.index.sessions.get(at)?.id),
            Line::Header(..) | Line::Said(_) | Line::More(_) => None,
        }
    }

    fn gliding(&self, index: usize, window: &mut Window, cx: &mut Context<Self>) -> Option<Div> {
        let hub = self.hub.read(cx);
        let id = Self::id_of(&self.lines[index], hub)?;
        let mut twins = 0;
        if let Line::Live(at) = self.lines[index] {
            let before = hub.live.sessions[..at].iter();
            twins = before.filter(|session| session.id == *id).count();
        }
        let (key, top) = (
            SharedString::from(format!("place-{twins}-{id}")),
            self.tops[index],
        );
        let settled = self.search.read(cx).value().is_empty();
        let off = glide(key, top.into(), settled, window, cx) - top;
        let most = self.row_height * 2.;
        (off != px(0.)).then(|| div().w_full().relative().top(off.clamp(-most, most)))
    }

    fn is_divided(&self, index: usize) -> bool {
        let pair = self.lines.get(index..index + 2);
        pair.is_some_and(|pair| !pair.iter().any(|line| matches!(line, Line::Header(..))))
            && !self.kin.get(index + 1).is_some_and(|below| below.depth > 0)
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
                .child(quiet(11.5, count.to_string(), cx))
                .when(FOLDED.contains(&name), |this| {
                    let open = self.unfolded.contains(name);
                    let Kin { jobs, .. } = self.kin[index];
                    let told = (jobs.count > 0).then(|| format!("{name}, {}", jobs.told()));
                    this.named(told.unwrap_or_else(|| name.to_owned()))
                        .aria_expanded(open)
                        .cursor_pointer()
                        .child(chevron("unfolded", open, 12.).text_color(ink(cx).muted))
                        .when(!self.kin[index].open, |this| {
                            this.child(quiet(11.5, marks(jobs, cx), cx))
                        })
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
                let (told, when) = standing::untold(session);
                let detail = detail([
                    hub.job(&session.id).map(|_| "Background".to_owned()),
                    hub.kept_running(&session.id),
                    snoozed.map(|until_ms| format!("Muted for {}", until(until_ms))),
                    place(session.cwd.as_deref()),
                    told,
                ]);
                self.session_row(
                    index,
                    session.id.clone(),
                    Some((standing::look(session), hub.words_of(session, cx))),
                    session.title.clone(),
                    session.agent,
                    detail,
                    when,
                    cx,
                )
            }
            Line::Said(at) => match self.found.hits.get(at) {
                Some(hit) => self.said_row(hit, cx),
                None => div().into_any_element(),
            },
            Line::More(count) => self.more(index, count, cx),
            Line::Job(at) => {
                let Some(job) = hub.jobs.get(at) else {
                    return div().into_any_element();
                };
                let is_new = hub.job_activity(job) == Activity::Finished;
                let doing = job.state.doing();
                self.session_row(
                    index,
                    job.session_id.clone(),
                    Some(((doing.mark(), is_new), hub.words(Standing::new(doing, 0)))),
                    hub.job_name(job).clone(),
                    Some(Agent::Claude),
                    format!("Background · {}", files::name(&job.cwd)),
                    ago(job.updated_ms),
                    cx,
                )
            }
            Line::Past(at) => {
                let Some(session) = hub.index.sessions.get(at) else {
                    return div().into_any_element();
                };
                let detail = detail([
                    hub.kept_running(&session.id),
                    place(session.cwd.as_deref()),
                    session.branch.clone(),
                ]);
                self.session_row(
                    index,
                    session.id.clone(),
                    None,
                    session.title.clone(),
                    Some(session.agent),
                    detail,
                    ago(session.updated_ms),
                    cx,
                )
            }
        }
    }

    fn opens(open: Open) -> impl Fn(&mut Self, &ClickEvent, &mut Window, &mut Context<Self>) {
        move |this, event, _, cx| {
            let open = if event.modifiers().control || event.click_count() > 1 {
                Open::Kept(Box::new(open.clone()))
            } else {
                open.clone()
            };
            this.hub.open(open, cx);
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
        let hub = self.hub.read(cx);
        let starter = hub.starter_of(session).and_then(|id| hub.session(id));
        row(
            SharedString::from(format!("said-{}", hit.session)),
            false,
            cx,
        )
        .named(session.title.clone())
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
                        .child(one_line(if hit.times > 1 {
                            format!("{who} · {} messages", hit.times)
                        } else {
                            who.to_owned()
                        }))
                        .children(
                            starter.map(|starter| one_line(format!("Job of {}", starter.title))),
                        )
                        .children(hit.at_ms.map(ago)),
                ),
        )
        .on_click(cx.listener(Self::opens(open)))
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
        index: usize,
        id: String,
        told: Option<(Look, Words)>,
        title: String,
        agent: Option<Agent>,
        detail: String,
        when: String,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ink = ink(cx);
        let Kin { depth, jobs, .. } = self.kin[index];
        let fold = (jobs.count > 0).then(|| self.fold(index, &id, cx));
        let spoken = match (depth, jobs.count) {
            (0, 0) => title.clone(),
            (0, _) => format!("{title}, {}", jobs.told()),
            (_, 0) => format!("Job: {title}"),
            _ => format!("Job: {title}, {}", jobs.told()),
        };
        let height = self.sizes[index].height;
        let is_lit = self.is_lit(&id);
        let pressed = id.clone();
        let kept = id.clone();
        let menu = id.clone();
        let dragged = Dragged::opening(Open::Session(id.clone()), title.clone())
            .holding(self.hub.read(cx).session_member(&id));
        let hub = self.hub.read(cx);
        let fill = hub.fill(&id);
        let (look, words) = told.unzip();
        let detail = match words {
            Some(_) if !detail.is_empty() => format!("· {detail}"),
            _ => detail,
        };
        let mark = match look {
            None | Some((Mark::None | Mark::Stopped | Mark::Done, _))
                if hub.state.unread.contains(&id) =>
            {
                state_mark(Activity::Finished, cx)
            }
            Some((mark, is_new)) => drawn_mark(mark, is_new, cx),
            None if hub.is_asleep(&id) => drawn_mark(Mark::Asleep, false, cx),
            None => div().into_any_element(),
        };
        let naming = self.naming.as_ref().filter(|naming| naming.id == id);
        let is_naming = naming.is_some();
        let name = match naming {
            Some(naming) => naming.field(Self::named, cx),
            None => one_line(title.clone()).text_size(px(13.)),
        };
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
        let row = row(SharedString::from(id), is_lit, cx)
            .named(spoken)
            .h(height)
            .when(depth > 0, |row| {
                row.aria_level(depth + 1)
                    .pl(indent(depth))
                    .children(branches(depth, cx))
            })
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
            .child(if height == COMPACT_HEIGHT {
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_2()
                    .child(agent_icon(agent, 12.).text_color(ink.muted))
                    .child(name)
                    .child(mark)
                    .child(match words {
                        Some(words) => quiet(11.5, words.short(), cx),
                        None => quiet(11.5, when, cx),
                    })
                    .children(fold)
            } else {
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap(px(1.))
                    .child(h_flex().gap_2().child(name).child(mark).children(fold))
                    .child(
                        h_flex()
                            .gap_1p5()
                            .text_size(px(11.5))
                            .text_color(ink.muted)
                            .child(agent_icon(agent, 12.))
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .h(px(18.))
                                    .overflow_hidden()
                                    .flex_wrap()
                                    .gap_x_1p5()
                                    .children(words)
                                    .child(one_line(detail).flex_basis(px(46.))),
                            )
                            .children(fill.map(|fill| context::mark(fill, "row-context", cx)))
                            .when(!when.is_empty(), |this| this.child(when)),
                    )
            });
        if is_naming {
            return row.into_any_element();
        }
        row.on_click(cx.listener(move |this, event, window, cx| {
            this.press(&pressed, event, window, cx);
        }))
        .on_mouse_down(
            MouseButton::Middle,
            cx.listener(move |this, _, _, cx| {
                let open = Open::Kept(Box::new(Open::Session(kept.clone())));
                this.hub.open(open, cx);
            }),
        )
        .on_drag(dragged, Dragged::preview)
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                let menu = this.menu_at(&menu, window, cx);
                cx.emit(SessionsEvent::Menu(event.position, menu));
            }),
        )
        .into_any_element()
    }

    fn menu(&self, id: &str, window: &mut Window, cx: &mut Context<Self>) -> Entity<PopupMenu> {
        let hub = self.hub.clone();
        let record: Option<SessionRecord> = hub.read(cx).session(id).cloned();
        let own = record.as_slice();
        let under = hub.read(cx).jobs_under(own);
        let id = id.to_owned();
        let pinned = hub.read(cx).state.pinned.contains(&id);
        let archived = match &record {
            Some(record) => hub.read(cx).is_archived(record),
            None => hub.read(cx).state.archived.contains(&id),
        };
        let known = &hub.read(cx).live;
        let hidden = known.hidden.iter().find(|session| session.id == id);
        let live = hidden.or_else(|| hub.read(cx).live_session(&id));
        let waits = live.is_some_and(|live| live.activity == Activity::NeedsYou);
        let hidden = hidden.is_some();
        let unread = hub.read(cx).is_unread(&id, hub.read(cx).activity_of(&id));
        let beacon = live.and_then(|live| live.beacon.clone());
        let member = hub.read(cx).session_member(&id);
        let job = hub.read(cx).job(&id).cloned();
        let idle = job.is_none() && live.is_none();
        let asleep = hub.read(cx).is_asleep(&id);
        let is_elsewhere = hub.read(cx).elsewhere(&id, cx).is_some();
        let tab = hub.read(cx).tabs.get(&id).and_then(WeakEntity::upgrade);
        let remote = tab.clone().filter(|tab| tab.read(cx).can_go_remote(cx));
        let call = tab.as_ref().and_then(|tab| call_item(tab, cx));
        let tab = tab.filter(|tab| tab.read(cx).can_sleep(cx));
        let hands_over = hub.read(cx).can_hand_over(&id);
        let can_copy = hub.read(cx).can_copy(&id);
        let can_ask_aside = hub.read(cx).can_ask_aside(&id);
        let (this, desk) = (cx.entity(), self.desk.clone());
        PopupMenu::build(window, cx, move |menu, window, cx| {
            let mut menu = grows(menu.min_w(px(190.)), window);
            if job.is_some() || record.as_ref().is_some_and(can_resume) {
                let act = |act| Open::Act(id.clone(), act);
                let (label, glyph, open) = if job.is_some() {
                    ("Attach", IconName::Play, Open::Resume(id.clone()))
                } else if asleep {
                    ("Wake", IconName::Play, Open::Resume(id.clone()))
                } else if is_elsewhere {
                    (Act::Bring.label(), IconName::Play, act(Act::Bring))
                } else {
                    let label = "Open in its terminal";
                    (label, IconName::SquareTerminal, act(Act::Terminal))
                };
                menu = menu.item(entry(&hub, label, glyph, move |hub, _, cx| {
                    hub.open(open.clone(), cx);
                }));
            }
            if let Some(tab) = tab {
                menu = menu.item(entry(&tab, "Put to sleep", IconName::Moon, |tab, _, cx| {
                    tab.sleep(cx);
                }));
            }
            if let Some(call) = call {
                menu = menu.item(call);
            }
            if let Some(tab) = remote {
                menu = menu.item(entry(
                    &tab,
                    "Turn on Remote Control",
                    IconName::Smartphone,
                    |tab, window, cx| tab.go_remote(window, cx),
                ));
            }
            if hands_over {
                menu = menu.item(continue_elsewhere(&hub, id.clone()));
            }
            if can_copy {
                menu = menu.item(copy_item(&hub, id.clone()));
            }
            if can_ask_aside {
                let id = id.clone();
                menu = menu.item(entry(
                    &hub,
                    "Ask a side question",
                    IconName::MessageCircleQuestionMark,
                    move |hub, _, cx| hub.open(Open::Aside(id.clone()), cx),
                ));
            }
            if record.is_some() {
                let id = id.clone();
                menu = menu.item(entry(
                    &hub,
                    "Review changes",
                    IconName::GitCompare,
                    move |hub, _, cx| hub.open(review(hub, &id, None), cx),
                ));
            }
            if let Some(record) = record.clone().filter(|record| idle && can_resume(record))
                && let Some(wt) = windows_terminal()
            {
                menu = menu.item(entry(
                    &hub,
                    "Open in Windows Terminal",
                    IconName::SquareTerminal,
                    move |hub, _, cx| {
                        let (record, wt) = (record.clone(), wt.clone());
                        hub.once_over(&record.id.clone(), cx, move |hub, cx| {
                            let launch = launch::resume(&record, &hub.settings, &hub.paths.home);
                            let launch = launch.map(|mut launch| {
                                hub.give_name(&record.id, &mut launch);
                                hub.leave_deleted_folder(&mut launch, record.agent, cx);
                                launch
                            });
                            let folder = record.cwd.as_deref().unwrap_or(&hub.paths.home);
                            let answers = launch.as_ref().ok();
                            let answers = answers
                                .and_then(|launch| hub.answers(record.agent, folder, launch));
                            hub.open_in_windows_terminal(wt, launch, answers, cx);
                        });
                    },
                ));
            }
            if let Some(job) = job.clone() {
                if let Some(wt) = windows_terminal() {
                    let job = job.clone();
                    menu = menu.item(entry(
                        &hub,
                        "Attach in Windows Terminal",
                        IconName::SquareTerminal,
                        move |hub, _, cx| {
                            let launch = attach(&hub.paths.home, &job);
                            hub.open_in_windows_terminal(wt.clone(), launch, None, cx);
                        },
                    ));
                }
                menu = menu.item(entry(
                    &hub,
                    "Show output",
                    IconName::ScrollText,
                    move |hub, _, cx| match logs(&hub.paths.home, &job) {
                        Ok(launch) => {
                            let title = format!("Output of {}", hub.job_name(&job));
                            hub.open(Open::Run { title, launch }, cx);
                        }
                        Err(problem) => hub.fail(problem, cx),
                    },
                ));
            }
            if let Some(record) = record
                .clone()
                .filter(|record| idle && record.agent == Agent::Claude)
            {
                menu = menu.item(entry(
                    &hub,
                    "Continue in the background",
                    IconName::Layers,
                    move |hub, _, cx| {
                        let (record, desk) = (record.clone(), desk.clone());
                        hub.once_over(&record.id.clone(), cx, move |hub, cx| {
                            hub.continue_in_background(&record, desk, cx);
                        });
                    },
                ));
            }
            if let Some(job) = job.clone() {
                if job.running {
                    let job = job.clone();
                    menu = menu.item(entry(
                        &hub,
                        "Stop",
                        IconName::CircleStop,
                        move |hub, _, cx| hub.stop_job(job.clone(), cx),
                    ));
                }
                menu = menu.item(entry(
                    &this,
                    "Remove from background sessions",
                    IconName::Trash,
                    move |this, window, cx| {
                        background::confirm_removal(&this.hub, job.clone(), window, cx);
                    },
                ));
            }
            if let Some(cwd) = record
                .as_ref()
                .and_then(|record| record.cwd.clone())
                .filter(|cwd| wsl::is_dir(cwd))
            {
                let shell = cwd.clone();
                menu = menu
                    .item(entry(
                        &hub,
                        "Open folder",
                        IconName::FolderTree,
                        move |hub, _, cx| {
                            hub.set_folder(
                                crate::git::place(&cwd).unwrap_or_else(|| cwd.clone()),
                                cx,
                            );
                        },
                    ))
                    .item(entry(
                        &hub,
                        "Terminal here",
                        IconName::SquareTerminal,
                        move |hub, _, cx| hub.open(Open::Shell(Some(shell.clone())), cx),
                    ));
            }
            if let Some(beacon) = beacon {
                let (key, session_id) = (beacon.key.clone(), beacon.key);
                menu = menu.separator().item(entry(
                    &hub,
                    Act::Show.label(),
                    IconName::AppWindow,
                    move |hub, _, cx| hub.show_window(key.clone(), cx),
                ));
                let session = Some(session_id.clone());
                menu = if beacon.snoozed_until_ms.is_some() {
                    menu.item(alert_again(&hub, "Resume alerts", session))
                } else {
                    let choices = [("Mute for 15 minutes", 15), ("Mute for an hour", 60)];
                    keep_quiet(menu, &hub, choices, session)
                };
                if hidden {
                    let shown = Request::Undismiss { session_id };
                    menu = menu.item(tell(&hub, "Show it again", IconName::Eye, shown));
                } else if !waits {
                    let hide = Request::Dismiss { session_id };
                    let label = "Hide until next activity";
                    menu = menu.item(tell(&hub, label, IconName::EyeOff, hide));
                }
            }
            if let Some(member) = member {
                menu = add_menu(menu.separator(), &hub, vec![member], window, cx);
            }
            let (pin, renamed, ids) = (id.clone(), id.clone(), [id.clone()]);
            let command = match &job {
                Some(job) if job.running => job.account.is_none().then(|| {
                    let home = &hub.read(cx).paths.home;
                    ("Copy attach command", attach_command(job, home))
                }),
                _ => record
                    .as_ref()
                    .filter(|record| can_resume(record))
                    .map(|record| {
                        let home = &hub.read(cx).paths.home;
                        ("Copy resume command", resume_command(record, home))
                    }),
            };
            let (pins, pin_glyph) = if pinned {
                ("Unpin", IconName::PinOff)
            } else {
                ("Pin", IconName::Pin)
            };
            let menu = menu
                .separator()
                .when(record.is_some(), |menu| {
                    menu.item(rename_entry(&this, move |this, window, cx| {
                        this.rename(renamed.clone(), window, cx);
                    }))
                })
                .item(entry(&hub, pins, pin_glyph, move |hub, _, cx| {
                    hub.toggle_pinned(&pin, cx);
                }));
            let menu = both_ways(menu, &hub, &ids, |_| unread, UNREAD, Hub::set_unread);
            let menu = both_ways(menu, &hub, &ids, |_| archived, ARCHIVED, Hub::set_archived);
            let mut texts = vec![
                ("Copy session ID", id.clone()),
                (
                    "Copy Lattice launch command",
                    format!("lattice {SESSION}{id}"),
                ),
            ];
            texts.extend(command);
            copy_menu(menu, &hub, texts, record.clone(), window, cx).when_some(
                record,
                |menu, record| {
                    let whole = [vec![record.clone()], under.clone()].concat();
                    let delete = |label: String, chosen: Vec<SessionRecord>| {
                        let delete =
                            entry(&this, label, IconName::Trash, move |this, window, cx| {
                                deleting::confirm(&this.hub, chosen.clone(), window, cx);
                            });
                        delete.danger()
                    };
                    menu.separator()
                        .item(delete("Delete session…".to_owned(), vec![record]))
                        .when(!under.is_empty(), |menu| {
                            let jobs = plural(under.len(), "job");
                            menu.item(delete(format!("Delete session and {jobs}…"), whole))
                        })
                },
            )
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
            .filter(|session| {
                session.beacon.is_some() || session.wsl.is_some() || session.lattice.is_some()
            })
            .map(|session| session.id.clone())
            .collect::<Vec<_>>();
        let (panel, alerts_open) = (cx.entity(), self.alerts_open);
        PopupMenu::build(window, cx, move |menu, _, _| {
            let mut menu = menu.min_w(px(220.));
            if let Some(until_ms) = quiet {
                let label = format!("Resume alerts. Muted for {}", until(until_ms));
                menu = menu.item(alert_again(&hub, label, None));
            }
            let choices = [
                ("Mute all alerts for 5 minutes", 5),
                ("Mute all alerts for 15 minutes", 15),
                ("Mute all alerts for an hour", 60),
            ];
            menu = keep_quiet(menu, &hub, choices, None).separator();
            if !finished.is_empty() {
                menu = menu.item(entry(
                    &hub,
                    "Mark all finished as seen",
                    IconName::Check,
                    move |hub, _, cx| {
                        for id in &finished {
                            hub.saw(id, cx);
                        }
                    },
                ));
            }
            let label = if alerts_open {
                "Back to the sessions"
            } else {
                "Recent alerts"
            };
            menu.item(entry(&panel, label, IconName::Clock, |panel, _, cx| {
                panel.alerts_open = !panel.alerts_open;
                cx.notify();
            }))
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
                    .named(entry.title.clone())
                    .py_2()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .text_size(px(13.))
                                    .child(one_line(entry.title.clone()))
                                    .child(quiet(11.5, ago(entry.at_ms), cx).flex_shrink_0()),
                            )
                            .child(
                                quiet(
                                    11.5,
                                    detail([&entry.what, &entry.detail].map(|text| {
                                        Some(text.clone()).filter(|text| !text.is_empty())
                                    })),
                                    cx,
                                )
                                .truncate(),
                            ),
                    )
                    .when_some(session, |this, id| {
                        this.cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.hub.open(Open::Session(id.clone()), cx);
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
                    "See which sessions need a response, finished or failed.",
                    None,
                    cx,
                )
                .into_any_element()
            } else {
                div()
                    .id("alerts")
                    .flex_1()
                    .min_h_0()
                    .scrolls()
                    .children(rows)
                    .into_any_element()
            })
    }
}

impl Render for SessionsPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if std::mem::take(&mut self.stale) {
            if !self.is_looking(cx) {
                self.forget_found_folds();
            }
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
        let looking = self.is_looking(cx);
        let own_order = hub.state.own_order;
        let agents = Agent::ALL
            .into_iter()
            .filter(|agent| hub.on(agent.key()))
            .collect::<Vec<_>>();
        let filter = |id: &'static str, on: bool, cx: &App| {
            choice_button(id, on, cx)
                .h(px(24.))
                .px_2()
                .gap_1()
                .text_size(px(12.))
        };
        let note = |text: String, cx: &App| {
            quiet(11.5, text, cx)
                .px_3()
                .py_1p5()
                .border_t_1()
                .border_color(ink.outline)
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
                                "Mute and recent alerts",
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
            .when(self.alerts_open, |this| {
                this.child(self.alerts(cx).track_focus(&self.focus))
            })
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
                            filter(agent.key(), self.agent == Some(agent), cx)
                                .child(icon(agent.icon(), 13.))
                                .tooltip(tip(agent.name()))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.agent = (this.agent != Some(agent)).then_some(agent);
                                    this.changed(cx);
                                }))
                        }))
                        .child(
                            filter("state", self.shows.is_some(), cx)
                                .flex_shrink_0()
                                .child(match self.shows {
                                    Some(show) => show.label().into_any_element(),
                                    None => icon(IconName::ListFilter, 13.).into_any_element(),
                                })
                                .tooltip(tip("More filters"))
                                .on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
                                    let menu = this.show_menu(window, cx);
                                    cx.emit(SessionsEvent::Menu(event.position(), menu));
                                })),
                        )
                        .child(div().flex_1())
                        .when_some(own, |this, own| {
                            let only = tip(format!("Sessions for {own} only"));
                            this.child(
                                filter("here", !everything, cx)
                                    .max_w(px(120.))
                                    .min_w_0()
                                    .child(div().truncate().child(own))
                                    .tooltip(only)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.desk.update(cx, |desk, cx| {
                                            desk.show_everything(!everything, cx);
                                        });
                                    })),
                            )
                        })
                        .child(
                            filter("own-order", own_order, cx)
                                .child(icon(IconName::ListOrdered, 13.))
                                .tooltip(tip("Drag sessions to set a custom order"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.hub.update(cx, |hub, cx| {
                                        hub.state.own_order = !hub.state.own_order;
                                        hub.save_state(cx);
                                        cx.notify();
                                    });
                                })),
                        ),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_h_0()
                        .track_focus(&self.focus)
                        .on_key_down(cx.listener(Self::key))
                        .child(if self.lines.is_empty() {
                            let (title, text) = if reading.is_some() {
                                (
                                    "Reading your sessions",
                                    "After the first scan, Lattice reads only new messages.",
                                )
                            } else {
                                (
                                    "No sessions here",
                                    "Change the filters above, or start a new session.",
                                )
                            };
                            empty(IconName::MessageSquareText, title, text, None, cx)
                                .into_any_element()
                        } else {
                            v_virtual_list(
                                cx.entity(),
                                "session-list",
                                self.sizes.clone(),
                                |this, range: Range<usize>, window, cx| {
                                    range
                                        .map(|index| {
                                            this.gliding(index, window, cx)
                                                .unwrap_or_else(|| div().w_full().relative())
                                                .when(this.is_divided(index), |this| {
                                                    this.child(
                                                        div()
                                                            .absolute()
                                                            .bottom_0()
                                                            .left_3()
                                                            .right_3()
                                                            .h(px(1.))
                                                            .bg(ink.outline_strong.opacity(0.7)),
                                                    )
                                                })
                                                .child(this.line(index, cx))
                                                .into_any_element()
                                        })
                                        .collect()
                                },
                            )
                            .flex_1()
                            .scrolls_by(&self.scroll)
                            .into_any_element()
                        }),
                )
            })
            .when(!self.alerts_open && looking, |this| {
                this.children(elsewhere(self.away, &self.desk, cx))
            })
            .when_some(reading, |this, (done, total)| {
                this.child(note(
                    format!("Reading history, {done} of {total} files"),
                    cx,
                ))
            })
            .when(searching && unread > 0, |this| {
                let told = if unread == 1 {
                    "One conversation is still being read".to_owned()
                } else {
                    format!("{unread} conversations are still being read")
                };
                this.child(note(told, cx))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::HubEvent;
    use crate::ui::session::tests::Told;
    use gpui_kit::TestAppContext;
    use std::cell::RefCell;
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

    #[gpui_kit::test]
    fn a_line_stands_only_between_two_sessions(cx: &mut TestAppContext) {
        let told = Told::new("divided", cx);
        let hub = told.hub.clone();
        let panel = told.cx.update(|window, cx| {
            let desk = cx.new(|_| Desk::new(hub.clone()));
            cx.new(|cx| SessionsPanel::new(desk, window, cx))
        });
        panel.update(told.cx, |panel, _| {
            panel.lines = vec![
                Line::Header("Now", 2),
                Line::Live(0),
                Line::Live(1),
                Line::Header("Today", 1),
                Line::Past(0),
            ];
            let divided = (0..5).filter(|at| panel.is_divided(*at));
            assert_eq!(divided.collect::<Vec<_>>(), [1]);
            panel.lines.clear();
        });
        drop((panel, hub));
        told.end();
    }
}
