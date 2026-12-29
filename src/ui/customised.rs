use super::parts::spawn_then;
use super::shared_icons::shared_icon;
use super::{Hub, HubEvent, Open, icon};
use crate::agents::{Agent, launch};
use crate::assets;
use crate::beacon::Source;
use crate::custom::{self, Custom};
use crate::discord::{Discord, Shown};
use crate::docks::{Area, End};
use crate::features::CONNECTED;
use crate::handed;
use crate::installing::SignIn;
use crate::live::{Live, LiveSession};
use crate::mods::{self, Look, Manifest, Mod, Run};
use crate::remote::Remote;
use crate::settings::Icons;
use crate::shared_mods::{self, Brought, Key, Part, Widget};
use crate::terminal::Launch;
use crate::theme;
use crate::watch;
use gpui_kit::assets::IconName;
use gpui_kit::component::Icon;
use gpui_kit::*;
use std::collections::HashSet;
use std::mem;
use std::path::PathBuf;
use std::sync::LazyLock;

static STANDARD: LazyLock<Custom> = LazyLock::new(Custom::default);

impl Hub {
    pub fn custom(&self) -> &Custom {
        if self.plain {
            &STANDARD
        } else {
            &self.settings.custom
        }
    }

    pub fn on(&self, feature: &str) -> bool {
        self.custom().on(feature)
    }

    pub fn agents(&self) -> impl Iterator<Item = Agent> {
        self.installed
            .iter()
            .copied()
            .filter(|agent| self.on(agent.key()))
    }

    pub fn connects(&self) -> bool {
        self.on("beacon") && self.settings.beacon_inside
    }

    pub fn has_no_agent(&self) -> bool {
        self.lacks_an_agent() && self.agents().next().is_none()
    }

    pub fn lacks_an_agent(&self) -> bool {
        Agent::ALL
            .iter()
            .any(|agent| self.on(agent.key()) && !self.installed.contains(agent))
    }

    pub fn is_installed(&self, agent: Agent) -> bool {
        self.installed.contains(&agent)
    }

    pub fn look_for_agents(&mut self, cx: &mut Context<Self>) {
        let home = self.paths.home.clone();
        let looking = async move { launch::programs(&home) };
        spawn_then(cx, looking, |this, programs, cx| {
            let installed = launch::installed(&programs);
            let before = mem::replace(&mut this.programs, programs);
            if this.programs != before || this.installed != installed {
                this.installed = installed;
                cx.notify();
            }
            for (agent, before) in Agent::ALL.into_iter().zip(before) {
                let at = agent as usize;
                if this.programs[at] != before {
                    (this.signed[at], this.asking[at]) = (None, None);
                    this.ask_sign_in(agent, cx);
                } else if this.signed[at] == Some(SignIn::Out) {
                    this.ask_sign_in(agent, cx);
                }
            }
            this.connect.update(cx, |connect, cx| connect.read(cx));
        })
        .detach();
    }

    pub fn is_watched_by(&self, id: &str) -> Option<bool> {
        self.remote.as_ref().map(|remote| remote.watched_by(id))
    }

    pub fn let_go_of_gone(&self) {
        if let Some(remote) = &self.remote {
            remote.let_go_of_gone();
        }
    }

    pub fn mods_folder(&self) -> PathBuf {
        self.paths.data.join("mods")
    }

    pub fn active_mods(&self) -> impl Iterator<Item = (&Mod, &Manifest)> {
        self.mods
            .iter()
            .filter_map(|found| Some((found, found.active(&self.custom().mods)?)))
            .chain(self.brought.iter().filter_map(|brought| {
                let part = brought.part.as_ref()?;
                Some((part, part.manifest.as_ref().ok()?))
            }))
    }

    pub fn follow_shared_mods(&mut self, cx: &mut Context<Self>) {
        if let Ok(place) = graphite_mods::root()
            && !self.plain
        {
            self.shared
                .update(cx, |shared, cx| shared.follow(place, cx));
        }
    }

    fn brought(&self, mod_id: &str) -> Option<&Brought> {
        self.brought.iter().find(|brought| brought.id == mod_id)
    }

    pub fn shared_widget(&self, mod_id: &str, id: &str) -> Option<&Widget> {
        let mut widgets = self.brought(mod_id)?.widgets.iter();
        widgets.find(|widget| widget.id == id)
    }

    pub fn shared_icon_of(&self, mod_id: &str, id: &str) -> IconName {
        let own = self.shared_widget(mod_id, id).map(|widget| &widget.icon);
        let brought = self.brought(mod_id).map(|brought| &brought.icon);
        let name = own.filter(|own| !own.is_empty()).or(brought);
        shared_icon(name.map_or("", String::as_str))
    }

    pub fn shared_keys(&self, mod_id: &str) -> &[Key] {
        self.brought(mod_id)
            .map_or(&[], |brought| brought.keys.as_slice())
    }

    pub fn shared_shortcuts(&self) -> impl Iterator<Item = (SharedString, SharedString)> {
        self.brought.iter().flat_map(|brought| {
            brought.keys.iter().map(|key| {
                (
                    Part::Key.key(&brought.id, &key.id).into(),
                    key.title.clone().into(),
                )
            })
        })
    }

    pub(super) fn bring(&mut self, brought: Vec<Brought>, cx: &mut Context<Self>) {
        self.brought = brought;
        self.follow_tables(cx);
        cx.emit(HubEvent::Customised);
        cx.notify();
    }

    pub fn look(&self) -> Look {
        let mut look = Look::default();
        for (_, manifest) in self.active_mods() {
            let next = &manifest.look;
            look.dark.extend(next.dark.clone());
            look.light.extend(next.light.clone());
            look.size = next.size.or(look.size);
            look.compact = next.compact.or(look.compact);
            look.radius = next.radius.or(look.radius);
            look.hide.extend(next.hide.iter().cloned());
        }
        let own = &self.settings;
        theme::tint(&mut look, own.accent);
        theme::colour_yours(&mut look, own.your_messages, own.your_words);
        look.own = own.own_theme;
        look.compact = own.compact.then_some(true).or(look.compact);
        look.radius = theme::radius_of(own.corners).or(look.radius);
        look.code_font.clone_from(&own.code_font);
        look
    }

    pub fn change_custom(&mut self, change: impl FnOnce(&mut Custom), cx: &mut Context<Self>) {
        self.change_settings(|settings| change(&mut settings.custom), cx);
    }

    pub fn switch_feature(&mut self, id: &str, on: bool, cx: &mut Context<Self>) {
        self.change_settings(
            |settings| {
                settings.custom.switch(id, on);
                if id == "beacon" {
                    settings.beacon_inside = on;
                }
            },
            cx,
        );
    }

    pub(super) fn keep_what_is_on(&self, live: &mut Live) {
        let off = |session: &LiveSession| session.agent.is_some_and(|agent| !self.on(agent.key()));
        let gone = live
            .sessions
            .iter()
            .chain(&live.hidden)
            .filter(|session| off(session))
            .filter_map(|session| Some(session.beacon.as_ref()?.key.clone()))
            .collect::<HashSet<_>>();
        let deleted = |session: &LiveSession| self.state.deleted.contains(&session.id);
        live.sessions
            .retain(|session| !off(session) && !deleted(session));
        live.hidden.retain(|session| !deleted(session));
        if !self.on("beacon") {
            live.source = Source::Files;
            live.app_open = false;
            live.config = None;
            live.requests.clear();
            for session in &mut live.sessions {
                session.beacon = None;
                if let Some(inside) = &mut session.wsl {
                    inside.needs = None;
                }
            }
        }
        live.requests
            .retain(|request| !gone.contains(&request.session_id));
        if live
            .limits
            .as_ref()
            .is_some_and(|limits| !self.on("usage") || !self.on(limits.agent.key()))
        {
            live.limits = None;
        }
    }

    pub(super) fn apply_custom(&mut self, cx: &mut Context<Self>) {
        let agents_changed = self.left.set(|agent| !self.custom().on(agent.key()));
        self.host.listen(self.on("beacon"));
        self.host
            .want(self.on("beacon") && self.settings.beacon_inside);
        let mut live = mem::take(&mut self.live);
        self.keep_what_is_on(&mut live);
        self.live = live;
        if let Some(inside) = self.in_wsl.clone() {
            self.hear_from_wsl(inside, cx);
        }
        if agents_changed {
            self.index
                .sessions
                .retain(|session| !self.left.out(session.agent));
            self.index.usage.retain(|row| !self.left.out(row.agent));
            self.index
                .limits
                .retain(|limits| !self.left.out(limits.agent));
            self.indexer.refresh();
        }
        self.watcher.wake();
        self.follow_tables(cx);
        self.pipe(cx);
        self.show_on_discord(cx);
    }

    pub(super) fn shown_on_discord(&self) -> Option<Shown> {
        let today = self.index.usage.iter();
        let today = today.filter(|row| row.day == self.index.today);
        Shown::new(
            &self.settings.discord,
            &self.live,
            self.state.folder.as_deref(),
            today.map(|row| row.usage.total()).sum(),
            self.opened_ms,
        )
    }

    pub(super) fn show_on_discord(&mut self, cx: &mut Context<Self>) {
        if !self.on("discord") {
            self.discord = None;
            self.on_discord = false;
            return;
        }
        let shown = self.shown_on_discord();
        if self.discord.is_none() {
            match Discord::start() {
                Ok((discord, connected)) => {
                    let following = cx.spawn(async move |this, cx| {
                        loop {
                            let now = connected.receive().await.pop_back();
                            let told = this.update(cx, |this, cx| {
                                this.on_discord = now == Some(true);
                                cx.notify();
                            });
                            if told.is_err() {
                                break;
                            }
                        }
                    });
                    self.discord = Some((discord, following));
                }
                Err(error) => fail_later(format!("Couldn't update Discord: {error}"), cx),
            }
        }
        if let Some((discord, _)) = &mut self.discord {
            discord.show(shown);
        }
    }

    pub(super) fn pipe(&mut self, cx: &mut Context<Self>) {
        let mut off = CONNECTED.map(str::to_owned).to_vec();
        off.retain(|id| !self.on(id));
        let is_wanted = off.len() < CONNECTED.len();
        self.watcher.follow(is_wanted || self.settings.keep_awake);
        if !is_wanted {
            self.held.clear();
            self.remote = None;
            self._asks = None;
            return;
        }
        if let Some(remote) = &self.remote {
            remote.refuse(off);
            return;
        }
        match Remote::start(&self.paths.data, off) {
            Ok((remote, asked)) => {
                self.remote = Some(remote);
                self._asks = Some(cx.spawn(async move |this, cx| {
                    loop {
                        for (ask, reply) in asked.receive().await {
                            if !reply.begin() {
                                continue;
                            }
                            let Ok(answer) = this.update(cx, |this, cx| this.answer(ask, cx))
                            else {
                                return;
                            };
                            let _ = reply.send(answer);
                        }
                    }
                }));
            }
            Err(error) => fail_later(format!("Other apps cannot reach Lattice: {error}"), cx),
        }
    }

    pub fn follow_handed(&mut self, cx: &mut Context<Self>) {
        let data = self.paths.data.clone();
        let folder = handed::folder(&data);
        if let Err(error) = std::fs::create_dir_all(&folder) {
            fail_later(format!("{}: {error}", folder.display()), cx);
            return;
        }
        let left = watch::folder(&folder);
        self._handed = Some(cx.spawn(async move |this, cx| {
            loop {
                let data = data.clone();
                let taking = cx.background_spawn(async move { handed::take(&data) });
                for handed in taking.await {
                    let open = if let Some(id) = handed.session {
                        Open::Session(id)
                    } else if handed.folder {
                        Open::Workspace(handed.path)
                    } else {
                        Open::Handed(handed)
                    };
                    if this.update(cx, |this, cx| this.open(open, cx)).is_err() {
                        return;
                    }
                }
                left.changes.receive().await;
            }
        }));
    }

    pub(super) fn watch_mods(&mut self, cx: &mut Context<Self>) {
        let folder = self.mods_folder();
        if let Err(error) = std::fs::create_dir_all(&folder) {
            fail_later(format!("Couldn't create mods folder: {error}"), cx);
            return;
        }
        self.reload_mods(cx);
        if self.plain {
            return;
        }
        let changed = watch::folder(&folder);
        self._mods_watch = Some(cx.spawn(async move |this, cx| {
            loop {
                changed.changes.receive().await;
                if this.update(cx, |this, cx| this.reload_mods(cx)).is_err() {
                    break;
                }
            }
        }));
    }

    pub fn reload_mods(&mut self, cx: &mut Context<Self>) {
        let folder = self.mods_folder();
        let loading = async move { mods::load(&folder) };
        self._mods_loading = Some(spawn_then(cx, loading, |this, found, cx| {
            if this.mods != found {
                this.mods = found;
                this.follow_tables(cx);
                cx.emit(HubEvent::Customised);
                cx.notify();
            }
        }));
    }

    pub fn run_mod(
        &mut self,
        run: &Run,
        title: &str,
        quietly: bool,
        own: PathBuf,
        cx: &mut Context<Self>,
    ) {
        let folder = mods::working_folder(run, &own, self.folder(cx).as_deref(), &self.paths.home);
        if !quietly {
            return self.run_in_terminal(title, &run.program, run.args.clone(), folder, cx);
        }
        let (run, title) = (run.clone(), title.to_owned());
        let running = async move { mods::run_quietly(&run, &folder) };
        spawn_then(cx, running, move |this, done, cx| match done {
            Ok(output) => {
                let first = output.lines().map(str::trim).find(|line| !line.is_empty());
                this.say(format!("{title}: {}", first.unwrap_or("done")), cx);
            }
            Err(problem) => this.fail(format!("{title}: {problem}"), cx),
        })
        .detach();
    }

    pub fn run_in_terminal(
        &mut self,
        title: &str,
        program: &str,
        mut args: Vec<String>,
        folder: PathBuf,
        cx: &mut Context<Self>,
    ) {
        let program = mods::program(program, &folder, std::env::var_os("PATH").as_deref());
        let script = program
            .extension()
            .is_some_and(|end| end == "cmd" || end == "bat");
        let program = program.to_string_lossy().into_owned();
        let program = if script {
            args.splice(0..0, ["/c".to_owned(), program]);
            "cmd.exe".to_owned()
        } else {
            program
        };
        let launch = Launch {
            program,
            args,
            cwd: Some(folder),
            image_paste: b"\x16",
            ..Launch::default()
        };
        self.open(
            Open::Run {
                title: title.to_owned(),
                launch,
            },
            cx,
        );
    }
}

fn fail_later(problem: String, cx: &mut Context<Hub>) {
    cx.spawn(async move |this, cx| {
        this.update(cx, |this, cx| this.fail(problem, cx)).ok();
    })
    .detach();
}

#[derive(Clone)]
pub struct Item {
    pub key: SharedString,
    pub icon: IconName,
    pub title: SharedString,
    pub feature: &'static str,
}

pub fn mod_icon(name: Option<&str>) -> IconName {
    match name {
        Some("bell") => IconName::Bell,
        Some("book") => IconName::BookOpen,
        Some("bookmark") => IconName::Bookmark,
        Some("file") => IconName::File,
        Some("folder") => IconName::Folder,
        Some("gauge") => IconName::Gauge,
        Some("globe") => IconName::Globe,
        Some("list") => IconName::List,
        Some("package") => IconName::Package,
        Some("pull-request") => IconName::GitPullRequest,
        Some("sparkles") => IconName::Sparkles,
        Some("star") => IconName::Star,
        Some("table") => IconName::Table,
        Some("terminal") => IconName::SquareTerminal,
        Some("zap") => IconName::Zap,
        _ => IconName::Puzzle,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ModPart {
    Page,
    Command,
    Panel,
    Place,
}

impl ModPart {
    const ALL: [(Self, &'static str); 4] = [
        (Self::Page, "page"),
        (Self::Command, "command"),
        (Self::Panel, "panel"),
        (Self::Place, "place"),
    ];

    pub fn key(self, id: &str, at: usize) -> SharedString {
        let part = Self::ALL.iter().find(|(part, _)| *part == self);
        format!("{id}/{}/{at}", part.map_or("page", |(_, name)| name)).into()
    }

    pub fn read(key: &str) -> Option<(&str, Self, usize)> {
        let mut parts = key.rsplitn(3, '/');
        let at = parts.next()?.parse().ok()?;
        let name = parts.next()?;
        let part = Self::ALL.iter().find(|(_, known)| *known == name)?.0;
        Some((parts.next()?, part, at))
    }
}

fn place_of(panel: &str) -> &str {
    if panel == "notes" {
        "notes-panel"
    } else {
        panel
    }
}

fn item(
    key: impl Into<SharedString>,
    icon: IconName,
    title: impl Into<SharedString>,
    feature: &'static str,
) -> Item {
    Item {
        key: key.into(),
        icon,
        title: title.into(),
        feature,
    }
}

pub fn customise() -> Item {
    item("customise", IconName::Blocks, "Customise", "")
}

impl Hub {
    pub fn bar_icon(&self, name: IconName, size: f32) -> Icon {
        let drawn = icon(name, size);
        match self.settings.icons {
            Icons::Lucide => drawn,
            Icons::Material => match assets::material(&name.path()) {
                Some(path) => drawn.path(path),
                None => drawn,
            },
        }
    }

    pub fn mod_items(&self, wanted: ModPart) -> Vec<Item> {
        let mut items = Vec::new();
        for (found, manifest) in self.active_mods() {
            let own = manifest.icon.as_deref();
            let mut add = |at, icon, title: &String, feature| {
                items.push(item(
                    wanted.key(&found.id, at),
                    icon,
                    title.clone(),
                    feature,
                ));
            };
            match wanted {
                ModPart::Page if !self.on("web") => {}
                ModPart::Page => {
                    for (at, page) in manifest.pages.iter().enumerate() {
                        add(
                            at,
                            mod_icon(page.icon.as_deref().or(own)),
                            &page.title,
                            "web",
                        );
                    }
                }
                ModPart::Panel => {
                    for (at, panel) in manifest.panels.iter().enumerate() {
                        add(
                            at,
                            mod_icon(panel.icon.as_deref().or(own)),
                            &panel.title,
                            "",
                        );
                    }
                }
                ModPart::Command => {
                    for (at, command) in manifest.commands.iter().enumerate() {
                        add(at, mod_icon(own), &command.title, "");
                    }
                }
                ModPart::Place => {
                    for (at, place) in manifest.places.iter().enumerate() {
                        add(at, IconName::Folder, &place.title, "");
                    }
                }
            }
        }
        for brought in &self.brought {
            let mut add = |part: Part, id: &str, own: &str, title: &String| {
                let name = Some(own).filter(|own| !own.is_empty());
                items.push(item(
                    part.key(&brought.id, id),
                    shared_icon(name.unwrap_or(&brought.icon)),
                    title.clone(),
                    "",
                ));
            };
            match wanted {
                ModPart::Command => {
                    for key in &brought.keys {
                        add(Part::Key, &key.id, &key.icon, &key.title);
                    }
                }
                ModPart::Panel => {
                    for widget in &brought.widgets {
                        add(Part::Widget, &widget.id, &widget.icon, &widget.name);
                    }
                }
                ModPart::Page | ModPart::Place => {}
            }
        }
        items
    }

    pub fn offers(&self, key: &str, space: u64) -> bool {
        let own = ModPart::read(key).map(|(id, ..)| id.to_owned());
        let id = own.or_else(|| Some(shared_mods::key(Part::read(key)?.0)));
        let Some((found, manifest)) =
            id.and_then(|id| self.active_mods().find(|(found, _)| found.id == id))
        else {
            return true;
        };
        let root = self.sight(space).root();
        manifest.only_in.is_empty()
            || manifest.only_in.iter().any(|path| {
                let wanted = mods::resolve(path, &found.folder, &self.paths.home);
                root.is_some_and(|root| {
                    root.folders
                        .iter()
                        .any(|folder| folder.starts_with(&wanted) || wanted.starts_with(folder))
                })
            })
    }

    pub fn hides(&self, part: &str) -> bool {
        self.active_mods()
            .any(|(_, manifest)| manifest.look.hide.iter().any(|hidden| hidden == part))
    }

    pub fn panels(&self) -> Vec<Item> {
        let sessions = Agent::ALL.iter().any(|agent| self.on(agent.key()));
        let mut top = vec![
            item("sessions", IconName::MessageSquareText, "Sessions", ""),
            item("files", IconName::FolderTree, "Files", "files"),
            item("search", IconName::Search, "Search", "files"),
            item("git", IconName::GitBranch, "Git", "git"),
            item("scripts", IconName::Play, "Scripts", "scripts"),
            item("groups", IconName::Boxes, "Groups", "groups"),
        ];
        top.retain(|item| item.key != "sessions" || sessions);
        top.extend(self.mod_items(ModPart::Panel));
        top.push(item("notes", IconName::NotebookPen, "Notes", "strata"));
        top.retain(|item| self.on(item.feature));
        self.in_rail_order(&top, place_of)
    }

    fn in_rail_order(&self, items: &[Item], place: fn(&str) -> &str) -> Vec<Item> {
        let keys = items
            .iter()
            .map(|item| place(&item.key))
            .collect::<Vec<_>>();
        custom::in_order(&keys, &self.custom().rail)
            .into_iter()
            .filter_map(|key| items.iter().find(|item| place(&item.key) == key).cloned())
            .collect()
    }

    pub fn panels_in(&self, area: Area) -> Vec<Item> {
        let mut panels = self.panels();
        panels.retain(|item| self.custom().area(&item.key) == area);
        panels
    }

    pub fn tools(&self) -> Vec<Item> {
        let mut tools = vec![
            item("web", IconName::Globe, "New web tab", "web"),
            item("strata", IconName::Layers, "Strata", "strata"),
            item("notes", IconName::NotebookPen, "Notes", "strata"),
            item("table", IconName::Users, "Round table", "table"),
            item("usage", IconName::ChartColumn, "Usage", "usage"),
        ];
        tools.extend(self.mod_items(ModPart::Page));
        tools.retain(|item| self.on(item.feature));
        self.in_rail_order(&tools, |key| key)
    }

    pub fn tools_in(&self, area: Area) -> Vec<Item> {
        let mut tools = self.tools();
        tools.retain(|item| {
            let at = self.custom().area(&item.key);
            if item.key == "notes" {
                area == Area::Left && at != Area::Hidden
            } else {
                at == area
            }
        });
        tools
    }

    pub fn rail(&self) -> [Vec<Item>; 2] {
        let mut items = self.panels_in(Area::Left);
        items.retain(|item| item.key != "notes");
        items.extend(self.tools_in(Area::Left));
        items.extend(Some(customise()).filter(|item| self.custom().area(&item.key) == Area::Left));
        self.in_rail_order(&items, |key| key)
            .into_iter()
            .partition::<Vec<_>, _>(|item| self.end_of(&item.key) == End::Top)
            .into()
    }

    pub fn end_of(&self, key: &str) -> End {
        let is_panel = || key != "notes" && self.panels().iter().any(|panel| panel.key == key);
        self.custom()
            .ends
            .get(key)
            .copied()
            .unwrap_or_else(|| if is_panel() { End::Top } else { End::Bottom })
    }

    pub fn put_at(&mut self, key: &str, end: End, cx: &mut Context<Self>) {
        if self.end_of(key) != end {
            self.change_custom(
                |custom| {
                    custom.ends.insert(key.to_owned(), end);
                },
                cx,
            );
        }
    }

    pub fn icons(&self) -> Vec<Item> {
        let mut icons = self.panels();
        let tools = self.tools().into_iter().chain([customise()]);
        icons.extend(tools.filter(|tool| tool.key != "notes"));
        icons
    }

    pub fn settle(
        &mut self,
        (key, is_icon): (&str, bool),
        area: Area,
        end: End,
        onto: Option<(&str, bool)>,
        cx: &mut Context<Self>,
    ) -> (bool, Area) {
        let is_panel = self.panels().iter().any(|panel| panel.key == key);
        let on_the_bar = area == Area::Left;
        let panel = is_panel && !(key == "notes" && is_icon && on_the_bar);
        let area = if is_panel && !panel {
            self.custom().area(key)
        } else {
            area
        };
        if on_the_bar {
            self.put_at(key, end, cx);
        }
        let named = if panel { place_of(key) } else { key };
        let beside = onto.and_then(|(onto, after)| {
            let onto = match onto {
                _ if onto == key => named,
                _ if on_the_bar => onto,
                _ => place_of(onto),
            };
            let places = self.rail_places();
            let shown = places.iter().map(String::as_str).collect::<Vec<_>>();
            custom::landing(&shown, named, onto, after).map(str::to_owned)
        });
        self.put_beside(key, named, area, beside.as_deref(), cx);
        (panel, area)
    }

    fn rail_places(&self) -> Vec<String> {
        let (panels, tools, own) = (self.panels(), self.tools(), customise());
        let standard = panels
            .iter()
            .map(|item| place_of(&item.key))
            .chain(tools.iter().chain([&own]).map(|item| item.key.as_ref()))
            .collect::<Vec<_>>();
        custom::in_order(&standard, &self.custom().rail)
            .into_iter()
            .map(str::to_owned)
            .collect()
    }

    fn reorder_rail(&self, place: &str, onto: Option<&str>) -> Vec<String> {
        let places = self.rail_places();
        let shown = places.iter().map(String::as_str).collect::<Vec<_>>();
        let mut order = custom::dropped(&shown, place, onto);
        let away = self
            .settings
            .custom
            .rail
            .iter()
            .filter(|key| !order.contains(key))
            .cloned()
            .collect::<Vec<_>>();
        order.extend(away);
        order
    }

    pub fn reset_arrangement(&mut self, cx: &mut Context<Self>) {
        self.change_custom(
            |custom| {
                custom.rail.clear();
                custom.areas.clear();
                custom.ends.clear();
            },
            cx,
        );
    }

    pub fn arrange(
        &mut self,
        key: &str,
        panel: bool,
        area: Area,
        onto: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let named = |key| if panel { place_of(key) } else { key };
        self.put_beside(key, named(key), area, onto.map(named), cx);
    }

    fn put_beside(
        &mut self,
        key: &str,
        place: &str,
        area: Area,
        onto: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        let order = self.reorder_rail(place, onto);
        let key = key.to_owned();
        self.change_custom(
            |custom| {
                custom.rail = order;
                if area == Area::standard(&key) {
                    custom.areas.remove(&key);
                } else {
                    custom.areas.insert(key, area);
                }
            },
            cx,
        );
    }

    pub fn run_item(&mut self, key: &str, cx: &mut Context<Self>) {
        if let Some((mod_id, Part::Key, id)) = Part::read(key) {
            self.shared
                .update(cx, |shared, cx| shared.press_key(mod_id, id, cx));
            return;
        }
        let Some((id, part, at)) = ModPart::read(key) else {
            return;
        };
        let Some((found, manifest)) = self.active_mods().find(|(found, _)| found.id == id) else {
            return;
        };
        let own = found.folder.clone();
        match part {
            ModPart::Page => {
                if let Some(page) = manifest.pages.get(at) {
                    let url = page.url.clone();
                    self.open(Open::Page(url), cx);
                }
            }
            ModPart::Command => {
                if let Some(command) = manifest.commands.get(at).cloned() {
                    self.run_mod(&command.run, &command.title, command.quietly, own, cx);
                }
            }
            ModPart::Place => {
                if let Some(place) = manifest.places.get(at) {
                    let path = mods::resolve(&place.path, &own, &self.paths.home);
                    self.open_path(path, cx);
                }
            }
            ModPart::Panel => {}
        }
    }

    pub fn open_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let looked = path.clone();
        let looking = async move { std::fs::metadata(looked) };
        spawn_then(cx, looking, move |this, found, cx| match found {
            Ok(found) if found.is_dir() => {
                this.set_folder(path, cx);
                this.open(Open::Folder, cx);
            }
            Ok(_) => this.open(Open::File(path), cx),
            Err(error) => this.fail(format!("{}: {error}", path.display()), cx),
        })
        .detach();
    }
}
