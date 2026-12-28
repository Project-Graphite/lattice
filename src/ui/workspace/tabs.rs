use super::layout::Aim;
use super::{BOTTOM, DeedOn, Dragged, Load, NewSession, View, Workspace};
use crate::live::Activity;
use crate::panes::{GAP, Side};
use crate::system::WINDOW_BUTTONS;
use crate::theme::{corner, ink};
use crate::ui::export::copy_menu;
use crate::ui::groups::add_menu;
use crate::ui::handover::continue_elsewhere;
use crate::ui::motion::{fade, glide};
use crate::ui::parts::{Pressed, cross, entry, menu_item};
use crate::ui::session::{SessionTab, call_item};
use crate::ui::{Open, asleep_mark, icon, state_mark, tool, web};
use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, TitleBar, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

const ROW: f32 = 36.;
const PILL: f32 = 28.;
const AREA_BUTTONS: f32 = 104.;
const PLUS: f32 = 34.;
const GRIP: f32 = 40.;
const WIDEST: f32 = 208.;
const ROOMY: f32 = 132.;
const LABELLED: f32 = 56.;
const PINNED: f32 = 36.;
const EDGE: f32 = 6.;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Strip {
    pinned: usize,
    tab: f32,
    first: usize,
    rows: usize,
    lead: f32,
}

impl Strip {
    #[cfg(test)]
    fn fit(count: usize, window: f32) -> Self {
        Self::of(count, 0, window, true)
    }

    fn within(count: usize, width: f32, lead: f32, trail: f32) -> Self {
        let top = (width - lead - trail - PLUS).max(PLUS);
        let bottom = (width - lead - PLUS).max(PLUS);
        let roomy = (top / ROOMY) as usize;
        if count <= roomy {
            return Self {
                pinned: 0,
                tab: (top / count.max(1) as f32).min(WIDEST),
                first: count,
                rows: 1,
                lead,
            };
        }
        let first = (roomy.max(1)..count)
            .find(|first| first + (bottom * *first as f32 / top) as usize >= count)
            .unwrap_or(count);
        Self {
            pinned: 0,
            tab: top / first as f32,
            first,
            rows: 2,
            lead,
        }
    }

    fn of(count: usize, pinned: usize, width: f32, buttons: bool) -> Self {
        let trail = if buttons {
            WINDOW_BUTTONS + AREA_BUTTONS + GRIP
        } else {
            0.
        };
        let small = pinned as f32 * PINNED;
        if EDGE + small + LABELLED + PLUS + trail > width {
            return Self::within(count, width, EDGE, trail);
        }
        Self {
            pinned,
            ..Self::within(count - pinned, width, EDGE + small, trail)
        }
    }

    fn wide(self, at: usize) -> f32 {
        if at < self.pinned { PINNED } else { self.tab }
    }

    fn place(self, at: usize) -> (usize, f32) {
        let Some(at) = at.checked_sub(self.pinned) else {
            return (0, self.lead - (self.pinned - at) as f32 * PINNED);
        };
        let (row, column) = if self.rows == 1 || at < self.first {
            (0, at)
        } else {
            (1, at - self.first)
        };
        (row, self.lead + column as f32 * self.tab)
    }

    fn at(self, x: f32, y: f32) -> usize {
        if y < ROW && x < self.lead {
            let start = self.lead - self.pinned as f32 * PINNED;
            return ((x - start).max(0.) / PINNED) as usize;
        }
        let column = ((x - self.lead).max(0.) / self.tab) as usize;
        self.pinned
            + match self.rows {
                1 => column.min(self.first),
                _ if y >= ROW => self.first + column,
                _ => column.min(self.first.saturating_sub(1)),
            }
    }
}

pub(super) fn spoken(
    name: impl Into<SharedString>,
    lines: Vec<String>,
) -> impl Fn(&mut Window, &mut App) -> AnyView {
    let name = name.into();
    move |window, cx| {
        let (name, lines) = (name.clone(), lines.clone());
        Tooltip::element(move |_, cx| {
            div()
                .max_w(px(420.))
                .child(div().truncate().child(name.clone()))
                .children(lines.iter().filter(|line| !line.is_empty()).map(|line| {
                    div()
                        .truncate()
                        .text_color(crate::theme::ink(cx).muted)
                        .child(line.clone())
                }))
        })
        .build(window, cx)
    }
}

impl Workspace {
    pub(super) fn line_up(&mut self) {
        let pinned = self
            .tabs
            .iter()
            .filter(|tab| tab.pinned)
            .map(|tab| tab.id)
            .collect::<Vec<_>>();
        for pane in self
            .panes
            .leaves_mut()
            .into_iter()
            .chain(std::iter::once(&mut self.bottom))
        {
            pane.tabs.sort_by_key(|id| !pinned.contains(id));
        }
    }

    pub(super) fn pin(&mut self, id: u64, cx: &mut Context<Self>) {
        let tab = self.entry_mut(id);
        tab.pinned = !tab.pinned;
        self.line_up();
        self.keep(id, cx);
    }

    fn pinned_in(&self, pane: u64, besides: Option<u64>) -> usize {
        let tabs = self.pane(pane).tabs.iter();
        tabs.filter(|&&id| Some(id) != besides && self.entry(id).pinned)
            .count()
    }

    fn lands_at(&self, pane: u64, id: Option<u64>, at: usize) -> usize {
        let pinned = self.pinned_in(pane, id);
        if self.tabs.iter().any(|tab| Some(tab.id) == id && tab.pinned) {
            at.min(pinned)
        } else {
            at.max(pinned)
        }
    }

    fn reorder(&mut self, pane: u64, id: u64, to: usize, cx: &mut Context<Self>) {
        let to = self.lands_at(pane, Some(id), to);
        let tabs = &mut self.pane_mut(pane).tabs;
        let to = to.min(tabs.len().saturating_sub(1));
        if let Some(from) = tabs.iter().position(|&tab| tab == id)
            && from != to
        {
            tabs.remove(from);
            tabs.insert(to, id);
            self.pulled_from.get_or_insert((id, from));
            self.remember(cx);
            cx.notify();
        }
    }

    pub(super) fn put_tab_back(&mut self, cx: &mut Context<Self>) {
        if let Some((id, from)) = self.pulled_from
            && let Some(pane) = self.holder(id)
        {
            self.reorder(pane, id, from, cx);
        }
        self.pulled_from = None;
    }

    fn tab_menu(
        &mut self,
        id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<PopupMenu> {
        let this = cx.weak_entity();
        let tab = self.entry(id);
        let (preview, pinned) = (tab.preview, tab.pinned);
        let alone = self
            .holder(id)
            .is_none_or(|pane| self.pane(pane).tabs.len() == 1);
        let hub = self.hub.clone();
        let unpinned = self.unpinned_beside(id);
        let last = unpinned.last() == Some(&id);
        let closes_others = unpinned.iter().any(|&tab| tab != id);
        let (address, relative, place) = match &self.entry(id).view {
            View::File(view) => {
                let path = view.read(cx).path.clone();
                let relative = self
                    .desk
                    .read(cx)
                    .roots(cx)
                    .iter()
                    .find_map(|root| path.strip_prefix(root).ok())
                    .map(|path| path.display().to_string());
                (Some(path.display().to_string()), relative, Some(path))
            }
            View::Web(view) if view.read(cx).url != web::START => {
                (Some(view.read(cx).url.clone()), None, None)
            }
            _ => (None, None, None),
        };
        let below = self.holder(id) == Some(BOTTOM);
        let across = !alone || self.order().len() > 1;
        let splits = hub.read(cx).on("panes") && !below;
        let member = self.tab_member(id, cx);
        let others = self
            .spaces
            .iter()
            .enumerate()
            .filter(|&(at, _)| at != self.shown && (self.is_here(at) || self.lead_of(at) == at))
            .map(|(_, space)| (space.id, SharedString::from(space.name())))
            .collect::<Vec<_>>();
        let apart = !self.has_only(id);
        let windows = self.other_windows(cx);
        let session = match self.view(id) {
            Some(View::Session(view)) => Some(view),
            _ => None,
        };
        let asleep = tab.face.asleep;
        let can_sleep = |view: &Entity<SessionTab>| view.read(cx).can_sleep(cx);
        let call = session.as_ref().and_then(|view| call_item(view, cx));
        let own = session.as_ref().and_then(|view| view.read(cx).id.clone());
        let record = own.as_ref().and_then(|id| hub.read(cx).session(id));
        let record = record.cloned();
        let hands_over = own.filter(|id| hub.read(cx).can_hand_over(id));
        let rests = session.filter(|view| asleep || can_sleep(view));
        PopupMenu::build(window, cx, move |menu, window, cx| {
            let item = |label: &'static str, glyph, act: DeedOn| {
                menu_item(&this, label, glyph, move |this, window, cx| {
                    act(this, id, window, cx);
                })
            };
            let (label, glyph) = if pinned {
                ("Unpin tab", IconName::PinOff)
            } else {
                ("Pin tab", IconName::Pin)
            };
            let menu = menu
                .min_w(px(190.))
                .when(preview, |menu| {
                    menu.item(item("Keep open", IconName::Check, |this, id, _, cx| {
                        this.keep(id, cx);
                    }))
                })
                .item(item(label, glyph, |this, id, _, cx| this.pin(id, cx)))
                .when_some(record, |menu, record| {
                    let rename = item("Rename…", IconName::SquarePen, Self::rename_session);
                    copy_menu(
                        menu.item(rename),
                        &hub,
                        Vec::new(),
                        Some(record),
                        window,
                        cx,
                    )
                })
                .when_some(call, PopupMenu::item)
                .when_some(rests, |menu, view| {
                    menu.item(if asleep {
                        entry(&view, "Wake", IconName::Play, |view, _, cx| view.wake(cx))
                    } else {
                        entry(&view, "Put to sleep", IconName::Moon, |view, _, cx| {
                            view.sleep(cx);
                        })
                    })
                })
                .when_some(hands_over, |menu, id| {
                    menu.item(continue_elsewhere(&hub, id))
                })
                .separator()
                .item(if below {
                    let label = "Move up with the tabs";
                    item(label, IconName::ArrowUp, |this, id, window, cx| {
                        this.move_to_pane(id, this.editor_pane(), window, cx);
                    })
                } else {
                    let label = "Move to the bottom";
                    item(label, IconName::PanelBottom, |this, id, window, cx| {
                        this.move_to_pane(id, BOTTOM, window, cx);
                    })
                })
                .when(splits, |menu| {
                    menu.item(item(
                        "Split right",
                        IconName::Columns2,
                        |this, id, window, cx| this.split_tab(id, Side::Right, window, cx),
                    ))
                    .item(item(
                        "Split down",
                        IconName::Rows2,
                        |this, id, window, cx| this.split_tab(id, Side::Bottom, window, cx),
                    ))
                    .when(across, |menu| {
                        let label = "Move the tab to the other side";
                        menu.item(item(label, IconName::ArrowRight, Self::move_across))
                    })
                })
                .when_some(address, |menu, address| {
                    let copy = |label: &'static str, text: String| {
                        PopupMenuItem::new(label)
                            .icon(icon(IconName::Copy, 14.))
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                            })
                    };
                    let label = if place.is_some() {
                        "Copy path"
                    } else {
                        "Copy address"
                    };
                    menu.separator()
                        .item(copy(label, address))
                        .when_some(relative, |menu, relative| {
                            menu.item(copy("Copy relative path", relative))
                        })
                        .when_some(place, |menu, place| {
                            let label = "Show in the file list";
                            menu.item(menu_item(
                                &this,
                                label,
                                IconName::FolderTree,
                                move |this, window, cx| {
                                    this.open(Open::Place(place.clone()), window, cx);
                                },
                            ))
                        })
                })
                .when_some(member, |menu, member| {
                    add_menu(menu.separator(), &hub, vec![member], window, cx)
                })
                .when(!others.is_empty(), |menu| {
                    let this = this.clone();
                    menu.separator().submenu_with_icon(
                        Some(icon(IconName::AppWindow, 14.)),
                        "Move to workspace",
                        window,
                        cx,
                        move |menu, _, _| {
                            others.iter().fold(menu, |menu, (space, name)| {
                                let (this, space) = (this.clone(), *space);
                                menu.item(PopupMenuItem::new(name.clone()).on_click(
                                    move |_, window, cx| {
                                        this.update(cx, |this, cx| {
                                            this.move_to_space(id, space, window, cx);
                                        })
                                        .ok();
                                    },
                                ))
                            })
                        },
                    )
                })
                .separator()
                .when(apart, |menu| {
                    menu.item(item(
                        "Move to its own window",
                        IconName::ExternalLink,
                        |this, id, window, cx| this.tear_off(Load::Tab(id), None, window, cx),
                    ))
                });
            let menu = windows.into_iter().fold(menu, |menu, (name, screen)| {
                let label = format!("Move to {name}'s window");
                menu.item(menu_item(
                    &this,
                    label,
                    IconName::AppWindow,
                    move |this, window, cx| {
                        this.hand_tab(id, screen.clone(), None, window, cx);
                    },
                ))
            });
            menu.separator()
                .item(item("Close", IconName::Close, Self::close))
                .when(closes_others, |menu| {
                    menu.item(item("Close others", IconName::Close, Self::close_others))
                        .when(!last, |menu| {
                            menu.item(item(
                                "Close to the right",
                                IconName::Close,
                                Self::close_right,
                            ))
                        })
                        .item(item("Close all", IconName::Close, Self::close_all))
                })
        })
    }

    fn rename_session(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.activate(Some(id), window, cx);
        if let Some(View::Session(view)) = self.view(id) {
            view.update(cx, |view, cx| view.rename(window, cx));
        }
    }

    fn keep(&mut self, id: u64, cx: &mut Context<Self>) {
        self.entry_mut(id).preview = false;
        self.remember(cx);
        cx.notify();
    }

    fn tab(
        &self,
        pane: u64,
        at: usize,
        strip: Strip,
        moves: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let ink = ink(cx);
        let known = self.pane(pane);
        let id = known.tabs[at];
        let tab = self.entry(id);
        let preview = tab.preview;
        let pinned = tab.pinned;
        let focused = self.focused == pane;
        let active = known.active == Some(id) && (pane != BOTTOM || self.tabs_shown_below(cx));
        let held = self.held == Some(id) && cx.has_active_drag();
        let face = &tab.face;
        let title = face.title.clone();
        let mark = if face.unsaved {
            Some(
                div()
                    .size(px(7.))
                    .m(px(2.5))
                    .rounded_full()
                    .bg(ink.text)
                    .into_any_element(),
            )
        } else if face.asleep {
            Some(asleep_mark(cx))
        } else {
            face.activity
                .filter(|activity| *activity != Activity::Idle)
                .map(|activity| state_mark(activity, cx))
        };
        let has_mark = mark.is_some();
        let (row, x) = strip.place(at);
        let cell = (pane << 32) + id * 2 + row as u64;
        let pill = h_flex()
            .size_full()
            .rounded(corner(7.))
            .when(!active, |this| {
                this.group_hover("tab", |style| style.bg(ink.raised).text_color(ink.text))
            })
            .map(|this| {
                if pinned || strip.tab < LABELLED {
                    return this.justify_center().child(
                        mark.filter(|_| !face.on_call)
                            .unwrap_or_else(|| tab.icon(cx)),
                    );
                }
                let tight = strip.tab < ROOMY;
                this.pl_2p5()
                    .pr_1()
                    .gap_2()
                    .when(tight, |this| this.pl_2().gap_1p5())
                    .child(tab.icon(cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .when(preview, |this| this.italic())
                            .child(title.clone()),
                    )
                    .child(
                        div()
                            .relative()
                            .size(px(18.))
                            .flex_shrink_0()
                            .when(tight && !has_mark, |this| {
                                this.absolute()
                                    .right(px(5.))
                                    .top(px(5.))
                                    .rounded(corner(4.))
                            })
                            .children(mark.map(|mark| {
                                div()
                                    .absolute()
                                    .inset(px(3.))
                                    .group_hover("tab", |style| style.invisible())
                                    .child(mark)
                            }))
                            .child(
                                cross(("close-tab", id), ink)
                                    .named("Close")
                                    .absolute()
                                    .inset_0()
                                    .when(!active || has_mark || tight, |this| this.invisible())
                                    .when(tight, |this| this.bg(ink.overlay))
                                    .group_hover("tab", |style| style.visible())
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.close(id, window, cx);
                                    })),
                            ),
                    )
            });
        fade(
            ("tab-in", cell),
            Self::side_buttons(Self::lands(div(), cx), cx)
                .id(("tab", id))
                .role(Role::Tab)
                .aria_label(title.clone())
                .aria_selected(active)
                .group("tab")
                .absolute()
                .occlude()
                .left(glide(("tab-x", cell), x, moves, window, cx))
                .top(px(row as f32 * ROW))
                .w(glide(("tab-w", cell), strip.wide(at), moves, window, cx))
                .h(px(ROW))
                .px(px(2.))
                .py(px((ROW - PILL) / 2.))
                .cursor_pointer()
                .text_size(px(12.5))
                .text_color(if active && focused {
                    ink.text
                } else if active {
                    ink.text.opacity(0.75)
                } else {
                    ink.muted
                })
                .child(pill.when(held, |this| this.opacity(0.35)))
                .tooltip(spoken(
                    title.clone(),
                    vec![
                        face.place.to_string(),
                        if face.on_call { "On a call" } else { "" }.to_owned(),
                    ],
                ))
                .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                    if event.click_count() == 2 {
                        this.keep(id, cx);
                    }
                    this.activate(Some(id), window, cx);
                    if let Some(View::Session(view)) = this.view(id) {
                        view.update(cx, |view, cx| view.wake(cx));
                    }
                }))
                .when(!pinned, |this| {
                    this.on_mouse_down(
                        MouseButton::Middle,
                        cx.listener(move |this, _, window, cx| this.close(id, window, cx)),
                    )
                })
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        let menu = this.tab_menu(id, window, cx);
                        this.show_menu(event.position, menu, window, cx);
                    }),
                )
                .on_drag(
                    Dragged::tab(id, title).holding(self.tab_member(id, cx)),
                    Dragged::preview,
                ),
        )
    }

    fn strip(
        &mut self,
        pane: u64,
        width: f32,
        buttons: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let ink = ink(cx);
        let single = self.order().len() == 1;
        let count = self.pane(pane).tabs.len();
        let strip = Strip::of(count, self.pinned_in(pane, None), width, buttons);
        let below = pane == BOTTOM;
        let covered = below && !self.tabs_shown_below(cx);
        let moves = self.pane(pane).drawn == width;
        self.pane_mut(pane).drawn = width;
        let height = strip.rows as f32 * ROW;
        let known = self.pane(pane);
        let focused = self.focused == pane;
        let pill = known
            .active
            .filter(|_| !covered)
            .and_then(|active| known.tabs.iter().position(|&id| id == active))
            .map(|at| {
                let (row, x) = strip.place(at);
                let y = row as f32 * ROW + (ROW - PILL) / 2.;
                (x + 2., y, strip.wide(at) - 4.)
            });
        let caret = match self.aim {
            Some(Aim::Strip { pane: aimed, at }) if aimed == pane && cx.has_active_drag() => {
                Some(strip.place(at.min(count)))
            }
            _ => None,
        };
        let (plus_row, plus_x) = strip.place(count);
        let plus = Self::lands(div(), cx);
        let plus = if pane == self.editor_pane() {
            self.pointed_at("new-tab", plus, cx)
        } else {
            plus
        };
        let tabs = (0..count)
            .map(|at| {
                self.tab(pane, at, strip, moves, window, cx)
                    .into_any_element()
            })
            .collect::<Vec<_>>();
        div()
            .id(("strip", pane))
            .relative()
            .w_full()
            .h(px(height))
            .children(pill.map(|(x, y, wide)| {
                let key = |name: &'static str| ElementId::NamedInteger(name.into(), pane);
                div()
                    .absolute()
                    .left(glide(key("pill-x"), x, moves, window, cx))
                    .top(glide(key("pill-y"), y, moves, window, cx))
                    .w(glide(key("pill-w"), wide, moves, window, cx))
                    .h(px(PILL))
                    .rounded(corner(7.))
                    .map(|this| {
                        if focused {
                            this.bg(ink.overlay)
                                .border_1()
                                .border_color(ink.outline_strong)
                        } else {
                            this.bg(ink.overlay.opacity(0.7))
                        }
                    })
            }))
            .children(tabs)
            .child(
                plus.absolute()
                    .occlude()
                    .left(glide(
                        ("plus-x", (pane << 1) + plus_row as u64),
                        plus_x + 4.,
                        moves,
                        window,
                        cx,
                    ))
                    .top(px(plus_row as f32 * ROW))
                    .h(px(ROW))
                    .flex()
                    .items_center()
                    .child(
                        tool(
                            ("new-tab", pane),
                            IconName::Plus,
                            if below {
                                "New terminal here"
                            } else {
                                "New tab"
                            },
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                if below {
                                    this.new_bottom_terminal(window, cx);
                                } else {
                                    this.focus_pane(pane, cx);
                                    window.dispatch_action(Box::new(NewSession), cx);
                                }
                            },
                        )),
                    ),
            )
            .children(caret.map(|(row, x)| {
                div()
                    .absolute()
                    .left(px(x - 1.))
                    .top(px(row as f32 * ROW + (ROW - PILL) / 2.))
                    .w(px(2.))
                    .h(px(PILL))
                    .rounded_full()
                    .bg(ink.mark)
            }))
            .when(focused && !single, |this| {
                this.child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom(px(1.))
                        .h(px(2.))
                        .bg(ink.mark.opacity(0.55)),
                )
            })
            .on_drag_move(
                cx.listener(move |this, event: &DragMoveEvent<Dragged>, _, cx| {
                    let dragged = match event.drag(cx).load {
                        Load::Tab(id) => Some(id),
                        Load::Open(_) => None,
                    };
                    let spot = event.event.position - event.bounds.origin;
                    let inside = event.bounds.contains(&event.event.position);
                    let at = strip.at(spot.x.into(), spot.y.into()).min(count);
                    if inside && this.held != dragged {
                        this.held = dragged;
                        cx.notify();
                    }
                    match dragged.filter(|id| this.holder(*id) == Some(pane)) {
                        Some(id) if inside => {
                            this.aim = None;
                            this.reorder(pane, id, at, cx);
                        }
                        _ if inside => {
                            let at = this.lands_at(pane, dragged, at);
                            this.aim_at(pane, Some(Aim::Strip { pane, at }), cx);
                        }
                        _ if matches!(this.aim, Some(Aim::Strip { .. })) => {
                            this.aim_at(pane, None, cx);
                        }
                        _ => {}
                    }
                }),
            )
            .on_drag_move(
                cx.listener(move |this, event: &DragMoveEvent<ExternalPaths>, _, cx| {
                    if event.bounds.contains(&event.event.position) {
                        this.aim_at(pane, Some(Aim::Strip { pane, at: count }), cx);
                    } else if matches!(this.aim, Some(Aim::Strip { .. })) {
                        this.aim_at(pane, None, cx);
                    }
                }),
            )
            .map(|this| Self::lands(this, cx))
    }

    pub(super) fn lands<E: InteractiveElement>(element: E, cx: &mut Context<Self>) -> E {
        element
            .on_drop(cx.listener(|this, dragged: &Dragged, window, cx| {
                this.land_aimed(&dragged.load, window, cx);
            }))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                this.land_files(paths, window, cx);
            }))
    }

    pub(super) fn lower_strip(
        &mut self,
        pane: u64,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let strip = self.strip(pane, width, false, window, cx);
        div()
            .flex_shrink_0()
            .bg(cx.theme().title_bar)
            .border_b_1()
            .border_color(ink(cx).outline)
            .child(strip)
    }

    pub(super) fn switcher_row(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let room =
            f32::from(window.viewport_size().width) - WINDOW_BUTTONS - AREA_BUTTONS - GRIP - PLUS;
        div()
            .relative()
            .flex_shrink_0()
            .h(px(ROW))
            .bg(cx.theme().title_bar)
            .border_b_1()
            .border_color(ink(cx).outline)
            .child(window_controls())
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w(px(room + PLUS))
                    .h_full()
                    .child(self.switcher(room, cx)),
            )
            .child(self.placed_area_buttons(window, cx))
    }

    fn placed_area_buttons(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        div()
            .absolute()
            .top_0()
            .right(px(WINDOW_BUTTONS))
            .h(px(ROW))
            .child(self.area_buttons(window, cx))
    }

    pub(super) fn overview_button(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let ink = ink(cx);
        let home = self.active().is_none();
        self.pointed_at("overview", Self::lands(div(), cx), cx)
            .id("overview")
            .pressable("Overview", ink)
            .w_full()
            .h(px(ROW))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .child(
                div()
                    .w(px(34.))
                    .h(px(PILL))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(corner(7.))
                    .border_1()
                    .border_color(transparent_black())
                    .map(|this| {
                        if home {
                            this.bg(ink.overlay).border_color(ink.outline_strong)
                        } else {
                            this.hover(|style| style.bg(ink.soft))
                        }
                    })
                    .child(
                        svg()
                            .path("lattice/mark.svg")
                            .size(px(16.))
                            .text_color(if home { ink.text } else { ink.muted }),
                    ),
            )
            .tooltip(|window, cx| Tooltip::new("Overview").build(window, cx))
            .on_click(cx.listener(|this, _, window, cx| {
                this.activate(None, window, cx);
            }))
    }

    pub(super) fn title_bar(
        &mut self,
        width: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let ink = ink(cx);
        let order = self.order();
        let spans = if order.len() == 1 {
            vec![(order[0], 0., width)]
        } else {
            let rects = self.rects(window);
            let (top, left, right) = rects.iter().fold(
                (f32::MAX, f32::MAX, 0_f32),
                |(top, left, right), (_, rect)| {
                    (
                        top.min(rect.y),
                        left.min(rect.x),
                        right.max(rect.x + rect.w),
                    )
                },
            );
            rects
                .into_iter()
                .filter(|(_, rect)| rect.y <= top + 1.)
                .map(|(pane, rect)| {
                    let from = if rect.x <= left + 1. {
                        0.
                    } else {
                        rect.x - left - GAP / 2.
                    };
                    let to = if rect.x + rect.w >= right - 1. {
                        width
                    } else {
                        rect.x - left + rect.w + GAP / 2.
                    };
                    (pane, from, to - from)
                })
                .collect()
        };
        let topmost = !self.has_switcher(cx);
        let mut height = ROW;
        let strips = spans
            .into_iter()
            .map(|(pane, x, wide)| {
                let count = self.pane(pane).tabs.len();
                let pinned = self.pinned_in(pane, None);
                let buttons = topmost && x + wide >= width - 1.;
                let strip = self.strip(pane, wide, buttons, window, cx);
                height = height.max(Strip::of(count, pinned, wide, buttons).rows as f32 * ROW);
                div()
                    .absolute()
                    .left(px(x))
                    .top_0()
                    .w(px(wide))
                    .when(x > 0., |this| this.border_l_1().border_color(ink.outline))
                    .child(strip)
            })
            .collect::<Vec<_>>();
        div()
            .id("tabs")
            .relative()
            .flex_shrink_0()
            .h(px(height))
            .bg(cx.theme().title_bar)
            .border_b_1()
            .border_color(ink.outline)
            .when(topmost, |this| this.child(window_controls()))
            .when(height > ROW || !topmost, |this| {
                this.child(
                    div()
                        .h(px(ROW))
                        .window_control_area(WindowControlArea::Drag),
                )
            })
            .children(strips)
            .when(topmost, |this| {
                this.child(self.placed_area_buttons(window, cx))
            })
    }
}

fn window_controls() -> TitleBar {
    TitleBar::new()
        .pl_0()
        .h(px(ROW))
        .border_b_0()
        .bg(transparent_black())
}

#[cfg(test)]
mod tests {
    use super::super::spaces::tests::{Rig, files, pane, shut};
    use super::super::{CloseAll, CloseOthers, PinTab};
    use super::*;
    use crate::docks::RAIL;
    use crate::settings::State;
    use gpui_kit::{TestAppContext, VisualTestContext};
    use std::prelude::v1::test;

    #[gpui_kit::test]
    fn pinned_tabs_stay_in_front_stay_open_and_come_back(cx: &mut TestAppContext) {
        let rig = Rig::new("pinned", cx);
        let state = State {
            panes: pane(
                ["one/a.md", "one/b.md", "one/c.md"]
                    .map(|path| rig.file(path))
                    .to_vec(),
                3,
            ),
            folder: Some(rig.at("one")),
            ..State::default()
        };
        let row = |this: &Workspace, cx: &App| {
            let pinned = this.pinned_in(this.focused, None);
            (files(this, 0, cx).join(" "), pinned)
        };
        let (workspace, mut window) = rig.open(state, cx);
        window.simulate_keystrokes("ctrl-3");
        window.dispatch_action(PinTab);
        let saved = workspace.update(&mut window, |this, cx| {
            assert_eq!(row(this, cx), ("c.md a.md b.md".to_owned(), 1));
            let (pane, tabs) = (this.focused, this.tabs_of(0));
            this.reorder(pane, tabs[0], 2, cx);
            this.reorder(pane, tabs[2], 0, cx);
            assert_eq!(row(this, cx), ("c.md b.md a.md".to_owned(), 1));
            this.remember(cx);
            this.hub.read(cx).state.clone()
        });
        drop(workspace);
        shut(&mut window);

        let (workspace, mut window) = rig.open(saved, cx);
        let shows = |row_shown: &str, pinned: usize, window: &mut VisualTestContext| {
            window.run_until_parked();
            workspace.read_with(window, |this, cx| {
                assert_eq!(row(this, cx), (row_shown.to_owned(), pinned));
            });
        };
        shows("c.md b.md a.md", 1, &mut window);
        for (x, left) in [(PINNED / 2., "c.md b.md a.md"), (PINNED * 2., "c.md a.md")] {
            window.simulate_mouse_down(
                point(px(RAIL + EDGE + x), px(ROW / 2.)),
                MouseButton::Middle,
                Modifiers::none(),
            );
            shows(left, 1, &mut window);
        }
        workspace.update_in(&mut window, |this, window, cx| {
            this.open(Open::Workspace(rig.at("two")), window, cx);
            this.show_space(0, window, cx);
        });
        shows("c.md a.md", 1, &mut window);
        window.simulate_keystrokes("ctrl-2");
        window.dispatch_action(CloseOthers);
        shows("c.md a.md", 1, &mut window);
        window.dispatch_action(CloseAll);
        shows("c.md", 1, &mut window);
        window.simulate_keystrokes("ctrl-1");
        window.dispatch_action(PinTab);
        shows("c.md", 0, &mut window);
        window.dispatch_action(CloseAll);
        shows("", 0, &mut window);
        drop(workspace);
        shut(&mut window);
        rig.remove();
    }

    #[test]
    fn a_narrow_pane_keeps_its_tabs_inside_it() {
        for width in [240., 400., 700.] {
            for count in 1..=20 {
                let strip = Strip::within(count, width, EDGE, 0.);
                let (row, plus) = strip.place(count);
                assert!(row < 2);
                assert!(
                    plus <= width - PLUS + 0.1,
                    "{count} tabs in {width}: {strip:?}"
                );
            }
        }
    }

    #[test]
    fn every_tab_fits_beside_the_window_buttons_at_any_width() {
        for window in [760., 1_024., 1_360., 1_920., 3_840.] {
            for count in 0..=60 {
                let strip = Strip::fit(count, window);
                let (row, plus) = strip.place(count);
                let room = [window - WINDOW_BUTTONS - GRIP, window][row] - PLUS;
                assert!(plus <= room + 0.1, "{count} tabs in {window}: {strip:?}");
                let last_on_top = EDGE + strip.first as f32 * strip.tab;
                assert!(last_on_top <= window - WINDOW_BUTTONS - GRIP - PLUS + 0.1);
                assert!(strip.tab <= WIDEST);
            }
        }
    }

    #[test]
    fn a_second_row_opens_only_when_the_first_is_full() {
        let full = Strip::fit(8, 1_360.);
        assert_eq!((full.rows, full.first), (1, 8));
        let over = Strip::fit(9, 1_360.);
        assert_eq!((over.rows, over.first), (2, 8));
        assert_eq!(over.place(8), (1, EDGE));
        assert_eq!(full.tab, over.tab);
    }

    #[test]
    fn pinned_tabs_stay_small_at_the_start_and_leave_the_rest_as_it_was() {
        for (width, buttons) in [(240., false), (760., true), (1_360., true)] {
            for pinned in 0..=30 {
                for count in pinned..=60 {
                    let strip = Strip::of(count, pinned, width, buttons);
                    let row_ends = |row| match (row, buttons) {
                        (0, true) => width - WINDOW_BUTTONS - AREA_BUTTONS - GRIP,
                        _ => width,
                    };
                    for at in 0..count {
                        let (row, x) = strip.place(at);
                        let (next_row, next) = strip.place(at + 1);
                        let wide = strip.wide(at);
                        assert!(next_row > row || (next - x - wide).abs() < 0.1);
                        assert!(x + wide <= row_ends(row) - PLUS + 0.1);
                        assert_eq!(strip.at(x + wide / 2., row as f32 * ROW + 1.), at);
                    }
                }
            }
        }
        let strip = Strip::of(5, 2, 1_360., true);
        assert_eq!([0, 1, 2].map(|at| strip.wide(at)), [PINNED, PINNED, WIDEST]);
        assert_eq!(strip.at(0., 60.), 2);
    }

    #[test]
    fn a_dragged_tab_lands_where_the_pointer_is() {
        let strip = Strip::fit(14, 1_360.);
        for at in 0..14 {
            let (row, x) = strip.place(at);
            let (x, y) = (x + strip.tab / 2., row as f32 * ROW + ROW / 2.);
            assert_eq!(strip.at(x, y), at);
        }
        assert_eq!(strip.at(1_300., 10.), strip.first - 1);
        assert_eq!(strip.at(3., 50.), strip.first);
    }
}
