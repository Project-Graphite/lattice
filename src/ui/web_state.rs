use super::{Hub, HubEvent};
use crate::browsers::{self, Installed, Saved};
use crate::{pictures, settings};
use gpui_kit::*;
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

pub struct Browsing {
    hub: Entity<Hub>,
    pub browsers: Vec<Browser>,
    from: BTreeSet<PathBuf>,
    chosen: Vec<Saved>,
    pub visits: Vec<Saved>,
    icons: HashMap<String, Arc<Image>>,
    asked: BTreeSet<String>,
    _settings: Subscription,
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

fn picture(bytes: Vec<u8>) -> Option<Arc<Image>> {
    let format = match bytes.as_slice() {
        [0x89, b'P', b'N', b'G', ..] => ImageFormat::Png,
        [0, 0, 1, 0, ..] => ImageFormat::Ico,
        [0xff, 0xd8, ..] => ImageFormat::Jpeg,
        [b'G', b'I', b'F', ..] => ImageFormat::Gif,
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => ImageFormat::Webp,
        _ if bytes.trim_ascii_start().starts_with(b"<svg") => ImageFormat::Svg,
        _ => return None,
    };
    Some(Arc::new(Image::from_bytes(format, bytes)))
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
            let cleared = browsers::clear_copies(&data);
            let browsers = browsers::installed()
                .into_iter()
                .map(|installed| Browser {
                    icon: pictures::program_icon(&installed.program).and_then(picture),
                    installed,
                })
                .collect::<Vec<_>>();
            (browsers, settings::load::<Vec<Saved>>(&visits), cleared)
        });
        cx.spawn(async move |this, cx| {
            let (browsers, visits, cleared) = loading.await;
            this.update(cx, |this, cx| {
                this.browsers = browsers;
                if let Err(problem) = cleared {
                    this.hub.update(cx, |hub, cx| hub.fail(problem, cx));
                }
                match visits {
                    Ok(visits) => this.visits = visits,
                    Err(error) => this.hub.update(cx, |hub, cx| {
                        hub.fail(format!("Could not read the visited pages: {error}"), cx)
                    }),
                }
                cx.notify();
            })
        })
        .detach();
        let mut this = Self {
            _settings: cx.subscribe(&hub, |this, _, event, cx| {
                if matches!(event, HubEvent::SettingsChanged) {
                    this.read_chosen(cx);
                }
            }),
            hub,
            browsers: Vec::new(),
            from: BTreeSet::new(),
            chosen: Vec::new(),
            visits: Vec::new(),
            icons: HashMap::new(),
            asked: BTreeSet::new(),
        };
        this.read_chosen(cx);
        this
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
                    this.hub.update(cx, |hub, cx| hub.fail(problem, cx));
                }
                cx.notify();
            })
        })
        .detach();
    }

    pub fn suggest(&self, typed: &str) -> Vec<Saved> {
        browsers::suggest(self.visits.iter().chain(&self.chosen), typed)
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
                        .map_err(|error| format!("Could not save the visited pages: {error}"))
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
                    cx.notify();
                }
            })
        })
        .detach();
    }
}
