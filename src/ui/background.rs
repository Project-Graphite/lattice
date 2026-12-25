use super::desk::{Desk, DeskEvent};
use super::{Hub, Open, dialogs, icon};
use crate::agents::SessionRecord;
use crate::agents::background::{self, Job, Removal, Start};
use crate::custom::Custom;
use crate::live::Activity;
use crate::settings::Settings;
use crate::theme::{DISPLAY_FONT, ink};
use crate::wsl;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariant};
use gpui_kit::component::dialog::DialogButtonProps;
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Sizable, StyledExt, WindowExt, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::path::PathBuf;

pub fn spawn_then<T: 'static, R: Send + 'static>(
    cx: &Context<T>,
    work: impl Future<Output = R> + Send + 'static,
    then: impl FnOnce(&mut T, R, &mut Context<T>) + 'static,
) -> Task<()> {
    let working = cx.background_spawn(work);
    cx.spawn(async move |this, cx| {
        let done = working.await;
        this.update(cx, |this, cx| then(this, done, cx)).ok();
    })
}

pub fn spawn_then_in<T: 'static, R: Send + 'static>(
    window: &Window,
    cx: &mut Context<T>,
    work: impl Future<Output = R> + Send + 'static,
    then: impl FnOnce(&mut T, R, &mut Window, &mut Context<T>) + 'static,
) -> Task<()> {
    let working = cx.background_spawn(work);
    cx.spawn_in(window, async move |this, cx| {
        let done = working.await;
        this.update_in(cx, |this, window, cx| then(this, done, window, cx))
            .ok();
    })
}

pub fn ask_for_folders<T: 'static>(
    cx: &mut Context<T>,
    prompt: &'static str,
    multiple: bool,
    then: impl FnOnce(&mut T, Vec<PathBuf>, &mut Context<T>) + 'static,
) {
    let chosen = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple,
        prompt: Some(prompt.into()),
    });
    cx.spawn(async move |this, cx| {
        if let Ok(Ok(Some(folders))) = chosen.await {
            this.update(cx, |this, cx| then(this, folders, cx)).ok();
        }
    })
    .detach();
}

pub fn picks<T: 'static, V, F: Fn(&mut T, V, &mut Context<T>) + Clone + 'static>(
    cx: &Context<T>,
    pick: F,
) -> impl Fn(V, &mut App) + Clone + use<T, V, F> {
    let this = cx.weak_entity();
    move |picked, cx| {
        this.update(cx, |this, cx| pick(this, picked, cx)).ok();
    }
}

pub trait HubExt {
    fn open(&self, open: Open, cx: &mut App);
    fn say(&self, text: impl Into<SharedString>, cx: &mut App);
    fn fail(&self, text: impl Into<SharedString>, cx: &mut App);
    fn change_settings(&self, change: impl FnOnce(&mut Settings), cx: &mut App);
    fn change_custom(&self, change: impl FnOnce(&mut Custom), cx: &mut App);
}

impl HubExt for Entity<Hub> {
    fn open(&self, open: Open, cx: &mut App) {
        self.update(cx, |hub, cx| hub.open(open, cx));
    }

    fn say(&self, text: impl Into<SharedString>, cx: &mut App) {
        self.update(cx, |hub, cx| hub.say(text, cx));
    }

    fn fail(&self, text: impl Into<SharedString>, cx: &mut App) {
        self.update(cx, |hub, cx| hub.fail(text, cx));
    }

    fn change_settings(&self, change: impl FnOnce(&mut Settings), cx: &mut App) {
        self.update(cx, |hub, cx| hub.change_settings(change, cx));
    }

    fn change_custom(&self, change: impl FnOnce(&mut Custom), cx: &mut App) {
        self.update(cx, |hub, cx| hub.change_custom(change, cx));
    }
}

impl Hub {
    pub fn job(&self, session: &str) -> Option<&Job> {
        self.jobs.iter().find(|job| job.session_id == session)
    }

    pub fn job_activity(&self, job: &Job) -> Activity {
        match job.state.activity() {
            Activity::Finished
                if self.state.seen_jobs.get(&job.session_id) == Some(&job.updated_ms) =>
            {
                Activity::Idle
            }
            activity => activity,
        }
    }

    pub(super) fn use_jobs(&mut self, mut next: Vec<Job>) {
        next.extend(self.in_wsl.iter().flat_map(|inside| inside.jobs.clone()));
        if self.left.out(crate::agents::Agent::Claude) {
            next.clear();
        }
        background::sort(&mut next);
        if !background::same_states(&self.jobs, &next) {
            self.indexer.refresh();
        }
        self.jobs = next;
        let all_read = self.in_wsl.is_some() && wsl::distros().iter().all(|distro| distro.running);
        if all_read || cfg!(unix) {
            let jobs = &self.jobs;
            self.state
                .seen_jobs
                .retain(|id, _| jobs.iter().any(|job| job.session_id == *id));
        }
    }

    pub(super) fn follow_jobs(&mut self, cx: &mut Context<Self>) {
        let watched = background::watch(self.paths.home.clone());
        cx.spawn(async move |this, cx| {
            loop {
                let update = watched.receive().await.pop_back();
                let applied = this.update(cx, |this, cx| {
                    this.use_jobs(update.unwrap_or_default());
                    cx.notify();
                });
                if applied.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    pub fn start_in_background(
        &mut self,
        start: Start,
        desk: Entity<Desk>,
        cx: &mut Context<Self>,
    ) {
        let space = desk.read(cx).space;
        let (home, settings) = (self.paths.home.clone(), self.settings.clone());
        self.say("Starting it in the background", cx);
        let starting = async move { background::start(&home, &start, &settings) };
        spawn_then(cx, starting, move |this, started, cx| match started {
            Ok(job) => {
                this.indexer.refresh();
                wsl::nudge();
                if let Some(job) = job {
                    let session = job.session_id.clone();
                    if this.job(&session).is_none() {
                        this.jobs.insert(0, job);
                    }
                    desk.update(cx, |_, cx| cx.emit(DeskEvent::Started(space, session)));
                }
            }
            Err(problem) => this.fail(problem, cx),
        })
        .detach();
    }

    pub fn continue_in_background(
        &mut self,
        session: &SessionRecord,
        desk: Entity<Desk>,
        cx: &mut Context<Self>,
    ) {
        let start = Start {
            cwd: session
                .cwd
                .clone()
                .unwrap_or_else(|| self.paths.home.clone()),
            resume: Some(session.id.clone()),
            ..Start::default()
        };
        self.start_in_background(start, desk, cx);
    }

    pub fn stop_job(&mut self, job: Job, cx: &mut Context<Self>) {
        let home = self.paths.home.clone();
        self.in_background(move || background::stop(&home, &job), cx);
    }

    pub(super) fn remove_job(
        &mut self,
        job: Job,
        discard: Option<[String; 2]>,
        then_delete: Option<SessionRecord>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let home = self.paths.home.clone();
        let removed = job.clone();
        let removing = async move { background::remove(&home, &removed, discard.as_ref()) };
        spawn_then_in(
            window,
            cx,
            removing,
            move |this, removal, window, cx| match removal {
                Removal::Removed => match then_delete {
                    Some(session) => this.delete_session(session, cx),
                    None => this.say("Removed. The conversation is kept", cx),
                },
                Removal::Refused {
                    why,
                    discard: Some(discard),
                } => ask(
                    cx.entity(),
                    "Discard the worktree too?",
                    why,
                    "Discard and remove",
                    move |this, window, cx| {
                        let (job, discard) = (job.clone(), Some(discard.clone()));
                        this.remove_job(job, discard, then_delete.clone(), window, cx);
                    },
                    window,
                    cx,
                ),
                Removal::Refused { why, .. } => ask(
                    cx.entity(),
                    "Claude Code kept it",
                    why,
                    "OK",
                    |_, _, _| {},
                    window,
                    cx,
                ),
            },
        )
        .detach();
    }
}

pub(super) fn ask(
    hub: Entity<Hub>,
    title: &'static str,
    reason: String,
    ok: &'static str,
    then: impl Fn(&mut Hub, &mut Window, &mut Context<Hub>) + Clone + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    window.open_alert_dialog(cx, move |dialog, _, _| {
        let (hub, then) = (hub.clone(), then.clone());
        dialog
            .title(title)
            .description(reason.clone())
            .button_props(
                DialogButtonProps::default()
                    .ok_text(ok)
                    .ok_variant(ButtonVariant::Danger)
                    .show_cancel(true),
            )
            .on_ok(move |_, window, cx| {
                hub.update(cx, |hub, cx| then(hub, window, cx));
                true
            })
    });
}

pub fn confirm<T: 'static>(
    this: &Entity<T>,
    title: &'static str,
    told: String,
    ok: &'static str,
    then: impl Fn(&mut T, &mut Window, &mut Context<T>) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let this = this.clone();
    dialogs::confirm(
        title,
        told,
        ok,
        move |window, cx| this.update(cx, |this, cx| then(this, window, cx)),
        window,
        cx,
    );
}

pub fn entry<T: 'static>(
    this: &Entity<T>,
    label: impl Into<SharedString>,
    glyph: IconName,
    run: impl Fn(&mut T, &mut Window, &mut Context<T>) + 'static,
) -> PopupMenuItem {
    let this = this.clone();
    PopupMenuItem::new(label)
        .icon(icon(glyph, 14.))
        .on_click(move |_, window, cx| this.update(cx, |this, cx| run(this, window, cx)))
}

pub fn button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    Button::new(id).small().label(label)
}

pub fn small_button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    Button::new(id).xsmall().label(label)
}

pub fn choice_button(id: &'static str, on: bool, cx: &App) -> Stateful<Div> {
    let ink = ink(cx);
    h_flex()
        .id(id)
        .rounded(px(6.))
        .cursor_pointer()
        .text_color(if on { ink.text } else { ink.muted })
        .when(on, |this| this.bg(ink.overlay))
        .hover(|style| style.text_color(ink.text))
}

pub fn one_line(child: impl IntoElement) -> Div {
    div().flex_1().min_w_0().truncate().child(child)
}

pub fn tinted(size: f32, color: Hsla, child: impl IntoElement) -> Div {
    div().text_size(px(size)).text_color(color).child(child)
}

pub fn headline(size: f32, text: impl Into<SharedString>) -> Div {
    div()
        .font_family(DISPLAY_FONT)
        .font_semibold()
        .text_size(px(size))
        .child(text.into())
}

pub fn quiet(size: f32, child: impl IntoElement, cx: &App) -> Div {
    tinted(size, ink(cx).muted, child)
}

pub fn chip(text: impl Into<SharedString>, cx: &App) -> Div {
    quiet(11., text.into(), cx)
        .flex_shrink_0()
        .px_1p5()
        .rounded(px(4.))
        .bg(ink(cx).overlay)
}

pub fn chevron(open: bool, size: f32) -> Icon {
    let glyph = if open {
        IconName::ChevronDown
    } else {
        IconName::ChevronRight
    };
    icon(glyph, size)
}

pub fn tip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView {
    let text = text.into();
    move |window, cx| Tooltip::new(text.clone()).build(window, cx)
}

pub fn confirm_removal(hub: &Entity<Hub>, job: Job, window: &mut Window, cx: &mut App) {
    ask(
        hub.clone(),
        "Remove this background session?",
        format!(
            "{} leaves the list. Its conversation is kept and can be continued later.",
            job.name
        ),
        "Remove",
        move |this, window, cx| this.remove_job(job.clone(), None, None, window, cx),
        window,
        cx,
    );
}
