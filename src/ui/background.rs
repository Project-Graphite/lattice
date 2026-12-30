use super::Hub;
use super::desk::{Desk, DeskEvent};
use super::parts::{spawn_then, spawn_then_in};
use crate::agents::SessionRecord;
use crate::agents::background::{self, Job, Removal, Start};
use crate::live::Activity;
use crate::unfinished::Place;
use crate::wsl;
use gpui_kit::component::WindowExt;
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::dialog::DialogButtonProps;
use gpui_kit::*;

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
        sent: Option<(Place, String)>,
        cx: &mut Context<Self>,
    ) {
        let space = desk.read(cx).space;
        let (home, settings) = (self.paths.home.clone(), self.settings.clone());
        self.say("Starting background session", cx);
        let starting = async move { background::start(&home, &start, &settings) };
        spawn_then(cx, starting, move |this, started, cx| match started {
            Ok(job) => {
                if let Some((place, request)) = sent {
                    this.used(&place, &request, cx);
                }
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
        self.start_in_background(start, desk, None, cx);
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
                    None => this.say("Removed. You can resume the conversation later", cx),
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
                    "Claude Code couldn't remove session",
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

pub fn confirm_removal(hub: &Entity<Hub>, job: Job, window: &mut Window, cx: &mut App) {
    ask(
        hub.clone(),
        "Remove background session?",
        format!(
            "{} will be removed from the list. You can resume the conversation later.",
            hub.read(cx).job_name(&job)
        ),
        "Remove",
        move |this, window, cx| this.remove_job(job.clone(), None, None, window, cx),
        window,
        cx,
    );
}
