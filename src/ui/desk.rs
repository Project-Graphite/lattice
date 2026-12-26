use super::parts::{Pressed, one_line};
use super::{FOLDERS_KEPT, Hub};
use crate::groups::Group;
use crate::scopes::Sight;
use crate::theme::ink;
use crate::wsl;
use gpui_kit::component::h_flex;
use gpui_kit::*;
use std::path::PathBuf;

pub enum DeskEvent {
    FolderChanged,
    Everything(bool),
    Started(u64, String),
}

pub struct Desk {
    pub hub: Entity<Hub>,
    pub folder: Option<PathBuf>,
    pub folders: Vec<PathBuf>,
    picked: Option<PathBuf>,
    pub space: u64,
    pub group: Option<u64>,
}

impl EventEmitter<DeskEvent> for Desk {}

impl Desk {
    pub fn new(hub: Entity<Hub>) -> Self {
        Self {
            hub,
            folder: None,
            folders: Vec::new(),
            picked: None,
            space: 0,
            group: None,
        }
    }

    pub fn start_folder(&self) -> Option<&PathBuf> {
        self.picked
            .as_ref()
            .or(self.folders.first())
            .or(self.folder.as_ref())
    }

    pub fn pick_folder(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        self.set_folder(folder.clone(), cx);
        self.picked = Some(folder);
        cx.notify();
    }

    pub fn set_folder(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        if self.picked.take().is_some() {
            cx.notify();
        }
        self.hub.update(cx, |hub, cx| hub.used_folder(&folder, cx));
        if self.folder.as_ref() != Some(&folder) {
            self.folder = Some(folder);
            cx.emit(DeskEvent::FolderChanged);
            cx.notify();
        }
    }

    pub fn enter(
        &mut self,
        space: u64,
        folders: Vec<PathBuf>,
        folder: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        self.space = space;
        self.folders = folders;
        self.folder = None;
        self.picked = None;
        match folder {
            Some(folder) => self.set_folder(folder, cx),
            None => {
                cx.emit(DeskEvent::FolderChanged);
                cx.notify();
            }
        }
    }

    pub fn here(&self) -> Vec<PathBuf> {
        if self.folders.len() > 1 {
            self.folders.clone()
        } else {
            self.folder.clone().into_iter().collect()
        }
    }

    pub fn roots(&self, cx: &App) -> Vec<PathBuf> {
        if self.hub.read(cx).on("files") {
            self.here()
        } else {
            Vec::new()
        }
    }

    pub fn known_folders(&self, cx: &App) -> Vec<PathBuf> {
        let start = self.start_folder();
        let mut folders = start
            .into_iter()
            .chain(&self.folder)
            .chain(&self.folders)
            .filter(|folder| wsl::is_dir(folder))
            .cloned()
            .collect::<Vec<_>>();
        let hub = self.hub.read(cx);
        folders.extend(hub.folders());
        let sight = self.sight(hub);
        let mut seen = std::collections::HashSet::new();
        folders.retain(|folder| {
            (Some(folder) == start || sight.holds(folder)) && seen.insert(folder.clone())
        });
        folders.truncate(FOLDERS_KEPT);
        folders
    }

    pub fn sight<'a>(&self, hub: &'a Hub) -> Sight<'a> {
        hub.sight(self.space)
    }

    pub fn groups<'a>(&self, hub: &'a Hub) -> impl Iterator<Item = &'a Group> {
        let sight = self.sight(hub);
        hub.state
            .groups
            .all()
            .iter()
            .filter(move |group| hub.group_belongs(group, sight))
    }

    pub fn show_everything(&self, everything: bool, cx: &mut Context<Self>) {
        cx.emit(DeskEvent::Everything(everything));
    }
}

pub fn elsewhere(count: usize, desk: &Entity<Desk>, cx: &App) -> Option<Stateful<Div>> {
    let ink = ink(cx);
    let desk = desk.clone();
    (count > 0).then(|| {
        h_flex()
            .id("elsewhere")
            .pressable("Show everything, not only this workspace", ink)
            .flex_shrink_0()
            .px_3()
            .py_1p5()
            .gap_2()
            .text_size(px(11.5))
            .text_color(ink.muted)
            .cursor_pointer()
            .hover(|style| style.text_color(ink.text))
            .child(one_line(format!("{count} more outside this workspace")))
            .child(div().flex_shrink_0().underline().child("Show all"))
            .on_click(move |_, _, cx| desk.update(cx, |desk, cx| desk.show_everything(true, cx)))
    })
}
