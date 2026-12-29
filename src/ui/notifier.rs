use super::parts::{HubExt, after, on_mail};
use super::pill::{Pill, PillEvent, Presence, measure, needs_you, placed, shown};
use super::restarting::Asking;
use super::{Hub, Open, now_ms};
use crate::alerts::{Alerts, Entry, FINISHED, LimitWatch, Notice, alerting, is_current, is_ours};
use crate::autostart::Start;
use crate::away::{self, Gate};
use crate::beacon::Source;
use crate::cards::{self, Cards, Heard};
use crate::frame::{follow_front, screen_is_taken};
use crate::live::Activity;
use crate::mailbox::Mailbox;
use crate::settings::{Settings, ShowPill};
use crate::shortcut::Shortcut;
use crate::system::{beep, local_time};
use crate::tray::Tray;
use crate::tray_menu::{Chosen, Told};
use beacon_core::{Decision, Request};
use gpui_kit::*;
use std::collections::HashSet;
use std::time::Duration;

const GATHER: Duration = Duration::from_secs(2);
const AWAY_CHECK: Duration = Duration::from_secs(5);
const SETTLE: Duration = Duration::from_millis(400);
const LINGER: Duration = Duration::from_secs(5);
const TAKEN_CHECK: Duration = Duration::from_secs(1);
const TAG: &str = "lattice";

pub enum NotifierEvent {
    Open(Option<String>),
    Quit,
    StopAndClose,
}

pub struct Notifier {
    hub: Entity<Hub>,
    alerts: Alerts,
    gate: Gate,
    notice: Option<Notice>,
    in_front: bool,
    unopened: bool,
    leaves_when_unused: bool,
    limits: LimitWatch,
    noticed: Vec<beacon_core::Notice>,
    shortcut: Option<String>,
    listening: Option<(Shortcut, Task<()>)>,
    open_next: bool,
    pill: Option<(AnyWindowHandle, Entity<Pill>, Subscription)>,
    tray: Option<(Tray, Task<()>)>,
    pub(super) make_tray: fn() -> Option<(Tray, Mailbox<Chosen>)>,
    asking: Option<Vec<Asking>>,
    _gathering: Option<Task<()>>,
    _away: Option<Task<()>>,
    _settling: Option<Task<()>>,
    _opening: Option<Task<()>>,
    _lingering: Option<Task<()>>,
    _checking: Option<Task<()>>,
    _front: Task<()>,
    _leaving: Option<Task<()>>,
    _cards: Option<Task<()>>,
    _hub: Subscription,
}

impl EventEmitter<NotifierEvent> for Notifier {}

impl Notifier {
    pub fn new(hub: Entity<Hub>, cx: &mut Context<Self>) -> Self {
        let cards = cx.try_global::<Cards>().cloned().map(|Cards(heard)| {
            on_mail(heard, cx, |this, heard, cx| {
                for heard in heard {
                    this.answered(heard, cx);
                }
            })
        });
        let (background, starts) = {
            let hub = hub.read(cx);
            (hub.background, hub.starts)
        };
        let mut this = Self {
            _hub: cx.observe(&hub, |this, _, cx| this.look(cx)),
            hub,
            alerts: Alerts::default(),
            gate: Gate::default(),
            notice: None,
            in_front: !background,
            unopened: background,
            leaves_when_unused: background && starts == Start::WithSession,
            limits: LimitWatch::default(),
            noticed: Vec::new(),
            shortcut: None,
            listening: None,
            open_next: false,
            pill: None,
            tray: None,
            make_tray: Tray::show,
            asking: None,
            _gathering: None,
            _away: None,
            _settling: None,
            _opening: None,
            _lingering: None,
            _checking: None,
            _front: on_mail(follow_front(), cx, |this: &mut Self, _, cx| {
                if this.pill.is_some() || this.wants_pill(cx) {
                    let settled = cx.background_executor().timer(TAKEN_CHECK);
                    this._checking = Some(after(settled, cx, |this, (), cx| this.show_pill(cx)));
                }
            }),
            _leaving: None,
            _cards: cards,
        };
        this.look(cx);
        this
    }

    pub fn set_in_front(&mut self, in_front: bool, cx: &mut Context<Self>) {
        self._settling = None;
        if in_front {
            self.in_front = true;
            self.unopened = false;
            self._leaving = None;
            self.dismiss(cx);
            self.show_tray(cx);
            self.show_pill(cx);
        } else {
            let settled = cx.background_executor().timer(SETTLE);
            self._settling = Some(after(settled, cx, |this, (), cx| {
                let active = cx.active_window();
                let hub = this.hub.read(cx);
                let mut windows = hub.screens.all().iter().map(|screen| screen.window);
                this.in_front = windows.any(|window| Some(window) == active);
                this.show_pill(cx);
            }));
        }
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        let settings = &hub.settings;
        let raised = self.alerts.observe(&hub.live);
        let ours = raised
            .iter()
            .filter(|raised| is_ours(raised, &hub.live))
            .cloned()
            .collect::<Vec<_>>();
        if !ours.is_empty() && hub.on("beacon") {
            if settings.sounds && !self.in_front {
                let live = hub.in_use();
                let mut heard = ours.iter().filter(|raised| is_current(raised, &live));
                let waiting = ours.iter().any(|raised| raised.needs != FINISHED);
                if waiting || settings.notify_finished && heard.next().is_some() {
                    beep(waiting);
                }
            }
            if self._gathering.is_none() {
                let gathered = cx.background_executor().timer(GATHER);
                self._gathering = Some(after(gathered, cx, |this, (), cx| this.notify(cx)));
            }
            if let Some((window, pill, _)) = &self.pill {
                let (window, pill) = (*window, pill.clone());
                let news = ours.iter().map(|raised| raised.session.clone());
                let news = news.collect::<HashSet<_>>();
                cx.defer(move |cx| {
                    window
                        .update(cx, |_, window, cx| {
                            pill.update(cx, |pill, cx| pill.signal(news, window, cx));
                        })
                        .ok();
                });
            }
            self.gate.add(&ours);
            if self.gate.is_waiting() && self._away.is_none() {
                self._away = Some(self.watch_away(cx));
            }
        }
        let entries = raised
            .iter()
            .map(|raised| Entry::of(raised, now_ms()))
            .collect::<Vec<_>>();
        self.hub.update(cx, |hub, cx| hub.keep_alerts(entries, cx));
        self.tell_who_asks(cx);
        self.pass_on(cx);
        self.leave_when_unused(cx);
        self.listen(cx);
        let answered = self
            .notice
            .as_ref()
            .and_then(|notice| notice.session.as_ref())
            .is_some_and(|session| {
                let mut asking = self.asking.iter().flatten();
                let hub = self.hub.read(cx);
                hub.live_session(session).and_then(alerting).is_none()
                    && asking.all(|asking| asking.session.as_ref() != Some(session))
            });
        if answered {
            self.dismiss(cx);
        }
        self.show_pill(cx);
        self.show_tray(cx);
    }

    fn tell_who_asks(&mut self, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        let asking = hub.restarting.asks.clone();
        let Some(known) = std::mem::replace(&mut self.asking, asking) else {
            return;
        };
        let is_told = |asking: &Asking| {
            let session = asking.session.as_ref();
            let session = session.and_then(|id| hub.live_session(id));
            hub.on("beacon") && session.and_then(alerting).is_some()
        };
        let mut news =
            self.asking.iter().flatten().filter(|asking| {
                !is_told(asking) && known.iter().all(|known| known.tab != asking.tab)
            });
        let Some(first) = news.next().filter(|_| hub.settings.notify_needs_you) else {
            return;
        };
        let more = news.count();
        let notice = Notice {
            title: match more {
                0 => format!("{} needs you", first.title),
                _ => format!("{} sessions need you", more + 1),
            },
            body: "Lattice stays open until you answer".to_owned(),
            session: first.session.clone().filter(|_| more == 0),
            allowable: None,
        };
        if hub.settings.sounds {
            beep(true);
        }
        let (title, body) = (notice.title.clone(), notice.body.clone());
        cards::show(TAG.to_owned(), title, body, None, cx);
        self.notice = Some(notice);
    }

    fn pass_on(&mut self, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        let quiet = hub.live.app_open;
        let crossed = self.limits.observe(&hub.limits(), now_ms());
        let notices = hub.live.notices.clone();
        let mut said = notices
            .iter()
            .filter(|notice| !self.noticed.contains(notice))
            .map(|notice| {
                let title = notice.title.clone();
                (
                    title.unwrap_or_else(|| "From an agent".to_owned()),
                    notice.message.clone(),
                )
            })
            .collect::<Vec<_>>();
        self.noticed = notices;
        if hub.settings.notify_needs_you {
            said.extend(crossed);
        }
        if quiet {
            return;
        }
        for (title, body) in &said {
            cards::show(
                format!("{TAG} {title}"),
                title.clone(),
                body.clone(),
                None,
                cx,
            );
        }
        let entries = said
            .into_iter()
            .map(|(title, detail)| Entry {
                at_ms: now_ms(),
                session: None,
                title,
                what: String::new(),
                detail,
            })
            .collect();
        self.hub.update(cx, |hub, cx| hub.keep_alerts(entries, cx));
    }

    fn leave_when_unused(&mut self, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        if !self.leaves_when_unused || !self.unopened || !hub.live.sessions.is_empty() {
            self._leaving = None;
        } else if self._leaving.is_none() {
            self._leaving = Some(cx.spawn(async move |_, cx| {
                cx.background_executor()
                    .timer(Duration::from_secs(15 * 60))
                    .await;
                cx.update(|cx| cx.quit());
            }));
        }
    }

    fn listen(&mut self, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        let wanted = hub.settings.shortcut.clone().filter(|_| {
            !hub.shortcut_paused
                && !hub.live.app_open
                && hub.on("beacon")
                && (hub.live.source != Source::Files || hub.live.alerts())
        });
        if wanted == self.shortcut {
            return;
        }
        self.listening = None;
        self.shortcut = wanted.clone();
        let problem = match wanted.as_deref().map(Shortcut::listen) {
            Some(Ok((shortcut, presses))) => {
                let hearing = on_mail(presses, cx, |this, _, cx| this.toggle_panel(cx));
                self.listening = Some((shortcut, hearing));
                None
            }
            Some(Err(problem)) => Some(problem),
            None => None,
        };
        self.hub.update(cx, |hub, cx| {
            hub.shortcut_problem = problem;
            cx.notify();
        });
    }

    fn toggle_panel(&mut self, cx: &mut Context<Self>) {
        match &self.pill {
            Some((window, pill, _)) => {
                let (window, pill) = (*window, pill.clone());
                cx.defer(move |cx| {
                    window
                        .update(cx, |_, window, cx| {
                            pill.update(cx, |pill, cx| pill.turn(!pill.is_open(), window, cx));
                        })
                        .ok();
                });
            }
            None => {
                self.open_next = true;
                if self._opening.is_none() {
                    self.open_pill(Presence::Shown, cx);
                }
            }
        }
    }

    fn notify(&mut self, cx: &mut Context<Self>) {
        self._gathering = None;
        let hub = self.hub.read(cx);
        let notice = self.alerts.flush(
            &hub.in_use(),
            hub.settings.notify_needs_you,
            hub.settings.notify_finished,
        );
        let Some(mut notice) = notice.filter(|_| !self.in_front) else {
            return;
        };
        if self.notice.as_ref().is_some_and(|older| {
            older.allowable != notice.allowable && (older.session.is_some() || needs_you(&hub.live))
        }) {
            notice.allowable = None;
        }
        cards::show(
            TAG.to_owned(),
            notice.title.clone(),
            notice.body.clone(),
            notice.allowable,
            cx,
        );
        self.notice = Some(notice);
    }

    fn dismiss(&mut self, cx: &mut Context<Self>) {
        if self.notice.take().is_some() {
            cards::dismiss(TAG, cx);
        }
    }

    fn answered(&mut self, heard: Heard, cx: &mut Context<Self>) {
        let (tag, decision) = match heard {
            Heard::Pressed { tag, decision } => (tag, decision),
            Heard::OfMod { tag, button, typed } => {
                let shared = self.hub.read(cx).shared.clone();
                return shared.update(cx, |shared, cx| shared.pressed(&tag, button, typed, cx));
            }
            Heard::Closed { tag } => {
                let shared = self.hub.read(cx).shared.clone();
                return shared.update(cx, |shared, _| shared.closed(&tag));
            }
            Heard::Moved => return self.hub.update(cx, |_, cx| cx.notify()),
        };
        let notice = self.notice.take_if(|_| tag == TAG);
        match decision {
            Some((id, allowed)) => {
                let decision = if allowed {
                    self.hub.update(cx, |hub, cx| hub.allowing(id, cx))
                } else {
                    Ok(Decision::Deny { message: None })
                };
                match decision {
                    Ok(decision) => self.hub.update(cx, |hub, cx| {
                        hub.tell_beacon(Request::Decide { id, decision }, cx);
                    }),
                    Err(told) => {
                        self.hub.fail(told, cx);
                        let session = notice.and_then(|notice| notice.session);
                        cx.emit(NotifierEvent::Open(session));
                    }
                }
            }
            None => cx.emit(NotifierEvent::Open(
                notice.and_then(|notice| notice.session),
            )),
        }
    }

    fn watch_away(&self, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(AWAY_CHECK).await;
                let waiting = this.update(cx, |this, cx| this.check_away(cx));
                if !waiting.unwrap_or_default() {
                    break;
                }
            }
            this.update(cx, |this, _| this._away = None).ok();
        })
    }

    fn check_away(&mut self, cx: &mut Context<Self>) -> bool {
        let hub = self.hub.read(cx);
        let settings = match away::Settings::load(&hub.paths.beacon) {
            Ok(settings) if settings.enabled && !hub.live.app_open => settings,
            Ok(_) => {
                self.gate = Gate::default();
                return false;
            }
            Err(error) => {
                self.gate = Gate::default();
                self.hub.fail(format!("Away alerts are off: {error}"), cx);
                return false;
            }
        };
        if let Some(raised) = self.gate.due(&settings, &hub.live) {
            self.hub.update(cx, |hub, cx| {
                hub.in_background(move || settings.send(&raised), cx);
            });
        }
        self.gate.is_waiting()
    }

    fn may_show_pill(&self, cx: &App) -> bool {
        let hub = self.hub.read(cx);
        let Settings {
            pill,
            pill_over_games,
            ..
        } = &hub.settings;
        hub.on("beacon")
            && *pill != ShowPill::Never
            && !self.in_front
            && !hub.live.app_open
            && hub.live.alerts()
            && (*pill_over_games || !screen_is_taken())
    }

    fn wants_pill(&self, cx: &App) -> bool {
        let hub = self.hub.read(cx);
        let live = hub.in_use();
        match hub.settings.pill {
            ShowPill::WhileWorking => !shown(&live).is_empty(),
            ShowPill::WhenNeeded => needs_you(&live),
            ShowPill::Always => true,
            ShowPill::Never => false,
        }
    }

    fn show_pill(&mut self, cx: &mut Context<Self>) {
        let may = self.may_show_pill(cx);
        let wanted = may && self.wants_pill(cx);
        let reveals = may && self.hub.read(cx).settings.pill_reveals;
        if wanted {
            self._lingering = None;
        }
        let Some((_, pill, _)) = &self.pill else {
            if (wanted || reveals) && self._opening.is_none() {
                let presence = if wanted {
                    Presence::Shown
                } else {
                    Presence::Away
                };
                self.open_pill(presence, cx);
            }
            return;
        };
        let pill = pill.read(cx);
        if pill.holds() {
            return;
        }
        if wanted {
            if pill.presence == Presence::Away {
                self.present(Presence::Shown, cx);
            }
        } else if !may {
            self.close_pill(cx);
        } else if self._lingering.is_none() && (pill.presence == Presence::Shown || !reveals) {
            let lingered = cx.background_executor().timer(LINGER);
            self._lingering = Some(after(lingered, cx, |this, (), cx| this.rest_pill(cx)));
        }
    }

    fn rest_pill(&mut self, cx: &mut Context<Self>) {
        self._lingering = None;
        let pill = self.pill.as_ref();
        if pill.is_none_or(|(_, pill, _)| pill.read(cx).holds()) {
            return;
        }
        if self.hub.read(cx).settings.pill_reveals {
            self.present(Presence::Away, cx);
        } else {
            self.close_pill(cx);
        }
    }

    fn present(&self, presence: Presence, cx: &mut Context<Self>) {
        if let Some((window, pill, _)) = &self.pill {
            let (window, pill) = (*window, pill.clone());
            cx.defer(move |cx| {
                window
                    .update(cx, |_, window, cx| {
                        pill.update(cx, |pill, cx| pill.appear(presence, window, cx));
                    })
                    .ok();
            });
        }
    }

    fn close_pill(&mut self, cx: &mut Context<Self>) {
        self._lingering = None;
        if let Some((window, ..)) = self.pill.take() {
            cx.defer(move |cx| {
                window
                    .update(cx, |_, window, _| window.remove_window())
                    .ok();
            });
        }
    }

    fn open_pill(&mut self, presence: Presence, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        let Some((_, place, _)) = placed(hub, measure(hub.settings.pill_size), cx) else {
            return;
        };
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(place)),
            titlebar: None,
            focus: false,
            kind: WindowKind::PopUp,
            is_resizable: false,
            is_minimizable: false,
            window_background: WindowBackgroundAppearance::Transparent,
            inactive_frame_interval: None,
            ..Default::default()
        };
        let hub = self.hub.clone();
        let opening = gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| Pill::new(hub, presence, window, cx))
        });
        self._opening = Some(after(opening, cx, |this, opened, cx| {
            this._opening = None;
            if let Ok((window, pill)) = opened {
                let heard = cx.subscribe(&pill, Self::heard);
                this.pill = Some((window, pill, heard));
                if std::mem::take(&mut this.open_next) {
                    this.toggle_panel(cx);
                } else {
                    this.show_pill(cx);
                }
            }
        }));
    }

    fn heard(&mut self, _: Entity<Pill>, event: &PillEvent, cx: &mut Context<Self>) {
        match event {
            PillEvent::OpenLattice(session) => cx.emit(NotifierEvent::Open(session.clone())),
            PillEvent::Shut => self.show_pill(cx),
        }
    }

    #[cfg(test)]
    pub fn says(&self) -> Option<&str> {
        self.notice.as_ref().map(|notice| notice.title.as_str())
    }

    pub fn waits_in_tray(&mut self, cx: &mut Context<Self>) -> bool {
        self.show_tray(cx);
        self.tray.as_ref().is_some_and(|(tray, _)| tray.is_shown)
    }

    fn show_tray(&mut self, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        let wanted =
            hub.settings.keep_running && hub.on("beacon") || self.unopened || hub.restarting.closes;
        if wanted != self.tray.is_some() {
            let made = wanted.then(self.make_tray).flatten();
            self.tray = made.map(|(tray, chosen)| {
                let hearing = on_mail(chosen, cx, |this, chosen, cx| {
                    for chosen in chosen {
                        this.chose(chosen, cx);
                    }
                });
                (tray, hearing)
            });
        }
        if let Some((tray, _)) = &self.tray {
            let hub = self.hub.read(cx);
            let until = hub.live.quiet_until_ms.filter(|until| *until > now_ms());
            tray.tell(Told {
                closes: hub.restarting.says().filter(|_| hub.restarting.closes),
                ..Told::of(&hub.live, &hub.settings, until.map(local_time))
            });
        }
    }

    fn chose(&mut self, chosen: Chosen, cx: &mut Context<Self>) {
        let session_id = None;
        match chosen {
            Chosen::Open => cx.emit(NotifierEvent::Open(None)),
            Chosen::Quit => cx.emit(NotifierEvent::Quit),
            Chosen::StopAndClose => cx.emit(NotifierEvent::StopAndClose),
            Chosen::Settings => {
                self.hub.open(Open::Preferences, cx);
                cx.emit(NotifierEvent::Open(None));
            }
            Chosen::Acknowledge => self.hub.update(cx, |hub, cx| {
                let sessions = hub.live.sessions.iter();
                let finished = sessions
                    .filter(|session| session.activity == Activity::Finished)
                    .map(|session| session.id.clone())
                    .collect::<Vec<_>>();
                for id in finished {
                    hub.saw(&id, cx);
                }
            }),
            Chosen::Snooze(minutes) => self.hub.update(cx, |hub, cx| {
                let request = Request::Snooze {
                    session_id,
                    minutes,
                };
                hub.tell_beacon(request, cx);
            }),
            Chosen::EndSnooze => self.hub.update(cx, |hub, cx| {
                hub.tell_beacon(Request::Unsnooze { session_id }, cx);
            }),
            Chosen::NeedsYou => self.hub.change_settings(
                |settings| settings.notify_needs_you = !settings.notify_needs_you,
                cx,
            ),
            Chosen::Finished => self.hub.change_settings(
                |settings| settings.notify_finished = !settings.notify_finished,
                cx,
            ),
            Chosen::Sounds => self
                .hub
                .change_settings(|settings| settings.sounds = !settings.sounds, cx),
        }
    }
}
