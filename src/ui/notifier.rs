use super::Hub;
use super::pill::{Pill, PillEvent, area_of, bounds, needs_you, place_in, shown};
use crate::alerts::{Alerts, FINISHED, Notice, alerting};
use crate::away::{self, Gate};
use crate::frame::screen_is_taken;
use crate::live::Live;
use crate::settings::ShowPill;
use crate::tray::{Chosen, Tray};
use beacon_core::{Decision, Request};
use gpui_kit::*;
use std::time::Duration;
use windows_sys::Win32::System::Diagnostics::Debug::MessageBeep;
use windows_sys::Win32::UI::WindowsAndMessaging::{MB_ICONASTERISK, MB_ICONEXCLAMATION};

const GATHER: Duration = Duration::from_secs(2);
const AWAY_CHECK: Duration = Duration::from_secs(5);
const SETTLE: Duration = Duration::from_millis(400);
const TAG: &str = "lattice";
const ALLOW: &str = "allow";
const DENY: &str = "deny";

pub enum NotifierEvent {
    Open(Option<String>),
    Quit,
}

pub struct Notifier {
    hub: Entity<Hub>,
    alerts: Alerts,
    gate: Gate,
    notice: Option<Notice>,
    in_front: bool,
    pill: Option<(AnyWindowHandle, Entity<Pill>, Subscription)>,
    tray: Option<(Tray, Task<()>)>,
    _gathering: Option<Task<()>>,
    _away: Option<Task<()>>,
    _settling: Option<Task<()>>,
    _opening: Option<Task<()>>,
    _saving: Option<Task<()>>,
    _hub: Subscription,
}

impl EventEmitter<NotifierEvent> for Notifier {}

impl Notifier {
    pub fn new(hub: Entity<Hub>, cx: &mut Context<Self>) -> Self {
        let weak = cx.weak_entity();
        cx.on_system_notification_response(move |response, cx| {
            weak.update(cx, |this, cx| {
                this.pressed(response.action_id.as_deref(), cx)
            })
            .ok();
        });
        let mut this = Self {
            _hub: cx.observe(&hub, |this, _, cx| this.look(cx)),
            hub,
            alerts: Alerts::default(),
            gate: Gate::default(),
            notice: None,
            in_front: true,
            pill: None,
            tray: None,
            _gathering: None,
            _away: None,
            _settling: None,
            _opening: None,
            _saving: None,
        };
        this.look(cx);
        this
    }

    pub fn set_in_front(&mut self, in_front: bool, cx: &mut Context<Self>) {
        self._settling = None;
        if in_front {
            self.in_front = true;
            self.dismiss(cx);
            self.show_pill(cx);
        } else {
            self._settling = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(SETTLE).await;
                this.update(cx, |this, cx| {
                    this.in_front = false;
                    this.show_pill(cx);
                })
                .ok();
            }));
        }
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        let settings = &hub.settings;
        let raised = self.alerts.observe(&hub.live);
        if !raised.is_empty() && !hub.live.app_open && hub.on("beacon") {
            if settings.sounds && !self.in_front {
                let waiting = raised.iter().any(|raised| raised.needs != FINISHED);
                if waiting || settings.notify_finished {
                    unsafe {
                        MessageBeep(if waiting {
                            MB_ICONEXCLAMATION
                        } else {
                            MB_ICONASTERISK
                        })
                    };
                }
            }
            if self._gathering.is_none() {
                self._gathering = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(GATHER).await;
                    this.update(cx, |this, cx| this.notify(cx)).ok();
                }));
            }
            self.gate.add(&raised);
            if self.gate.is_waiting() && self._away.is_none() {
                self._away = Some(self.watch_away(cx));
            }
        }
        let answered = self
            .notice
            .as_ref()
            .and_then(|notice| notice.session.as_ref())
            .is_some_and(|session| {
                self.hub
                    .read(cx)
                    .live_session(session)
                    .and_then(alerting)
                    .is_none()
            });
        if answered {
            self.dismiss(cx);
        }
        self.show_pill(cx);
        self.show_tray(cx);
    }

    fn notify(&mut self, cx: &mut Context<Self>) {
        self._gathering = None;
        let hub = self.hub.read(cx);
        let notice = self.alerts.flush(
            &hub.live,
            hub.settings.notify_needs_you,
            hub.settings.notify_finished,
        );
        let Some(notice) = notice.filter(|_| !self.in_front && !hub.live.app_open) else {
            return;
        };
        let action = |id: &'static str, label: &'static str| SystemNotificationAction {
            id: id.into(),
            label: label.into(),
        };
        cx.show_system_notification(SystemNotification {
            tag: TAG.into(),
            title: notice.title.clone().into(),
            body: notice.body.clone().into(),
            actions: if notice.allowable.is_some() {
                vec![action(ALLOW, "Allow"), action(DENY, "Deny")]
            } else {
                Vec::new()
            },
        });
        self.notice = Some(notice);
    }

    fn dismiss(&mut self, cx: &mut Context<Self>) {
        if self.notice.take().is_some() {
            cx.dismiss_system_notification(TAG).detach();
        }
    }

    fn pressed(&mut self, action: Option<&str>, cx: &mut Context<Self>) {
        let notice = self.notice.take();
        let decision = match action {
            Some(ALLOW) => Some(Decision::Allow),
            Some(DENY) => Some(Decision::Deny { message: None }),
            _ => None,
        };
        let request = decision
            .zip(notice.as_ref().and_then(|notice| notice.allowable))
            .map(|(decision, id)| Request::Decide { id, decision });
        match request {
            Some(request) => self.hub.update(cx, |hub, cx| hub.tell_beacon(request, cx)),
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
                self.hub.update(cx, |hub, cx| {
                    hub.fail(format!("Away alerts are off: {error}"), cx);
                });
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

    fn wants_pill(&self, live: &Live, wanted: ShowPill) -> bool {
        !self.in_front
            && !live.app_open
            && live.config.is_some()
            && match wanted {
                ShowPill::WhileWorking => !shown(live).is_empty(),
                ShowPill::WhenNeeded => needs_you(live),
                ShowPill::Never => false,
            }
            && !screen_is_taken()
    }

    fn show_pill(&mut self, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        let wanted = self.wants_pill(&hub.live, hub.settings.pill);
        match &self.pill {
            None if wanted && self._opening.is_none() => self.open_pill(cx),
            Some((_, pill, _)) if !wanted && !pill.read(cx).open => {
                if let Some((window, ..)) = self.pill.take() {
                    cx.defer(move |cx| {
                        window
                            .update(cx, |_, window, _| window.remove_window())
                            .ok();
                    });
                }
            }
            _ => {}
        }
    }

    fn open_pill(&mut self, cx: &mut Context<Self>) {
        let saved = self
            .hub
            .read(cx)
            .state
            .pill
            .map(|(x, y)| point(px(x), px(y)));
        let area = saved
            .and_then(|place| area_of(place, cx))
            .or_else(|| cx.primary_display().map(|display| display.visible_bounds()));
        let Some(area) = area else {
            return;
        };
        let place = place_in(area, saved);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds(area, place, false))),
            titlebar: None,
            focus: false,
            kind: WindowKind::PopUp,
            is_resizable: false,
            is_minimizable: false,
            window_background: WindowBackgroundAppearance::Transparent,
            ..Default::default()
        };
        let hub = self.hub.clone();
        let opening = gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| Pill::new(hub, area, place, window, cx))
        });
        self._opening = Some(cx.spawn(async move |this, cx| {
            let opened = opening.await;
            this.update(cx, |this, cx| {
                this._opening = None;
                if let Ok((window, pill)) = opened {
                    let heard = cx.subscribe(&pill, Self::heard);
                    this.pill = Some((window, pill, heard));
                    this.show_pill(cx);
                }
            })
            .ok();
        }));
    }

    fn heard(&mut self, _: Entity<Pill>, event: &PillEvent, cx: &mut Context<Self>) {
        match event {
            PillEvent::OpenLattice(session) => cx.emit(NotifierEvent::Open(session.clone())),
            PillEvent::Shut => self.show_pill(cx),
            PillEvent::Moved(place) => {
                let place = (place.x.into(), place.y.into());
                self._saving = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(SETTLE).await;
                    this.update(cx, |this, cx| {
                        this.hub.update(cx, |hub, cx| {
                            hub.state.pill = Some(place);
                            hub.save_state(cx);
                        });
                    })
                    .ok();
                }));
            }
        }
    }

    fn show_tray(&mut self, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        let wanted = hub.settings.keep_running && hub.on("beacon");
        if wanted == self.tray.is_some() {
            return;
        }
        self.tray = wanted.then(Tray::show).flatten().map(|(tray, chosen)| {
            let hearing = cx.spawn(async move |this, cx| {
                loop {
                    let chosen = chosen.receive().await.pop_back();
                    let told = this.update(cx, |_, cx| match chosen {
                        Some(Chosen::Quit) => cx.emit(NotifierEvent::Quit),
                        _ => cx.emit(NotifierEvent::Open(None)),
                    });
                    if told.is_err() {
                        break;
                    }
                }
            });
            (tray, hearing)
        });
    }
}
