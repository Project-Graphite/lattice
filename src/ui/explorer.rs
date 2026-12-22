use super::drag::Dragged;
use super::groups::add_menu;
use super::{Hub, HubEvent, Open, empty, heading, icon, panel_header, row, tool};
use crate::files::{self, Item};
use crate::groups::Member;
use crate::theme::ink;
use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};

const ROW: Pixels = px(26.);

struct Line {
    item: Item,
    depth: usize,
    root: bool,
    note: Option<String>,
}

pub struct Explorer {
    hub: Entity<Hub>,
    folders: Vec<PathBuf>,
    hubs: Vec<PathBuf>,
    open: HashSet<PathBuf>,
    listed: HashMap<PathBuf, Result<Vec<Item>, String>>,
    lines: Vec<Line>,
    scroll: UniformListScrollHandle,
    pub selected: Option<PathBuf>,
    _reading: Option<Task<()>>,
    _subscription: Subscription,
}

pub enum ExplorerEvent {
    Menu(Point<Pixels>, Entity<PopupMenu>),
}

impl EventEmitter<ExplorerEvent> for Explorer {}

impl Explorer {
    pub fn new(hub: Entity<Hub>, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            _subscription: cx.subscribe(&hub, |this, _, event, cx| {
                if matches!(event, HubEvent::FolderChanged | HubEvent::Customised) {
                    this.show_folder(cx);
                }
            }),
            hub,
            folders: Vec::new(),
            hubs: Vec::new(),
            open: HashSet::new(),
            listed: HashMap::new(),
            lines: Vec::new(),
            scroll: UniformListScrollHandle::new(),
            selected: None,
            _reading: None,
        };
        this.show_folder(cx);
        this
    }

    fn show_folder(&mut self, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        let folders = if hub.on("files") {
            hub.here()
        } else {
            Vec::new()
        };
        if !folders.is_empty() && folders == self.folders {
            return;
        }
        self.folders = folders;
        self.hubs.clear();
        for found in self.folders.iter().flat_map(|folder| files::hubs(folder)) {
            if !self.hubs.contains(&found) {
                self.hubs.push(found);
            }
        }
        self.open.clear();
        self.open.extend(self.folders.iter().cloned());
        self.listed.clear();
        self.read(self.folders.clone(), cx);
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.read(self.open.iter().cloned().collect(), cx);
    }

    fn read(&mut self, folders: Vec<PathBuf>, cx: &mut Context<Self>) {
        let reading = cx.background_spawn(async move {
            folders
                .into_iter()
                .map(|folder| {
                    let items = files::list(&folder).map_err(|error| error.to_string());
                    (folder, items)
                })
                .collect::<Vec<_>>()
        });
        self._reading = Some(cx.spawn(async move |this, cx| {
            let found = reading.await;
            this.update(cx, |this, cx| {
                this.listed.extend(found);
                this.arrange(cx);
            })
            .ok();
        }));
        self.arrange(cx);
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let mut lines = Vec::new();
        for (root, note) in self
            .hubs
            .iter()
            .map(|hub| (hub, hub.parent().map(files::name)))
            .chain(self.folders.iter().map(|folder| (folder, None)))
        {
            lines.push(Line {
                item: Item {
                    path: root.clone(),
                    name: files::name(root),
                    folder: true,
                    quiet: false,
                },
                depth: 0,
                root: true,
                note,
            });
            self.add(root, 1, &mut lines);
        }
        self.lines = lines;
        cx.notify();
    }

    fn add(&self, folder: &Path, depth: usize, lines: &mut Vec<Line>) {
        if !self.open.contains(folder) {
            return;
        }
        let shown_above = |item: &&Item| !self.hubs.contains(&item.path);
        for item in self
            .listed
            .get(folder)
            .into_iter()
            .flatten()
            .flatten()
            .filter(shown_above)
        {
            let inside = item.folder.then(|| item.path.clone());
            lines.push(Line {
                item: item.clone(),
                depth,
                root: false,
                note: None,
            });
            if let Some(inside) = inside {
                self.add(&inside, depth + 1, lines);
            }
        }
    }

    fn press(&mut self, index: usize, keep: bool, cx: &mut Context<Self>) {
        let Some(line) = self.lines.get(index) else {
            return;
        };
        let path = line.item.path.clone();
        self.selected = Some(path.clone());
        if !line.item.folder {
            let open = if keep {
                Open::Kept(Box::new(Open::File(path)))
            } else {
                Open::File(path)
            };
            self.hub.update(cx, |hub, cx| hub.open(open, cx));
        } else if self.open.remove(&path) {
            self.arrange(cx);
        } else {
            self.open.insert(path.clone());
            self.read(vec![path], cx);
        }
        cx.notify();
    }

    fn menu(&self, item: &Item, window: &mut Window, cx: &mut Context<Self>) -> Entity<PopupMenu> {
        let hub = self.hub.clone();
        let (path, folder) = (item.path.clone(), item.folder);
        let place = if folder {
            path.clone()
        } else {
            path.parent().map(Path::to_owned).unwrap_or_default()
        };
        let member = member(item);
        PopupMenu::build(window, cx, move |menu, window, cx| {
            let menu = add_menu(menu, &hub, member.clone(), window, cx).separator();
            let (terminal, project, workspace) = (place.clone(), place.clone(), place);
            let (reveal, copied, opened) = (path.clone(), path.clone(), path);
            let hubs = (hub.clone(), hub.clone(), hub.clone());
            menu.min_w(px(190.))
                .item(
                    PopupMenuItem::new("Terminal here")
                        .icon(icon(IconName::SquareTerminal, 14.))
                        .on_click(move |_, _, cx| {
                            hubs.0.update(cx, |hub, cx| {
                                hub.open(Open::Shell(Some(terminal.clone())), cx);
                            });
                        }),
                )
                .when(folder, |menu| {
                    menu.item(
                        PopupMenuItem::new("Work in this folder")
                            .icon(icon(IconName::FolderOpen, 14.))
                            .on_click(move |_, _, cx| {
                                hubs.1
                                    .update(cx, |hub, cx| hub.set_folder(project.clone(), cx));
                            }),
                    )
                    .item(
                        PopupMenuItem::new("Open as a workspace")
                            .icon(icon(IconName::AppWindow, 14.))
                            .on_click(move |_, _, cx| {
                                hubs.2.update(cx, |hub, cx| {
                                    hub.open(Open::Workspace(workspace.clone()), cx);
                                });
                            }),
                    )
                })
                .separator()
                .when(!folder, |menu| {
                    menu.item(
                        PopupMenuItem::new("Open with its usual app")
                            .icon(icon(IconName::ExternalLink, 14.))
                            .on_click(move |_, _, cx| cx.open_with_system(&opened)),
                    )
                })
                .item(
                    PopupMenuItem::new("Show in Explorer")
                        .icon(icon(IconName::Folder, 14.))
                        .on_click(move |_, _, cx| cx.reveal_path(&reveal)),
                )
                .item(
                    PopupMenuItem::new("Copy path")
                        .icon(icon(IconName::Copy, 14.))
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(
                                copied.display().to_string(),
                            ));
                        }),
                )
        })
    }

    fn line(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(line) = self.lines.get(index) else {
            return div().into_any_element();
        };
        let ink = ink(cx);
        let open = self.open.contains(&line.item.path);
        let glyph = match (line.item.name.to_lowercase().as_str(), line.item.folder) {
            (".agents", true) => IconName::Bot,
            (".archive", true) => IconName::Archive,
            (_, true) if open => IconName::FolderOpen,
            (_, true) => IconName::Folder,
            _ => IconName::File,
        };
        let item = line.item.clone();
        let dragged = Dragged::opening(
            if line.item.folder {
                Open::Shell(Some(line.item.path.clone()))
            } else {
                Open::File(line.item.path.clone())
            },
            line.item.name.clone(),
        )
        .holding(Some(member(&item)));
        row(index, self.selected.as_ref() == Some(&line.item.path), cx)
            .h(ROW)
            .pl(px(8. + 14. * line.depth as f32))
            .gap_1p5()
            .cursor_pointer()
            .text_size(px(13.))
            .when(line.item.quiet, |this| this.text_color(ink.faint))
            .child(
                div()
                    .w(px(12.))
                    .flex_shrink_0()
                    .when(line.item.folder, |this| {
                        this.child(
                            icon(
                                if open {
                                    IconName::ChevronDown
                                } else {
                                    IconName::ChevronRight
                                },
                                12.,
                            )
                            .text_color(ink.muted),
                        )
                    }),
            )
            .child(icon(glyph, 14.).text_color(if line.root { ink.text } else { ink.muted }))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .when(line.root, |this| this.font_weight(FontWeight::MEDIUM))
                    .child(line.item.name.clone()),
            )
            .when_some(line.note.clone(), |this, note| {
                this.child(
                    div()
                        .flex_1()
                        .truncate()
                        .text_size(px(11.5))
                        .text_color(ink.muted)
                        .child(note),
                )
            })
            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                let keep = event.modifiers().control || event.click_count() > 1;
                this.press(index, keep, cx);
            }))
            .when(!line.item.folder, |this| {
                this.on_mouse_down(
                    MouseButton::Middle,
                    cx.listener(move |this, _, _, cx| this.press(index, true, cx)),
                )
            })
            .on_drag(dragged, Dragged::preview)
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    let menu = this.menu(&item, window, cx);
                    cx.emit(ExplorerEvent::Menu(event.position, menu));
                }),
            )
            .into_any_element()
    }
}

fn member(item: &Item) -> Member {
    let path = item.path.clone();
    if item.folder {
        Member::Folder { path }
    } else {
        Member::File { path }
    }
}

impl Render for Explorer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let failed = match &self.folders[..] {
            [folder] => self
                .listed
                .get(folder)
                .and_then(|listed| listed.as_ref().err().cloned()),
            _ => None,
        };
        v_flex()
            .size_full()
            .child(panel_header(
                "Files",
                h_flex()
                    .child(
                        tool("refresh-files", IconName::RefreshCw, "Refresh")
                            .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                    )
                    .child(
                        tool(
                            "choose-folder",
                            IconName::FolderPlus,
                            "Choose another folder",
                        )
                        .on_click(cx.listener(|_, _, window, cx| {
                            window.dispatch_action(Box::new(super::workspace::ChooseFolder), cx);
                        })),
                    ),
                cx,
            ))
            .map(|this| match (self.folders.first(), failed) {
                (None, _) => this.child(empty(
                    IconName::FolderOpen,
                    "No folder yet",
                    "Choose a folder to see its files and its .agents and .archive hubs.",
                    None,
                    cx,
                )),
                (_, Some(error)) => this.child(div().p_3().child(heading(error, cx))),
                _ => this.child(
                    uniform_list(
                        "files",
                        self.lines.len(),
                        cx.processor(|this, range: Range<usize>, _, cx| {
                            range.map(|index| this.line(index, cx)).collect()
                        }),
                    )
                    .track_scroll(&self.scroll)
                    .flex_1()
                    .pb_2(),
                ),
            })
    }
}
