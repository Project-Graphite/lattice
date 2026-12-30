use super::SessionTab;
use super::entries::{Row, called, glyph, last_lines, small_note, written};
use super::talk::so_far;
use crate::agents::Agent;
use crate::agents::conversation::{Conversation, NOT_SAVED};
use crate::agents::helpers::{Helper, Parent};
use crate::agents::steps::{Ending, Step};
use crate::agents::transcript::{self, Entry};
use crate::agents::work::{Settled, Todo};
use crate::board::Standing;
use crate::direct::Command;
use crate::log_text::plain;
use crate::theme::{Ink, corner, ink, mono};
use crate::ui::parts::{Pressed, one_line, plural, small_button, spawn_then};
use crate::ui::saying::Message;
use crate::ui::{heading, icon, motion, now_ms, tool};
use crate::wsl;
use gpui_kit::assets::IconName;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

const LOG_BYTES: u64 = 32_000;
const LINES_BESIDE: usize = 16;
const TO_THE_BACKGROUND: &[u8] = b"\x02";
const CAN_GO_ON_BEHIND: [&str; 4] = ["Bash", "PowerShell", "Agent", "Task"];

#[derive(Default)]
pub struct Work {
    pub since_ms: u64,
    pub is_stale: bool,
    pub blocked: HashMap<String, String>,
    helpers: Vec<Helper>,
    ended: HashSet<String>,
    unfolded: HashSet<String>,
    pub logs: HashMap<String, u64>,
    open: Option<OpenHelper>,
    _helpers: Option<Task<()>>,
    _logs: Option<Task<()>>,
    _reading: Option<Task<()>>,
}

struct OpenHelper {
    id: String,
    was_reading: bool,
    conversation: Conversation,
    read_to: u64,
}

fn log_end(path: &Path, known: Option<u64>) -> io::Result<Option<(u64, String)>> {
    let about = fs::metadata(path)?;
    let size = about.len();
    if known == Some(size) || !about.is_file() {
        return Ok(None);
    }
    let from = size.saturating_sub(LOG_BYTES);
    let mut file = File::open(path)?;
    file.seek(SeekFrom::Start(from))?;
    let mut end = Vec::new();
    file.take(LOG_BYTES).read_to_end(&mut end)?;
    let end = plain(&String::from_utf8_lossy(&end));
    let whole = match end.split_once('\n') {
        Some((_, rest)) if from > 0 => rest,
        _ => &end,
    };
    Ok(Some((size, whole.trim_end().to_owned())))
}

fn is_command(step: &Step) -> bool {
    !step.is_helper() && step.name != "write_stdin"
}

impl SessionTab {
    pub(super) fn helper_said(&self) -> Option<&Conversation> {
        self.work.open.as_ref().map(|open| &open.conversation)
    }

    fn read_helper(&self) -> Option<&Helper> {
        let id = &self.work.open.as_ref()?.id;
        self.work.helpers.iter().find(|helper| helper.id == *id)
    }

    pub(super) fn place_read(&self) -> String {
        match (&self.work.open, &self.part) {
            (Some(open), _) => open.id.clone(),
            (_, Some(part)) => format!("{:?}", part.place(0)),
            _ => String::new(),
        }
    }

    pub(super) fn is_going_on(&self) -> bool {
        match &self.work.open {
            Some(_) => self
                .read_helper()
                .is_some_and(|helper| helper.ended.is_none()),
            None => self.is_working && self.part.is_none(),
        }
    }

    pub(super) fn shows_part(&self) -> bool {
        self.part.is_some() && self.helper_said().is_none()
    }

    pub(super) fn is_watched(&self, cx: &App) -> bool {
        self.reading
            || self.details.is_some()
            || self.awaits_an_answer(cx)
            || self.direct.is_ruled && self.is_on_call()
    }

    fn is_alive(&self, cx: &App) -> bool {
        self.is_running(cx) || self.activity(cx).is_some()
    }

    pub(super) fn goes_on_behind(&self, step: &Step, cx: &App) -> bool {
        step.is_in_background()
            && self.is_alive(cx)
            && step.at_ms.is_none_or(|at| at >= self.work.since_ms)
    }

    fn commands(&self, cx: &App) -> Vec<&Step> {
        let steps = self.conversation.noted().map(|(_, step)| step);
        steps
            .filter(|step| is_command(step) && self.goes_on_behind(step, cx))
            .collect()
    }

    fn helpers_at_work(&self) -> usize {
        let helpers = self.work.helpers.iter();
        helpers.filter(|helper| helper.ended.is_none()).count()
    }

    pub(super) fn count_running(&self, cx: &App) -> usize {
        let commands = self.direct.status.background;
        match self.direct.still_runs.max(commands) {
            Some(count) => count,
            None if self._keeping_up.is_some() => self.helpers_at_work() + self.commands(cx).len(),
            None => 0,
        }
    }

    pub(super) fn still_runs(&self, cx: &App) -> bool {
        self.count_running(cx) > 0
    }

    pub(super) fn task_of(&self, step: &Step) -> Option<String> {
        match self.agent {
            Some(Agent::Codex) => Some(step.id.clone()),
            _ => step.background().map(|task| task.id.clone()),
        }
    }

    pub(super) fn end_task(&mut self, id: &str, cx: &mut Context<Self>) {
        self.tell_agent(Command::StopTask(id.to_owned()));
        cx.notify();
    }

    pub(super) fn look_behind(&mut self, cx: &mut Context<Self>) {
        let is_read = self._keeping_up.is_some() && self.is_watched(cx);
        let is_known = self.read_to.is_some() && !self.is_alive(cx);
        let transcript = self.transcript(cx);
        if is_read || is_known || transcript.is_some_and(|(_, path, _)| wsl::asleep(&path)) {
            return;
        }
        self.look_at_helpers(cx);
        if self._reading.is_none() {
            self.read_again(cx);
        }
    }

    pub(super) fn stands_of(&self, task: &str, cx: &App) -> Option<Standing> {
        let mut helpers = self.work.helpers.iter().rev();
        let helper = helpers.find(|helper| helper.is_called(task));
        let is_it = |step: &&Step| {
            let id = step.background().map(|known| known.id.as_str());
            let is_the_helper = |helper: &Helper| match id {
                Some(id) => id == helper.id,
                None => step.detail == helper.task,
            };
            id == Some(task)
                || step.is_helper() && (step.detail == task || helper.is_some_and(is_the_helper))
        };
        let step = self.conversation.steps().filter(is_it).last();
        let step = step.filter(|step| self.agent == Some(Agent::Claude) || !step.is_helper());
        let is_alive = self.is_alive(cx);
        let ended = match (step, helper) {
            (Some(step), _) => match &step.outcome {
                Some(outcome) if !step.is_in_background() => {
                    let is_told =
                        outcome.background.is_none() || outcome.at_ms.is_some() || outcome.is_final;
                    Some((outcome.ending, is_told))
                }
                _ => step
                    .at_ms
                    .filter(|at| *at < self.work.since_ms)
                    .map(|_| (Ending::Stopped, is_alive)),
            },
            (None, helper) => helper?.ended.map(|ending| (ending, is_alive)),
        };
        let asks = |id: &String| self.asks_for(id);
        match ended {
            Some((Ending::Done, _)) => Some(Standing::Done),
            Some((Ending::Stopped, false)) => None,
            Some(_) => Some(Standing::Stuck),
            None if !is_alive => None,
            None => {
                let started = step.and_then(Step::background).map(|known| &known.id);
                let is_asking =
                    started.is_some_and(asks) || helper.is_some_and(|one| asks(&one.id));
                Some(match is_asking {
                    true => Standing::Waiting,
                    false => Standing::Doing,
                })
            }
        }
    }

    pub(super) fn has_ended(&mut self, id: &str) {
        self.work.ended.insert(id.to_owned());
        self.work.is_stale = true;
        let settled = Settled {
            id: Some(id.to_owned()),
            ending: Ending::Stopped,
            at_ms: Some(now_ms()),
        };
        self.conversation.settled(&settled, NOT_SAVED);
    }

    fn can_end_tasks(&self) -> bool {
        self.is_linked() && self.agent != Some(Agent::Antigravity)
    }

    pub(super) fn look_at_work(&mut self, cx: &mut Context<Self>) {
        let transcript = self.transcript(cx);
        if transcript.is_some_and(|(_, path, _)| wsl::asleep(&path)) {
            return;
        }
        self.look_at_helpers(cx);
        self.look_at_logs(cx);
        self.read_on_helper(cx);
    }

    fn look_at_helpers(&mut self, cx: &mut Context<Self>) {
        let is_due = self.work.is_stale || self.helpers_at_work() > 0;
        if !is_due
            || self.work._helpers.is_some()
            || !self.conversation.noted().any(|(_, step)| step.is_helper())
        {
            return;
        }
        let Some(((agent, transcript, _), id)) = self.transcript(cx).zip(self.id.clone()) else {
            return;
        };
        self.work.is_stale = false;
        let parent = Parent {
            agent,
            id,
            transcript,
            runs_since: self.is_alive(cx).then_some(self.work.since_ms),
            tells_steps: self.details.is_some(),
        };
        let known = self.work.helpers.clone();
        let looking = async move { parent.helpers(&known) };
        self.work._helpers = Some(spawn_then(cx, looking, |this, mut helpers, cx| {
            this.work._helpers = None;
            for helper in &mut helpers {
                if this.work.ended.contains(&helper.id) {
                    helper.ended = helper.ended.or(Some(Ending::Stopped));
                }
            }
            if this.work.helpers != helpers {
                this.work.helpers = helpers;
                this.read_on_helper(cx);
                this.arrange();
                cx.notify();
            }
        }));
    }

    fn look_at_logs(&mut self, cx: &mut Context<Self>) {
        if self.work._logs.is_some() {
            return;
        }
        let Some((_, own, _)) = self.transcript(cx) else {
            return;
        };
        let distro = wsl::split(&own).map(|(distro, _)| distro);
        let steps = self.conversation.noted().map(|(_, step)| step);
        let logs = steps
            .filter(|step| {
                self.reading && self.is_unfolded(&step.id)
                    || self.details.is_some() && self.work.unfolded.contains(&step.id)
            })
            .filter_map(|step| {
                let log = step.background()?.log.as_ref()?;
                let log = match &distro {
                    Some(distro) => wsl::unc(distro, &log.to_string_lossy()),
                    None => log.clone(),
                };
                let known = self.work.logs.get(&step.id).copied();
                wsl::is_near(&log, &own).then(|| (step.id.clone(), log, known))
            })
            .collect::<Vec<(String, PathBuf, Option<u64>)>>();
        if logs.is_empty() {
            return;
        }
        let looking = async move {
            let logs = logs.into_iter();
            logs.filter_map(|(id, log, known)| Some((id, log_end(&log, known).ok()??)))
                .collect::<Vec<_>>()
        };
        self.work._logs = Some(spawn_then(cx, looking, |this, printed, cx| {
            this.work._logs = None;
            for (id, (size, end)) in printed {
                this.work.logs.insert(id.clone(), size);
                if let Some(index) = this.conversation.print(&id, end)
                    && this.helper_said().is_none()
                    && this.part.is_none()
                {
                    this.measure_from(index);
                }
                cx.notify();
            }
        }));
    }

    fn read_on_helper(&mut self, cx: &mut Context<Self>) {
        let (Some(agent), Some(open), Some(helper)) =
            (self.agent, &self.work.open, self.read_helper())
        else {
            return;
        };
        if self.work._reading.is_some() {
            return;
        }
        let (id, path, from) = (open.id.clone(), helper.transcript.clone(), open.read_to);
        let reading = async move { transcript::read(agent, &path, from) };
        self.work._reading = Some(spawn_then(cx, reading, move |this, read, cx| {
            this.work._reading = None;
            let Some(open) = this.work.open.as_mut().filter(|open| open.id == id) else {
                return this.read_on_helper(cx);
            };
            let Ok(read) = read else {
                return;
            };
            open.read_to = read.read_to;
            if read.has_news() {
                open.conversation.take(read);
                this.arrange();
                this.measure_from(0);
                cx.notify();
            }
        }));
    }

    pub(super) fn open_helper(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.work.open = Some(OpenHelper {
            id,
            was_reading: self.reading,
            conversation: Conversation::default(),
            read_to: 0,
        });
        self.reading = true;
        self.search = None;
        self.direct.glance = None;
        self.show_anew();
        self.list.set_follow_mode(FollowMode::Tail);
        self.read_on_helper(cx);
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(super) fn leave_helper(&mut self) -> bool {
        let Some(open) = self.work.open.take() else {
            return false;
        };
        self.reading = open.was_reading;
        self.search = None;
        self.show_anew();
        self.list.set_follow_mode(FollowMode::Tail);
        true
    }

    pub(super) fn close_helper(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.leave_helper() {
            self.focus(window, cx);
            cx.notify();
        }
    }

    fn standing_of(&self, helper: &Helper, ink: &Ink) -> AnyElement {
        let mark = |name: IconName, color: Hsla| {
            icon(name, 12.)
                .mt(px(3.))
                .text_color(color)
                .into_any_element()
        };
        match helper.ended {
            None => div()
                .mt(px(3.))
                .child(motion::working(ink.text))
                .into_any_element(),
            Some(Ending::Done) => mark(IconName::Check, ink.positive),
            Some(Ending::Failed) => mark(IconName::TriangleAlert, ink.danger),
            Some(_) => mark(IconName::Minus, ink.muted),
        }
    }

    pub(super) fn helper_bar(&self, cx: &mut Context<Self>) -> Option<Div> {
        let helper = self.read_helper()?;
        let ink = ink(cx);
        Some(
            h_flex()
                .flex_shrink_0()
                .h(px(40.))
                .px_3()
                .gap_2()
                .border_b_1()
                .border_color(ink.outline)
                .bg(ink.surface)
                .text_size(px(12.5))
                .child(
                    tool("back", IconName::ArrowLeft, "Back to the conversation")
                        .on_click(cx.listener(|this, _, window, cx| this.close_helper(window, cx))),
                )
                .child(self.standing_of(helper, ink))
                .child(div().flex_shrink_0().child(helper.name.clone()))
                .child(one_line(helper.task.clone()).text_color(ink.muted)),
        )
    }

    pub fn todos(&self) -> &[Todo] {
        &self.conversation.todos
    }

    pub fn at_work(&self, cx: &mut Context<Self>) -> Vec<Div> {
        let mut parts = Vec::new();
        parts.extend(self.helper_list(cx));
        parts.extend(self.command_list(cx));
        parts
    }

    fn helper_list(&self, cx: &mut Context<Self>) -> Option<Div> {
        let ink = ink(cx);
        let helpers = &self.work.helpers;
        let read = self.work.open.as_ref().map(|open| &open.id);
        let rows = helpers.iter().rev().enumerate().map(|(at, helper)| {
            let id = helper.id.clone();
            let doing = helper.doing.as_ref().map(|step| {
                h_flex()
                    .gap_1p5()
                    .min_w_0()
                    .text_color(ink.muted)
                    .child(icon(glyph(step), 11.))
                    .child(one_line(format!(
                        "{} {}",
                        called(step),
                        step.detail.lines().next().unwrap_or_default()
                    )))
            });
            h_flex()
                .id(("helper", at))
                .group("helper")
                .pressable(format!("Read what {} does", helper.name), ink)
                .items_start()
                .mx(px(-6.))
                .px(px(6.))
                .py_1()
                .gap_2()
                .rounded(corner(6.))
                .cursor_pointer()
                .when(read == Some(&helper.id), |this| this.bg(ink.raised))
                .hover(|style| style.bg(ink.raised))
                .child(self.standing_of(helper, ink))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(div().child(helper.task.clone()))
                        .children(
                            Some(helper.name.clone())
                                .filter(|name| !name.is_empty())
                                .map(|name| div().text_color(ink.muted).child(name)),
                        )
                        .children(doing),
                )
                .children((helper.ended.is_none() && self.can_end_tasks()).then(|| {
                    let id = id.clone();
                    tool(("end-helper", at), IconName::CircleStop, "Stop helper").on_click(
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.end_task(&id, cx);
                        }),
                    )
                }))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.leave_helper();
                    this.open_helper(id.clone(), window, cx);
                }))
        });
        (!helpers.is_empty()).then(|| {
            v_flex()
                .gap_1()
                .child(heading("Helpers", cx))
                .children(rows.collect::<Vec<_>>())
        })
    }

    fn command_list(&self, cx: &mut Context<Self>) -> Option<Div> {
        let ink = ink(cx);
        let commands = self.commands(cx);
        let rows =
            commands.iter().enumerate().map(|(at, step)| {
                let is_open = self.work.unfolded.contains(&step.id);
                let (id, task) = (step.id.clone(), self.task_of(step));
                let printed = last_lines(&step.printed, LINES_BESIDE);
                v_flex()
                    .gap_1()
                    .child(
                        h_flex()
                            .id(("command", at))
                            .pressable(step.detail.clone(), ink)
                            .aria_expanded(is_open)
                            .mx(px(-6.))
                            .px(px(6.))
                            .py_1()
                            .gap_2()
                            .rounded(corner(6.))
                            .cursor_pointer()
                            .hover(|style| style.bg(ink.raised))
                            .child(motion::working(ink.text))
                            .child(
                                one_line(step.detail.lines().next().unwrap_or_default().to_owned())
                                    .font_family(mono(cx)),
                            )
                            .children(step.at_ms.and_then(so_far).map(|time| {
                                div().flex_shrink_0().text_color(ink.muted).child(time)
                            }))
                            .children(task.filter(|_| self.can_end_tasks()).map(|task| {
                                tool(("end-command", at), IconName::CircleStop, "Stop command")
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.end_task(&task, cx);
                                    }))
                            }))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if !this.work.unfolded.remove(&id) {
                                    this.work.unfolded.insert(id.clone());
                                    this.look_at_logs(cx);
                                }
                                cx.notify();
                            })),
                    )
                    .children(match printed.is_empty() {
                        _ if !is_open => None,
                        true => self
                            .silence_of(step, cx)
                            .map(|silence| small_note(silence, px(12.), ink)),
                        false => Some(written(("command-output", at), &printed, px(11.5))),
                    })
            });
        (!commands.is_empty()).then(|| {
            v_flex()
                .gap_1()
                .child(heading("In the background", cx))
                .children(rows.collect::<Vec<_>>())
        })
    }

    pub(super) fn silence_of(&self, step: &Step, cx: &App) -> Option<&'static str> {
        let Some(task) = step.background() else {
            return Some("No output");
        };
        let is_known = match task.log {
            Some(_) => self.work.logs.contains_key(&step.id),
            None => self.agent == Some(Agent::Codex),
        };
        match (is_known, self.goes_on_behind(step, cx)) {
            _ if step.is_helper() => None,
            (true, true) => Some("No output yet"),
            (true, false) => Some("No output"),
            _ => self
                .work
                ._logs
                .is_none()
                .then_some("Output unavailable here"),
        }
    }

    fn opens_details(
        &self,
        id: &'static str,
        glyph: IconName,
        words: String,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let ink = ink(cx);
        h_flex()
            .id(id)
            .pressable("Running tasks", ink)
            .flex_shrink_0()
            .gap_1p5()
            .cursor_pointer()
            .hover(|style| style.text_color(ink.text))
            .child(icon(glyph, 13.))
            .child(words)
            .on_click(cx.listener(|this, _, _, cx| this.turn_details(cx)))
    }

    pub(super) fn what_runs(&self, cx: &Context<Self>) -> Vec<Stateful<Div>> {
        let (helpers, commands) = (self.helpers_at_work(), self.commands(cx).len());
        let commands = commands.max(self.direct.status.background.unwrap_or_default());
        let helpers = (helpers > 0)
            .then(|| self.opens_details("helpers", IconName::Bot, plural(helpers, "helper"), cx));
        let commands = (commands > 0).then(|| {
            let words = format!("{commands} in the background");
            self.opens_details("background", IconName::Layers, words, cx)
        });
        helpers.into_iter().chain(commands).collect()
    }

    pub fn is_ruled(&self) -> bool {
        self.direct.is_ruled
    }

    pub(super) fn was_blocked(&mut self, id: &str, why: &str) {
        self.work.blocked.insert(id.to_owned(), why.to_owned());
        self.arrange();
    }

    pub(super) fn ending_of(&self, step: &Step) -> Option<Ending> {
        let blocked = self.work.blocked.get(&step.id);
        blocked.map(|_| Ending::Refused).or(step.ending())
    }

    pub(super) fn was_turn_blocked(&self) -> bool {
        let since = self.conversation.entries.iter().rev();
        since
            .take_while(|entry| !matches!(entry, Entry::User(_)))
            .any(|entry| {
                matches!(entry, Entry::Step(step) if self.work.blocked.contains_key(&step.id))
            })
    }

    pub(super) fn keep_blocked_in_view(&self, rows: &mut Vec<Row>) {
        if self.work.blocked.is_empty() {
            return;
        }
        let noted = self.said().noted();
        let blocked = noted.filter(|(_, step)| self.work.blocked.contains_key(&step.id));
        rows.extend(blocked.map(|(at, _)| Row::Entry(at)));
        rows.sort_by_key(|row| match row {
            Row::Steps(from, _) => (*from, false),
            Row::Entry(at) => (*at, true),
        });
        rows.dedup();
    }

    pub(super) fn blocked(&self, at: usize, step: &Step, cx: &mut Context<Self>) -> Option<Div> {
        let why = self.work.blocked.get(&step.id)?;
        let ink = ink(cx);
        let id = step.id.clone();
        Some(
            h_flex()
                .ml_3()
                .pl(px(30.))
                .pr_2()
                .py_1()
                .gap_3()
                .text_size(self.small())
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_color(ink.muted)
                        .child(match why.as_str() {
                            "" => "Blocked".to_owned(),
                            why => format!("Blocked: {why}"),
                        }),
                )
                .children((!self.direct.is_ruled).then(|| {
                    small_button(("once-more", at), "Allow one more try")
                        .on_click(cx.listener(move |this, _, _, _| this.allow_once_more(&id)))
                })),
        )
    }

    fn once_more(&self, id: &str) -> Option<String> {
        let mut steps = self.conversation.steps();
        let step = steps.find(|step| step.id == id && self.work.blocked.contains_key(id))?;
        let line = step.line();
        let what = line.split_whitespace().collect::<Vec<_>>().join(" ");
        Some(format!(
            "Try “{what}” once more, exactly as it was. I allow it this time."
        ))
    }

    pub(super) fn allow_once_more(&mut self, id: &str) {
        if let Some(words) = self.once_more(id) {
            self.tell_agent(Command::Retry {
                id: id.to_owned(),
                words,
            });
        }
    }

    pub(super) fn was_allowed(&mut self, id: &str, cx: &mut Context<Self>) {
        let (Some(session), Some(words)) = (&self.id, self.once_more(id)) else {
            return;
        };
        let message = Message::new(words, Vec::new());
        let sent = self
            .hub
            .update(cx, |hub, cx| hub.send_to(session, message, cx));
        match sent {
            Ok(_) => {
                self.work.blocked.remove(id);
                self.direct.failed = None;
                self.arrange();
                self.measure_from(0);
            }
            Err(problem) => self.hub.update(cx, |hub, cx| hub.fail(problem, cx)),
        }
    }

    pub(super) fn to_the_background(
        &self,
        index: usize,
        step: &Step,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let can_go_on_behind = step.outcome.is_none()
            && self.is_at_work(index)
            && self.agent == Some(Agent::Claude)
            && self.terminal.is_some()
            && self.helper_said().is_none()
            && CAN_GO_ON_BEHIND.contains(&step.name.as_str());
        can_go_on_behind.then(|| {
            div()
                .flex_shrink_0()
                .invisible()
                .group_hover("step", |style| style.visible())
                .child(
                    tool(
                        ("behind", index),
                        IconName::Layers,
                        "Continue in the background",
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        if let Some(terminal) = &this.terminal {
                            terminal.read(cx).write(TO_THE_BACKGROUND.to_vec());
                        }
                    })),
                )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::steps::Outcome;
    use crate::agents::work::Background;
    use crate::direct::Event;
    use crate::live::Activity;
    use crate::mailbox::locked;
    use crate::terminal::Terminal;
    use crate::ui::saying::tests::{echoing, live};
    use crate::ui::session::board::tests::{asks, board_of};
    use crate::ui::session::link::tests::Wire;
    use crate::ui::session::tests::Told;
    use gpui_kit::TestAppContext;
    use serde_json::{Value, json};
    use std::fs;
    use std::prelude::v1::test;

    fn save(path: &Path, lines: &[Value]) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut file = File::options()
            .create(true)
            .append(true)
            .open(path)
            .unwrap();
        for line in lines {
            io::Write::write_all(&mut file, format!("{line}\n").as_bytes()).unwrap();
        }
    }

    fn call(id: &str, name: &str, input: Value) -> Value {
        json!({"type":"assistant","message":{"content":[
            {"type":"tool_use","id":id,"name":name,"input":input}]}})
    }

    fn result(id: &str, told: Value) -> Value {
        json!({"type":"user","toolUseResult":told,"message":{"content":[
            {"type":"tool_result","tool_use_id":id,"content":"Started"}]}})
    }

    #[test]
    fn only_a_file_of_this_pc_is_read_as_output() {
        let folder = std::env::temp_dir().join(format!("lattice-output-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        assert_eq!(log_end(&folder, None).ok().flatten(), None);
        let log = folder.join("dev.log");
        fs::write(&log, "one\ntwo\n").unwrap();
        assert_eq!(
            log_end(&log, None).unwrap(),
            Some((8, "one\ntwo".to_owned()))
        );
        assert_eq!(log_end(&log, Some(8)).unwrap(), None);
        fs::remove_dir_all(folder).unwrap();
        assert!(wsl::is_near(&log, &log));
        if cfg!(windows) {
            let inside = wsl::unc("Ubuntu", "/tmp/dev.log");
            let far = Path::new(r"\\orchard\logs\dev.log");
            assert!(!wsl::is_near(far, &log) && !wsl::is_near(far, &inside));
            assert!(wsl::is_near(&inside, &wsl::unc("Ubuntu", "/home/a.jsonl")));
            assert!(wsl::is_near(&log, &inside));
            assert!(!wsl::is_near(&inside, &log));
            assert!(!wsl::is_near(&inside, &wsl::unc("Debian", "/home/a.jsonl")));
        }
    }

    #[gpui_kit::test]
    fn helpers_and_commands_are_seen_read_and_stopped(cx: &mut TestAppContext) {
        let mut told = Told::new("beside-answer", cx);
        let (home, settings) = told.hub.read_with(told.cx, |hub, _| {
            (hub.paths.home.clone(), hub.settings.clone())
        });
        let project = home.join(".claude").join("projects").join("orchard");
        let helper = project.join("gate").join("subagents").join("agent-h1");
        save(
            &helper.with_extension("meta.json"),
            &[json!({"agentType":"Explore","description":"Find the hinges","toolUseId":"t1"})],
        );
        save(
            &helper.with_extension("jsonl"),
            &[
                json!({"type":"user","isSidechain":true,"message":{"content":"Look for hinges"}}),
                call("s1", "Bash", json!({"command":"ls"})),
            ],
        );
        let log = home.join("dev.log");
        fs::write(&log, "one\nready\n").unwrap();
        save(
            &project.join("gate.jsonl"),
            &[
                call("t1", "Agent", json!({"description":"Find the hinges"})),
                result("t1", json!({"isAsync":true,"agentId":"h1"})),
                call("t2", "Bash", json!({"command":"npm run dev"})),
                result(
                    "t2",
                    json!({"backgroundTaskId":"b1","backgroundOutputPath":log}),
                ),
                call("t3", "Bash", json!({"command":"npm run water"})),
                result("t3", json!({"backgroundTaskId":"b2"})),
            ],
        );
        let terminal = told
            .cx
            .update(|_, cx| Terminal::open(echoing(), &settings, cx).unwrap());
        told.hub.clone().update(told.cx, |hub, _| {
            hub.live.sessions = vec![live("gate", Activity::Working, 1)];
        });
        let wire = Wire::new(&mut told, Some(terminal.clone()));
        wire.say(&mut told, [Event::Ready, Event::Began]);
        let tab = wire.tab.clone();
        told.until(|cx| tab.read_with(cx, |tab, _| tab.helpers_at_work() == 1));
        tab.update(told.cx, |tab, cx| {
            assert!(tab.work.helpers[0].doing.is_none());
            let commands = tab.commands(cx);
            let commands = commands.iter().map(|step| step.detail.as_str());
            assert_eq!(
                commands.collect::<Vec<_>>(),
                ["npm run dev", "npm run water"]
            );
            tab.work.unfolded.insert("t2".to_owned());
            tab.turn_details(cx);
        });
        told.until(|cx| tab.read_with(cx, |tab, cx| tab.commands(cx)[0].printed == "one\nready"));
        tab.read_with(told.cx, |tab, cx| {
            let silence = tab
                .commands(cx)
                .into_iter()
                .map(|step| tab.silence_of(step, cx));
            let unread = "Output unavailable here";
            assert_eq!(
                silence.collect::<Vec<_>>(),
                [Some("No output yet"), Some(unread)]
            );
        });
        told.until(|cx| {
            tab.read_with(cx, |tab, _| {
                let doing = tab.work.helpers[0].doing.as_ref().map(Step::line);
                doing.as_deref() == Some("Bash: ls")
            })
        });

        let note = "<task-notification><task-id>b2</task-id><status>completed</status></task-notification>";
        save(
            &project.join("gate.jsonl"),
            &[
                json!({"type":"attachment","attachment":{"type":"queued_command",
                "commandMode":"task-notification","prompt":note}}),
            ],
        );
        told.until(|cx| tab.read_with(cx, |tab, cx| tab.commands(cx).len() == 1));

        told.cx.update(|window, cx| {
            tab.update(cx, |tab, cx| tab.open_helper("h1".to_owned(), window, cx));
        });
        told.until(|cx| tab.read_with(cx, |tab, _| tab.said().entries.len() == 2));
        tab.update(told.cx, |tab, cx| {
            assert_eq!(
                tab.said().entries[0],
                Entry::User("Look for hinges".to_owned())
            );
            assert!(tab.is_going_on() && tab.talk(cx).is_none());
        });
        save(
            &helper.with_extension("jsonl"),
            &[call("s2", "Bash", json!({"command":"cat hinges"}))],
        );
        told.until(|cx| tab.read_with(cx, |tab, _| tab.said().entries.len() == 3));
        told.cx.simulate_keystrokes("escape");
        tab.update(told.cx, |tab, cx| {
            assert!(tab.helper_said().is_none() && !tab.said().entries.is_empty());
            tab.end_task("h1", cx);
            tab.end_task("b1", cx);
        });
        let ended = ["h1", "b1"].map(|id| Command::StopTask(id.to_owned()));
        assert!(locked(&wire.commands).ends_with(&ended));
        wire.say(
            &mut told,
            ["h1", "b1"].map(|id| Event::Ended(id.to_owned())),
        );
        told.until(|cx| {
            tab.read_with(cx, |tab, cx| {
                tab.helpers_at_work() == 0 && tab.commands(cx).is_empty()
            })
        });
        terminal.update(told.cx, |terminal, cx| terminal.stop(cx));
        drop((wire, tab, terminal));
        told.end();
    }

    #[gpui_kit::test]
    fn a_card_that_follows_a_task_tells_only_what_is_known(cx: &mut TestAppContext) {
        let mut told = Told::new("task-standing", cx);
        let wire = Wire::new(&mut told, None);
        wire.say(&mut told, [Event::Ready]);
        let step = |id: &str, name: &str, detail: &str, outcome: Option<Outcome>| {
            Event::Step(Step {
                id: id.to_owned(),
                name: name.to_owned(),
                detail: detail.to_owned(),
                at_ms: Some(50),
                outcome,
                ..Step::default()
            })
        };
        let behind = |id: &str| Outcome {
            background: Some(Background::new(id, None)),
            ..Outcome::default()
        };
        let over = |ending: Ending| Outcome {
            ending,
            ..Outcome::default()
        };
        let stands = |tab: &Entity<SessionTab>, task: &str, told: &mut Told| {
            tab.read_with(told.cx, |tab, cx| tab.stands_of(task, cx))
        };
        wire.tab.update(told.cx, |tab, _| {
            tab.agent = Some(Agent::Claude);
            tab.work.since_ms = 10;
        });
        wire.say(
            &mut told,
            [
                Event::Began,
                step("t1", "Bash", "npm test", Some(behind("b1"))),
                step("t2", "Agent", "Find the hinges", Some(behind("h1"))),
                step("t3", "Agent", "Plan the gate", None),
                step("t4", "Agent", "Oil it", Some(over(Ending::Done))),
                step("t5", "Agent", "Paint it", Some(over(Ending::Failed))),
            ],
        );
        for (task, standing) in [
            ("b1", Some(Standing::Doing)),
            ("npm test", None),
            ("h1", Some(Standing::Doing)),
            ("Find the hinges", Some(Standing::Doing)),
            ("Plan the gate", Some(Standing::Doing)),
            ("Oil it", Some(Standing::Done)),
            ("Paint it", Some(Standing::Stuck)),
            ("b2", None),
        ] {
            assert_eq!(stands(&wire.tab, task, &mut told), standing, "{task}");
        }
        let mut asked = crate::direct::claude::asked(&json!({"tool": "Bash", "helper": "h1"}));
        asked.key = "7".to_owned();
        wire.say(&mut told, [Event::Asks(asked)]);
        for (task, standing) in [
            ("Find the hinges", Standing::Waiting),
            ("b1", Standing::Doing),
        ] {
            assert_eq!(stands(&wire.tab, task, &mut told), Some(standing));
        }
        wire.say(&mut told, [Event::Settled("7".to_owned())]);
        assert_eq!(stands(&wire.tab, "h1", &mut told), Some(Standing::Doing));
        let mut settle = |id: &str, ending: Ending, at_ms: Option<u64>| {
            let id = Some(id.to_owned());
            wire.tab.update(told.cx, |tab, _| {
                let settled = Settled { id, ending, at_ms };
                tab.conversation.settled(&settled, NOT_SAVED);
            });
        };
        settle("b1", Ending::Done, Some(60));
        settle("h1", Ending::Stopped, None);
        assert_eq!(stands(&wire.tab, "b1", &mut told), Some(Standing::Done));
        assert_eq!(stands(&wire.tab, "h1", &mut told), None);
        wire.tab.update(told.cx, |tab, _| tab.work.since_ms = 55);
        let cut_off = stands(&wire.tab, "Plan the gate", &mut told);
        assert_eq!(cut_off, Some(Standing::Stuck));

        wire.tab.update(told.cx, |tab, _| {
            tab.agent = Some(Agent::Codex);
            tab.work.helpers = vec![Helper {
                id: "0199".to_owned(),
                name: "Ada".to_owned(),
                task: "Look for hinges".to_owned(),
                place: "/root/find_hinges".to_owned(),
                ended: None,
                doing: None,
                transcript: PathBuf::new(),
                size: 0,
                written_ms: 0,
            }];
        });
        for name in ["0199", "find_hinges", "/root/find_hinges"] {
            assert_eq!(stands(&wire.tab, name, &mut told), Some(Standing::Doing));
        }
        assert_eq!(stands(&wire.tab, "find_posts", &mut told), None);
        wire.tab.update(told.cx, |tab, _| {
            tab.work.helpers[0].ended = Some(Ending::Done);
        });
        let ended = stands(&wire.tab, "find_hinges", &mut told);
        assert_eq!(ended, Some(Standing::Done));
        drop(wire);
        told.end();
    }

    #[gpui_kit::test]
    fn a_card_follows_a_command_to_its_end_and_through_a_restart(cx: &mut TestAppContext) {
        let mut told = Told::new("task-followed", cx);
        let wire = Wire::new(&mut told, None);
        wire.say(&mut told, [Event::Ready]);
        let board = json!({"action": "show", "title": "Gate", "parts": [
            {"timeline": [{"text": "Test", "state": "waiting", "follows": {"task": "7"}}]},
        ]});
        asks(&wire, &mut told, board);
        let state = |tab: &Entity<SessionTab>, told: &mut Told| {
            told.cx
                .executor()
                .advance_clock(std::time::Duration::from_secs(3));
            told.cx.run_until_parked();
            let board = board_of(tab, told);
            let kept = board.read_with(told.cx, |board, _| board.kept.board.clone());
            kept.parts[0].timeline[0].state
        };
        assert_eq!(state(&wire.tab, &mut told), Some(Standing::Waiting));
        let runs = |outcome: Option<Outcome>| {
            Event::Step(Step {
                id: "c1".to_owned(),
                name: "Shell".to_owned(),
                detail: "npm test".to_owned(),
                outcome,
                ..Step::default()
            })
        };
        let running = vec![("c1".to_owned(), "7".to_owned())];
        wire.say(
            &mut told,
            [Event::Began, runs(None), Event::Background(running)],
        );
        assert_eq!(state(&wire.tab, &mut told), Some(Standing::Doing));
        let ended = Outcome {
            output: "All passed".to_owned(),
            ..Outcome::default()
        };
        wire.say(&mut told, [runs(Some(ended))]);
        assert_eq!(state(&wire.tab, &mut told), Some(Standing::Done));
        let hub = told.hub.clone();
        let again = told
            .cx
            .update(|window, cx| cx.new(|cx| SessionTab::past(hub, "gate".to_owned(), window, cx)));
        assert_eq!(state(&again, &mut told), Some(Standing::Done));
        drop((again, wire));
        told.end();
    }
}
