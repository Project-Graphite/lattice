use super::{Hub, HubEvent, Open};
use crate::agents::{Agent, launch};
use crate::beacon::Source;
use crate::custom::{self, Custom};
use crate::discord::{Discord, Shown};
use crate::docks::Area;
use crate::features::CONNECTED;
use crate::handed;
use crate::live::{Live, LiveSession};
use crate::mods::{self, Look, Manifest, Mod, Run};
use crate::remote::Remote;
use crate::terminal::Launch;
use crate::watch;
use gpui_kit::assets::IconName;
use gpui_kit::*;
use std::collections::{HashMap, HashSet};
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
        let looking = cx.background_spawn(async move { launch::installed(&home) });
        cx.spawn(async move |this, cx| {
            let installed = looking.await;
            this.update(cx, |this, cx| {
                if this.installed != installed {
                    this.installed = installed;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    pub fn is_watched_by(&self, id: &str) -> Option<bool> {
        self.remote.as_ref().map(|remote| remote.watched_by(id))
    }

    pub fn mods_folder(&self) -> PathBuf {
        self.paths.data.join("mods")
    }

    pub fn active_mods(&self) -> impl Iterator<Item = (&Mod, &Manifest)> {
        self.mods
            .iter()
            .filter_map(|found| Some((found, found.active(&self.custom().mods)?)))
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
        let mut live = std::mem::take(&mut self.live);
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
                Err(error) => fail_later(format!("Discord cannot be told: {error}"), cx),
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
        self.watcher.follow(is_wanted);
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
            fail_later(format!("The mods folder could not be made: {error}"), cx);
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
        let loading = cx.background_spawn(async move { mods::load(&folder) });
        self._mods_loading = Some(cx.spawn(async move |this, cx| {
            let found = loading.await;
            this.update(cx, |this, cx| {
                if this.mods != found {
                    this.mods = found;
                    this.follow_tables(cx);
                    cx.emit(HubEvent::Customised);
                    cx.notify();
                }
            })
            .ok();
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
            let program = mods::program(&run.program, &folder, std::env::var_os("PATH").as_deref());
            let script = program
                .extension()
                .is_some_and(|end| end == "cmd" || end == "bat");
            let program = program.to_string_lossy().into_owned();
            let mut args = run.args.clone();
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
                env: HashMap::new(),
                image_paste: b"\x16",
            };
            self.open(
                Open::Run {
                    title: title.to_owned(),
                    launch,
                },
                cx,
            );
            return;
        }
        let (run, title) = (run.clone(), title.to_owned());
        let running = cx.background_spawn(async move { mods::run_quietly(&run, &folder) });
        cx.spawn(async move |this, cx| {
            let done = running.await;
            this.update(cx, |this, cx| match done {
                Ok(output) => {
                    let first = output.lines().map(str::trim).find(|line| !line.is_empty());
                    this.say(format!("{title}: {}", first.unwrap_or("done")), cx);
                }
                Err(problem) => this.fail(format!("{title}: {problem}"), cx),
            })
            .ok();
        })
        .detach();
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

impl Hub {
    pub fn mod_items(&self, wanted: ModPart) -> Vec<Item> {
        let mut items = Vec::new();
        for (found, manifest) in self.active_mods() {
            let id = &found.id;
            let own = manifest.icon.as_deref();
            match wanted {
                ModPart::Page if self.on("web") => {
                    items.extend(manifest.pages.iter().enumerate().map(|(at, page)| {
                        item(
                            wanted.key(id, at),
                            mod_icon(page.icon.as_deref().or(own)),
                            page.title.clone(),
                            "web",
                        )
                    }));
                }
                ModPart::Panel => {
                    items.extend(manifest.panels.iter().enumerate().map(|(at, panel)| {
                        item(
                            wanted.key(id, at),
                            mod_icon(panel.icon.as_deref().or(own)),
                            panel.title.clone(),
                            "",
                        )
                    }));
                }
                ModPart::Command => {
                    items.extend(manifest.commands.iter().enumerate().map(|(at, command)| {
                        item(wanted.key(id, at), mod_icon(own), command.title.clone(), "")
                    }));
                }
                ModPart::Place => {
                    items.extend(manifest.places.iter().enumerate().map(|(at, place)| {
                        item(
                            wanted.key(id, at),
                            IconName::Folder,
                            place.title.clone(),
                            "",
                        )
                    }));
                }
                ModPart::Page => {}
            }
        }
        items
    }

    pub fn offers(&self, key: &str, space: u64) -> bool {
        let Some((found, manifest)) = ModPart::read(key)
            .and_then(|(id, ..)| self.active_mods().find(|(found, _)| found.id == id))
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
            item("debug", IconName::Bug, "Debug", "debug"),
            item("groups", IconName::Boxes, "Groups", "groups"),
        ];
        top.retain(|item| item.key != "sessions" || sessions);
        top.extend(self.mod_items(ModPart::Panel));
        top.push(item("notes", IconName::NotebookPen, "Notes", "strata"));
        top.retain(|item| self.on(item.feature));
        let keys = top
            .iter()
            .map(|item| place_of(&item.key))
            .collect::<Vec<_>>();
        custom::in_order(&keys, &self.custom().rail)
            .into_iter()
            .filter_map(|key| top.iter().find(|item| place_of(&item.key) == key).cloned())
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
        let keys = tools
            .iter()
            .map(|item| item.key.as_ref())
            .collect::<Vec<_>>();
        custom::in_order(&keys, &self.custom().rail)
            .into_iter()
            .filter_map(|key| tools.iter().find(|item| item.key == key).cloned())
            .collect()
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
        let mut panels = self.panels_in(Area::Left);
        panels.retain(|item| item.key != "notes");
        [panels, self.tools_in(Area::Left)]
    }

    fn rail_places(&self) -> Vec<String> {
        self.panels()
            .iter()
            .map(|item| place_of(&item.key).to_owned())
            .chain(self.tools().iter().map(|item| item.key.to_string()))
            .collect()
    }

    pub fn landing(&self, key: &str, onto: &str, after: bool, panel: bool) -> Option<String> {
        let places = self.rail_places();
        let shown = places.iter().map(String::as_str).collect::<Vec<_>>();
        let named = |key| if panel { place_of(key) } else { key };
        custom::landing(&shown, named(key), named(onto), after).map(str::to_owned)
    }

    fn reorder_rail(&self, key: &str, onto: Option<&str>, panel: bool) -> Vec<String> {
        let places = self.rail_places();
        let shown = places.iter().map(String::as_str).collect::<Vec<_>>();
        let named = |key| if panel { place_of(key) } else { key };
        let mut order = custom::dropped(&shown, named(key), onto.map(named));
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
        let order = self.reorder_rail(key, onto, panel);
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
        let looking = cx.background_spawn(async move { std::fs::metadata(looked) });
        cx.spawn(async move |this, cx| {
            let found = looking.await;
            this.update(cx, |this, cx| match found {
                Ok(found) if found.is_dir() => {
                    this.set_folder(path, cx);
                    this.open(Open::Folder, cx);
                }
                Ok(_) => this.open(Open::File(path), cx),
                Err(error) => this.fail(format!("{}: {error}", path.display()), cx),
            })
            .ok();
        })
        .detach();
    }
}
