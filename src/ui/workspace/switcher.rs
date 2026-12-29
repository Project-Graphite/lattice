use super::crossing::follow_from_the_start;
use super::layout::Aim;
use super::layouts::outline;
use super::tabs::spoken;
use super::{DeedOn, Dragged, GoToWorkspace, NewWorkspace, Workspace};
use crate::custom::WORKSPACES;
use crate::scopes::{self, Scope, lead};
use crate::settings::{Accent, TopStrip};
use crate::system::ADD_FOLDER;
use crate::theme::{corner, ink, marked};
use crate::ui::drag::chip;
use crate::ui::parts::{Pressed, cross, grows, menu_item, one_line};
use crate::ui::{icon, state_mark, tool};
use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

const PILL: f32 = 28.;
const WIDEST: f32 = 180.;
const NARROW: f32 = 92.;

#[derive(Clone)]
pub(super) struct DraggedSpace {
    pub id: u64,
    pub name: SharedString,
}

impl DraggedSpace {
    fn preview(&self, _: Point<Pixels>, window: &mut Window, cx: &mut App) -> Entity<Self> {
        follow_from_the_start(self.clone(), window, cx)
    }
}

impl Render for DraggedSpace {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        chip(self.name.clone(), cx)
    }
}

pub(super) fn spot(colour: Option<Hsla>) -> Div {
    div()
        .size(px(9.))
        .flex_shrink_0()
        .rounded(px(3.))
        .when_some(colour, |spot, colour| spot.bg(colour))
}

pub(super) fn painted(name: impl Into<SharedString>, colour: Option<Accent>) -> PopupMenuItem {
    let name = name.into();
    let shown = name.clone();
    PopupMenuItem::element(move |_, cx| {
        h_flex()
            .gap_2()
            .child(spot(colour.and_then(|colour| marked(colour, cx))))
            .child(shown.clone())
    })
    .accessibility_label(name)
}

pub(super) fn colours(
    menu: PopupMenu,
    now: Option<Accent>,
    has_none: bool,
    colour: impl Fn(Option<Accent>, &mut Window, &mut App) + Clone + 'static,
) -> PopupMenu {
    let named = Accent::CHOICES
        .into_iter()
        .filter(|(_, colour)| *colour != Accent::OfTheTheme)
        .map(|(name, colour)| (name, Some(colour)));
    has_none
        .then_some(("None", None))
        .into_iter()
        .chain(named)
        .fold(menu, |menu, (name, choice)| {
            let colour = colour.clone();
            menu.item(
                painted(name, choice)
                    .checked(choice == now)
                    .on_click(move |_, window, cx| colour(choice, window, cx)),
            )
        })
}

impl Workspace {
    fn in_strip(&self, cx: &App) -> Vec<usize> {
        let hub = self.hub.read(cx);
        match hub.settings.workspaces.strip {
            _ if hub.hides("workspace-strip") => Vec::new(),
            TopStrip::Layouts => self.family(),
            TopStrip::Workspaces => (0..self.spaces.len()).collect(),
            TopStrip::Hidden => Vec::new(),
        }
    }

    pub(super) fn has_switcher(&self, cx: &App) -> bool {
        self.in_strip(cx).len() > 1
    }

    pub(super) fn switcher(&self, room: f32, cx: &mut Context<Self>) -> Div {
        let shown = self.in_strip(cx);
        let each = room / shown.len() as f32;
        h_flex()
            .h_full()
            .pl(px(6.))
            .gap(px(2.))
            .children(
                shown
                    .into_iter()
                    .map(|at| self.space_entry(at, each < NARROW, cx)),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .occlude()
                    .pl_1()
                    .child(tool("new-layout", IconName::Plus, "New layout").on_click(
                        cx.listener(|this, _, window, cx| this.show_layouts(window, cx)),
                    )),
            )
    }

    fn space_entry(&self, at: usize, tight: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let ink = ink(cx);
        let space = &self.spaces[at];
        let (id, name) = (space.id, SharedString::from(space.name()));
        let shown = at == self.shown;
        let is_layout = space.parent.is_some();
        let state = self.space_activity(at, cx);
        let hub = self.hub.read(cx);
        let closes = is_layout || hub.settings.workspaces.strip == TopStrip::Workspaces;
        let places = space.folders.iter().map(|folder| hub.short(folder));
        let places = places
            .chain(state.as_ref().map(|(_, said)| said.clone()))
            .collect();
        let dragged = DraggedSpace {
            id,
            name: name.clone(),
        };
        let marked = state.is_some();
        let mark = state.map(|(activity, _)| state_mark(activity, cx));
        let usual = if shown { ink.text } else { ink.faint };
        let color = self.colour_of(id, cx).unwrap_or(usual);
        let group = space
            .group
            .and_then(|id| hub.state.groups.get(id))
            .map(|group| icon(group.mark.icon(), 12.).text_color(color));
        let picture = match group {
            Some(mark) => mark.into_any_element(),
            None => outline(self.panes_of(at), color, ink).into_any_element(),
        };
        h_flex()
            .id(("space", id as usize))
            .named(name.clone())
            .role(Role::Tab)
            .aria_selected(shown)
            .group("space")
            .occlude()
            .flex_1()
            .min_w_0()
            .max_w(px(WIDEST))
            .h(px(PILL))
            .pl_2p5()
            .pr_1()
            .gap_1p5()
            .when(tight, |this| this.pl_1p5().gap_1())
            .rounded(corner(7.))
            .cursor_pointer()
            .text_size(px(12.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(if shown { ink.text } else { ink.muted })
            .map(|this| {
                if shown {
                    this.bg(ink.overlay)
                        .border_1()
                        .border_color(ink.outline_strong)
                } else {
                    this.border_1()
                        .border_color(transparent_black())
                        .hover(|style| style.bg(ink.raised).text_color(ink.text))
                }
            })
            .when(!tight, |this| this.child(picture))
            .children(mark)
            .child(one_line(name.clone()))
            .when(closes && (!tight || (shown && !marked)), |this| {
                this.child(
                    cross(("close-space", id as usize), ink)
                        .size(px(18.))
                        .flex_shrink_0()
                        .invisible()
                        .group_hover("space", |style| style.visible())
                        .tooltip(move |window, cx| {
                            Tooltip::new(if is_layout {
                                "Close layout"
                            } else {
                                "Close workspace"
                            })
                            .build(window, cx)
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.close_space(id, window, cx);
                        })),
                )
            })
            .tooltip(spoken(name, places))
            .on_click(cx.listener(move |this, _, window, cx| this.show_space(at, window, cx)))
            .when(closes, |this| {
                this.on_mouse_down(
                    MouseButton::Middle,
                    cx.listener(move |this, _, window, cx| this.close_space(id, window, cx)),
                )
            })
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    let items = this.space_items(id, cx);
                    let menu = PopupMenu::build(window, cx, items);
                    this.show_menu(event.position, menu, window, cx);
                }),
            )
            .on_drag(dragged, DraggedSpace::preview)
            .drag_over::<DraggedSpace>(move |style, _, _, cx| {
                style.border_color(crate::theme::ink(cx).muted)
            })
            .drag_over::<Dragged>(move |style, _, _, cx| {
                style
                    .bg(cx.theme().list_hover)
                    .border_color(crate::theme::ink(cx).text)
            })
            .on_drop(cx.listener(move |this, dragged: &DraggedSpace, _, cx| {
                this.move_space(dragged.id, id, cx);
            }))
            .on_drop(cx.listener(move |this, dragged: &Dragged, window, cx| {
                this.aim = None;
                this.land(dragged.load.clone(), Aim::Space(id), window, cx);
            }))
            .on_drag_move(
                cx.listener(move |this, event: &DragMoveEvent<Dragged>, _, cx| {
                    let aimed = this.aim == Some(Aim::Space(id));
                    if event.bounds.contains(&event.event.position) != aimed {
                        this.aim = (!aimed).then_some(Aim::Space(id));
                        cx.notify();
                    }
                }),
            )
    }

    pub(super) fn workspaces_menu(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<PopupMenu> {
        let hub = self.hub.read(cx);
        let here = lead(&hub.scopes, self.spaces[self.shown].id);
        let neighbours = hub.neighbours(here);
        let numbered = self.leads();
        let this = cx.weak_entity();
        let has_colours = hub.scopes.iter().any(|scope| scope.colour.is_some());
        let row = |scope: &Scope| {
            let this = this.clone();
            let colour = scope.colour.and_then(|colour| marked(colour, cx));
            let (space, name) = (scope.space, SharedString::from(scope.name.clone()));
            let state = neighbours
                .iter()
                .find(|neighbour| neighbour.space == space)
                .map(|neighbour| (neighbour.activity, neighbour.said.clone()));
            let number = numbered
                .iter()
                .position(|&at| self.spaces[at].id == space)
                .filter(|&number| number < WORKSPACES.len());
            let dragged = self.space_at(space).map(|_| DraggedSpace {
                id: space,
                name: name.clone(),
            });
            PopupMenuItem::element({
                let (this, name) = (this.clone(), name.clone());
                move |_, cx| {
                    let muted = ink(cx).muted;
                    h_flex()
                        .id(("workspace", space as usize))
                        .flex_1()
                        .when_some(dragged.clone(), |row, dragged| {
                            let this = this.clone();
                            row.on_drag(dragged, move |dragged, at, window, cx| {
                                this.update(cx, |this, cx| {
                                    this.menu = None;
                                    cx.notify();
                                })
                                .ok();
                                dragged.preview(at, window, cx)
                            })
                        })
                        .gap_2()
                        .when(has_colours, |row| row.child(spot(colour)))
                        .child(div().max_w(px(260.)).truncate().child(name.clone()))
                        .children(state.clone().map(|(activity, said)| {
                            h_flex()
                                .gap_1p5()
                                .text_size(px(11.5))
                                .text_color(muted)
                                .child(state_mark(activity, cx))
                                .child(said)
                        }))
                }
            })
            .accessibility_label(name)
            .checked(space == here)
            .when_some(number, |item, number| {
                item.action(Box::new(GoToWorkspace(number + 1)))
            })
            .on_click(move |_, window, cx| {
                this.update(cx, |this, cx| this.show_workspace(space, window, cx))
                    .ok();
            })
        };
        let (closed, open) = hub
            .scopes
            .iter()
            .filter(|scope| lead(&hub.scopes, scope.space) == scope.space)
            .partition::<Vec<_>, _>(|scope| scope.closed);
        let [open, closed] =
            [open, closed].map(|scopes| scopes.into_iter().map(row).collect::<Vec<_>>());
        let items = self.space_items(self.spaces[self.lead_of(self.shown)].id, cx);
        PopupMenu::build(window, cx, move |menu, window, cx| {
            let menu = open.into_iter().fold(grows(menu, window), PopupMenu::item);
            let menu = if closed.is_empty() {
                menu
            } else {
                closed
                    .into_iter()
                    .fold(menu.separator().label("Closed"), PopupMenu::item)
            };
            items(
                menu.separator()
                    .item(
                        PopupMenuItem::new("Open a workspace…")
                            .icon(icon(IconName::Plus, 14.))
                            .action(Box::new(NewWorkspace)),
                    )
                    .separator(),
                window,
                cx,
            )
        })
    }

    fn space_items(
        &self,
        id: u64,
        cx: &mut Context<Self>,
    ) -> impl FnOnce(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + use<> {
        let this = cx.weak_entity();
        let space = self.spaces.iter().find(|space| space.id == id);
        let folders = space.map_or_else(Vec::new, |space| space.folders.clone());
        let is_layout = space.is_some_and(|space| space.parent.is_some());
        let closing = if is_layout {
            "Close layout"
        } else {
            "Close workspace"
        };
        let hub = self.hub.read(cx);
        let colour = scopes::colour(&hub.scopes, id);
        let windows = self.other_windows(cx);
        let sight = hub.sight(id);
        let (alone, everything) = (sight.is_alone(), sight.everything());
        let apart = self.can_move_out(id);
        move |menu, window, cx| {
            let item = |label: &'static str, glyph, act: DeedOn| {
                menu_item(&this, label, glyph, move |this, window, cx| {
                    act(this, id, window, cx);
                })
            };
            let mut menu = menu
                .min_w(px(210.))
                .item(item("Rename", IconName::SquarePen, Self::rename_space))
                .item(item(ADD_FOLDER, IconName::FolderPlus, Self::add_folder));
            if folders.len() > 1 {
                for folder in folders {
                    let label = format!("Remove {}", crate::files::name(&folder));
                    menu = menu.item(menu_item(
                        &this,
                        label,
                        IconName::Folder,
                        move |this, _, cx| {
                            this.remove_folder(id, &folder, cx);
                        },
                    ));
                }
            }
            if !is_layout {
                let this = this.clone();
                menu = menu.submenu_with_icon(
                    Some(icon(IconName::Palette, 14.)),
                    "Colour",
                    window,
                    cx,
                    move |menu, _, _| {
                        let this = this.clone();
                        colours(menu, colour, true, move |colour, _, cx| {
                            this.update(cx, |this, cx| this.colour_space(id, colour, cx))
                                .ok();
                        })
                    },
                );
            }
            menu = menu.separator();
            if apart {
                let label = "Move to its own window";
                menu = menu.item(item(label, IconName::ExternalLink, Self::move_out));
            }
            for (name, screen) in windows {
                let label = format!("Move to {name}'s window");
                menu = menu.item(menu_item(
                    &this,
                    label,
                    IconName::AppWindow,
                    move |this, window, cx| {
                        this.move_into(id, screen.clone(), window, cx);
                    },
                ));
            }
            if !alone {
                let label = if everything {
                    "Only this workspace's sessions"
                } else {
                    "Show every session here"
                };
                menu = menu.item(menu_item(
                    &this,
                    label,
                    IconName::ListFilter,
                    move |this, _, cx| {
                        if let Some(at) = this.space_at(id) {
                            this.show_everything(at, !everything, cx);
                        }
                    },
                ));
            }
            menu.separator()
                .item(item(closing, IconName::Close, Self::close_space))
        }
    }
}
