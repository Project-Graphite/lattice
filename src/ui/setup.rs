use super::controls::columns;
use super::motion::turned;
use super::parts::{HubExt, button, confirm, menu_item, picks, quiet, spawn_then};
use super::parts::{small_button, tip};
use super::saying::Message;
use super::session::{SessionTab, standing};
use super::{Hub, Open, heading, motion, segments, tool, wanted};
use crate::agents::Agent;
use crate::agents::limits::claude_accounts;
use crate::files;
use crate::setup::{self, Act, Form, Kind, Part, Place, Row, Setup};
use crate::theme::{corner, ink};
use crate::wsl;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::fs;
use std::path::PathBuf;
use std::time::Duration;

const MANY: usize = 12;
const MOST: usize = 80;
const ADDING: &str = "+";
const LOOKS_AGAIN: [Duration; 2] = [Duration::from_secs(2), Duration::from_secs(5)];

struct Adding {
    form: Form,
    inputs: Vec<Entity<InputState>>,
    picked: Vec<String>,
    to: &'static str,
    _entered: Vec<Subscription>,
}

impl Adding {
    fn values(&self, cx: &App) -> Vec<String> {
        let fields = self.form.fields.iter().zip(&self.inputs);
        fields
            .zip(&self.picked)
            .map(|((field, input), picked)| match field.options.is_empty() {
                true => input.read(cx).value().trim().to_owned(),
                false => picked.clone(),
            })
            .collect()
    }

    fn is_ready(&self, cx: &App) -> bool {
        let values = self.values(cx).into_iter();
        let mut fields = self.form.fields.iter().zip(values);
        fields.all(|(field, value)| !field.is_needed || !value.is_empty())
    }
}

pub struct SetupPage {
    hub: Entity<Hub>,
    place: Place,
    opened: Option<Kind>,
    session: Option<String>,
    folders: Vec<(String, PathBuf)>,
    accounts: Vec<(String, Option<PathBuf>)>,
    read: Option<Result<Setup, String>>,
    more: Option<Result<Vec<Row>, String>>,
    adding: Option<Adding>,
    doing: Option<String>,
    is_stale: bool,
    filter: Entity<InputState>,
    _filtering: Subscription,
    _session: Option<Subscription>,
    _reading: Option<Task<()>>,
    _more: Option<Task<()>>,
    _doing: Option<Task<()>>,
    _looking: Option<Task<()>>,
}

fn chooser<T: Clone + PartialEq + 'static>(
    id: impl Into<ElementId>,
    shown: String,
    options: Vec<(String, T)>,
    now: Option<T>,
    is_busy: bool,
    pick: impl Fn(T, &mut App) + Clone + 'static,
) -> AnyElement {
    let button = Button::new(id)
        .small()
        .ghost()
        .label(shown)
        .dropdown_caret(true);
    if is_busy {
        return button.disabled(true).into_any_element();
    }
    button
        .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
            let menu = menu.max_h(px(360.)).scrollable(options.len() > MANY);
            options.iter().cloned().fold(menu, |menu, (name, option)| {
                let (is_now, pick) = (now.as_ref() == Some(&option), pick.clone());
                menu.item(
                    PopupMenuItem::new(name)
                        .checked(is_now)
                        .on_click(move |_, _, cx| pick(option.clone(), cx)),
                )
            })
        })
        .into_any_element()
}

fn matches(row: &Row, typed: &str) -> bool {
    let about = format!("{} {} {}", row.name, row.about, row.from).to_lowercase();
    let typed = typed.to_lowercase();
    typed.split_whitespace().all(|word| about.contains(word))
}

fn grouped(rows: Vec<Row>) -> Vec<(String, Vec<Row>)> {
    let mut groups = Vec::<(String, Vec<Row>)>::new();
    for row in rows {
        match groups.iter_mut().find(|(from, _)| *from == row.from) {
            Some((_, rows)) => rows.push(row),
            None => groups.push((row.from.clone(), vec![row])),
        }
    }
    groups
}

impl SetupPage {
    pub fn new(hub: Entity<Hub>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder("Find in this list"));
        let known = hub.read(cx);
        let agent = known.agents().next().unwrap_or(Agent::Claude);
        let home = known.paths.home.clone();
        Self {
            place: Place {
                agent,
                folder: known.state.folder.clone().unwrap_or(home.clone()),
                account: None,
                home,
            },
            opened: None,
            session: None,
            folders: Vec::new(),
            accounts: Vec::new(),
            read: None,
            more: None,
            adding: None,
            doing: None,
            is_stale: false,
            _filtering: cx.observe(&filter, |_, _, cx| cx.notify()),
            filter,
            _session: None,
            _reading: None,
            _more: None,
            _doing: None,
            _looking: None,
            hub,
        }
    }

    pub fn show(
        &mut self,
        (place, kind, session): (Place, Kind, Option<String>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settle(place, cx);
        self.unfold(Some(kind), window, cx);
        let tabs = &self.hub.read(cx).tabs;
        let tab = session.as_ref().and_then(|id| tabs.get(id)?.upgrade());
        self._session = tab.map(|tab| cx.observe(&tab, |_, _, cx| cx.notify()));
        if self.session != session {
            (self.session, self._looking) = (session, None);
        }
        self.look_at_session(cx);
    }

    pub fn leave(&mut self) {
        (self.adding, self._looking) = (None, None);
    }

    fn agents(&self, cx: &App) -> Vec<Agent> {
        let hub = self.hub.read(cx);
        let is_in_wsl = wsl::split(&self.place.folder).is_some();
        let agents = Agent::ALL.into_iter().filter(|agent| hub.on(agent.key()));
        agents
            .filter(|agent| is_in_wsl || hub.is_installed(*agent))
            .collect()
    }

    fn look_at_session(&self, cx: &mut Context<Self>) {
        if let Some(tab) = self.tab(cx) {
            tab.update(cx, |tab, _| tab.look());
        }
    }

    fn settle(&mut self, place: Place, cx: &mut Context<Self>) {
        let is_in_wsl = wsl::split(&place.folder).is_some();
        let place = Place {
            account: place.account.filter(|_| !is_in_wsl),
            ..place
        };
        if self.place != place {
            self.place = place;
            (self.read, self.more, self._more) = (None, None, None);
            self.session = None;
            self.leave();
        }
        self.refresh(cx);
    }

    fn unfold(&mut self, kind: Option<Kind>, window: &mut Window, cx: &mut Context<Self>) {
        self.opened = kind;
        self.adding = None;
        self.filter
            .update(cx, |filter, cx| filter.set_value("", window, cx));
        cx.notify();
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.is_stale = false;
        if cfg!(test) {
            self.doing = None;
            return;
        }
        let agents = self.agents(cx);
        if !agents.contains(&self.place.agent) {
            let Some(&agent) = agents.first() else {
                (self.read, self._reading) = (None, None);
                return cx.notify();
            };
            let place = Place {
                agent,
                account: None,
                ..self.place.clone()
            };
            return self.settle(place, cx);
        }
        let hub = self.hub.read(cx);
        let home = self.place.home.clone();
        let mut folders = hub.folders();
        if !folders.contains(&self.place.folder) {
            folders.push(self.place.folder.clone());
        }
        folders.retain(|folder| *folder != home);
        let folders = folders.into_iter().map(|path| (hub.short(&path), path));
        self.folders = [("No project".to_owned(), home)]
            .into_iter()
            .chain(folders)
            .collect();
        self.look_at_session(cx);
        let accounts = claude_accounts(&self.place.home).into_iter();
        self.accounts = accounts
            .map(|account| match account.name {
                Some(name) => (name, account.config.parent().map(PathBuf::from)),
                None => ("Yours".to_owned(), None),
            })
            .collect();
        let place = self.place.clone();
        let reading = async move { setup::read(&place) };
        self._reading = Some(spawn_then(cx, reading, |this, read, cx| {
            this._reading = None;
            this.read = Some(read);
            if this._doing.is_none() {
                this.doing = None;
            }
            cx.notify();
        }));
        cx.notify();
    }

    fn browse(&mut self, cx: &mut Context<Self>) {
        let place = self.place.clone();
        let asking = async move { setup::more(&place) };
        self._more = Some(spawn_then(cx, asking, |this, more, cx| {
            this._more = None;
            this.more = Some(more);
            cx.notify();
        }));
        cx.notify();
    }

    fn work(
        &mut self,
        doing: String,
        work: impl Future<Output = Result<Option<PathBuf>, String>> + Send + 'static,
        then: impl FnOnce(&mut Self) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.doing = Some(doing);
        self._doing = Some(spawn_then(cx, work, |this, done, cx| {
            this._doing = None;
            match done {
                Ok(made) => {
                    then(this);
                    if let Some(made) = made {
                        this.hub.open(Open::File(made), cx);
                    }
                }
                Err(problem) => this.hub.fail(problem, cx),
            }
            this.is_stale = true;
            cx.notify();
        }));
        cx.notify();
    }

    fn act(&mut self, row: Row, act: Act, cx: &mut Context<Self>) {
        let (Some(kind), None) = (self.opened, &self.doing) else {
            return;
        };
        let place = self.place.clone();
        match setup::opens(&place, kind, &row, &act) {
            Some(Ok(launch)) => {
                let verb = if act == Act::SignIn { "in" } else { "out" };
                let title = format!("{}: sign {verb}", place.agent.name());
                self.hub.open(Open::Run { title, launch }, cx);
            }
            Some(Err(problem)) => self.hub.fail(problem, cx),
            None => {
                let rows = match &mut self.read {
                    Some(Ok(read)) => read.parts.iter_mut().find(|part| part.kind == kind),
                    _ => None,
                };
                let mut rows = rows.into_iter().flat_map(|part| &mut part.rows);
                if let Some(shown) = rows.find(|known| known.key == row.key) {
                    match &act {
                        Act::Switch(on) => shown.on = Some(*on),
                        Act::Choose(value) => shown.chosen = Some(value.clone()),
                        _ => {}
                    }
                }
                let (doing, installs) = (row.key.clone(), act == Act::Install);
                let work = async move { setup::act(&place, kind, &row, &act).map(|()| None) };
                let then =
                    move |this: &mut Self| this.more = this.more.take().filter(|_| !installs);
                self.work(doing, work, then, cx);
            }
        }
    }

    fn ask_first(&mut self, row: Row, act: Act, window: &mut Window, cx: &mut Context<Self>) {
        let (name, agent) = (&row.name, self.place.agent.name());
        let (title, told, ok) = match &act {
            Act::Remove => (
                "Remove it?",
                format!("{agent} forgets {name} and what was set for it."),
                "Remove",
            ),
            Act::Install => (
                "Install this plugin?",
                format!(
                    "{name} comes from {}. A plugin can run programs on this PC, so install only what you trust.",
                    row.from
                ),
                "Install",
            ),
            Act::Trust => (
                "Trust this hook?",
                format!("From now on {agent} runs it by itself: {}", row.about),
                "Trust",
            ),
            Act::SignOut => (
                "Sign out?",
                format!("{agent} signs out of {name}. You can sign in again at any time."),
                "Sign out",
            ),
            _ => return self.act(row, act, cx),
        };
        confirm(
            &cx.entity(),
            title,
            told,
            ok,
            move |this, _, cx| this.act(row.clone(), act.clone(), cx),
            window,
            cx,
        );
    }

    fn create(&mut self, file: PathBuf, cx: &mut Context<Self>) {
        if self.doing.is_some() {
            return;
        }
        let doing = file.to_string_lossy().into_owned();
        let work = async move {
            let folder = file.parent().map_or(Ok(()), fs::create_dir_all);
            folder
                .and_then(|()| fs::File::create_new(&file))
                .map_err(|problem| format!("{} could not be made: {problem}", file.display()))?;
            Ok(Some(file))
        };
        self.work(doing, work, |_| {}, cx);
    }

    fn open_form(&mut self, form: &Form, window: &mut Window, cx: &mut Context<Self>) {
        let inputs = form.fields.iter().map(|field| {
            cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(field.hint)
                    .masked(field.is_secret)
            })
        });
        let inputs = inputs.collect::<Vec<_>>();
        let entered = inputs.iter().map(|input| {
            cx.subscribe(input, |this, _, event, cx| match event {
                InputEvent::PressEnter { .. } => this.add(cx),
                _ => cx.notify(),
            })
        });
        self.adding = Some(Adding {
            _entered: entered.collect(),
            picked: form
                .fields
                .iter()
                .map(|field| {
                    let first = field.options.first();
                    first.map(|(value, _)| value.clone()).unwrap_or_default()
                })
                .collect(),
            to: form.places.first().map_or("", |(_, place)| place),
            form: form.clone(),
            inputs,
        });
        if let Some(input) = self.adding.as_ref().and_then(|adding| {
            let fields = adding.form.fields.iter().zip(&adding.inputs);
            let mut typed = fields.filter(|(field, _)| field.options.is_empty());
            typed.next().map(|(_, input)| input.clone())
        }) {
            input.update(cx, |input, cx| input.focus(window, cx));
        }
        cx.notify();
    }

    fn add(&mut self, cx: &mut Context<Self>) {
        let (Some(kind), Some(adding), None) = (self.opened, &self.adding, &self.doing) else {
            return;
        };
        if !adding.is_ready(cx) {
            return;
        }
        let place = self.place.clone();
        let parts = self.read.iter().flatten().flat_map(|read| &read.parts);
        let mut known = parts
            .filter(|part| part.kind == kind)
            .flat_map(|part| &part.forms);
        let fresh = known.find(|form| form.label == adding.form.label);
        let form = fresh.unwrap_or(&adding.form).clone();
        let (values, to) = (adding.values(cx), adding.to);
        let work = async move { setup::add(&place, kind, &form, &values, to).map(|()| None) };
        let then = |this: &mut Self| (this.adding, this.more) = (None, None);
        self.work(ADDING.to_owned(), work, then, cx);
    }

    fn tab(&self, cx: &App) -> Option<Entity<SessionTab>> {
        let tabs = &self.hub.read(cx).tabs;
        tabs.get(self.session.as_ref()?)?.upgrade()
    }

    fn in_session(row: &Row) -> String {
        match row.from.strip_prefix("Plugin ") {
            Some(plugin) => format!("plugin:{plugin}:{}", row.name),
            None => row.name.clone(),
        }
    }

    fn state_of(&self, row: &Row, rows: &[Row], cx: &App) -> Option<String> {
        let name = Self::in_session(row);
        let is_shadowed = |other: &&Row| Self::in_session(other) == name;
        let tab = self
            .tab(cx)
            .filter(|_| self.opened == Some(Kind::Servers))?;
        let mut states = tab.read(cx).servers().iter();
        let (_, state) = states.find(|(known, _)| *known == name)?;
        (rows.iter().filter(is_shadowed).count() == 1).then(|| state.clone())
    }

    fn tell_session(&mut self, verb: &str, row: &Row, cx: &mut Context<Self>) {
        let Some((id, tab)) = self.session.clone().zip(self.tab(cx)) else {
            return;
        };
        let words = format!("/mcp {verb} {}", Self::in_session(row));
        let message = Message::new(words, Vec::new());
        let sent = self.hub.update(cx, |hub, cx| hub.send_to(&id, message, cx));
        match sent {
            Ok(false) => {}
            Ok(true) => return self.hub.say("It waits until the agent is done", cx),
            Err(problem) => return self.hub.fail(problem, cx),
        }
        let tab = tab.downgrade();
        self._looking = Some(cx.spawn(async move |_, cx| {
            for wait in LOOKS_AGAIN {
                cx.background_executor().timer(wait).await;
                if tab.update(cx, |tab, _| tab.look()).is_err() {
                    return;
                }
            }
        }));
    }

    fn top(&self, cx: &mut Context<Self>) -> Div {
        let agents = self.agents(cx).into_iter();
        let agents = agents.map(|agent| (agent.name(), agent));
        let shown = match self.place.has_project() {
            true => files::name(&self.place.folder),
            false => "No project".to_owned(),
        };
        let has_accounts = self.place.agent == Agent::Claude
            && self.accounts.len() > 1
            && wsl::split(&self.place.folder).is_none();
        let account = self.accounts.iter();
        let account = { account }.find(|(_, account)| *account == self.place.account);
        let account = account.map(|(name, _)| name.clone()).unwrap_or_default();
        h_flex()
            .flex_wrap()
            .gap_2()
            .child(segments(
                &agents.collect::<Vec<_>>(),
                self.place.agent,
                cx,
                picks(cx, |this, agent, cx| {
                    let place = Place {
                        agent,
                        account: None,
                        ..this.place.clone()
                    };
                    this.settle(place, cx);
                }),
            ))
            .when(!self.folders.is_empty(), |this| {
                this.child(chooser(
                    "setup-folder",
                    shown,
                    self.folders.clone(),
                    Some(self.place.folder.clone()),
                    false,
                    picks(cx, |this, folder, cx| {
                        let place = this.place.clone();
                        this.settle(Place { folder, ..place }, cx);
                    }),
                ))
            })
            .when(has_accounts, |this| {
                this.child(chooser(
                    "setup-account",
                    format!("Account: {account}"),
                    self.accounts.clone(),
                    Some(self.place.account.clone()),
                    false,
                    picks(cx, |this, account, cx| {
                        let place = this.place.clone();
                        this.settle(Place { account, ..place }, cx);
                    }),
                ))
            })
            .child(div().flex_1())
            .child(
                tool("setup-refresh", IconName::RotateCcw, "Read it again")
                    .loading(self._reading.is_some())
                    .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
            )
    }

    fn section(
        &self,
        kind: Kind,
        part: Option<&Part>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let opened = part.filter(|_| self.opened == Some(kind));
        let is_open = opened.is_some();
        let is_single = matches!(kind, Kind::Styles | Kind::Sandbox | Kind::Account);
        let rows = part.filter(|_| !is_single).into_iter();
        let rows = rows.flat_map(|part| &part.rows);
        let count = rows.filter(|row| !row.is_missing).count();
        let mark = turned(("setup-turned", kind as usize), is_open, 13., window, cx);
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .gap_1()
                    .ml(px(-8.))
                    .child(
                        Button::new(kind.name())
                            .ghost()
                            .small()
                            .icon(mark)
                            .label(kind.name())
                            .aria_expanded(is_open)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.unfold((!is_open).then_some(kind), window, cx);
                                if this.read.is_none() {
                                    this.refresh(cx);
                                }
                            })),
                    )
                    .children((count > 0).then(|| quiet(12., count.to_string(), cx))),
            )
            .children(opened.map(|part| motion::fade("opened", self.list(part, cx).pl_4().pb_5())))
    }

    fn shown<'a>(&self, read: Option<&'a Setup>, cx: &App) -> Vec<(Kind, Option<&'a Part>)> {
        let kinds = Kind::ALL.into_iter();
        let kinds = kinds.filter(|kind| wanted::setting(kind.name(), cx));
        let Some(read) = read else {
            return kinds.map(|kind| (kind, None)).collect();
        };
        let parts = kinds.filter_map(|kind| {
            let part = read.parts.iter().find(|part| part.kind == kind)?;
            let has_some = !part.rows.is_empty() || !part.forms.is_empty() || part.has_more;
            (has_some || self.opened == Some(kind)).then_some((kind, Some(part)))
        });
        parts.collect()
    }

    fn menu(
        &self,
        row: &Row,
        is_live: bool,
        wants_sign_in: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let mut entries = Vec::new();
        let mut entry = |label: &'static str, glyph: IconName, act: Act| {
            entries.push((label, glyph, act));
        };
        for act in &row.acts {
            match act {
                Act::Update => entry("Update", IconName::RotateCcw, Act::Update),
                Act::SignIn if !wants_sign_in => entry("Sign in", IconName::Lock, Act::SignIn),
                Act::SignOut => entry("Sign out", IconName::Lock, Act::SignOut),
                Act::Remove => entry("Remove", IconName::Close, Act::Remove),
                _ => {}
            }
        }
        let file = row.file.clone();
        if entries.is_empty() && file.is_none() && !is_live {
            return None;
        }
        let (this, row) = (cx.weak_entity(), row.clone());
        let id = SharedString::from(format!("more {}", row.key));
        let button = tool(id, IconName::Ellipsis, "More");
        if self.doing.is_some() {
            return Some(button.disabled(true).into_any_element());
        }
        let menu =
            button.dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu: PopupMenu, _, _| {
                if is_live {
                    let row = row.clone();
                    menu = menu.item(menu_item(
                        &this,
                        "Connect again",
                        IconName::Plug,
                        move |this, _, cx| this.tell_session("reconnect", &row, cx),
                    ));
                }
                if let Some(file) = file.clone() {
                    menu = menu.item(match row.is_missing {
                        true => menu_item(
                            &this,
                            "Create it",
                            IconName::Plus,
                            move |this: &mut Self, _, cx| this.create(file.clone(), cx),
                        ),
                        false => menu_item(
                            &this,
                            "Open its file",
                            IconName::SquarePen,
                            move |this: &mut Self, _, cx| {
                                this.hub.open(Open::File(file.clone()), cx);
                            },
                        ),
                    });
                }
                let entries = entries.iter().cloned();
                entries.fold(menu, |menu, (label, glyph, act)| {
                    let row = row.clone();
                    menu.item(menu_item(&this, label, glyph, move |this, window, cx| {
                        this.ask_first(row.clone(), act.clone(), window, cx);
                    }))
                })
            });
        Some(menu.into_any_element())
    }

    fn row(&self, row: Row, rows: &[Row], cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let ink = ink(cx);
        let named = |what: &str| SharedString::from(format!("{what} {}", row.key));
        let is_busy = self.doing.is_some();
        let live = self.state_of(&row, rows, cx);
        let said = live.as_deref().map(standing).map(str::to_owned);
        let missing = row.is_missing.then(|| "Not there yet".to_owned());
        let state = said.or(missing).or_else(|| row.state.clone());
        let press = |label: &'static str, act: Act, cx: &mut Context<Self>| {
            let row = row.clone();
            small_button(named(label), label)
                .disabled(is_busy)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.ask_first(row.clone(), act.clone(), window, cx);
                }))
        };
        let has = |act: &Act| row.acts.contains(act);
        let is_out = self.opened == Some(Kind::Account) && !has(&Act::SignOut);
        let wants_sign_in = has(&Act::SignIn) && (is_out || live.as_deref() == Some("needs-auth"));
        let hovered = h_flex()
            .gap_1()
            .invisible()
            .group_hover("setup-row", |style| style.visible())
            .children(has(&Act::Install).then(|| press("Install", Act::Install, cx)))
            .children(self.menu(&row, live.is_some(), wants_sign_in, cx));
        let mut controls = Vec::new();
        for (label, act, is_shown) in [
            ("Trust", Act::Trust, has(&Act::Trust)),
            ("Sign in", Act::SignIn, wants_sign_in),
        ] {
            controls.extend(is_shown.then(|| press(label, act, cx).into_any_element()));
        }
        if !row.choices.is_empty() {
            let known = row.choices.iter();
            let chosen = row.chosen.clone();
            let shown = { known }.find(|(value, _)| Some(value) == chosen.as_ref());
            let shown = shown.map(|(_, name)| name.clone()).or(chosen.clone());
            let options = row.choices.iter();
            let changed = row.clone();
            controls.push(chooser(
                named("choose"),
                shown.unwrap_or_else(|| "Choose".to_owned()),
                options
                    .map(|(value, name)| (name.clone(), value.clone()))
                    .collect(),
                chosen,
                is_busy,
                picks(cx, move |this, value, cx| {
                    this.act(changed.clone(), Act::Choose(value), cx);
                }),
            ));
        }
        let is_switched = has(&Act::Switch(true));
        let on = match &live {
            Some(state) if !is_switched => Some(state != "disabled"),
            _ => row.on,
        };
        if let Some(on) = on.filter(|_| is_switched || live.is_some()) {
            let switched = row.clone();
            let switch = picks(cx, move |this, on, cx| match is_switched {
                true => this.act(switched.clone(), Act::Switch(on), cx),
                false => {
                    let verb = if on { "enable" } else { "disable" };
                    this.tell_session(verb, &switched, cx);
                }
            });
            controls.push(
                Switch::new(named("switch"))
                    .small()
                    .checked(on)
                    .disabled(is_busy)
                    .on_click(move |on, _, cx| switch(*on, cx))
                    .into_any_element(),
            );
        }
        let is_doing = self.doing.as_ref() == Some(&row.key);
        h_flex()
            .id(named("row"))
            .group("setup-row")
            .min_h(px(44.))
            .py_1()
            .gap_3()
            .border_b_1()
            .border_color(ink.outline)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(13.))
                            .when(on == Some(false), |this| this.text_color(ink.muted))
                            .child(row.name.clone()),
                    )
                    .when(!row.about.is_empty(), |this| {
                        this.child(
                            div()
                                .id(named("about"))
                                .truncate()
                                .text_size(px(12.))
                                .text_color(ink.muted)
                                .child(row.about.clone())
                                .tooltip(tip(row.about.clone())),
                        )
                    }),
            )
            .children(state.map(|state| quiet(12., state, cx).flex_shrink_0()))
            .children(is_doing.then(|| motion::working(ink.muted, cx)))
            .child(
                h_flex()
                    .flex_shrink_0()
                    .gap_1()
                    .child(hovered)
                    .children(controls),
            )
    }

    fn rows(&self, rows: Vec<Row>, known: &[Row], cx: &mut Context<Self>) -> Div {
        let left_out = rows.len().saturating_sub(MOST);
        let shown = rows.into_iter().take(MOST).collect();
        let groups = grouped(shown).into_iter().map(|(from, rows)| {
            let rows = rows.into_iter().map(|row| self.row(row, known, cx));
            let rows = rows.collect::<Vec<_>>();
            v_flex()
                .gap_1()
                .children((!from.is_empty()).then(|| heading(from, cx)))
                .child(columns("setup-rows", 480., size(px(48.), px(0.)), rows))
        });
        v_flex()
            .gap_5()
            .children(groups.collect::<Vec<_>>())
            .children((left_out > 0).then(|| {
                let words = format!("{left_out} more. Type a word to find them");
                quiet(12.5, words, cx)
            }))
    }

    fn form(&self, adding: &Adding, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let fields = adding.form.fields.iter().zip(&adding.inputs).enumerate();
        let fields = fields.map(|(at, (field, input))| {
            v_flex()
                .gap_1()
                .flex_1()
                .min_w(px(200.))
                .child(quiet(12., field.name, cx))
                .child(if field.options.is_empty() {
                    Input::new(input)
                        .small()
                        .when(field.is_secret, |this| this.mask_toggle())
                        .into_any_element()
                } else {
                    let now = adding.picked[at].clone();
                    let mut names = field.options.iter();
                    let shown = names.find(|(value, _)| *value == now);
                    let options = field.options.iter();
                    h_flex()
                        .child(chooser(
                            ("setup-pick", at),
                            shown.map(|(_, name)| name.clone()).unwrap_or_default(),
                            options
                                .map(|(value, name)| (name.clone(), value.clone()))
                                .collect(),
                            Some(now),
                            false,
                            picks(cx, move |this, value, cx| {
                                if let Some(adding) = &mut this.adding {
                                    adding.picked[at] = value;
                                }
                                cx.notify();
                            }),
                        ))
                        .into_any_element()
                })
        });
        let fields = fields.collect::<Vec<_>>();
        let places = &adding.form.places;
        let is_adding = self.doing.as_deref() == Some(ADDING);
        v_flex()
            .p_4()
            .gap_4()
            .rounded(corner(10.))
            .border_1()
            .border_color(ink.outline_strong)
            .child(h_flex().flex_wrap().items_start().gap_4().children(fields))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .when(places.len() > 1, |this| {
                        this.child(segments(
                            places,
                            adding.to,
                            cx,
                            picks(cx, |this, to, cx| {
                                if let Some(adding) = &mut this.adding {
                                    adding.to = to;
                                }
                                cx.notify();
                            }),
                        ))
                    })
                    .child(
                        h_flex()
                            .ml_auto()
                            .gap_2()
                            .child(
                                button("setup-cancel", "Cancel")
                                    .ghost()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.adding = None;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                button("setup-add", adding.form.label)
                                    .loading(is_adding)
                                    .disabled(self.doing.is_some() || !adding.is_ready(cx))
                                    .on_click(cx.listener(|this, _, _, cx| this.add(cx))),
                            ),
                    ),
            )
    }

    fn list(&self, part: &Part, cx: &mut Context<Self>) -> Div {
        let typed = self.filter.read(cx).value();
        let more = self.more.as_ref().filter(|_| part.has_more);
        let (rows, problem) = match more {
            Some(Ok(offered)) => (offered, None),
            Some(Err(problem)) => (&Vec::new(), Some(problem.clone())),
            None => (&part.rows, None),
        };
        let forms = part.forms.iter().filter(|_| self.adding.is_none());
        let forms = forms.enumerate().map(|(at, form)| {
            let opened = form.clone();
            button(("setup-form", at), form.label)
                .disabled(self.doing.is_some())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.open_form(&opened, window, cx);
                }))
        });
        let forms = forms.collect::<Vec<_>>();
        let is_browsing = more.is_some();
        let browse = part.has_more.then(|| {
            let name = match is_browsing {
                true => "Show installed",
                false => "Browse plugins",
            };
            button("setup-browse", name)
                .loading(self._more.is_some())
                .disabled(self.doing.is_some())
                .on_click(cx.listener(move |this, _, _, cx| match is_browsing {
                    true => {
                        this.more = None;
                        cx.notify();
                    }
                    false => this.browse(cx),
                }))
        });
        let can_filter = rows.len() > MANY || !typed.is_empty();
        let has_tools = !forms.is_empty() || browse.is_some() || can_filter;
        let rows = rows.iter().filter(|row| matches(row, &typed));
        let rows = rows.cloned().collect::<Vec<_>>();
        let nothing = rows.is_empty().then(|| match (problem, typed.is_empty()) {
            (Some(problem), _) => problem,
            (None, true) => "Nothing here yet".to_owned(),
            (None, false) => "Nothing here has that name".to_owned(),
        });
        v_flex()
            .gap_5()
            .when(has_tools, |this| {
                this.child(
                    h_flex()
                        .flex_wrap()
                        .gap_2()
                        .children(forms)
                        .children(browse)
                        .child(div().flex_1())
                        .when(can_filter, |this| {
                            this.child(
                                div()
                                    .w(px(240.))
                                    .child(Input::new(&self.filter).small().cleanable(true)),
                            )
                        }),
                )
            })
            .children(self.adding.as_ref().map(|adding| self.form(adding, cx)))
            .children(nothing.map(|nothing| quiet(13., nothing, cx)))
            .child(self.rows(rows, &part.rows, cx))
    }
}

impl Render for SetupPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.is_stale {
            self.refresh(cx);
        }
        let name = self.place.agent.name();
        if self.agents(cx).is_empty() {
            return quiet(13., "No agent is installed and turned on", cx);
        }
        let page = v_flex().gap_4().child(self.top(cx));
        let read = match self.read.take() {
            Some(Err(problem)) => {
                let shown = quiet(13., problem.clone(), cx);
                self.read = Some(Err(problem));
                return page.child(shown);
            }
            None if self._reading.is_some() => {
                return page.child(
                    h_flex()
                        .gap_2()
                        .child(motion::working(ink(cx).muted, cx))
                        .child(quiet(13., format!("Asking {name}"), cx)),
                );
            }
            Some(Ok(read)) => Some(read),
            None => None,
        };
        let shown = self.shown(read.as_ref(), cx).into_iter();
        let sections = shown.map(|(kind, part)| self.section(kind, part, window, cx));
        let sections = sections.collect::<Vec<_>>();
        let notes = read.iter().flat_map(|read| &read.notes);
        let notes = notes.map(|note| quiet(12.5, note.clone(), cx));
        let page = page
            .children(notes)
            .when(sections.is_empty(), |this| {
                this.child(quiet(13., format!("{name} has none of it"), cx))
            })
            .child(v_flex().gap_1().children(sections));
        self.read = read.map(Ok);
        page
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::setup::tests::row;
    use crate::ui::HubEvent;
    use crate::ui::session::tests::Told;
    use gpui_kit::TestAppContext;
    use std::cell::RefCell;
    use std::prelude::v1::test;
    use std::rc::Rc;

    #[test]
    fn rows_stay_together_by_where_they_come_from() {
        let rows = vec![
            row("gate", "You"),
            row("well", "Plugin a"),
            row("oil", "You"),
        ];
        assert!(matches(&rows[1], "plugin WELL") && !matches(&rows[1], "well gate"));
        let groups = grouped(rows).into_iter();
        let groups = groups.map(|(from, rows)| (from, rows.len()));
        assert_eq!(
            groups.collect::<Vec<_>>(),
            [("You".to_owned(), 2), ("Plugin a".to_owned(), 1)]
        );
    }

    #[gpui_kit::test]
    fn a_missing_file_is_made_only_by_a_click_and_opened(cx: &mut TestAppContext) {
        let mut told = Told::new("setup-page", cx);
        let page = told
            .cx
            .update(|window, cx| cx.new(|cx| SetupPage::new(told.hub.clone(), window, cx)));
        told.show(&page);
        let home = told
            .hub
            .read_with(told.cx, |hub, _| hub.paths.home.join("orchard"));
        let file = home.join("AGENTS.md");
        let mut missing = row("gate", "You");
        missing.file = Some(file.clone());
        missing.is_missing = true;
        missing.on = Some(true);
        missing.acts = vec![Act::Switch(true), Act::Trust, Act::Remove];
        missing.choices = vec![("a".to_owned(), "A".to_owned())];
        let parts = Kind::ALL.map(|kind| setup::Part {
            kind,
            rows: vec![missing.clone()],
            forms: Vec::new(),
            has_more: true,
        });
        let read = Setup {
            parts: parts.into(),
            notes: vec!["Not everything is shown".to_owned()],
        };
        page.update(told.cx, |page, cx| {
            page.read = Some(Ok(read));
            page.more = Some(Ok(vec![row("shears", "market")]));
            cx.notify();
        });
        for kind in Kind::ALL {
            told.cx.update(|window, cx| {
                page.update(cx, |page, cx| page.unfold(Some(kind), window, cx));
            });
            told.cx.run_until_parked();
        }
        assert!(!file.exists());

        let opened = Rc::<RefCell<Vec<_>>>::default();
        let heard = opened.clone();
        let _hearing = told.cx.update(|_, cx| {
            cx.subscribe(&told.hub, move |_, event, _| {
                if let HubEvent::Open(Open::File(path)) = event {
                    heard.borrow_mut().push(path.clone());
                }
            })
        });
        let other = home.join("GEMINI.md");
        told.cx.update(|window, cx| {
            page.update(cx, |page, cx| {
                page.open_form(&setup::tests::server_form(), window, cx);
                page.create(file.clone(), cx);
                page.create(other.clone(), cx);
            });
        });
        told.until(|_| !opened.borrow().is_empty());
        assert!(file.is_file() && opened.borrow()[..] == [file.clone()]);
        assert!(!other.exists(), "one change at a time");
        page.update(told.cx, |page, cx| {
            assert!(page.doing.is_none());
            assert!(
                page.adding.is_some(),
                "a form that is being filled in stays"
            );
            page.create(file.clone(), cx);
        });
        told.until(|cx| page.read_with(cx, |page, _| page.doing.is_none()));
        assert_eq!(opened.borrow().len(), 1);
        drop(page);
        told.end();
    }

    pub fn fill_in(
        page: &mut SetupPage,
        window: &mut Window,
        cx: &mut Context<SetupPage>,
    ) -> WeakEntity<InputState> {
        page.unfold(Some(Kind::Servers), window, cx);
        page.open_form(&setup::tests::server_form(), window, cx);
        let secret = page.adding.as_ref().unwrap().inputs.last().unwrap();
        secret.update(cx, |secret, cx| secret.set_value("plum", window, cx));
        secret.downgrade()
    }

    #[gpui_kit::test]
    fn a_change_that_ends_out_of_sight_is_read_when_the_page_comes_back(cx: &mut TestAppContext) {
        let mut told = Told::new("setup-away", cx);
        let page = told
            .cx
            .update(|window, cx| cx.new(|cx| SetupPage::new(told.hub.clone(), window, cx)));
        let secret = told
            .cx
            .update(|window, cx| page.update(cx, |page, cx| fill_in(page, window, cx)));
        page.update(told.cx, |page, cx| {
            let then = |page: &mut SetupPage| page.adding = None;
            page.work(ADDING.to_owned(), async { Ok(None) }, then, cx);
        });
        assert!(secret.upgrade().is_some());
        told.until(|cx| page.read_with(cx, |page, _| page._doing.is_none()));
        assert!(secret.upgrade().is_none(), "an added key is not kept");
        page.read_with(told.cx, |page, _| {
            assert!(page.is_stale && page.doing.is_some());
        });
        told.show(&page);
        page.update(told.cx, |page, _| {
            assert!(!page.is_stale && page.doing.is_none());
            page._looking = Some(Task::ready(()));
            page.leave();
            assert!(page._looking.is_none());
        });
        drop(page);
        told.end();
    }

    #[gpui_kit::test]
    fn a_list_shows_when_it_has_something_or_is_asked_for(cx: &mut TestAppContext) {
        let mut told = Told::new("setup-lists", cx);
        let page = told
            .cx
            .update(|window, cx| cx.new(|cx| SetupPage::new(told.hub.clone(), window, cx)));
        told.show(&page);
        let part = |kind, rows| Part {
            kind,
            rows,
            forms: Vec::new(),
            has_more: false,
        };
        let read = Setup {
            parts: vec![
                part(Kind::Servers, vec![row("gate", "You")]),
                part(Kind::Hooks, Vec::new()),
                part(Kind::Styles, vec![row("Plain", "")]),
            ],
            notes: Vec::new(),
        };
        told.cx.update(|window, cx| {
            page.update(cx, |page, cx| {
                let shown = |page: &SetupPage, cx: &App| {
                    let shown = page.shown(Some(&read), cx).into_iter();
                    shown.map(|(kind, _)| kind).collect::<Vec<_>>()
                };
                assert_eq!(page.shown(None, cx).len(), Kind::ALL.len());
                assert_eq!(shown(page, cx), [Kind::Servers, Kind::Styles]);
                page.unfold(Some(Kind::Hooks), window, cx);
                assert_eq!(shown(page, cx), [Kind::Servers, Kind::Hooks, Kind::Styles]);
                wanted::tests::search("output style", cx);
                assert_eq!(shown(page, cx), [Kind::Styles]);
            });
        });
        drop(page);
        told.end();
    }

    #[gpui_kit::test]
    fn a_form_waits_for_what_it_needs(cx: &mut TestAppContext) {
        let mut told = Told::new("setup-form", cx);
        let page = told
            .cx
            .update(|window, cx| cx.new(|cx| SetupPage::new(told.hub.clone(), window, cx)));
        told.show(&page);
        let form = setup::tests::server_form();
        told.cx.update(|window, cx| {
            page.update(cx, |page, cx| {
                page.open_form(&form, window, cx);
                let adding = page.adding.as_ref().unwrap();
                assert!(!adding.is_ready(cx));
                assert_eq!(adding.to, "user");
                let inputs = adding.inputs.clone();
                for (input, text) in inputs.iter().zip(["garden", " npx garden "]) {
                    input.update(cx, |input, cx| input.set_value(text, window, cx));
                }
                let adding = page.adding.as_ref().unwrap();
                assert!(adding.is_ready(cx));
                assert_eq!(adding.values(cx), ["garden", "npx garden", "", ""]);
            });
        });
        told.cx.run_until_parked();
        drop(page);
        told.end();
    }
}
