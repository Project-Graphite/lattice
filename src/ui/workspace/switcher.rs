use super::layouts::outline;
use super::{Dragged, Load, Workspace};
use crate::scopes::Sight;
use crate::theme::ink;
use crate::ui::drag::chip;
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
struct DraggedSpace {
    id: u64,
    name: SharedString,
}

impl Render for DraggedSpace {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        chip(self.name.clone(), cx)
    }
}

impl Workspace {
    pub(super) fn has_switcher(&self, cx: &App) -> bool {
        self.spaces.len() > 1 || self.hub.read(cx).screens.all().len() > 1
    }

    pub(super) fn switcher(&self, room: f32, cx: &mut Context<Self>) -> Div {
        let each = room / self.spaces.len() as f32;
        h_flex()
            .h_full()
            .pl(px(6.))
            .gap(px(2.))
            .children((0..self.spaces.len()).map(|at| self.space_entry(at, each < NARROW, cx)))
            .child(
                div().flex_shrink_0().occlude().pl_1().child(
                    tool("new-workspace", IconName::Plus, "New workspace")
                        .on_click(cx.listener(|this, _, window, cx| this.show_layouts(window, cx))),
                ),
            )
    }

    fn space_entry(&self, at: usize, tight: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let ink = ink(cx);
        let space = &self.spaces[at];
        let (id, name) = (space.id, SharedString::from(space.name()));
        let shown = at == self.shown;
        let state = self.space_activity(at, cx);
        let hub = self.hub.read(cx);
        let places = space
            .folders
            .iter()
            .map(|folder| hub.short(folder))
            .collect::<Vec<_>>();
        let dragged = DraggedSpace {
            id,
            name: name.clone(),
        };
        let marked = state.is_some();
        let said = state.as_ref().map(|(_, text)| text.clone());
        let mark = state.map(|(activity, _)| state_mark(activity, cx));
        let color = if shown { ink.text } else { ink.faint };
        let group = space
            .group
            .and_then(|id| hub.state.groups.get(id))
            .map(|group| icon(group.mark.icon(), 12.));
        let picture = match group {
            Some(mark) => mark.into_any_element(),
            None => outline(self.panes_of(at), color, ink).into_any_element(),
        };
        h_flex()
            .id(("space", id as usize))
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
            .rounded(px(7.))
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
            .child(div().flex_1().min_w_0().truncate().child(name.clone()))
            .when(!tight || (shown && !marked), |this| {
                this.child(
                    div()
                        .id(("close-space", id as usize))
                        .size(px(18.))
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(4.))
                        .invisible()
                        .group_hover("space", |style| style.visible())
                        .hover(|style| style.bg(ink.outline_strong))
                        .child(icon(IconName::Close, 12.))
                        .tooltip(|window, cx| Tooltip::new("Close workspace").build(window, cx))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.close_space(id, window, cx);
                        })),
                )
            })
            .tooltip({
                let name = name.clone();
                move |window, cx| {
                    let (name, places, said) = (name.clone(), places.clone(), said.clone());
                    Tooltip::element(move |_, cx| {
                        div()
                            .max_w(px(420.))
                            .child(div().truncate().child(name.clone()))
                            .children(places.iter().chain(&said).map(|line| {
                                div()
                                    .truncate()
                                    .text_color(crate::theme::ink(cx).muted)
                                    .child(line.clone())
                            }))
                    })
                    .build(window, cx)
                }
            })
            .on_click(cx.listener(move |this, _, window, cx| this.show_space(at, window, cx)))
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |this, _, window, cx| this.close_space(id, window, cx)),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    let menu = this.space_menu(id, window, cx);
                    this.show_menu(event.position, menu, window, cx);
                }),
            )
            .on_drag(dragged, |dragged, _, _, cx| cx.new(|_| dragged.clone()))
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
                match dragged.load.clone() {
                    Load::Tab(tab) => this.move_to_space(tab, id, window, cx),
                    Load::Open(open) => {
                        this.show_space(at, window, cx);
                        this.open(open, window, cx);
                    }
                }
            }))
    }

    fn space_menu(
        &mut self,
        id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<PopupMenu> {
        let this = cx.weak_entity();
        let folders = self
            .spaces
            .iter()
            .find(|space| space.id == id)
            .map(|space| space.folders.clone())
            .unwrap_or_default();
        let hub = self.hub.read(cx);
        let windows = hub
            .screens
            .beside(window.window_handle())
            .filter_map(|screen| {
                let other = screen.workspace.upgrade()?;
                Some((other.read(cx).shown_name(), screen.clone()))
            })
            .collect::<Vec<_>>();
        let sight = Sight {
            scopes: &hub.scopes,
            space: id,
        };
        let (alone, everything) = (sight.is_alone(), sight.everything());
        let apart = self.can_move_out(id);
        PopupMenu::build(window, cx, move |menu, _, _| {
            type Act = fn(&mut Workspace, u64, &mut Window, &mut Context<Workspace>);
            let item = |label: &'static str, glyph, act: Act| {
                let this = this.clone();
                PopupMenuItem::new(label)
                    .icon(icon(glyph, 14.))
                    .on_click(move |_, window, cx| {
                        this.update(cx, |this, cx| act(this, id, window, cx)).ok();
                    })
            };
            let mut menu = menu
                .min_w(px(210.))
                .item(item(
                    "Rename",
                    IconName::SquarePen,
                    |this, id, window, cx| this.rename_space(id, window, cx),
                ))
                .item(item(
                    "Add a folder…",
                    IconName::FolderPlus,
                    |this, id, window, cx| this.add_folder(id, window, cx),
                ));
            if folders.len() > 1 {
                for folder in folders.clone() {
                    let this = this.clone();
                    menu = menu.item(
                        PopupMenuItem::new(format!("Remove {}", crate::files::name(&folder)))
                            .icon(icon(IconName::Folder, 14.))
                            .on_click(move |_, _, cx| {
                                this.update(cx, |this, cx| this.remove_folder(id, &folder, cx))
                                    .ok();
                            }),
                    );
                }
            }
            menu = menu.separator();
            if apart {
                menu = menu.item(item(
                    "Move to its own window",
                    IconName::ExternalLink,
                    |this, id, window, cx| this.move_out(id, window, cx),
                ));
            }
            for (name, screen) in windows {
                let this = this.clone();
                menu = menu.item(
                    PopupMenuItem::new(format!("Move to {name}'s window"))
                        .icon(icon(IconName::AppWindow, 14.))
                        .on_click(move |_, window, cx| {
                            let screen = screen.clone();
                            this.update(cx, |this, cx| this.move_into(id, screen, window, cx))
                                .ok();
                        }),
                );
            }
            if !alone {
                let this = this.clone();
                menu = menu.item(
                    PopupMenuItem::new(if everything {
                        "Show only its own sessions"
                    } else {
                        "Show every session here"
                    })
                    .icon(icon(IconName::ListFilter, 14.))
                    .on_click(move |_, _, cx| {
                        this.update(cx, |this, cx| {
                            if let Some(at) = this.space_at(id) {
                                this.show_everything(at, !everything, cx);
                            }
                        })
                        .ok();
                    }),
                );
            }
            menu.separator().item(item(
                "Close workspace",
                IconName::Close,
                |this, id, window, cx| this.close_space(id, window, cx),
            ))
        })
    }
}
