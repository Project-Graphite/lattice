use super::parts::{after, on_mail, spawn_then};
use super::{Hub, HubEvent, Open, now_ms};
use crate::cards::{self, ModCard};
use crate::mailbox::Mailbox;
use crate::shared_mods::{
    self, Act, Answer, Brought, Does, Due, Heard, KeptText, Notice, Part, SESSIONS, Standing,
    TRY_AGAIN, View, WORKSPACE,
};
use crate::system::beep;
use beacon_core::{idle_for, screen_locked};
use gpui_kit::*;
use graphite_mods::{Event, Fields, Host, Listed, Offer, OpenView, Place, Request, What};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

type Then = Box<dyn FnOnce(Result<Value, String>, &mut App)>;

pub enum SharedEvent {
    Shown {
        mod_id: String,
        with: Value,
        view: View,
    },
    Answered {
        mod_id: String,
        about: String,
        answer: Answer,
    },
}

#[derive(Clone, Default, PartialEq)]
pub struct Showing {
    pub mod_id: String,
    pub widget: Option<String>,
    pub open: Vec<Value>,
    pub about: String,
}

pub struct SharedMods {
    hub: WeakEntity<Hub>,
    place: Option<PathBuf>,
    host: Option<Host>,
    is_opening: bool,
    pub is_listed: bool,
    pub mods: Arc<[Listed]>,
    pub offers: Arc<[Offer]>,
    brought: Vec<Brought>,
    views: HashMap<(String, String), View>,
    lights: HashMap<String, BTreeMap<String, bool>>,
    notices: Vec<Notice>,
    raised: Vec<Notice>,
    closed: HashSet<String>,
    pub texts: Vec<KeptText>,
    on_the_way: HashSet<String>,
    seen: HashSet<String>,
    tried: HashMap<String, (Instant, Option<Task<()>>)>,
    asked: HashMap<u64, Then>,
    unsent: Vec<(u64, Request)>,
    last_id: u64,
    readers: HashSet<EntityId>,
    showing: HashMap<EntityId, Showing>,
    is_searching: bool,
    shown: Option<Request>,
    wants: BTreeMap<String, u64>,
    told: HashMap<String, (Instant, Value)>,
    pub wanted: Option<String>,
    pub busy: HashSet<String>,
    pub said: HashMap<String, (String, bool)>,
    _heard: Option<Task<()>>,
    _following: Option<Subscription>,
    _telling: Option<Task<()>>,
    _raising: Option<Task<()>>,
    _quit: Subscription,
}

impl EventEmitter<SharedEvent> for SharedMods {}

fn fields(value: Value) -> Fields {
    match value {
        Value::Object(fields) => fields,
        _ => Fields::new(),
    }
}

impl SharedMods {
    pub fn new(hub: WeakEntity<Hub>, texts: Vec<KeptText>, cx: &mut Context<Self>) -> Self {
        Self {
            hub,
            place: None,
            host: None,
            is_opening: false,
            is_listed: false,
            mods: Arc::default(),
            offers: Arc::default(),
            brought: Vec::new(),
            views: HashMap::new(),
            lights: HashMap::new(),
            notices: Vec::new(),
            raised: Vec::new(),
            closed: HashSet::new(),
            texts,
            on_the_way: HashSet::new(),
            seen: HashSet::new(),
            tried: HashMap::new(),
            asked: HashMap::new(),
            unsent: Vec::new(),
            last_id: 0,
            readers: HashSet::new(),
            showing: HashMap::new(),
            is_searching: false,
            shown: None,
            wants: BTreeMap::new(),
            told: HashMap::new(),
            wanted: None,
            busy: HashSet::new(),
            said: HashMap::new(),
            _heard: None,
            _following: None,
            _telling: None,
            _raising: None,
            _quit: cx.on_app_quit(|this, cx| {
                let host = this.host.take();
                cx.background_spawn(async move { drop(host) })
            }),
        }
    }

    pub fn follow(&mut self, place: PathBuf, cx: &mut Context<Self>) {
        self.place = Some(place.clone());
        let looking = async move { graphite_mods::any_on(&place, shared_mods::ID) };
        spawn_then(cx, looking, |this, any, cx| {
            if any {
                this.wake(cx);
            }
        })
        .detach();
    }

    pub fn is_there(&self) -> bool {
        self.place.is_some()
    }

    fn wake(&mut self, cx: &mut Context<Self>) {
        let Some(place) = self.place.clone() else {
            return;
        };
        if self.host.is_some() || self.is_opening {
            return;
        }
        self.is_opening = true;
        let mail = Mailbox::new();
        let heard = mail.clone();
        let opening = async move { shared_mods::open(&place, move |event| heard.send(event)) };
        spawn_then(cx, opening, move |this, opened, cx| {
            this.is_opening = false;
            match opened {
                Ok(host) => {
                    this._heard = Some(on_mail(mail, cx, |this, mail, cx| {
                        for heard in mail {
                            this.hear(heard, cx);
                        }
                    }));
                    host.send(Request::Start);
                    for (id, request) in std::mem::take(&mut this.unsent) {
                        host.ask(id, request);
                    }
                    this.host = Some(host);
                    this.shown = None;
                    this.tell_shown();
                }
                Err(problem) => {
                    this.unsent.clear();
                    for (_, then) in std::mem::take(&mut this.asked) {
                        let problem = problem.clone();
                        cx.defer(move |cx| then(Err(problem), cx));
                    }
                    this.tell(problem, true, cx);
                }
            }
            cx.notify();
        })
        .detach();
    }

    fn rest(&mut self, cx: &mut Context<Self>) {
        let is_used = !self.is_listed
            || !self.readers.is_empty()
            || !self.asked.is_empty()
            || self.mods.iter().any(|listed| listed.on);
        if is_used {
            return;
        }
        let host = self.host.take();
        cx.background_spawn(async move { drop(host) }).detach();
        self.is_listed = false;
        self._heard = None;
        self._following = None;
        self._telling = None;
        self.wants.clear();
        self.told.clear();
        self.notices.clear();
        self.raise(cx);
    }

    pub fn read_list(&mut self, reader: EntityId, reads: bool, cx: &mut Context<Self>) {
        if !reads {
            if self.readers.remove(&reader) {
                self.said.clear();
                self.rest(cx);
            }
        } else if self.is_there() && self.readers.insert(reader) {
            self.ask(Request::Look { fresh: true }, cx, |_, _| {});
        }
    }

    pub fn ask(
        &mut self,
        request: Request,
        cx: &mut Context<Self>,
        then: impl FnOnce(Result<Value, String>, &mut App) + 'static,
    ) {
        self.last_id += 1;
        self.asked.insert(self.last_id, Box::new(then));
        match &self.host {
            Some(host) => {
                host.ask(self.last_id, request);
            }
            None => {
                self.unsent.push((self.last_id, request));
                self.wake(cx);
            }
        }
    }

    fn send(&self, request: Request) {
        if let Some(host) = &self.host {
            host.send(request);
        }
    }

    fn on_hub<R>(
        &self,
        cx: &mut Context<Self>,
        work: impl FnOnce(&mut Hub, &mut Context<Hub>) -> R,
    ) -> Option<R> {
        self.hub.update(cx, work).ok()
    }

    fn tell(&self, text: impl Into<SharedString>, bad: bool, cx: &mut Context<Self>) {
        self.on_hub(cx, |hub, cx| {
            if bad {
                hub.fail(text, cx);
            } else {
                hub.say(text, cx);
            }
        });
    }

    fn name_of(&self, mod_id: &str) -> String {
        self.mods
            .iter()
            .find(|listed| listed.id == mod_id)
            .map_or_else(|| mod_id.to_owned(), |listed| listed.name.clone())
    }

    fn hear(&mut self, heard: Heard, cx: &mut Context<Self>) {
        match heard {
            Heard::Answer(id, answer) => {
                if let Some(then) = self.asked.remove(&id) {
                    let this = cx.weak_entity();
                    cx.defer(move |cx| {
                        then(answer, cx);
                        this.update(cx, |this, cx| this.rest(cx)).ok();
                    });
                }
            }
            Heard::View {
                mod_id,
                place,
                view,
            } => {
                self.has_shown(&mod_id, &view, cx);
                match place {
                    Place::Widget(id) => {
                        self.views.insert((mod_id, id), *view);
                        cx.notify();
                    }
                    Place::With(with) => cx.emit(SharedEvent::Shown {
                        mod_id,
                        with,
                        view: *view,
                    }),
                }
            }
            Heard::Event(event) => self.happened(event, cx),
        }
    }

    fn happened(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::Mods { mods, offers, .. } => self.list(mods, offers, cx),
            Event::Notices { notices } => {
                self.notices = notices.iter().map(Notice::read).collect();
                self.raise(cx);
            }
            Event::Lights { mod_id, keys, .. } => {
                self.lights.insert(mod_id, keys);
                cx.notify();
            }
            Event::Wants { topics } => {
                self.wants = topics;
                self._following = self
                    .hub
                    .upgrade()
                    .filter(|_| !self.wants.is_empty())
                    .map(|hub| cx.observe(&hub, |this, _, cx| this.tell_topics(cx)));
                self.tell_topics(cx);
            }
            Event::Do {
                id,
                mod_id,
                what,
                rest,
            } => {
                let held = Arc::<OnceLock<()>>::default();
                let waits = held.clone();
                let reading = async move {
                    match what {
                        What::Act(act) => Act::read(&act, &rest, &waits),
                        What::T(said) => Err(shared_mods::unknown(&said)),
                    }
                };
                spawn_then(cx, reading, move |this, act, cx| {
                    let done = act.and_then(|act| this.act(&mod_id, act, cx));
                    this.send(Request::Done {
                        id,
                        value: match held.get() {
                            Some(()) => json!({ "at_turn_end": true }),
                            None => Value::Null,
                        },
                        error: done.err(),
                    });
                })
                .detach();
            }
            Event::Read { id, topics, .. } => {
                let (mut values, mut off) = (Fields::new(), Fields::new());
                for topic in topics {
                    match self.topic(&topic, cx) {
                        Some(value) => values.insert(topic, value),
                        None => off.insert(topic.clone(), shared_mods::unknown(&topic).into()),
                    };
                }
                self.send(Request::Done {
                    id,
                    value: json!({ "values": values, "off": off }),
                    error: None,
                });
            }
            Event::Said { mod_id, text, bad } => {
                self.tell(format!("{}: {text}", self.name_of(&mod_id)), bad, cx);
            }
            Event::Log { text } => eprintln!("{text}"),
            Event::Answer { .. } | Event::View { .. } | Event::Other { .. } => {}
        }
    }

    fn list(&mut self, mods: Vec<Listed>, offers: Vec<Offer>, cx: &mut Context<Self>) {
        (self.mods, self.offers) = (mods.into(), offers.into());
        self.views.retain(|(id, _), _| is_on(&self.mods, id));
        self.lights.retain(|id, _| is_on(&self.mods, id));
        let brought = shared_mods::brought(&self.mods);
        if brought != self.brought {
            self.brought.clone_from(&brought);
            self.tell_shown();
            self.on_hub(cx, |hub, cx| hub.bring(brought, cx));
        }
        if !std::mem::replace(&mut self.is_listed, true) {
            for kept in self.texts.clone() {
                if matches!(kept.standing, Standing::Sending | Standing::Waiting(_)) {
                    self.try_again(&kept.once, cx);
                }
            }
        }
        cx.notify();
        self.rest(cx);
    }

    fn act(&mut self, mod_id: &str, act: Act, cx: &mut Context<Self>) -> Result<(), String> {
        let tag = shared_mods::card_of(mod_id);
        self.on_hub(cx, |hub, cx| {
            match act {
                Act::Ask(ask) => return hub.answer(ask, cx),
                Act::Terminal(folder) => {
                    cx.emit(HubEvent::Raise);
                    hub.open(Open::Shell(folder), cx);
                }
                Act::Run {
                    title,
                    program,
                    args,
                    folder,
                } => {
                    cx.emit(HubEvent::Raise);
                    hub.run_in_terminal(&title, &program, args, folder, cx);
                }
                Act::Link(link) if link.starts_with("http://") => {
                    cx.emit(HubEvent::Raise);
                    hub.open(Open::Web(link), cx);
                }
                Act::Link(link) => hub.open_outside(&link, cx),
                Act::Notify { title, text } => {
                    let card = ModCard {
                        tag,
                        title,
                        text,
                        ..ModCard::default()
                    };
                    cards::show_for_mod(card, cx);
                }
            }
            Ok(())
        })
        .unwrap_or(Ok(()))
    }

    fn topic(&self, topic: &str, cx: &App) -> Option<Value> {
        let hub = self.hub.upgrade()?;
        let hub = hub.read(cx);
        match topic {
            WORKSPACE => Some(hub.front_workspace(cx)),
            SESSIONS => Some(hub.known_sessions(cx).into_iter().map(brief).collect()),
            _ => None,
        }
    }

    fn tell_topics(&mut self, cx: &mut Context<Self>) {
        let mut next: Option<Duration> = None;
        for (topic, every) in self.wants.clone() {
            let told = self.told.get(&topic);
            let every = Duration::from_millis(every);
            if let Some(wait) = told.and_then(|(at, _)| every.checked_sub(at.elapsed())) {
                next = Some(next.map_or(wait, |next| next.min(wait)));
                continue;
            }
            if let Some(value) = self.topic(&topic, cx)
                && told.is_none_or(|(_, told)| *told != value)
            {
                self.send(Request::Topic {
                    topic: topic.clone(),
                    value: value.clone(),
                });
                self.told.insert(topic, (Instant::now(), value));
            }
        }
        self._telling = next.map(|wait| {
            after(cx.background_executor().timer(wait), cx, |this, (), cx| {
                this.tell_topics(cx);
            })
        });
    }

    pub fn show(&mut self, panel: EntityId, showing: Option<Showing>, cx: &mut Context<Self>) {
        let before = match showing.clone() {
            Some(showing) => self.showing.insert(panel, showing),
            None => self.showing.remove(&panel),
        };
        if before != showing {
            self.tell_shown();
            self.raise(cx);
        }
    }

    pub fn search(&mut self, is_open: bool) {
        self.is_searching = is_open;
        self.tell_shown();
    }

    fn tell_shown(&mut self) {
        let mut widgets = Vec::new();
        let mut open = Vec::new();
        for showing in self.showing.values() {
            widgets.extend(
                showing
                    .widget
                    .iter()
                    .map(|id| format!("{}/{id}", showing.mod_id)),
            );
            open.extend(showing.open.iter().map(|with| OpenView {
                mod_id: showing.mod_id.clone(),
                with: with.clone(),
            }));
        }
        widgets.sort();
        widgets.dedup();
        let keys = self
            .brought
            .iter()
            .filter(|_| self.is_searching)
            .flat_map(|brought| {
                brought
                    .keys
                    .iter()
                    .map(|key| format!("{}/{}", brought.id, key.id))
            });
        let shown = Request::Shown {
            widgets,
            keys: keys.collect(),
            notices: true,
            open,
        };
        if self.host.is_some() && self.shown.as_ref() != Some(&shown) {
            self.send(shown.clone());
            self.shown = Some(shown);
        }
    }

    pub fn view(&self, mod_id: &str, widget: &str) -> Option<&View> {
        self.views.get(&(mod_id.to_owned(), widget.to_owned()))
    }

    pub fn title_of(&self, key: &str) -> Option<String> {
        let (mod_id, Part::Key, id) = Part::read(key)? else {
            return None;
        };
        let brought = self.brought.iter().find(|brought| brought.id == mod_id)?;
        let key = brought.keys.iter().find(|key| key.id == id)?;
        let is_on = self
            .lights
            .get(mod_id)
            .is_some_and(|keys| keys.get(id) == Some(&true));
        (is_on && !key.title_on.is_empty()).then(|| key.title_on.clone())
    }

    pub fn open(
        &mut self,
        mod_id: &str,
        with: Value,
        cx: &mut Context<Self>,
        then: impl FnOnce(Result<View, String>, &mut App) + 'static,
    ) {
        let request = Request::Open {
            mod_id: mod_id.to_owned(),
            rest: fields(json!({ "with": with, "on": "pc" })),
        };
        let (this, mod_id) = (cx.weak_entity(), mod_id.to_owned());
        self.ask(request, cx, move |answer, cx| {
            let answer = answer.map(|view| View::read(&view));
            if let Ok(view) = &answer {
                this.update(cx, |this, cx| this.has_shown(&mod_id, view, cx))
                    .ok();
            }
            then(answer, cx);
        });
    }

    pub fn press(
        &mut self,
        mod_id: &str,
        with: &Value,
        more: Value,
        cx: &mut Context<Self>,
        then: impl FnOnce(Result<Answer, String>, &mut App) + 'static,
    ) {
        let mut rest = fields(more);
        rest.insert("with".to_owned(), with.clone());
        rest.insert("on".to_owned(), "pc".into());
        let request = Request::Press {
            mod_id: mod_id.to_owned(),
            rest,
        };
        self.ask(request, cx, move |answer, cx| {
            then(answer.map(|answer| Answer::read(&answer)), cx);
        });
    }

    pub fn press_key(&mut self, mod_id: &str, key: &str, cx: &mut Context<Self>) {
        let request = Request::Key {
            mod_id: mod_id.to_owned(),
            rest: fields(json!({ "key": key, "on": "pc" })),
        };
        let this = cx.weak_entity();
        self.ask(request, cx, move |answer, cx| {
            this.update(cx, |this, cx| match answer {
                Ok(answer) => this.say(&Answer::read(&answer).say, cx),
                Err(problem) => this.tell(problem, true, cx),
            })
            .ok();
        });
    }

    pub fn say(&self, text: &str, cx: &mut Context<Self>) {
        if !text.is_empty() {
            self.tell(text.to_owned(), false, cx);
        }
    }

    fn keep_texts(&mut self, cx: &mut Context<Self>) {
        let texts = self.texts.clone();
        self.tried
            .retain(|once, _| texts.iter().any(|kept| kept.once == *once));
        self.on_hub(cx, |hub, cx| {
            if hub.state.mod_texts != texts {
                hub.state.mod_texts = texts;
                hub.save_state(cx);
            }
        });
        cx.notify();
    }

    pub fn keep_text(&mut self, mut kept: KeptText, cx: &mut Context<Self>) {
        match shared_mods::new_name() {
            Ok(once) => {
                kept.once.clone_from(&once);
                self.texts.push(kept);
                self.send_text(&once, cx);
            }
            Err(problem) => self.tell(problem, true, cx),
        }
    }

    pub fn send_again(&mut self, once: &str, cx: &mut Context<Self>) {
        if let Some(at) = self.texts.iter().position(|kept| kept.once == once) {
            let kept = self.texts.remove(at);
            self.keep_text(
                KeptText {
                    standing: Standing::Sending,
                    ..kept
                },
                cx,
            );
        }
    }

    pub fn take_back(&mut self, once: &str, cx: &mut Context<Self>) -> Option<String> {
        if self.on_the_way.contains(once) {
            self.tell("Sending now", true, cx);
            return None;
        }
        let at = self.texts.iter().position(|kept| kept.once == once)?;
        let kept = self.texts.remove(at);
        self.keep_texts(cx);
        Some(kept.text)
    }

    fn send_text(&mut self, once: &str, cx: &mut Context<Self>) {
        let Some(kept) = self.texts.iter().find(|kept| kept.once == once).cloned() else {
            return;
        };
        if !self.on_the_way.insert(kept.once.clone()) {
            return;
        }
        let now = cx.background_executor().now();
        self.tried.insert(kept.once.clone(), (now, None));
        self.keep_texts(cx);
        let mut rest =
            json!({ "with": kept.press, "on": "pc", "text": kept.text, "once": kept.once });
        if !kept.chosen.is_null() {
            rest["chosen"] = kept.chosen;
        }
        let request = Request::Press {
            mod_id: kept.mod_id.clone(),
            rest: fields(rest),
        };
        let this = cx.weak_entity();
        self.ask(request, cx, move |answer, cx| {
            this.update(cx, |this, cx| {
                this.on_the_way.remove(&kept.once);
                let is_seen = this.seen.remove(&kept.once);
                let known = this.texts.iter_mut().find(|known| known.once == kept.once);
                let Some(known) = known else { return };
                known.hear(&answer);
                let is_sent = known.standing == Standing::Sent;
                if is_sent && is_seen {
                    this.texts.retain(|known| known.once != kept.once);
                }
                this.keep_texts(cx);
                if let (true, Ok(answer)) = (is_sent, answer) {
                    let answer = Answer::read(&answer);
                    if let Some(view) = &answer.view {
                        this.has_shown(&kept.mod_id, view, cx);
                    }
                    cx.emit(SharedEvent::Answered {
                        mod_id: kept.mod_id,
                        about: kept.about,
                        answer,
                    });
                }
            })
            .ok();
        });
    }

    fn has_shown(&mut self, mod_id: &str, view: &View, cx: &mut Context<Self>) {
        let before = self.texts.len();
        self.texts.retain(|kept| {
            kept.mod_id != mod_id || kept.standing != Standing::Sent || !view.is_about(&kept.about)
        });
        if self.texts.len() != before {
            self.keep_texts(cx);
        }
        let on_the_way = self.texts.iter().filter(|kept| {
            kept.mod_id == mod_id
                && self.on_the_way.contains(&kept.once)
                && view.is_about(&kept.about)
                && view.has_said(&kept.text)
        });
        self.seen.extend(on_the_way.map(|kept| kept.once.clone()));
        let waiting = self
            .texts
            .iter()
            .filter(|kept| kept.mod_id == mod_id && matches!(kept.standing, Standing::Waiting(_)));
        for once in waiting.map(|kept| kept.once.clone()).collect::<Vec<_>>() {
            self.try_again(&once, cx);
        }
    }

    fn try_again(&mut self, once: &str, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let tried = self.tried.get_mut(once).and_then(|(at, again)| {
            let wait = TRY_AGAIN.checked_sub(now.duration_since(*at))?;
            (!wait.is_zero()).then_some((wait, again))
        });
        let Some((wait, again)) = tried else {
            return self.send_text(once, cx);
        };
        if again.is_none() {
            let once = once.to_owned();
            let waited = cx.background_executor().timer(wait);
            *again = Some(after(waited, cx, move |this, (), cx| {
                let kept = this.texts.iter().find(|kept| kept.once == once);
                if kept.is_some_and(|kept| is_on(&this.mods, &kept.mod_id)) {
                    this.send_text(&once, cx);
                }
            }));
        }
    }

    fn raise(&mut self, cx: &mut Context<Self>) {
        let is_front = cx.active_window().is_some();
        let is_open = |notice: &Notice| {
            is_front
                && !notice.about.is_empty()
                && self
                    .showing
                    .values()
                    .any(|showing| showing.mod_id == notice.mod_id && showing.about == notice.about)
        };
        let now = now_ms();
        let (unused, is_locked) = (idle_for(), screen_locked());
        let is_over = |notice: &Notice| notice.until.is_some_and(|until| until <= now);
        self.closed
            .retain(|tag| self.notices.iter().any(|notice| notice.tag() == *tag));
        let mut known = self.closed.clone();
        for raised in std::mem::take(&mut self.raised) {
            let tag = raised.tag();
            let next = self.notices.iter().find(|notice| notice.tag() == tag);
            let Some(next) = next.filter(|next| !is_open(next) && !is_over(next)) else {
                cards::dismiss(&tag, cx);
                continue;
            };
            let card = ModCard::of(next);
            if card != ModCard::of(&raised) {
                cards::show_for_mod(card, cx);
            }
            self.raised.push(next.clone());
            known.insert(tag);
        }
        let mut waits = Vec::new();
        let mut rings = false;
        for notice in &self.notices {
            if known.contains(&notice.tag()) || is_open(notice) {
                continue;
            }
            match notice.due(now, unused, is_locked) {
                Due::Now => {
                    cards::show_for_mod(ModCard::of(notice), cx);
                    rings |= !notice.quiet;
                    self.raised.push(notice.clone());
                }
                Due::Never => {}
                Due::In(wait) => waits.push(wait),
            }
        }
        if rings
            && let Some(hub) = self.hub.upgrade()
            && hub.read(cx).settings.sounds
        {
            beep(false);
        }
        let ends = self.raised.iter().filter_map(|raised| raised.until);
        waits.extend(ends.map(|until| Duration::from_millis(until - now)));
        self._raising = waits.into_iter().min().map(|wait| {
            after(cx.background_executor().timer(wait), cx, |this, (), cx| {
                this.raise(cx);
            })
        });
    }

    pub fn pressed(
        &mut self,
        tag: &str,
        button: Option<usize>,
        typed: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(mod_id) = Notice::mod_of(tag).map(str::to_owned) else {
            return;
        };
        let notice = self.notices.iter().find(|notice| notice.tag() == tag);
        let does = notice.and_then(|notice| match button {
            Some(at) => notice.buttons.get(at).map(|button| button.does.clone()),
            None => notice.open.clone().map(Does::Open),
        });
        let with = match does {
            Some(Does::Press(with)) => {
                let more = typed.map_or_else(|| json!({}), |text| json!({ "text": text }));
                let (this, pressed) = (cx.weak_entity(), mod_id.clone());
                self.press(&mod_id, &with, more, cx, move |answer, cx| {
                    this.update(cx, |this, cx| this.answered(&pressed, answer, cx))
                        .ok();
                });
                return;
            }
            Some(Does::Open(with)) => Some(with),
            None => None,
        };
        let brought = self.brought.iter().find(|brought| brought.id == mod_id);
        let widget = brought.and_then(|brought| {
            let mut widgets = brought.widgets.iter();
            widgets
                .clone()
                .find(|widget| widget.page)
                .or_else(|| widgets.next())
        });
        let key = widget.map(|widget| Part::Widget.key(&mod_id, &widget.id));
        self.on_hub(cx, |hub, cx| {
            cx.emit(HubEvent::Raise);
            if let Some(key) = key {
                hub.open(
                    Open::Sheet {
                        key: key.into(),
                        with,
                    },
                    cx,
                );
            }
        });
    }

    pub fn closed(&mut self, tag: &str) {
        if self.notices.iter().any(|notice| notice.tag() == tag) {
            self.raised.retain(|raised| raised.tag() != tag);
            self.closed.insert(tag.to_owned());
        }
    }

    fn answered(&mut self, mod_id: &str, answer: Result<Answer, String>, cx: &mut Context<Self>) {
        let bad = answer.is_err();
        let text = answer.map_or_else(|problem| problem, |answer| answer.say);
        if text.is_empty() {
            return;
        }
        if cx.active_window().is_some() {
            return self.tell(text, bad, cx);
        }
        let card = ModCard {
            tag: shared_mods::card_of(mod_id),
            title: self.name_of(mod_id),
            text,
            ..ModCard::default()
        };
        cards::show_for_mod(card, cx);
    }

    pub fn change(&mut self, about: &str, request: Request, cx: &mut Context<Self>) {
        let (this, about) = (cx.weak_entity(), about.to_owned());
        self.said.remove(&about);
        self.busy.insert(about.clone());
        let removed = match &request {
            Request::Remove { mod_id, .. } => Some(mod_id.clone()),
            _ => None,
        };
        self.ask(request, cx, move |answer, cx| {
            this.update(cx, |this, cx| {
                this.busy.remove(&about);
                if let (Some(removed), Ok(answer)) = (&removed, &answer) {
                    this.texts.retain(|kept| kept.mod_id != *removed);
                    this.keep_texts(cx);
                    this.on_hub(cx, |hub, cx| hub.forget_mod(removed, cx));
                    if let Some(folder) = answer["folder"].as_str() {
                        cx.open_with_system(folder.as_ref());
                    }
                }
                let said = match answer {
                    Ok(answer) => answer.as_str().map(|said| (said.to_owned(), false)),
                    Err(problem) => Some((problem, true)),
                };
                this.said.extend(said.map(|said| (about, said)));
                cx.notify();
            })
            .ok();
        });
        cx.notify();
    }
}

fn is_on(mods: &[Listed], id: &str) -> bool {
    mods.iter().any(|listed| listed.on && listed.id == id)
}

fn brief(session: Value) -> Value {
    json!({
        "id": session["id"],
        "title": session["title"],
        "agent": session["agent"],
        "state": session["state"],
    })
}

impl Hub {
    fn front_workspace(&self, cx: &App) -> Value {
        let desk = self
            .screens
            .front()
            .and_then(|screen| screen.desk.upgrade());
        desk.map_or(Value::Null, |desk| {
            let desk = desk.read(cx);
            let scope = self.scopes.iter().find(|scope| scope.space == desk.space);
            json!({
                "name": scope.map(|scope| &scope.name),
                "folders": desk.folders,
            })
        })
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::live::Activity;
    use crate::remote::Ask;
    use crate::ui::customised::ModPart;
    use crate::ui::saying::tests::live;
    use crate::ui::session::tests::Told;
    use gpui_kit::{TestAppContext, VisualTestContext};
    use std::fs;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::TcpListener;
    use std::prelude::v1::test;
    use std::sync::Mutex;
    use std::thread;

    pub fn asked(shared: &SharedMods) -> Vec<(u64, Value)> {
        let all = shared.unsent.iter();
        all.map(|(id, request)| (*id, serde_json::to_value(request).unwrap()))
            .collect()
    }

    pub fn answers(
        shared: &mut SharedMods,
        id: u64,
        answer: Result<Value, String>,
        cx: &mut Context<SharedMods>,
    ) {
        shared.unsent.retain(|(sent, _)| *sent != id);
        shared.hear(Heard::Answer(id, answer), cx);
    }

    pub fn hears_of(shared: &mut SharedMods, mods: Vec<Listed>, cx: &mut Context<SharedMods>) {
        let (offers, taken) = (Vec::new(), Vec::new());
        shared.hear(
            Event::Mods {
                mods,
                offers,
                taken,
            }
            .into(),
            cx,
        );
    }

    pub fn shows(
        shared: &mut SharedMods,
        place: Place,
        view: &Value,
        cx: &mut Context<SharedMods>,
    ) {
        let view = Event::View {
            mod_id: "dice".to_owned(),
            place,
            view: graphite_mods::json(view),
        };
        shared.hear(view.into(), cx);
    }

    pub fn dice() -> Listed {
        Listed {
            id: "dice".to_owned(),
            name: "Dice".to_owned(),
            on: true,
            agreed: true,
            state: graphite_mods::State::Ready,
            keys: json!([{"id": "throw", "title": "Throw"}]),
            widgets: json!([
                {"id": "last", "name": "Last throw"},
                {"id": "all", "name": "All throws", "page": true, "filters": [
                    {"key": "kind", "title": "Kind", "all": "Every die", "choices": [["d6", "Six sides"]]}
                ]}
            ]),
            ..Listed::default()
        }
    }

    fn shared(told: &mut Told) -> Entity<SharedMods> {
        let hub = told.hub.clone();
        hub.update(told.cx, |hub, _| {
            hub.settings.sounds = false;
            hub.shared.clone()
        })
    }

    fn lamp() -> (String, Arc<Mutex<bool>>) {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", server.local_addr().unwrap());
        let light = Arc::new(Mutex::new(false));
        let switched = light.clone();
        thread::spawn(move || {
            for stream in server.incoming().flatten() {
                let mut reader = BufReader::new(stream);
                let mut asked = String::new();
                reader.read_line(&mut asked).unwrap_or_default();
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    let count = reader.read_line(&mut line).unwrap_or_default();
                    if count == 0 || line.trim().is_empty() {
                        break;
                    }
                    if let Some(said) = line.to_lowercase().strip_prefix("content-length: ") {
                        length = said.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap_or_default();
                let mut is_lit = switched.lock().unwrap();
                let answer = if asked.starts_with("POST /press") {
                    *is_lit = !*is_lit;
                    json!({ "Say": "Done" })
                } else {
                    json!({ "Lamp": *is_lit })
                };
                let answer = answer.to_string();
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    answer.len()
                );
                let stream = reader.get_mut();
                stream
                    .write_all((head + &answer).as_bytes())
                    .unwrap_or_default();
            }
        });
        (address, light)
    }

    #[gpui_kit::test]
    fn the_host_is_there_only_while_a_mod_is_on_or_the_list_is_read(cx: &mut TestAppContext) {
        let mut told = Told::new("shared-host", cx);
        let shared = shared(&mut told);
        let hub = told.hub.clone();
        let place = hub.read_with(told.cx, |hub, _| hub.paths.data.join("made-up-mods"));
        shared.update(told.cx, |shared, cx| shared.follow(place.clone(), cx));
        told.cx.run_until_parked();
        assert!(!place.exists());
        let (address, light) = lamp();
        let own = place.join("lamp");
        fs::create_dir_all(&own).unwrap();
        let manifest = json!({
            "name": "Lamp",
            "about": "A made-up lamp",
            "platforms": ["windows", "linux"],
            "address": address,
            "state": "state",
            "press": "press",
            "keys": [{"id": "lamp", "title": "Lamp on", "title_on": "Lamp off", "on": "Lamp"}],
            "for": {"lattice": {"pages": [{"title": "Lamps", "url": "https://example.com"}]}}
        });
        fs::write(own.join("mod.json"), manifest.to_string()).unwrap();
        shared.update(told.cx, |shared, cx| shared.follow(place.clone(), cx));
        told.cx.run_until_parked();
        let is_open = |shared: &SharedMods| shared.host.is_some() || shared.is_opening;
        assert!(!shared.read_with(told.cx, |shared, _| is_open(shared)));

        let reader = hub.entity_id();
        shared.update(told.cx, |shared, cx| {
            shared.readers.insert(reader);
            shared.wake(cx);
        });
        told.until(|cx| {
            shared.read_with(cx, |shared, _| {
                let mut mods = shared.mods.iter();
                mods.any(|listed| !listed.on && !listed.fingerprint.is_empty())
            })
        });
        let offered = |cx: &mut VisualTestContext| {
            hub.read_with(cx, |hub, _| {
                [ModPart::Command, ModPart::Page]
                    .into_iter()
                    .flat_map(|part| hub.mod_items(part))
                    .map(|item| item.key.to_string())
                    .filter(|key| key.starts_with("shared/"))
                    .collect::<Vec<_>>()
            })
        };
        assert!(offered(told.cx).is_empty());
        shared.update(told.cx, |shared, cx| {
            let turn = Request::Turn {
                mod_id: "lamp".to_owned(),
                on: true,
                agreed: shared.mods[0].fingerprint.clone(),
            };
            shared.change("lamp", turn, cx);
        });
        told.until(|cx| offered(cx) == ["shared/lamp/key/lamp", "shared/lamp/page/0"]);
        assert!(graphite_mods::any_on(&place, shared_mods::ID));
        shared.update(told.cx, |shared, cx| {
            shared.read_list(reader, false, cx);
            shared.search(true);
        });
        hub.update(told.cx, |hub, cx| hub.run_item("shared/lamp/key/lamp", cx));
        told.until(|_| *light.lock().unwrap());
        let now = |shared: &SharedMods| shared.title_of("shared/lamp/key/lamp");
        told.until(|cx| {
            shared.read_with(cx, |shared, _| now(shared).as_deref() == Some("Lamp off"))
        });

        shared.update(told.cx, |shared, cx| {
            let turn = Request::Turn {
                mod_id: "lamp".to_owned(),
                on: false,
                agreed: String::new(),
            };
            shared.change("lamp", turn, cx);
        });
        told.until(|cx| shared.read_with(cx, |shared, _| !is_open(shared)));
        assert!(offered(told.cx).is_empty() && !graphite_mods::any_on(&place, shared_mods::ID));
        drop((shared, hub));
        told.end();
    }

    fn text_for_dice(standing: Standing) -> KeptText {
        KeptText {
            once: "first".to_owned(),
            mod_id: "dice".to_owned(),
            about: "talk/1".to_owned(),
            press: json!({ "say": 1 }),
            chosen: Value::Null,
            text: "Hello".to_owned(),
            standing,
        }
    }

    #[gpui_kit::test]
    fn a_kept_text_is_sent_again_only_when_that_cannot_send_it_twice(cx: &mut TestAppContext) {
        let mut told = Told::new("shared-texts", cx);
        let shared = shared(&mut told);
        let hub = told.hub.clone();
        let mut hears = |work: &dyn Fn(&mut SharedMods, &mut Context<SharedMods>)| {
            shared.update(told.cx, |shared, cx| work(shared, cx));
            told.cx.run_until_parked();
            let kept = hub.read_with(told.cx, |hub, _| hub.state.mod_texts.clone());
            shared.read_with(told.cx, |shared, _| {
                assert_eq!(shared.texts, kept);
                let standing = kept.iter().map(|kept| kept.standing.clone());
                (standing.collect::<Vec<_>>(), asked(shared))
            })
        };
        let view = json!({"rows": [{"write": {"press": 1}, "keep": true, "about": "talk/1"}]});
        let shown = |shared: &mut SharedMods, cx: &mut Context<SharedMods>| {
            shows(shared, Place::Widget("last".to_owned()), &view, cx);
        };
        let answered = |answer: Result<Value, String>| {
            move |shared: &mut SharedMods, cx: &mut Context<SharedMods>| {
                let id = asked(shared)[0].0;
                answers(shared, id, answer.clone(), cx);
            }
        };
        let (standing, sent) = hears(&|shared, cx| {
            shared.keep_text(text_for_dice(Standing::Sending), cx);
        });
        assert_eq!(standing, [Standing::Sending]);
        let once = sent[0].1["once"].clone();
        assert_eq!(sent[0].1["text"], "Hello");
        assert_eq!(sent[0].1["with"], json!({ "say": 1 }));

        let (standing, sent) = hears(&answered(Ok(json!({"later": "The table is away"}))));
        assert_eq!(
            standing,
            [Standing::Waiting("The table is away".to_owned())]
        );
        assert!(sent.is_empty());
        let (_, sent) = hears(&|shared, cx| {
            cx.background_executor().advance_clock(TRY_AGAIN);
            shown(shared, cx);
        });
        assert_eq!((sent.len(), &sent[0].1["once"]), (1, &once));
        let (_, sent) = hears(&shown);
        assert_eq!(sent.len(), 1);

        let (standing, _) = hears(&answered(Ok(json!({"unsure": true}))));
        assert_eq!(standing, [Standing::Unsure]);
        let (_, sent) = hears(&shown);
        assert!(sent.is_empty());

        let (_, sent) = hears(&|shared, cx| {
            let once = shared.texts[0].once.clone();
            shared.send_again(&once, cx);
        });
        assert!(sent[0].1["once"].is_string() && sent[0].1["once"] != once);
        let (standing, _) = hears(&answered(Ok(json!("Sent"))));
        assert_eq!(standing, [Standing::Sent]);
        let (standing, _) = hears(&shown);
        assert!(standing.is_empty());

        hears(&|shared, cx| shared.keep_text(text_for_dice(Standing::Sending), cx));
        let mut said = view.clone();
        let rows = said["rows"].as_array_mut().unwrap();
        rows.push(json!({"text": "Hello", "from": "person"}));
        hears(&|shared, cx| shows(shared, Place::Widget("last".to_owned()), &said, cx));
        let (standing, _) = hears(&answered(Ok(json!("Sent"))));
        assert!(standing.is_empty());

        hears(&|shared, cx| shared.keep_text(text_for_dice(Standing::Sending), cx));
        let (standing, _) = hears(&answered(Err("The table is gone".to_owned())));
        assert_eq!(standing, [Standing::Failed("The table is gone".to_owned())]);
        let (standing, _) = hears(&|shared, cx| {
            let once = shared.texts[0].once.clone();
            assert_eq!(shared.take_back(&once, cx).as_deref(), Some("Hello"));
        });
        assert!(standing.is_empty());
        drop((shared, hub));
        told.end();
    }

    #[gpui_kit::test]
    fn after_a_restart_only_texts_that_nobody_has_yet_are_sent(cx: &mut TestAppContext) {
        let told = Told::new("shared-restart", cx);
        for (standing, is_sent) in [
            (Standing::Sending, true),
            (Standing::Waiting("Away".to_owned()), true),
            (Standing::Unsure, false),
            (Standing::Failed("Gone".to_owned()), false),
            (Standing::Sent, false),
        ] {
            let texts = vec![text_for_dice(standing.clone())];
            let hub = told.hub.downgrade();
            let shared = told
                .cx
                .update(|_, cx| cx.new(|cx| SharedMods::new(hub, texts, cx)));
            shared.update(told.cx, |shared, cx| {
                assert!(asked(shared).is_empty());
                hears_of(shared, vec![dice()], cx);
                hears_of(shared, vec![dice()], cx);
                let sent = asked(shared);
                assert_eq!(sent.len(), usize::from(is_sent), "{standing:?}");
                assert!(sent.iter().all(|(_, sent)| sent["once"] == "first"));
            });
        }
        told.end();
    }

    #[gpui_kit::test]
    fn a_mod_hears_what_lattice_knows_and_goes_by_its_rules(cx: &mut TestAppContext) {
        let mut told = Told::new("shared-acts", cx);
        let shared = shared(&mut told);
        told.hub.clone().update(told.cx, |hub, _| {
            hub.live.sessions = vec![live("a", Activity::Working, 1)];
        });
        shared.update(told.cx, |shared, cx| {
            let sessions = shared.topic(SESSIONS, cx).unwrap();
            assert_eq!(sessions[0]["id"], "a");
            let names = sessions[0].as_object().unwrap().keys();
            assert_eq!(names.collect::<Vec<_>>(), ["id", "title", "agent", "state"]);
            assert_eq!(shared.topic(WORKSPACE, cx), Some(Value::Null));
            assert_eq!(shared.topic("weather", cx), None);
            let say = Act::Ask(Ask::Say {
                id: "nobody".to_owned(),
                text: "Hello".to_owned(),
                held: Arc::default(),
            });
            assert!(shared.act("dice", say, cx).is_err());
            let shell = Act::Terminal(None);
            assert_eq!(shared.act("dice", shell, cx), Ok(()));
        });
        drop(shared);
        told.end();
    }

    #[gpui_kit::test]
    fn a_notice_is_raised_once_and_not_for_what_is_open(cx: &mut TestAppContext) {
        let mut told = Told::new("shared-notices", cx);
        let shared = shared(&mut told);
        let hub = told.hub.clone();
        let opened = Arc::new(Mutex::new(Vec::new()));
        let heard = opened.clone();
        let _opening = told.cx.update(|window, cx| {
            window.activate_window();
            cx.subscribe(&hub, move |_, event, _| {
                if let HubEvent::Open(Open::Sheet { key, with }) = event {
                    let mut heard = heard.lock().unwrap();
                    heard.push((key.to_string(), with.clone()));
                }
            })
        });
        let notice = |id: &str, more: Value| {
            let mut notice = json!({"mod": "dice", "id": id, "title": "Four"});
            let fields = notice.as_object_mut().unwrap();
            fields.extend(more.as_object().unwrap().clone());
            notice
        };
        let notices = vec![
            notice("a", json!({"about": "talk/1", "open": {"throw": 4}})),
            notice(
                "b",
                json!({"buttons": [{"title": "Again", "press": "again"}, {"title": "Say", "press": 2, "write": {"hint": "Why"}}]}),
            ),
            notice("c", json!({"until": 1})),
        ];
        let raised = |shared: &SharedMods| {
            let all = shared.raised.iter();
            all.map(|notice| notice.id.clone()).collect::<Vec<_>>()
        };
        let panel = hub.entity_id();
        shared.update(told.cx, |shared, cx| {
            hears_of(shared, vec![dice()], cx);
            let event = Event::Notices { notices };
            shared.hear(event.into(), cx);
            assert_eq!(raised(shared), ["a", "b"]);
            let tags = shared.raised.iter().map(Notice::tag).collect::<Vec<_>>();
            shared.pressed(&tags[0], None, None, cx);
            shared.pressed(&tags[1], Some(0), None, cx);
            shared.pressed(&tags[1], Some(1), Some("Luck".to_owned()), cx);
            let showing = Showing {
                mod_id: "dice".to_owned(),
                widget: Some("last".to_owned()),
                open: Vec::new(),
                about: "talk/1".to_owned(),
            };
            shared.show(panel, Some(showing), cx);
            assert_eq!(raised(shared), ["b"]);
            shared.show(panel, None, cx);
            assert_eq!(raised(shared), ["b", "a"]);
            let event = Event::Notices {
                notices: Vec::new(),
            };
            shared.hear(event.into(), cx);
            assert!(raised(shared).is_empty());
            let sent = asked(shared)
                .into_iter()
                .map(|(_, sent)| (sent["with"].clone(), sent["text"].clone()));
            assert_eq!(
                sent.collect::<Vec<_>>(),
                [(json!("again"), Value::Null), (json!(2), json!("Luck"))]
            );
        });
        told.cx.run_until_parked();
        assert_eq!(
            *opened.lock().unwrap(),
            [(
                "shared/dice/widget/all".to_owned(),
                Some(json!({"throw": 4}))
            )]
        );
        drop((shared, hub));
        told.end();
    }

    #[gpui_kit::test]
    fn a_waiting_text_is_tried_again_after_a_view_but_not_at_every_one(cx: &mut TestAppContext) {
        let mut told = Told::new("shared-tries", cx);
        let shared = shared(&mut told);
        let tries =
            |told: &mut Told, seconds: u64, work: fn(&mut SharedMods, &mut Context<SharedMods>)| {
                let wait = Duration::from_secs(seconds);
                told.cx.executor().advance_clock(wait);
                told.cx.run_until_parked();
                shared.update(told.cx, |shared, cx| {
                    work(shared, cx);
                    asked(shared).len()
                })
            };
        let shown = |shared: &mut SharedMods, cx: &mut Context<SharedMods>| {
            shows(shared, Place::Widget("last".to_owned()), &json!({}), cx);
        };
        let later = |shared: &mut SharedMods, cx: &mut Context<SharedMods>| {
            let id = asked(shared)[0].0;
            answers(shared, id, Ok(json!({"later": "Away"})), cx);
        };
        let nothing = |_: &mut SharedMods, _: &mut Context<SharedMods>| {};
        shared.update(told.cx, |shared, cx| hears_of(shared, vec![dice()], cx));
        let keep = |shared: &mut SharedMods, cx: &mut Context<SharedMods>| {
            shared.keep_text(text_for_dice(Standing::Sending), cx);
        };
        assert_eq!(tries(&mut told, 0, keep), 1);
        assert_eq!(tries(&mut told, 0, later), 0);
        assert_eq!(tries(&mut told, 1, shown), 0);
        assert_eq!(tries(&mut told, 3, shown), 0);
        assert_eq!(tries(&mut told, 1, nothing), 1);
        assert_eq!(tries(&mut told, 0, later), 0);
        assert_eq!(tries(&mut told, 60, nothing), 0);
        assert_eq!(tries(&mut told, 0, shown), 1);

        assert_eq!(tries(&mut told, 0, later), 0);
        assert_eq!(tries(&mut told, 1, shown), 0);
        let off = |shared: &mut SharedMods, cx: &mut Context<SharedMods>| {
            hears_of(shared, Vec::new(), cx)
        };
        assert_eq!(tries(&mut told, 0, off), 0);
        assert_eq!(tries(&mut told, 60, nothing), 0);
        drop(shared);
        told.end();
    }

    fn says(
        shared: &mut SharedMods,
        notices: &[(&str, &str)],
        cx: &mut Context<SharedMods>,
    ) -> Vec<(String, String)> {
        let notices = notices.iter().map(|(id, text)| {
            let about = format!("talk/{id}");
            json!({"mod": "dice", "id": id, "title": "Four", "text": text, "about": about})
        });
        let event = Event::Notices {
            notices: notices.collect(),
        };
        shared.hear(event.into(), cx);
        up(shared)
    }

    fn up(shared: &SharedMods) -> Vec<(String, String)> {
        let raised = shared.raised.iter();
        raised
            .map(|notice| (notice.id.clone(), notice.text.clone()))
            .collect()
    }

    fn cards(all: &[(&str, &str)]) -> Vec<(String, String)> {
        let all = all.iter();
        all.map(|(id, text)| ((*id).to_owned(), (*text).to_owned()))
            .collect()
    }

    #[gpui_kit::test]
    fn a_notice_changes_in_place_and_stays_away_once_the_person_closed_it(cx: &mut TestAppContext) {
        let mut told = Told::new("shared-closed", cx);
        let shared = shared(&mut told);
        told.cx.update(|window, _| window.activate_window());
        let panel = told.hub.entity_id();
        shared.update(told.cx, |shared, cx| {
            let looks_at = |shared: &mut SharedMods, id: &str, cx: &mut Context<SharedMods>| {
                let showing = Showing {
                    mod_id: "dice".to_owned(),
                    about: format!("talk/{id}"),
                    ..Showing::default()
                };
                shared.show(panel, Some(showing), cx);
                let meanwhile = up(shared);
                shared.show(panel, None, cx);
                meanwhile
            };
            hears_of(shared, vec![dice()], cx);
            let both = [("a", "One"), ("b", "One")];
            assert_eq!(says(shared, &both, cx), cards(&both));
            let changed = [("a", "Two"), ("b", "One")];
            assert_eq!(says(shared, &changed, cx), cards(&changed));
            assert_eq!(looks_at(shared, "b", cx), cards(&[("a", "Two")]));
            assert_eq!(up(shared), cards(&changed));

            shared.closed(&shared.raised[0].tag());
            let left = cards(&[("b", "One")]);
            assert_eq!(up(shared), left);
            let changed = [("a", "Three"), ("b", "One")];
            assert_eq!(says(shared, &changed, cx), left);
            looks_at(shared, "a", cx);
            assert_eq!(up(shared), left);

            assert_eq!(says(shared, &[("b", "One")], cx), left);
            let anew = cards(&[("b", "One"), ("a", "Three")]);
            assert_eq!(says(shared, &changed, cx), anew);
        });
        drop(shared);
        told.end();
    }

    #[gpui_kit::test]
    fn the_cards_leave_with_the_last_mod(cx: &mut TestAppContext) {
        let mut told = Told::new("shared-last", cx);
        let shared = shared(&mut told);
        shared.update(told.cx, |shared, cx| {
            hears_of(shared, vec![dice()], cx);
            let notice = [("a", "One")];
            assert_eq!(says(shared, &notice, cx), cards(&notice));
            hears_of(shared, Vec::new(), cx);
            assert!(up(shared).is_empty() && shared.notices.is_empty());
        });
        drop(shared);
        told.end();
    }
}
