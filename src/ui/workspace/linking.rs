use super::layout::Aim;
use super::tab_groups::Joins;
use super::{BOTTOM, Load, View, Workspace};
use crate::browsers::{LinksIn, is_web};
use crate::menus::Listed;
use crate::panes::{self, Side};
use crate::system::REVEAL;
use crate::ui::browser_links::{pictured, targets};
use crate::ui::dialogs::after_menu;
use crate::ui::keeping::{self, Draft};
use crate::ui::links::runs;
use crate::ui::parts::{copies, menu_item};
use crate::ui::web::WebTab;
use crate::ui::web_state::{Browsing, browsing};
use crate::ui::{Open, icon};
use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::path::PathBuf;

pub const ELSEWHERE: &str = "Open in another browser";
pub const PRIVATELY: &str = "Open in a private tab";
type Act = fn(&Entity<Browsing>, u64, &mut Window, &mut App);

const SIDES: [Side; 3] = [Side::Left, Side::Right, Side::Bottom];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Destination {
    Tab,
    Behind,
    Window,
    Beside(Side),
    Group(u64),
    NewGroup,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Linking {
    To(Destination),
    Privately,
    In(LinksIn),
}

impl Destination {
    pub fn label(self) -> &'static str {
        match self {
            Self::Tab => "Open in a new tab",
            Self::Behind => "Open in the background",
            Self::Window => "Open in a new window",
            Self::Beside(Side::Left) => "Open to the left",
            Self::Beside(Side::Right) => "Open to the right",
            Self::Beside(Side::Top) => "Open above",
            Self::Beside(Side::Bottom) => "Open below",
            Self::Group(_) => "Add to tab group",
            Self::NewGroup => "New tab group…",
        }
    }

    fn glyph(self) -> IconName {
        match self {
            Self::Tab => IconName::Plus,
            Self::Behind => IconName::Layers,
            Self::Window => IconName::AppWindow,
            Self::Beside(Side::Left) => IconName::ArrowLeft,
            Self::Beside(Side::Right) => IconName::ArrowRight,
            Self::Beside(Side::Top) => IconName::ArrowUp,
            Self::Beside(Side::Bottom) => IconName::ArrowDown,
            Self::Group(_) | Self::NewGroup => IconName::Group,
        }
    }

    pub fn listed(self) -> Listed<Linking> {
        Listed::Item(self.label().to_owned(), Linking::To(self))
    }
}

impl Workspace {
    pub(super) fn neighbour(&self, pane: u64, side: Side, window: &Window) -> Option<u64> {
        panes::beside(&self.rects(window), pane, side)
    }

    fn aim_beside(&self, pane: u64, side: Side, window: &Window, cx: &App) -> Option<Aim> {
        match self.neighbour(pane, side, window) {
            Some(pane) => Some(Aim::Body { pane, side: None }),
            None => self.room(pane, side, cx).then_some(Aim::Body {
                pane,
                side: Some(side),
            }),
        }
    }

    fn sides(&self, pane: u64, window: &Window, cx: &App) -> Vec<Destination> {
        let sides = SIDES.into_iter();
        sides
            .filter(|&side| self.aim_beside(pane, side, window, cx).is_some())
            .map(Destination::Beside)
            .collect()
    }

    pub(super) fn send_to(
        &mut self,
        open: Open,
        to: Destination,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sending = Some(to);
        match to {
            Destination::Tab => self.open_here(Open::Kept(Box::new(open)), window, cx),
            Destination::Behind => {
                self.place(Open::Kept(Box::new(open)), None, window, cx);
                self.remember(cx);
                cx.notify();
            }
            Destination::Window => {
                let open = match open {
                    Open::FileAt { path, .. } => Open::File(path),
                    open => open,
                };
                self.tear_off(Load::Open(open), None, window, cx);
            }
            Destination::Beside(side) => {
                if let Some(aim) = self.aim_beside(self.editor_pane(), side, window, cx) {
                    self.land(Load::Open(open), aim, window, cx);
                }
            }
            Destination::Group(group) => {
                if let Some(pane) = self.holder(group) {
                    let at = usize::MAX;
                    self.land(Load::Open(open), Aim::Group { pane, group, at }, window, cx);
                }
            }
            Destination::NewGroup => self.name_group(
                ("New tab group", "Create"),
                String::new(),
                move |this, name, window, cx| {
                    this.send_to_new_group(open.clone(), name, window, cx);
                },
                window,
                cx,
            ),
        }
        self.sending = None;
    }

    pub(super) fn send_to_new_group(
        &mut self,
        open: Open,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sending = Some(Destination::NewGroup);
        let id = self.place(Open::Kept(Box::new(open)), None, window, cx);
        self.sending = None;
        if let Some(id) = id {
            self.group_tabs(vec![id], name, window, cx);
            self.activate(Some(id), window, cx);
        }
    }

    pub fn offer_link(
        &mut self,
        open: Open,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let browsing = browsing(&self.hub, cx);
        if matches!(&open, Open::Web(url) if is_web(url)) && !browsing.read(cx).is_ready {
            self._offering = Some(
                cx.observe_in(&browsing, window, move |this, _, window, cx| {
                    this._offering = None;
                    this.offer_link(open.clone(), at, window, cx);
                }),
            );
            return;
        }
        if let Some(menu) = self.link_menu(open, window, cx) {
            self.show_menu(at, menu, window, cx);
        }
    }

    pub(super) fn link_menu(
        &self,
        open: Open,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<PopupMenu>> {
        Some(match open {
            Open::Web(url) if is_web(&url) => self.page_menu(url, window, cx),
            Open::Web(link) => {
                let hub = self.hub.clone();
                let is_mail = link.to_lowercase().starts_with("mailto:");
                PopupMenu::build(window, cx, move |menu, _, _| {
                    menu.min_w(px(190.))
                        .when(is_mail, |menu| {
                            let link = link.clone();
                            let (label, glyph) = ("Open in default app", IconName::ExternalLink);
                            menu.item(menu_item(&hub.downgrade(), label, glyph, {
                                move |hub, _, cx| hub.open_outside(&link, cx)
                            }))
                            .separator()
                        })
                        .item(copies("Copy link", link.clone()))
                })
            }
            Open::Place(folder) => self.folder_menu(folder, window, cx),
            Open::File(ref path) | Open::FileAt { ref path, .. } => {
                let path = path.clone();
                self.file_menu(open, path, window, cx)
            }
            _ => return None,
        })
    }

    fn with_places(
        &self,
        open: Open,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl FnOnce(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + use<> {
        let this = cx.weak_entity();
        let is_open = matches!(&open, Open::File(path) | Open::FileAt { path, .. }
            if self.file_tab(path, cx).is_some());
        let sides = self.sides(self.editor_pane(), window, cx);
        let joinable = self.joining(Joins::Link(open.clone()), cx);
        move |menu, window, cx| {
            let item = |menu: PopupMenu, to: Destination| {
                let open = open.clone();
                let send = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                    this.send_to(open.clone(), to, window, cx);
                };
                menu.item(menu_item(&this, to.label(), to.glyph(), send))
            };
            let menu = item(menu, Destination::Tab);
            let menu = match is_open {
                true => menu,
                false => item(menu, Destination::Behind),
            };
            let menu = item(menu, Destination::Window).separator();
            let menu = sides.into_iter().fold(menu, item).separator();
            menu.when_some(joinable, |menu, joinable| {
                joinable.add_to(menu, &this, window, cx).separator()
            })
        }
    }

    fn page_menu(
        &self,
        url: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<PopupMenu> {
        let offers = self.with_page(url, false, window, cx);
        PopupMenu::build(window, cx, |menu, window, cx| {
            offers(menu.min_w(px(210.)), window, cx)
        })
    }

    fn with_page(
        &self,
        url: String,
        is_private: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl FnOnce(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + use<> {
        let (this, hub) = (cx.weak_entity(), self.hub.clone());
        let tab = |private| Open::Tab {
            url: url.clone(),
            private,
        };
        let privately = tab(true);
        let places = self.hub.read(cx).on("web").then(|| tab(is_private));
        let places = places.map(|open| self.with_places(open, window, cx));
        let found = targets(&browsing(&hub, cx).read(cx).browsers);
        move |menu, window, cx| {
            menu.when_some(places, |menu, places| {
                places(menu, window, cx).when(!is_private, |menu| {
                    menu.item(menu_item(
                        &this,
                        PRIVATELY,
                        IconName::EyeOff,
                        move |this, window, cx| {
                            this.send_to(privately.clone(), Destination::Tab, window, cx);
                        },
                    ))
                })
            })
            .when(!is_private, |menu| {
                let url = url.clone();
                let glyph = icon(IconName::Globe, 14.);
                menu.submenu_with_icon(Some(glyph), ELSEWHERE, window, cx, move |menu, _, _| {
                    found.iter().fold(menu.min_w(px(180.)), |menu, target| {
                        let (hub, url) = (hub.clone(), url.clone());
                        let (links, name) = (target.links.clone(), target.label.clone());
                        let (label, picture) = (name.clone(), target.icon.clone());
                        menu.item(
                            PopupMenuItem::element(move |_, _| {
                                pictured(label.clone(), picture.clone())
                            })
                            .accessibility_label(name)
                            .on_click(move |_, _, cx| {
                                hub.update(cx, |hub, cx| {
                                    hub.open_in(&links, &url, cx);
                                });
                            }),
                        )
                    })
                })
            })
            .separator()
            .item(copies("Copy link", url))
        }
    }

    pub(super) fn mark_menu(
        &self,
        view: &Entity<WebTab>,
        id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<PopupMenu>> {
        let browsing = browsing(&self.hub, cx);
        let all = &browsing.read(cx).marks.all;
        let entry = all.get(id)?.clone();
        let count = all.pages(id).len();
        let private = view.read(cx).private;
        let offers = entry
            .url
            .map(|url| self.with_page(url, private, window, cx));
        let is_folder = offers.is_none();
        let view = view.clone();
        Some(PopupMenu::build(window, cx, move |menu, window, cx| {
            let acts = |label: &'static str, glyph: IconName, act: Act| {
                let browsing = browsing.clone();
                PopupMenuItem::new(label)
                    .icon(icon(glyph, 14.))
                    .on_click(move |_, window, cx| {
                        let browsing = browsing.clone();
                        after_menu(window, cx, move |window, cx| act(&browsing, id, window, cx));
                    })
            };
            let menu = menu.min_w(px(210.));
            let menu = match offers {
                Some(offers) => offers(menu, window, cx),
                None => menu.item(
                    PopupMenuItem::new(format!("Open all ({count})"))
                        .icon(icon(IconName::Layers, 14.))
                        .disabled(count == 0)
                        .on_click(move |_, window, cx| {
                            let view = view.clone();
                            after_menu(window, cx, move |window, cx| {
                                view.update(cx, |view, cx| view.open_all(id, window, cx));
                            });
                        }),
                ),
            };
            menu.separator()
                .item(acts("Rename…", IconName::TextCursor, keeping::rename))
                .item(acts(
                    "Edit…",
                    IconName::SquarePen,
                    |browsing, id, window, cx| {
                        keeping::edit(browsing, Draft::of(id, browsing, cx), window, cx);
                    },
                ))
                .when(is_folder, |menu| {
                    menu.item(acts(
                        "New folder inside…",
                        IconName::FolderPlus,
                        |browsing, id, window, cx| {
                            keeping::new_folder(browsing, Some(id), window, cx);
                        },
                    ))
                })
                .item(acts("Remove", IconName::Trash, keeping::remove).danger())
        }))
    }

    fn file_menu(
        &self,
        open: Open,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<PopupMenu> {
        let this = cx.weak_entity();
        let has_files = self.hub.read(cx).on("files");
        let places = has_files.then(|| self.with_places(open, window, cx));
        PopupMenu::build(window, cx, move |menu, window, cx| {
            let menu = menu.min_w(px(210.));
            let menu = match places {
                Some(places) => places(menu, window, cx).item(shows_place(&this, path.clone())),
                None => menu,
            };
            let app = path.clone();
            menu.when(!runs(&path), |menu| {
                let (label, glyph) = ("Open in default app", IconName::ExternalLink);
                menu.item(menu_item(&this, label, glyph, move |_, _, cx| {
                    cx.open_with_system(&app);
                }))
            })
            .item(reveals(&this, path.clone()))
            .separator()
            .item(copies("Copy path", path.display().to_string()))
        })
    }

    fn folder_menu(
        &self,
        folder: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<PopupMenu> {
        let this = cx.weak_entity();
        let has_files = self.hub.read(cx).on("files");
        PopupMenu::build(window, cx, move |menu, _, _| {
            let opens = |label: &'static str, glyph: IconName, open: Open| {
                menu_item(&this, label, glyph, move |this, window, cx| {
                    this.open(open.clone(), window, cx);
                })
            };
            let (here, space) = (folder.clone(), folder.clone());
            menu.min_w(px(210.))
                .when(has_files, |menu| {
                    menu.item(shows_place(&this, folder.clone()))
                })
                .item(opens(
                    "Terminal here",
                    IconName::SquareTerminal,
                    Open::Shell(Some(here)),
                ))
                .item(opens(
                    "Open as a workspace",
                    IconName::AppWindow,
                    Open::Workspace(space),
                ))
                .item(reveals(&this, folder.clone()))
                .separator()
                .item(copies("Copy path", folder.display().to_string()))
        })
    }

    pub(super) fn offer_places(&self, window: &Window, cx: &App) {
        for id in self.shown_tabs(cx) {
            let Some(pane) = self.holder(id) else {
                continue;
            };
            let places = || self.page_places(pane, window, cx);
            match self.view(id) {
                Some(View::Web(view) | View::Strata(view)) => view.read(cx).offer(places(), cx),
                Some(View::File(view)) if view.read(cx).is_page() => {
                    view.read(cx).offer(places(), cx);
                }
                _ => {}
            }
        }
    }

    pub(super) fn page_places(&self, pane: u64, window: &Window, cx: &App) -> Vec<Listed<Linking>> {
        let pane = if pane == BOTTOM {
            self.editor_pane()
        } else {
            pane
        };
        let ways = [Destination::Behind, Destination::Window].map(Destination::listed);
        let sides = self.sides(pane, window, cx);
        let mut places = Vec::from(ways);
        if !sides.is_empty() {
            places.push(Listed::Line);
            places.extend(sides.into_iter().map(Destination::listed));
        }
        if let Some(groups) = self.groups_here(cx) {
            places.push(Listed::Line);
            let new = Destination::NewGroup.listed();
            if groups.is_empty() {
                places.push(new);
            } else {
                let known = groups
                    .into_iter()
                    .map(|(id, name, _)| Listed::Item(name, Linking::To(Destination::Group(id))));
                let listed = known.chain([Listed::Line, new]).collect();
                let label = Destination::Group(0).label().to_owned();
                places.push(Listed::Under(label, listed));
            }
        }
        places
    }
}

fn shows_place(this: &WeakEntity<Workspace>, place: PathBuf) -> PopupMenuItem {
    let (label, glyph) = ("Show in the file list", IconName::FolderTree);
    menu_item(this, label, glyph, move |this, window, cx| {
        this.open(Open::Place(place.clone()), window, cx);
    })
}

fn reveals(this: &WeakEntity<Workspace>, place: PathBuf) -> PopupMenuItem {
    menu_item(this, REVEAL, IconName::Folder, move |_, _, cx| {
        cx.reveal_path(&place);
    })
}
