use super::Browsing;
use crate::base64;
use crate::bookmarks::sources::{self, Reading, Source};
use crate::bookmarks::{self, Added, Bookmarks};
use crate::browsers::{Saved, host};
use crate::files;
use crate::settings::{self, BookmarkBar};
use crate::ui::HubEvent;
use crate::ui::parts::{HubExt, plural, spawn_then};
use crate::ui::viewer::media::picture;
use gpui_kit::*;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const FILE: &str = "bookmarks.json";
const ICONS: &str = "bookmark-icons.json";

#[derive(Default)]
pub struct Marks {
    pub all: Bookmarks,
    pub is_loaded: bool,
    suggested: Vec<Saved>,
    added: Option<Added>,
    pictured: BTreeSet<String>,
    is_saving: bool,
    is_changed: bool,
    saves: u64,
    saved: Arc<Mutex<u64>>,
}

struct Saving {
    all: Bookmarks,
    icons: Option<BTreeMap<String, Arc<Image>>>,
    data: PathBuf,
    turn: u64,
    saved: Arc<Mutex<u64>>,
}

pub struct Kept {
    all: Option<Bookmarks>,
    icons: HashMap<String, Arc<Image>>,
    problem: Option<String>,
}

pub fn read(data: &Path) -> Kept {
    let file = data.join(FILE);
    let unreadable = |error: io::Error| (None, Some(format!("Couldn't read bookmarks: {error}")));
    let (all, problem) = match bookmarks::load(&file) {
        Ok(all) => (Some(all), None),
        Err(error) if error.kind() == io::ErrorKind::InvalidData => settings::set_aside(&file)
            .map_or_else(unreadable, |aside| {
                let said = format!(
                    "Bookmarks were damaged. The file is kept as {}",
                    files::name(&aside)
                );
                (Some(Bookmarks::default()), Some(said))
            }),
        Err(error) => unreadable(error),
    };
    let icons = files::json::<BTreeMap<String, String>>(&data.join(ICONS)).unwrap_or_default();
    Kept {
        all,
        problem,
        icons: icons
            .into_iter()
            .filter_map(|(host, icon)| Some((host, picture(base64::decode(&icon)?)?)))
            .collect(),
    }
}

#[cfg(test)]
impl Kept {
    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }
}

impl Saving {
    fn save(self) -> io::Result<()> {
        let mut saved = self.saved.lock().unwrap();
        if *saved > self.turn {
            return Ok(());
        }
        settings::save(&self.data.join(FILE), &self.all)?;
        if let Some(icons) = &self.icons {
            let icons = icons
                .iter()
                .map(|(host, icon)| (host, base64::encode(icon.bytes())))
                .collect::<BTreeMap<_, _>>();
            settings::save(&self.data.join(ICONS), &icons)?;
        }
        *saved = self.turn;
        Ok(())
    }
}

impl Marks {
    pub fn suggested(&self) -> &[Saved] {
        &self.suggested
    }

    #[cfg(test)]
    pub fn is_busy(&self) -> bool {
        self.is_saving || self.is_changed
    }

    #[cfg(test)]
    pub fn is_unsaved(&self) -> bool {
        !self.is_saving && self.is_changed
    }

    pub fn can_take_back(&self) -> bool {
        self.added.is_some()
    }
}

impl Browsing {
    pub(super) fn take_marks(&mut self, kept: Kept, cx: &mut Context<Self>) {
        if let Some(problem) = kept.problem {
            self.hub.fail(problem, cx);
        }
        if let Some(all) = kept.all {
            self.marks.suggested = all.suggestions();
            self.marks.all = all;
            self.marks.is_loaded = true;
        }
        self.marks.pictured = kept.icons.keys().cloned().collect();
        for (host, icon) in kept.icons {
            self.icons.entry(host).or_insert(icon);
        }
    }

    pub fn scratch(&self, cx: &App) -> PathBuf {
        self.hub.read(cx).paths.data.clone()
    }

    pub fn bar(&self, cx: &App) -> BookmarkBar {
        let chosen = self.hub.read(cx).settings.bookmark_bar;
        chosen.unwrap_or(if self.marks.all.is_empty() {
            BookmarkBar::Never
        } else {
            BookmarkBar::Always
        })
    }

    pub fn change_marks<T>(
        &mut self,
        change: impl FnOnce(&mut Bookmarks) -> T,
        cx: &mut Context<Self>,
    ) -> T {
        let changed = change(&mut self.marks.all);
        self.marks.suggested = self.marks.all.suggestions();
        self.marks.is_changed = true;
        self.keep_marks(cx);
        cx.notify();
        changed
    }

    pub(super) fn keep_marks(&mut self, cx: &mut Context<Self>) {
        if self.marks.is_saving || !self.marks.is_loaded {
            return;
        }
        let Some(saving) = self.next_save(cx) else {
            return;
        };
        self.marks.is_saving = true;
        self.marks.is_changed = false;
        spawn_then(cx, async move { saving.save() }, |this, saved, cx| {
            this.marks.is_saving = false;
            if let Err(error) = saved {
                this.marks.is_changed = true;
                this.marks.pictured.clear();
                this.hub
                    .fail(format!("Couldn't save bookmarks: {error}"), cx);
            } else {
                this.keep_marks(cx);
            }
        })
        .detach();
    }

    pub(super) fn save_last_marks(&mut self, cx: &App) {
        let is_open = self.marks.is_saving || self.marks.is_changed;
        if !self.marks.is_loaded || !is_open {
            return;
        }
        self.marks.is_changed = true;
        self.marks.pictured.clear();
        if let Some(Err(error)) = self.next_save(cx).map(Saving::save) {
            eprintln!("Couldn't save bookmarks: {error}");
        }
    }

    fn next_save(&mut self, cx: &App) -> Option<Saving> {
        let icons = self
            .marks
            .all
            .addresses()
            .filter_map(|url| Some((host(url).to_owned(), self.icons.get(host(url))?.clone())))
            .collect::<BTreeMap<_, _>>();
        let has_new_icons = !icons.keys().eq(&self.marks.pictured);
        if !self.marks.is_changed && !has_new_icons {
            return None;
        }
        self.marks.pictured = icons.keys().cloned().collect();
        self.marks.saves += 1;
        Some(Saving {
            all: self.marks.all.clone(),
            icons: has_new_icons.then_some(icons),
            data: self.scratch(cx),
            turn: self.marks.saves,
            saved: self.marks.saved.clone(),
        })
    }

    pub fn bring_in(&mut self, source: &Source, reading: Reading, cx: &mut Context<Self>) {
        let key = source.folder.display().to_string();
        let added = self.change_marks(|all| all.bring_in(&key, &reading.found), cx);
        if added.is_nothing() {
            self.hub.say("No new bookmarks", cx);
        } else {
            let said = match added.pages {
                0 => plural(added.folders(), "folder"),
                pages => plural(pages, "bookmark"),
            };
            self.marks.added = Some(added);
            self.hub.update(cx, |_, cx| {
                cx.emit(HubEvent::BroughtIn(
                    format!("Brought in {said} from {}", source.browser).into(),
                ));
            });
        }
        let (folder, scratch) = (source.folder.clone(), self.scratch(cx));
        let looking = async move {
            let found = sources::icons(&folder, &scratch, &reading)?;
            let drawn = found
                .into_iter()
                .filter_map(|(host, icon)| Some((host, picture(icon)?)))
                .collect::<Vec<_>>();
            Ok::<_, String>(drawn)
        };
        spawn_then(cx, looking, |this, found, cx| match found {
            Ok(found) => {
                for (host, icon) in found {
                    this.icons.entry(host).or_insert(icon);
                }
                this.keep_marks(cx);
                cx.notify();
            }
            Err(error) => eprintln!("Bookmarks show without site icons: {error}"),
        })
        .detach();
    }

    pub fn take_back(&mut self, cx: &mut Context<Self>) {
        if let Some(added) = self.marks.added.take() {
            self.change_marks(|all| all.take_back(&added), cx);
            self.hub.say("Bookmarks taken out again", cx);
        }
    }
}
