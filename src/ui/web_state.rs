mod marks;

use super::parts::HubExt;
use super::viewer::media::picture;
use super::{Hub, HubEvent};
use crate::browsers::{self, Installed, Saved};
use crate::engine::TAKES_EXTENSIONS;
use crate::extensions::{self, Extension, Kept};
use crate::{pictures, settings};
use gpui_kit::*;
use marks::Marks;
#[cfg(test)]
pub use marks::read as read_marks;
use std::collections::{BTreeSet, HashMap};
use std::io::Read;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

const ICON_LIMIT: u64 = 256 * 1024;

#[derive(Clone)]
pub struct Browser {
    pub installed: Installed,
    pub icon: Option<Arc<Image>>,
}

#[derive(Clone)]
pub struct Addon {
    pub extension: Extension,
    pub icon: Option<Arc<Image>>,
}

impl From<Extension> for Addon {
    fn from(extension: Extension) -> Self {
        Self {
            icon: extension
                .icon
                .as_ref()
                .and_then(|icon| std::fs::read(icon).ok())
                .and_then(picture),
            extension,
        }
    }
}

pub struct Browsing {
    hub: Entity<Hub>,
    pub found: Vec<(PathBuf, Addon)>,
    pub addons: Vec<Addon>,
    pub unfitted: Option<Kept>,
    fitted: Option<BTreeSet<PathBuf>>,
    is_fitting: bool,
    pub browsers: Vec<Browser>,
    pub is_ready: bool,
    from: BTreeSet<PathBuf>,
    chosen: Vec<Saved>,
    pub visits: Vec<Saved>,
    pub marks: Marks,
    icons: HashMap<String, Arc<Image>>,
    asked: BTreeSet<String>,
    _settings: Subscription,
    _quit: Subscription,
}

pub struct Shared(Entity<Browsing>);

impl Global for Shared {}

pub fn browsing(hub: &Entity<Hub>, cx: &mut App) -> Entity<Browsing> {
    if !cx.has_global::<Shared>() {
        let shared = cx.new(|cx| Browsing::new(hub.clone(), cx));
        cx.set_global(Shared(shared));
    }
    cx.global::<Shared>().0.clone()
}

fn download_icon(address: &str) -> Option<Vec<u8>> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(8)))
        .build()
        .into();
    let mut bytes = Vec::new();
    agent
        .get(address)
        .call()
        .ok()?
        .into_body()
        .into_reader()
        .take(ICON_LIMIT)
        .read_to_end(&mut bytes)
        .ok()?;
    Some(bytes)
}

impl Browsing {
    fn new(hub: Entity<Hub>, cx: &mut Context<Self>) -> Self {
        let data = hub.read(cx).paths.data.clone();
        let visits = data.join("visits.json");
        let loading = cx.background_spawn(async move {
            let kept = marks::read(&data);
            let cleared = browsers::clear_copies(&data);
            let browsers = browsers::installed()
                .into_iter()
                .map(|installed| Browser {
                    icon: pictures::program_icon(&installed.program).and_then(picture),
                    installed,
                })
                .collect::<Vec<_>>();
            let visits = settings::load::<Vec<Saved>>(&visits);
            (browsers, visits, cleared, kept)
        });
        cx.spawn(async move |this, cx| {
            let (browsers, visits, cleared, kept) = loading.await;
            this.update(cx, |this, cx| {
                this.browsers = browsers;
                this.is_ready = true;
                if let Err(problem) = cleared {
                    this.hub.fail(problem, cx);
                }
                match visits {
                    Ok(visits) => this.visits = visits,
                    Err(error) => this
                        .hub
                        .fail(format!("Couldn't read browsing history: {error}"), cx),
                }
                this.take_marks(kept, cx);
                cx.notify();
            })
        })
        .detach();
        let mut this = Self {
            _settings: cx.subscribe(&hub, |this, _, event, cx| {
                if matches!(event, HubEvent::SettingsChanged) {
                    this.read_chosen(cx);
                    this.keep_extensions(cx);
                }
            }),
            _quit: cx.on_app_quit(|this, cx| {
                this.save_last_marks(cx);
                async {}
            }),
            hub,
            found: Vec::new(),
            addons: Vec::new(),
            unfitted: None,
            fitted: None,
            is_fitting: false,
            browsers: Vec::new(),
            is_ready: false,
            from: BTreeSet::new(),
            chosen: Vec::new(),
            visits: Vec::new(),
            marks: Marks::default(),
            icons: HashMap::new(),
            asked: BTreeSet::new(),
        };
        this.read_chosen(cx);
        this.keep_extensions(cx);
        this
    }

    pub fn find_extensions(&mut self, cx: &mut Context<Self>) {
        let finding = cx.background_spawn(async {
            let browsers = browsers::installed();
            extensions::installed(browsers.iter().flat_map(|browser| {
                browser.profiles.iter().filter_map(|profile| {
                    browsers::profile_folder(&browser.program, &profile.folder)
                })
            }))
            .into_iter()
            .map(|(source, extension)| (source, extension.into()))
            .collect()
        });
        cx.spawn(async move |this, cx| {
            let found = finding.await;
            this.update(cx, |this, cx| {
                this.found = found;
                cx.notify();
            })
        })
        .detach();
    }

    fn keep_extensions(&mut self, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        let wanted = hub.settings.extensions.clone();
        if !TAKES_EXTENSIONS || self.is_fitting || self.fitted.as_ref() == Some(&wanted) {
            return;
        }
        let folder = hub.paths.data.join("extensions");
        self.is_fitting = true;
        self.fitted = Some(wanted.clone());
        let keeping = cx.background_spawn(async move {
            let (kept, problem) = extensions::keep(&wanted, &folder);
            let addons = kept.on.iter().cloned().map(Addon::from).collect();
            (kept, addons, problem)
        });
        cx.spawn(async move |this, cx| {
            let (kept, addons, problem) = keeping.await;
            this.update(cx, |this, cx| {
                this.is_fitting = false;
                this.addons = addons;
                this.unfitted = (kept != Kept::default()).then_some(kept);
                if let Some(problem) = problem {
                    this.hub.fail(problem, cx);
                }
                this.keep_extensions(cx);
                cx.notify();
            })
        })
        .detach();
    }

    pub fn forget_extensions(&self, off: Vec<String>, cx: &mut Context<Self>) {
        let folder = self.hub.read(cx).paths.data.join("extensions");
        self.hub.update(cx, |hub, cx| {
            hub.in_background(
                move || {
                    extensions::forget(&off, &folder)
                        .map_err(|error| format!("Couldn't delete extension: {error}"))
                },
                cx,
            )
        });
    }

    fn read_chosen(&mut self, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        if hub.settings.suggest_from == self.from {
            return;
        }
        let from = hub.settings.suggest_from.clone();
        let scratch = hub.paths.data.clone();
        self.from = from.clone();
        self.chosen.clear();
        let wanted = from.clone();
        let reading = cx.background_spawn(async move { browsers::read_chosen(&wanted, &scratch) });
        cx.spawn(async move |this, cx| {
            let (chosen, problem) = reading.await;
            this.update(cx, |this, cx| {
                if this.from != from {
                    return;
                }
                this.chosen = chosen;
                if let Some(problem) = problem {
                    this.hub.fail(problem, cx);
                }
                cx.notify();
            })
        })
        .detach();
    }

    pub fn suggest(&self, typed: &str) -> Vec<Saved> {
        let saved = self.visits.iter().chain(self.marks.suggested());
        browsers::suggest(saved.chain(&self.chosen), typed)
            .into_iter()
            .cloned()
            .collect()
    }

    pub fn visit(&mut self, url: &str, title: &str, cx: &mut Context<Self>) {
        browsers::visit(&mut self.visits, url, title);
        let visits = self.visits.clone();
        let file = self.hub.read(cx).paths.data.join("visits.json");
        self.hub.update(cx, |hub, cx| {
            hub.in_background(
                move || {
                    settings::save(&file, &visits)
                        .map_err(|error| format!("Couldn't save browsing history: {error}"))
                },
                cx,
            )
        });
    }

    pub fn icon(&self, url: &str) -> Option<Arc<Image>> {
        self.icons.get(browsers::host(url)).cloned()
    }

    pub fn want_icon(&mut self, page: &str, address: String, cx: &mut Context<Self>) {
        let host = browsers::host(page).to_owned();
        if !address.starts_with("http") || !self.asked.insert(address.clone()) {
            return;
        }
        let downloading =
            cx.background_spawn(async move { download_icon(&address).and_then(picture) });
        cx.spawn(async move |this, cx| {
            let found = downloading.await;
            this.update(cx, |this, cx| {
                if let Some(found) = found {
                    this.icons.insert(host, found);
                    this.keep_marks(cx);
                    cx.notify();
                }
            })
        })
        .detach();
    }
}
