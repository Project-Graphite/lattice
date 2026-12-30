use super::{START, WebEvent, WebTab};
use crate::bookmarks::{Entry, folder_name, page_name};
use crate::browsers::is_web;
use crate::settings::BookmarkBar;
use crate::theme::{Ink, corner, ink};
use crate::ui::bring_in::bring_in;
use crate::ui::dialogs::after_menu;
use crate::ui::drag::chip;
use crate::ui::floating::{GAP, beside, coming};
use crate::ui::keeping::{Draft, edit, new_folder};
use crate::ui::parts::{self, HubExt, Pressed, follow_size, grows, plural, tip};
use crate::ui::web_state::Browsing;
use crate::ui::workspace::linking::Destination;
use crate::ui::{Open, icon, tool};
use gpui_kit::assets::IconName;
use gpui_kit::base::{Align, Placement};
use gpui_kit::component::button::Button;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::{ElementExt, Icon, Selectable, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

const TEXT: f32 = 12.5;
const MOST_NAME: f32 = 150.;
const AROUND_NAME: f32 = 38.;
const ICON_ONLY: f32 = 32.;
const MORE: f32 = 30.;
const SIDES: f32 = 16.;
const MANY: usize = 10;
const ROWS: usize = 100;
const DEEPEST: usize = 5;

pub(super) struct Dropped {
    of: Option<u64>,
    place: Bounds<Pixels>,
    menu: Entity<PopupMenu>,
    from: Option<FocusHandle>,
    _closes: Subscription,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Landing {
    Before,
    After,
    Into,
}

#[derive(Clone)]
struct DraggedMark {
    id: u64,
    title: SharedString,
}

impl Render for DraggedMark {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        chip(self.title.clone(), cx)
    }
}

#[derive(Clone)]
struct Filling {
    tab: WeakEntity<WebTab>,
    browsing: Entity<Browsing>,
    inside: Rc<HashMap<Option<u64>, Vec<Entry>>>,
    root: WeakEntity<PopupMenu>,
    place: Bounds<Pixels>,
}

fn name_of(entry: &Entry) -> String {
    match &entry.url {
        Some(url) => page_name(&entry.name, url),
        None => folder_name(&entry.name),
    }
}

fn landing(along: f32, is_folder: bool) -> Landing {
    let edge = if is_folder { 0.25 } else { 0.5 };
    if along < edge {
        Landing::Before
    } else if along >= 1. - edge {
        Landing::After
    } else {
        Landing::Into
    }
}

fn fitting(widths: impl Iterator<Item = f32>, room: f32) -> usize {
    let (mut used, mut beside_more, mut count) = (0., 0, 0);
    for width in widths {
        used += width;
        if used > room {
            return beside_more;
        }
        count += 1;
        if used + MORE <= room {
            beside_more = count;
        }
    }
    count
}

fn measured(text: &str, window: &Window) -> f32 {
    let run = window.text_style().to_run(text.len());
    let system = window.text_system();
    let line = system.shape_line(text.to_owned().into(), px(TEXT), &[run], None);
    f32::from(line.width).ceil()
}

impl Filling {
    fn rows(
        &self,
        rows: &[Entry],
        depth: usize,
        menu: PopupMenu,
        window: &mut Window,
        cx: &mut Context<PopupMenu>,
    ) -> PopupMenu {
        let menu = grows(menu.min_w(px(200.)).max_w(px(360.)), window);
        if rows.len() > ROWS && depth < DEEPEST {
            return rows
                .chunks(ROWS)
                .enumerate()
                .fold(menu, |menu, (at, part)| {
                    let (this, part) = (self.clone(), part.to_vec());
                    let first = at * ROWS + 1;
                    let label = format!("{first} to {}", first + part.len() - 1);
                    menu.submenu(label, window, cx, move |menu, window, cx| {
                        this.rows(&part, depth + 1, menu, window, cx)
                    })
                });
        }
        rows.iter().fold(menu, |menu, entry| match &entry.url {
            Some(url) => menu.item(self.page(entry.id, name_of(entry), url.clone(), cx)),
            None if depth < DEEPEST => {
                let (this, id) = (self.clone(), entry.id);
                let glyph = icon(IconName::Folder, 14.);
                menu.submenu_with_icon(
                    Some(glyph),
                    name_of(entry),
                    window,
                    cx,
                    move |menu, window, cx| this.folder(id, depth + 1, menu, window, cx),
                )
            }
            None => menu.item(self.deeper(entry)),
        })
    }

    fn folder(
        &self,
        id: u64,
        depth: usize,
        menu: PopupMenu,
        window: &mut Window,
        cx: &mut Context<PopupMenu>,
    ) -> PopupMenu {
        let rows = self.inside.get(&Some(id)).map_or(&[][..], Vec::as_slice);
        let pages = rows.iter().filter(|entry| entry.url.is_some()).count();
        let menu = self.rows(rows, depth, menu, window, cx);
        let (opens, edits) = (self.tab.clone(), self.browsing.clone());
        menu.when(rows.is_empty(), |menu| menu.label("Empty folder"))
            .separator()
            .when(pages > 0, |menu| {
                menu.item(
                    PopupMenuItem::new(format!("Open all ({pages})"))
                        .icon(icon(IconName::Layers, 14.))
                        .on_click(move |_, window, cx| {
                            let tab = opens.clone();
                            after_menu(window, cx, move |window, cx| {
                                tab.update(cx, |tab, cx| tab.open_all(id, window, cx)).ok();
                            });
                        }),
                )
            })
            .item(
                PopupMenuItem::new("Edit folder…")
                    .icon(icon(IconName::SquarePen, 14.))
                    .on_click(move |_, window, cx| {
                        let browsing = edits.clone();
                        after_menu(window, cx, move |window, cx| {
                            edit(&browsing, Draft::of(id, &browsing, cx), window, cx);
                        });
                    }),
            )
    }

    fn deeper(&self, entry: &Entry) -> PopupMenuItem {
        let (tab, id, place) = (self.tab.clone(), entry.id, self.place);
        PopupMenuItem::new(format!("{}…", name_of(entry)))
            .icon(icon(IconName::Folder, 14.))
            .on_click(move |_, window, cx| {
                let tab = tab.clone();
                after_menu(window, cx, move |window, cx| {
                    tab.update(cx, |tab, cx| tab.drop_down(Some(id), place, window, cx))
                        .ok();
                });
            })
    }

    fn page(&self, id: u64, name: String, url: String, cx: &App) -> PopupMenuItem {
        let picture = self.browsing.read(cx).icon(&url);
        let glyph = match picture {
            Some(_) => Icon::empty().size(px(14.)),
            None => icon(IconName::Globe, 14.),
        };
        let (tab, behind, root) = (self.tab.clone(), self.tab.clone(), self.root.clone());
        let (address, label) = (url.clone(), name.clone());
        PopupMenuItem::element(move |_, _| {
            let (behind, address) = (behind.clone(), address.clone());
            let (offers, root) = (behind.clone(), root.clone());
            h_flex()
                .relative()
                .flex_1()
                .min_w_0()
                .children(picture.clone().map(|picture| {
                    h_flex()
                        .absolute()
                        .left(px(-18.))
                        .top_0()
                        .h_full()
                        .child(img(picture).size(px(14.)))
                }))
                .child(
                    div()
                        .min_w_0()
                        .max_w(px(300.))
                        .truncate()
                        .child(name.clone()),
                )
                .on_mouse_down(MouseButton::Middle, move |_, window, cx| {
                    cx.stop_propagation();
                    behind
                        .update(cx, |tab, cx| tab.open_mark(&address, true, window, cx))
                        .ok();
                })
                .on_mouse_down(MouseButton::Right, move |event, window, cx| {
                    cx.stop_propagation();
                    root.update(cx, |_, cx| cx.emit(DismissEvent)).ok();
                    let (tab, at) = (offers.clone(), event.position);
                    after_menu(window, cx, move |_, cx| {
                        tab.update(cx, |_, cx| cx.emit(WebEvent::Offer(Some(id), at)))
                            .ok();
                    });
                })
        })
        .icon(glyph)
        .accessibility_label(label)
        .on_click(move |event, window, cx| {
            let is_behind = event.modifiers().control;
            tab.update(cx, |tab, cx| tab.open_mark(&url, is_behind, window, cx))
                .ok();
        })
    }
}

impl WebTab {
    pub(super) fn shows_bar(&self, cx: &App) -> bool {
        self.driven.is_none()
            && match self.browsing.read(cx).bar(cx) {
                BookmarkBar::Always => true,
                BookmarkBar::StartPage => self.url == START,
                BookmarkBar::Never => false,
            }
    }

    pub fn toggle_bar(&mut self, cx: &mut Context<Self>) {
        let to = if self.shows_bar(cx) {
            BookmarkBar::Never
        } else {
            BookmarkBar::Always
        };
        self.hub
            .change_settings(|settings| settings.bookmark_bar = Some(to), cx);
        cx.notify();
    }

    pub fn is_typing(&self, window: &Window, cx: &App) -> bool {
        self.address.focus_handle(cx).is_focused(window)
    }

    fn can_save(&self, cx: &App) -> bool {
        self.driven.is_none() && is_web(&self.url) && self.browsing.read(cx).marks.is_loaded
    }

    pub fn save_page(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_save(cx) {
            return;
        }
        let known = self.browsing.read(cx).marks.all.saved(&self.url);
        let draft = match known.map(|entry| entry.id) {
            Some(id) => Draft::of(id, &self.browsing, cx),
            None => Draft::page(self.title(), self.url.clone()),
        };
        edit(&self.browsing, draft, window, cx);
    }

    pub(super) fn star(&self, cx: &mut Context<Self>) -> Option<Button> {
        let ink = ink(cx);
        self.can_save(cx).then(|| {
            let is_saved = self.browsing.read(cx).marks.all.saved(&self.url).is_some();
            let tip = if is_saved {
                "Edit bookmark"
            } else {
                "Bookmark the page"
            };
            let color = if is_saved { ink.accent } else { ink.muted };
            tool("web-star", IconName::Star, tip)
                .icon(icon(IconName::Star, 14.).text_color(color))
                .selected(is_saved)
                .on_click(cx.listener(|this, _, window, cx| this.save_page(window, cx)))
        })
    }

    pub fn open_mark(
        &mut self,
        url: &str,
        is_behind: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if is_behind {
            let (url, private) = (url.to_owned(), self.private);
            cx.emit(WebEvent::Link(
                Open::Tab { url, private },
                Destination::Behind,
            ));
        } else {
            self.go(url.to_owned(), window, cx);
        }
    }

    pub fn open_all(&mut self, folder: u64, window: &mut Window, cx: &mut Context<Self>) {
        let pages = self.browsing.read(cx).marks.all.pages(folder);
        let count = pages.len();
        let open = move |this: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
            for url in &pages {
                this.open_mark(url, true, window, cx);
            }
        };
        if count > MANY {
            parts::confirm(
                &cx.entity(),
                format!("Open {}?", plural(count, "page")),
                "Each page opens in its own tab.".to_owned(),
                "Open",
                open,
                window,
                cx,
            );
        } else {
            open(self, window, cx);
        }
    }

    fn drop_down(
        &mut self,
        of: Option<u64>,
        place: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut inside: HashMap<Option<u64>, Vec<Entry>> = HashMap::new();
        for entry in self.browsing.read(cx).marks.all.entries() {
            inside.entry(entry.parent).or_default().push(entry.clone());
        }
        let (tab, browsing, shown) = (cx.weak_entity(), self.browsing.clone(), self.bar_shows);
        let menu = PopupMenu::build(window, cx, move |menu, window, cx| {
            let filling = Filling {
                tab,
                browsing,
                inside: Rc::new(inside),
                root: cx.weak_entity(),
                place,
            };
            match of {
                Some(id) => filling.folder(id, 1, menu, window, cx),
                None => {
                    let rows = filling.inside.get(&None).map_or(&[][..], Vec::as_slice);
                    filling.rows(rows.get(shown..).unwrap_or_default(), 1, menu, window, cx)
                }
            }
        });
        let from = window.focused(cx);
        window.focus(&menu.focus_handle(cx), cx);
        self.dropped = Some(Dropped {
            of,
            place,
            from,
            _closes: cx.subscribe_in(&menu, window, |this, menu, _: &DismissEvent, window, cx| {
                let from = this.dropped.take().and_then(|dropped| dropped.from);
                if let Some(from) = from
                    && menu.focus_handle(cx).contains_focused(window, cx)
                {
                    window.focus(&from, cx);
                }
                cx.notify();
            }),
            menu,
        });
        cx.notify();
    }

    fn drops(
        &self,
        of: Option<u64>,
        place: &Rc<Cell<Bounds<Pixels>>>,
        cx: &Context<Self>,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + use<> {
        let (place, this) = (place.clone(), cx.weak_entity());
        move |event, window, cx| {
            this.update(cx, |this, cx| {
                let was_open = this.was_dropped.take() == Some(of);
                if !was_open || matches!(event, ClickEvent::Keyboard(_)) {
                    this.drop_down(of, place.get(), window, cx);
                }
            })
            .ok();
        }
    }

    fn land(&mut self, dragged: u64, cx: &mut Context<Self>) {
        let landing = self.landing.take();
        self.browsing.update(cx, |browsing, cx| {
            browsing.change_marks(
                |all| match landing {
                    Some((over, Landing::Into)) => all.place(dragged, Some(over), None),
                    Some((over, Landing::Before)) => all.place(dragged, None, Some(over)),
                    Some((over, Landing::After)) => {
                        let mut row = all.children(None).map(|entry| entry.id);
                        let next = row.by_ref().find(|id| *id == over).and(row.next());
                        drop(row);
                        all.place(dragged, None, next)
                    }
                    None => all.place(dragged, None, None),
                },
                cx,
            );
        });
        cx.notify();
    }

    fn bar_key(
        &mut self,
        id: u64,
        place: Bounds<Pixels>,
        event: &KeyDownEvent,
        cx: &mut Context<Self>,
    ) {
        let Keystroke { key, modifiers, .. } = &event.keystroke;
        let is_moving = modifiers.control && modifiers.shift;
        match key.as_str() {
            "menu" => {}
            "f10" if modifiers.shift => {}
            "left" | "right" if is_moving => {
                let forward = key == "right";
                self.browsing.update(cx, |browsing, cx| {
                    browsing.change_marks(|all| all.step(id, forward), cx);
                });
                return cx.stop_propagation();
            }
            _ => return,
        }
        cx.stop_propagation();
        cx.emit(WebEvent::Offer(Some(id), place.bottom_left()));
    }

    fn mark(&self, entry: &Entry, label: Option<String>, ink: &Ink, cx: &Context<Self>) -> Div {
        let (id, name) = (entry.id, name_of(entry));
        let is_folder = entry.url.is_none();
        let place = Rc::<Cell<Bounds<Pixels>>>::default();
        let (placed, keyed, called) = (place.clone(), place.clone(), name.clone());
        let is_open = self
            .dropped
            .as_ref()
            .is_some_and(|dropped| dropped.of == Some(id));
        let landing_here = self
            .landing
            .filter(|(over, _)| *over == id && cx.has_active_drag())
            .map(|(_, landing)| landing);
        let picture = entry
            .url
            .as_deref()
            .and_then(|url| self.browsing.read(cx).icon(url));
        let glyph = match picture {
            Some(picture) => img(picture)
                .size(px(14.))
                .flex_shrink_0()
                .into_any_element(),
            None => icon(
                if is_folder {
                    IconName::Folder
                } else {
                    IconName::Globe
                },
                14.,
            )
            .flex_shrink_0()
            .text_color(ink.muted)
            .into_any_element(),
        };
        let told = match &entry.url {
            Some(url) if name_of(entry) != page_name("", url) => format!("{name}\n{url}"),
            Some(url) => url.clone(),
            None => name.clone(),
        };
        let item = h_flex()
            .id(("bookmark", id))
            .debug_selector(move || called)
            .pressable(name.clone(), ink)
            .h(px(24.))
            .px_2()
            .gap_1p5()
            .rounded(corner(6.))
            .border_1()
            .border_color(transparent_black())
            .cursor_pointer()
            .hover(|style| style.bg(ink.raised))
            .when(is_open || landing_here == Some(Landing::Into), |this| {
                this.bg(ink.overlay)
            })
            .child(glyph)
            .children(label.map(|label| div().max_w(px(MOST_NAME)).truncate().child(label)))
            .when(!is_open, |this| this.tooltip(tip(told)))
            .on_drag(
                DraggedMark {
                    id,
                    title: name.into(),
                },
                |dragged, _, _, cx| cx.new(|_| dragged.clone()),
            )
            .on_drag_move(
                cx.listener(move |this, event: &DragMoveEvent<DraggedMark>, _, cx| {
                    let (at, bounds) = (event.event.position, event.bounds);
                    if !bounds.contains(&at) {
                        return;
                    }
                    let along = f32::from(at.x - bounds.left()) / f32::from(bounds.size.width);
                    let landing = Some((id, landing(along, is_folder)));
                    if this.landing != landing {
                        this.landing = landing;
                        cx.notify();
                    }
                }),
            )
            .on_drop(cx.listener(|this, dragged: &DraggedMark, _, cx| {
                cx.stop_propagation();
                this.land(dragged.id, cx);
            }))
            .on_key_down(cx.listener(move |this, event, _, cx| {
                this.bar_key(id, keyed.get(), event, cx);
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |_, event: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    cx.emit(WebEvent::Offer(Some(id), event.position));
                }),
            );
        let item = match entry.url.clone() {
            Some(url) => {
                let behind = url.clone();
                item.on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                    this.open_mark(&url, event.modifiers().control, window, cx);
                }))
                .on_mouse_down(
                    MouseButton::Middle,
                    cx.listener(move |this, _, window, cx| {
                        this.open_mark(&behind, true, window, cx);
                    }),
                )
            }
            None => item
                .on_click(self.drops(Some(id), &place, cx))
                .on_mouse_down(
                    MouseButton::Middle,
                    cx.listener(move |this, _, window, cx| this.open_all(id, window, cx)),
                ),
        };
        let line = |line: Div| {
            line.absolute()
                .top(px(3.))
                .bottom(px(3.))
                .w(px(2.))
                .bg(ink.text)
        };
        div()
            .relative()
            .flex_shrink_0()
            .on_prepaint(move |bounds, _, _| placed.set(bounds))
            .child(item)
            .children(match landing_here {
                Some(Landing::Before) => Some(line(div()).left(px(-1.))),
                Some(Landing::After) => Some(line(div()).right(px(-1.))),
                _ => None,
            })
    }

    pub(super) fn bookmark_bar(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        if !self.shows_bar(cx) {
            self.dropped = None;
            return None;
        }
        let ink = ink(cx);
        let browsing = self.browsing.clone();
        let marks = &browsing.read(cx).marks;
        let room = match self.bar_width.get() {
            width if width > px(0.) => width,
            _ => window.viewport_size().width,
        };
        let row = marks.all.children(None).collect::<Vec<_>>();
        let label = |entry: &Entry| {
            let url = entry.url.as_deref()?;
            let is_bare = entry.name.trim().is_empty() && browsing.read(cx).icon(url).is_some();
            (!is_bare).then(|| name_of(entry))
        };
        let label = |entry: &Entry| match entry.url {
            Some(_) => label(entry),
            None => Some(name_of(entry)),
        };
        let widths = row.iter().map(|entry| {
            label(entry).map_or(ICON_ONLY, |label| {
                measured(&label, window).min(MOST_NAME) + AROUND_NAME
            })
        });
        let shown = fitting(widths, f32::from(room) - SIDES);
        let items = row[..shown]
            .iter()
            .map(|entry| self.mark(entry, label(entry), ink, cx))
            .collect::<Vec<_>>();
        let has_more = shown < row.len();
        let is_bare = marks.all.is_empty() && marks.is_loaded;
        self.bar_shows = shown;
        let place = Rc::<Cell<Bounds<Pixels>>>::default();
        let (placed, asked) = (place.clone(), browsing.clone());
        let bar = h_flex()
            .h(px(30.))
            .flex_shrink_0()
            .px_2()
            .overflow_hidden()
            .border_b_1()
            .border_color(ink.outline)
            .text_size(px(TEXT))
            .text_color(ink.text)
            .debug_selector(|| "bookmark-bar".to_owned())
            .capture_any_mouse_down(cx.listener(|this, event: &MouseDownEvent, _, _| {
                this.take_over();
                this.was_dropped = this
                    .dropped
                    .as_ref()
                    .filter(|_| event.button == MouseButton::Left)
                    .map(|dropped| dropped.of);
            }))
            .on_drop(cx.listener(|this, dragged: &DraggedMark, _, cx| {
                this.landing = None;
                this.land(dragged.id, cx);
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|_, event: &MouseDownEvent, _, cx| {
                    cx.emit(WebEvent::Offer(None, event.position));
                }),
            )
            .children(items)
            .when(is_bare, |this| {
                this.child(
                    parts::small_button("bring-in", "Bring in bookmarks…")
                        .icon(icon(IconName::Bookmark, 13.))
                        .on_click(move |_, window, cx| bring_in(&asked, window, cx)),
                )
            })
            .child(div().flex_1())
            .when(has_more, |this| {
                this.child(
                    div()
                        .on_prepaint(move |bounds, _, _| placed.set(bounds))
                        .child(
                            tool("more-bookmarks", IconName::ChevronsRight, "More bookmarks")
                                .on_click(self.drops(None, &place, cx)),
                        ),
                )
            });
        let dropped = self.dropped.as_ref().map(|dropped| {
            beside(
                dropped.place,
                Placement::Bottom,
                if dropped.of.is_some() {
                    Align::Start
                } else {
                    Align::End
                },
                coming(&dropped.menu, -GAP),
                cx,
            )
        });
        Some(follow_size(bar, |size| size.width, &self.bar_width, cx).children(dropped))
    }

    pub fn offer_bar(&self, window: &mut Window, cx: &mut Context<Self>) -> Entity<PopupMenu> {
        let is_loaded = self.browsing.read(cx).marks.is_loaded;
        let (asked, named, this) = (self.browsing.clone(), self.browsing.clone(), cx.entity());
        PopupMenu::build(window, cx, move |menu, _, _| {
            menu.min_w(px(190.))
                .item(
                    PopupMenuItem::new("New folder…")
                        .icon(icon(IconName::FolderPlus, 14.))
                        .disabled(!is_loaded)
                        .on_click(move |_, window, cx| {
                            let browsing = named.clone();
                            after_menu(window, cx, move |window, cx| {
                                new_folder(&browsing, None, window, cx);
                            });
                        }),
                )
                .item(
                    PopupMenuItem::new("Bring in bookmarks…")
                        .icon(icon(IconName::Bookmark, 14.))
                        .disabled(!is_loaded)
                        .on_click(move |_, window, cx| {
                            let browsing = asked.clone();
                            after_menu(window, cx, move |window, cx| {
                                bring_in(&browsing, window, cx);
                            });
                        }),
                )
                .separator()
                .item(parts::entry(
                    &this,
                    "Hide the bookmark bar",
                    IconName::Minus,
                    |this, _, cx| this.toggle_bar(cx),
                ))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn the_bar_holds_as_many_as_fit_beside_the_menu_at_its_end() {
        for (widths, room, wanted) in [
            (vec![], 100., 0),
            (vec![50., 50.], 100., 2),
            (vec![50., 50., 1.], 100., 1),
            (vec![200.], 100., 0),
            (vec![40.; 9], 160., 3),
            (vec![40.; 9], 10., 0),
        ] {
            let shown = fitting(widths.iter().copied(), room);
            assert_eq!(shown, wanted, "{widths:?}");
            let used = widths[..shown].iter().sum::<f32>();
            let more = if shown < widths.len() { MORE } else { 0. };
            assert!(shown == 0 || used + more <= room);
        }
    }

    #[test]
    fn a_drop_lands_beside_a_page_and_inside_a_folder() {
        for (along, page, folder) in [
            (0., Landing::Before, Landing::Before),
            (0.4, Landing::Before, Landing::Into),
            (0.6, Landing::After, Landing::Into),
            (0.9, Landing::After, Landing::After),
        ] {
            assert_eq!(landing(along, false), page);
            assert_eq!(landing(along, true), folder);
        }
    }
}
