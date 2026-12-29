use super::layout::Aim;
use super::switcher::spot;
use super::tab_groups::titled;
use super::{BOTTOM, DeedOn, Dragged, Load, NewSession, Tab, View, Workspace};
use crate::live::Activity;
use crate::panes::{GAP, Side};
use crate::settings::TabGroup;
use crate::standing::Mark;
use crate::system::WINDOW_BUTTONS;
use crate::theme::{corner, ink, marked, words_over};
use crate::ui::copies::copy_item;
use crate::ui::export::copy_menu;
use crate::ui::groups::add_menu;
use crate::ui::handover::continue_elsewhere;
use crate::ui::motion::{fade, glide, goes};
use crate::ui::palette::Glyph;
use crate::ui::parts::{Pressed, cross, entry, grows, menu_item, plural};
use crate::ui::session::{SessionTab, call_item};
use crate::ui::standing::drawn_mark;
use crate::ui::{Open, icon, now_ms, state_mark, tool, web};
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
const LABEL: f32 = 140.;
const DOT: f32 = 22.;
const LABEL_TEXT: f32 = 11.5;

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

pub(super) struct LastLook {
    id: u64,
    pane: u64,
    place: (usize, f32),
    wide: f32,
    glyph: Glyph,
    title: Option<SharedString>,
    preview: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Cell {
    Tab(u64),
    Folded(u64),
}

#[derive(Clone)]
struct Label {
    group: u64,
    first: usize,
    wide: f32,
}

#[derive(Clone)]
struct Lane {
    strip: Strip,
    cells: Vec<Cell>,
    starts: Vec<usize>,
    labels: Vec<Label>,
}

struct Hit {
    at: usize,
    label: Option<u64>,
    share: f32,
}

impl Lane {
    fn row(&self, at: usize) -> usize {
        self.strip.place(at).0
    }

    fn place(&self, at: usize) -> (usize, f32) {
        let (row, x) = self.strip.place(at);
        let before = self.labels.iter();
        let before = before.filter(|label| label.first <= at && self.row(label.first) == row);
        (row, x + before.map(|label| label.wide).sum::<f32>())
    }

    fn hit(&self, x: f32, y: f32) -> Hit {
        let row = usize::from(self.strip.rows > 1 && y >= ROW);
        let (mut flat, mut on) = (x, None);
        for label in &self.labels {
            let (its_row, start) = self.place(label.first);
            if its_row != row {
                continue;
            }
            if x >= start {
                flat -= label.wide;
            } else if x >= start - label.wide {
                flat = self.strip.place(label.first).1 + self.strip.wide(label.first) / 2.;
                on = Some(label.group);
            }
        }
        let at = self.strip.at(flat, y).min(self.cells.len());
        Hit {
            at,
            label: on,
            share: ((x - self.place(at).1) / self.strip.wide(at)).clamp(0., 1.),
        }
    }

    fn cell_of(&self, raw: usize) -> usize {
        self.starts.partition_point(|&start| start < raw)
    }

    fn span(&self, cells: std::ops::Range<usize>, row: usize) -> Option<(f32, f32)> {
        let mut own = cells.filter(|&at| self.row(at) == row);
        let first = own.next()?;
        let last = own.next_back().unwrap_or(first);
        let label = self.labels.iter().find(|label| label.first == first);
        let label = label.map_or(0., |label| label.wide);
        Some((
            self.place(first).1 - label,
            self.place(last).1 + self.strip.wide(last),
        ))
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
        if tab.pinned
            && let Some(pane) = self.holder(id)
        {
            self.pane_mut(pane).leave(id);
        }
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

    fn reorder(&mut self, pane: u64, what: u64, to: usize, cx: &mut Context<Self>) {
        self.slide(pane, what, to, None, cx);
    }

    fn slide(
        &mut self,
        pane: u64,
        what: u64,
        to: usize,
        group: Option<u64>,
        cx: &mut Context<Self>,
    ) {
        let to = self.lands_at(pane, Some(what), to);
        let known = self.pane_mut(pane);
        let was = known.clone();
        if let Some(group) = group {
            known.join(what, group, Some(to));
        } else {
            known.leave(what);
            known.shift(what, to);
        }
        if (&known.tabs, &known.groups) != (&was.tabs, &was.groups) {
            self.pulled_from.get_or_insert(was);
            self.remember(cx);
            cx.notify();
        }
    }

    pub(super) fn put_tab_back(&mut self, cx: &mut Context<Self>) {
        if !self.picked.is_empty() {
            self.picked.clear();
            cx.notify();
        }
        let Some(was) = self.pulled_from.take() else {
            return;
        };
        if self.all_panes().any(|pane| {
            pane.id == was.id
                && pane.tabs.len() == was.tabs.len()
                && was.tabs.iter().all(|tab| pane.tabs.contains(tab))
        }) {
            let pane = self.pane_mut(was.id);
            (pane.tabs, pane.groups) = (was.tabs, was.groups);
            self.remember(cx);
            cx.notify();
        }
    }

    fn slide_along(
        &mut self,
        pane: u64,
        what: u64,
        lane: &Lane,
        spot: Point<f32>,
        cx: &mut Context<Self>,
    ) {
        let hit = lane.hit(spot.x, spot.y);
        let known = self.pane(pane);
        let block = |group: &TabGroup<u64>| {
            let start = known.tabs.iter().position(|&tab| tab == group.tabs[0]);
            let start = start.unwrap_or_default();
            start..start + group.tabs.len()
        };
        let Some(from) = known
            .tabs
            .iter()
            .position(|&tab| tab == what || known.group(what).is_some_and(|g| g.tabs[0] == tab))
        else {
            return;
        };
        let cell = lane.cells.get(hit.at).copied();
        if known.group(what).is_some() {
            let raw = lane.starts.get(hit.at).copied();
            let raw = raw.unwrap_or(known.tabs.len());
            let over = match (hit.label, cell) {
                (Some(group), _) | (None, Some(Cell::Folded(group))) => known.group(group),
                (None, Some(Cell::Tab(tab))) => known.group_of(tab),
                (None, None) => None,
            };
            if over.is_some_and(|over| over.id == what) {
                return;
            }
            let own = from..from + known.members(what).len();
            let over = over.map_or(raw..raw + 1, block);
            let to = if own.start < over.start {
                over.end - own.len()
            } else {
                over.start
            };
            let cells =
                |raw: &std::ops::Range<usize>| lane.cell_of(raw.start)..lane.cell_of(raw.end);
            let row = lane.row(hit.at);
            let widths = lane
                .span(cells(&own), row)
                .zip(lane.span(cells(&over), row));
            let is_past = widths.is_none_or(|(own, over)| {
                if own.0 < over.0 {
                    spot.x >= own.0 + over.1 - over.0
                } else {
                    spot.x < over.0 + own.1 - own.0
                }
            });
            if is_past {
                self.reorder(pane, what, to, cx);
            }
            return;
        }
        let is_pinned = self.entry(what).pinned;
        let before = |start: usize| if from < start { start - 1 } else { start };
        if let Some(group) = hit.label.and_then(|group| known.group(group)) {
            let to = before(block(group).start);
            return self.reorder(pane, what, to, cx);
        }
        match cell {
            Some(Cell::Tab(tab)) if tab == what => {}
            Some(Cell::Tab(tab)) => {
                let group = known.group_of(tab).filter(|_| !is_pinned);
                let group = group.map(|group| group.id);
                self.slide(pane, what, lane.starts[hit.at], group, cx);
            }
            Some(Cell::Folded(id)) => {
                let Some(block) = known.group(id).map(block) else {
                    return;
                };
                if !is_pinned && (0.25..0.75).contains(&hit.share) {
                    let at = block.end;
                    self.aim_at(
                        pane,
                        Some(Aim::Group {
                            pane,
                            group: id,
                            at,
                        }),
                        cx,
                    );
                } else if from < block.start && hit.share >= 0.75 {
                    self.reorder(pane, what, block.end - 1, cx);
                } else if from >= block.end && hit.share < 0.25 {
                    self.reorder(pane, what, block.start, cx);
                }
            }
            None => {
                let end = known.tabs.len();
                self.reorder(pane, what, end, cx);
            }
        }
    }

    fn strip_aim(
        &self,
        pane: u64,
        dragged: Option<u64>,
        lane: &Lane,
        spot: Point<f32>,
        cx: &App,
    ) -> Aim {
        let hit = lane.hit(spot.x, spot.y);
        let known = self.pane(pane);
        let joins = !dragged.is_some_and(|id| {
            self.is_group(id, cx) || self.tabs.iter().any(|tab| tab.id == id && tab.pinned)
        });
        let raw = lane.starts.get(hit.at).copied();
        let raw = raw.unwrap_or(known.tabs.len());
        let (group, is_folded) = match (hit.label, lane.cells.get(hit.at)) {
            (Some(_), _) | (None, None) => (None, false),
            (None, Some(Cell::Folded(group))) => (known.group(*group), true),
            (None, Some(Cell::Tab(tab))) => (known.group_of(*tab), false),
        };
        let at = match group {
            Some(group) if is_folded => {
                let end = raw + group.tabs.len();
                if joins && (0.25..0.75).contains(&hit.share) {
                    let group = group.id;
                    return Aim::Group {
                        pane,
                        group,
                        at: end,
                    };
                }
                if hit.share < 0.5 { raw } else { end }
            }
            Some(group) if joins => {
                let is_last = group.tabs.last() == known.tabs.get(raw);
                return Aim::Group {
                    pane,
                    group: group.id,
                    at: raw + usize::from(is_last && hit.share >= 0.5),
                };
            }
            Some(group) => {
                let first = known.tabs.iter().position(|&tab| tab == group.tabs[0]);
                first.unwrap_or(raw)
            }
            None => raw,
        };
        Aim::Strip {
            pane,
            at: self.lands_at(pane, dragged, at),
        }
    }

    fn lane(&self, pane: u64, width: f32, buttons: bool, window: &Window) -> Lane {
        let known = self.pane(pane);
        let shown = known.groups.iter().filter(|group| !group.folded).count();
        let most = (width * 0.3 / shown.max(1) as f32).min(LABEL);
        let (mut cells, mut starts, mut labels) = (Vec::new(), Vec::new(), Vec::new());
        for (raw, &tab) in known.tabs.iter().enumerate() {
            let group = known.group_of(tab);
            if let Some(group) = group.filter(|group| group.tabs[0] == tab && !group.folded) {
                let wide = if group.name.is_empty() || most < 2. * DOT {
                    DOT
                } else {
                    (words(&group.name, window) + 22.).min(most)
                };
                labels.push(Label {
                    group: group.id,
                    first: cells.len(),
                    wide,
                });
            }
            let cell = match group {
                Some(group) if group.folded && group.tabs[0] != tab => continue,
                Some(group) if group.folded => Cell::Folded(group.id),
                _ => Cell::Tab(tab),
            };
            cells.push(cell);
            starts.push(raw);
        }
        let labelled = labels.iter().map(|label| label.wide).sum::<f32>();
        let pinned = self.pinned_in(pane, None);
        Lane {
            strip: Strip::of(cells.len(), pinned, width - labelled, buttons),
            cells,
            starts,
            labels,
        }
    }

    pub(super) fn tab_menu(
        &mut self,
        id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<PopupMenu> {
        let this = cx.weak_entity();
        let chosen = self.picked_with(id);
        if chosen.len() > 1 {
            return self.picked_menu(chosen, window, cx);
        }
        let joinable = self.joinable(chosen, cx);
        let can_duplicate = self.can_duplicate(id, cx);
        let tab = self.entry(id);
        let (preview, pinned) = (tab.preview, tab.pinned);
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
        let splits = hub.read(cx).on("panes") && !below;
        let ways = [
            (Side::Left, "Move to the left", IconName::ArrowLeft),
            (Side::Right, "Move to the right", IconName::ArrowRight),
            (Side::Top, "Move up", IconName::ArrowUp),
            (Side::Bottom, "Move down", IconName::ArrowDown),
        ];
        let pane = self.holder(id).filter(|_| splits);
        let moves = ways.into_iter().filter_map(|(side, label, glyph)| {
            Some((self.neighbour(pane?, side, window)?, label, glyph))
        });
        let moves = moves.collect::<Vec<_>>();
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
        let copies = own.clone().filter(|id| hub.read(cx).can_copy(id));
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
            let menu = grows(menu.min_w(px(190.)), window)
                .when(preview, |menu| {
                    menu.item(item("Keep open", IconName::Check, |this, id, _, cx| {
                        this.keep(id, cx);
                    }))
                })
                .item(item(label, glyph, |this, id, _, cx| this.pin(id, cx)))
                .when(can_duplicate, |menu| {
                    menu.item(item("Duplicate", IconName::Copy, Self::duplicate))
                })
                .when_some(joinable, |menu, joinable| {
                    joinable.add_to(menu, &this, window, cx)
                })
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
                .when_some(copies, |menu, id| menu.item(copy_item(&hub, id)))
                .when_some(hands_over, |menu, id| {
                    menu.item(continue_elsewhere(&hub, id))
                })
                .separator()
                .item(if below {
                    let label = "Move to the top";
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
                        "Split left",
                        IconName::Columns2,
                        |this, id, window, cx| this.split_tab(id, Side::Left, window, cx),
                    ))
                    .item(item(
                        "Split right",
                        IconName::Columns2,
                        |this, id, window, cx| this.split_tab(id, Side::Right, window, cx),
                    ))
                    .item(item(
                        "Split down",
                        IconName::Rows2,
                        |this, id, window, cx| this.split_tab(id, Side::Bottom, window, cx),
                    ))
                })
                .map(|menu| {
                    moves.into_iter().fold(menu, |menu, (pane, label, glyph)| {
                        menu.item(menu_item(&this, label, glyph, move |this, window, cx| {
                            this.move_to_pane(id, pane, window, cx);
                        }))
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

    fn folded_entry(
        &self,
        pane: u64,
        (group, at): (&TabGroup<u64>, usize),
        lane: &Lane,
        moves: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ink = ink(cx);
        let id = group.id;
        let colour = marked(group.colour, cx).unwrap_or(ink.mark);
        let count = group.tabs.len();
        let (row, x) = lane.place(at);
        let cell = (pane << 32) + id * 2 + row as u64;
        let wide = lane.strip.wide(at);
        let aimed = matches!(self.aim, Some(Aim::Group { group, .. }) if group == id);
        let held = self.held == Some(id) && cx.has_active_drag();
        let (state, is_unsaved) = self.state_within(group);
        let mut tabs = group.tabs.iter().map(|&tab| self.entry(tab));
        let on_call = tabs.find(|tab| tab.face.on_call).map(|tab| tab.icon(cx));
        let mark = match state {
            Some(state @ Activity::NeedsYou) => Some(state_mark(state, cx)),
            _ if on_call.is_some() => on_call,
            _ if is_unsaved => Some(unsaved_mark(cx)),
            state => state.map(|state| state_mark(state, cx)),
        };
        let name = titled(group);
        let dot = spot(Some(colour));
        let pill = h_flex()
            .size_full()
            .rounded(corner(7.))
            .bg(colour.opacity(0.16))
            .border_1()
            .border_color(colour.opacity(if aimed { 1. } else { 0.35 }))
            .group_hover("tab", |style| style.bg(colour.opacity(0.26)))
            .map(|this| {
                if wide < LABELLED {
                    return this
                        .justify_center()
                        .child(mark.unwrap_or_else(|| dot.into_any_element()));
                }
                this.px_2()
                    .gap_1p5()
                    .child(dot)
                    .child(div().flex_1().min_w_0().truncate().child(name.clone()))
                    .when(!group.name.is_empty(), |this| {
                        this.child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(LABEL_TEXT))
                                .child(count.to_string()),
                        )
                    })
                    .children(mark)
            });
        let titles = group
            .tabs
            .iter()
            .map(|&tab| self.entry(tab).face.title.to_string());
        let titles = titles.collect::<Vec<_>>();
        fade(
            ("tab-in", cell),
            Self::side_buttons(Self::lands(div(), cx), cx)
                .id(("tab-group", id))
                .named(format!("{name}, folded"))
                .group("tab")
                .absolute()
                .occlude()
                .left(glide(("tab-x", cell), x, moves, window, cx))
                .top(px(row as f32 * ROW))
                .w(glide(("tab-w", cell), wide, moves, window, cx))
                .h(px(ROW))
                .px(px(2.))
                .py(px((ROW - PILL) / 2.))
                .cursor_pointer()
                .text_size(px(12.5))
                .text_color(ink.text)
                .child(pill.when(held, |this| this.opacity(0.35)))
                .tooltip(spoken(name.clone(), titles))
                .map(|this| Self::grouped(this, id, name, cx)),
        )
        .into_any_element()
    }

    fn grouped(
        element: Stateful<Div>,
        id: u64,
        name: String,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        element
            .on_click(cx.listener(move |this, _, window, cx| this.fold(id, window, cx)))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    if let Some(menu) = this.group_menu(id, window, cx) {
                        this.show_menu(event.position, menu, window, cx);
                    }
                }),
            )
            .on_drag(Dragged::tab(id, name), Dragged::preview)
    }

    fn label(
        &self,
        group: &TabGroup<u64>,
        label: &Label,
        lane: &Lane,
        moves: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ink = ink(cx);
        let id = group.id;
        let colour = marked(group.colour, cx).unwrap_or(ink.mark);
        let (row, x) = lane.place(label.first);
        let cell = id * 2 + row as u64;
        let held = self.held == Some(id) && cx.has_active_drag();
        let name = titled(group);
        let is_dot = label.wide <= DOT;
        let chip = div()
            .rounded(corner(6.))
            .bg(colour)
            .text_size(px(LABEL_TEXT))
            .text_color(words_over(colour))
            .map(|chip| {
                if is_dot {
                    chip.size(px(12.))
                } else {
                    chip.w_full()
                        .h(px(20.))
                        .px(px(7.))
                        .flex()
                        .items_center()
                        .child(div().truncate().child(group.name.clone()))
                }
            });
        Self::side_buttons(Self::lands(div(), cx), cx)
            .id(("tab-group", id))
            .named(name.clone())
            .absolute()
            .occlude()
            .left(glide(("label-x", cell), x - label.wide, moves, window, cx))
            .top(px(row as f32 * ROW))
            .w(px(label.wide))
            .h(px(ROW))
            .px(px(4.))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .child(chip.when(held, |this| this.opacity(0.35)))
            .tooltip(spoken(name.clone(), vec![plural(group.tabs.len(), "tab")]))
            .map(|this| Self::grouped(this, id, name, cx))
            .into_any_element()
    }

    fn tab(
        &self,
        pane: u64,
        (id, at): (u64, usize),
        lane: &Lane,
        moves: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let ink = ink(cx);
        let strip = lane.strip;
        let known = self.pane(pane);
        let tab = self.entry(id);
        let preview = tab.preview;
        let pinned = tab.pinned;
        let focused = self.focused == pane;
        let active = known.active == Some(id) && (pane != BOTTOM || self.tabs_shown_below(cx));
        let is_shown =
            active || known.facing().contains(&id) && (pane != BOTTOM || self.tabs_shown_below(cx));
        let picked = self.picked.contains(&id);
        let group = known.group_of(id).map(|group| group.id);
        let held = self
            .held
            .is_some_and(|held| held == id || Some(held) == group)
            && cx.has_active_drag();
        let face = &tab.face;
        let title = face.title.clone();
        let mark = mark_of(tab, cx);
        let has_mark = mark.is_some();
        let (row, x) = lane.place(at);
        let cell = (pane << 32) + id * 2 + row as u64;
        let pill = h_flex()
            .size_full()
            .rounded(corner(7.))
            .when(is_shown && !active, |this| {
                this.bg(ink.overlay.opacity(0.6))
            })
            .when(picked, |this| {
                this.bg(ink.text.opacity(0.12))
                    .border_1()
                    .border_color(ink.outline_strong)
            })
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
                .aria_selected(is_shown || picked)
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
                } else if is_shown || picked {
                    ink.text.opacity(0.85)
                } else {
                    ink.muted
                })
                .child(pill.when(held, |this| this.opacity(0.35)))
                .tooltip({
                    let (title, place) = (title.clone(), face.place.to_string());
                    let call = if face.on_call { "On a call" } else { "" };
                    let session = face.session.clone();
                    let hub = self.hub.clone();
                    move |window, cx| {
                        let known = hub.read(cx);
                        let session = session.as_deref().and_then(|id| known.live_session(id));
                        let words = session.map(|session| {
                            let standing = known.standing_of(session, cx);
                            standing.sentence(now_ms())
                        });
                        let lines = vec![words.unwrap_or_default(), place.clone(), call.to_owned()];
                        spoken(title.clone(), lines)(window, cx)
                    }
                })
                .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                    let keys = event.modifiers();
                    if keys.shift || keys.secondary(cx) {
                        return this.pick(id, keys.shift, cx);
                    }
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

    pub(super) fn last_look(&self, id: u64, pane: u64, window: &Window) -> Option<LastLook> {
        let known = self.pane(pane);
        let lane = self.lane(pane, known.drawn, known.has_buttons, window);
        let mut cells = lane.cells.iter();
        let at = cells.position(|&cell| cell == Cell::Tab(id))?;
        let tab = self.entry(id);
        let is_small = tab.pinned || lane.strip.tab < LABELLED;
        Some(LastLook {
            id,
            pane,
            place: lane.place(at),
            wide: lane.strip.wide(at),
            glyph: tab.face.glyph,
            title: (!is_small).then(|| tab.face.title.clone()),
            preview: tab.preview,
        })
    }

    fn leaving_tab(&self, pane: u64, cx: &App) -> Option<Div> {
        let gone = &self.tab_gone.as_ref()?.was;
        let (row, x) = gone.place;
        let shown = h_flex()
            .size_full()
            .pl_2p5()
            .pr(px(30.))
            .gap_2()
            .when(gone.title.is_none(), |this| this.px_0().justify_center())
            .when(gone.preview, |this| this.italic())
            .child(gone.glyph.mark(13., None))
            .children(
                gone.title
                    .clone()
                    .map(|title| div().flex_1().min_w_0().truncate().child(title)),
            );
        (gone.pane == pane).then(|| {
            div()
                .absolute()
                .left(px(x))
                .top(px(row as f32 * ROW))
                .w(px(gone.wide))
                .h(px(ROW))
                .px(px(2.))
                .text_size(px(12.5))
                .text_color(ink(cx).muted)
                .child(goes(("tab-out", gone.id), -3., shown))
        })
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
        let lane = self.lane(pane, width, buttons, window);
        let (strip, count) = (lane.strip, lane.cells.len());
        let below = pane == BOTTOM;
        let covered = below && !self.tabs_shown_below(cx);
        let moves = self.pane(pane).drawn == width;
        let known = self.pane_mut(pane);
        (known.drawn, known.has_buttons) = (width, buttons);
        let height = strip.rows as f32 * ROW;
        let known = self.pane(pane);
        let end = known.tabs.len();
        let focused = self.focused == pane;
        let pill = known
            .active
            .filter(|_| !covered)
            .and_then(|active| {
                let mut cells = lane.cells.iter();
                cells.position(|&cell| cell == Cell::Tab(active))
            })
            .map(|at| {
                let (row, x) = lane.place(at);
                let y = row as f32 * ROW + (ROW - PILL) / 2.;
                (x + 2., y, strip.wide(at) - 4.)
            });
        let aim = self
            .aim
            .filter(|aim| aim.pane() == Some(pane) && cx.has_active_drag());
        let caret = match aim {
            Some(Aim::Strip { at, .. }) => {
                let at = lane.cell_of(at);
                let (row, x) = lane.place(at);
                let label = lane.labels.iter().find(|label| label.first == at);
                Some((row, x - label.map_or(0., |label| label.wide), ink.mark))
            }
            Some(Aim::Group { group, at, .. }) => {
                let group = known.group(group).filter(|group| !group.folded);
                group.map(|group| {
                    let colour = marked(group.colour, cx).unwrap_or(ink.mark);
                    let is_first = known.tabs.get(at) == group.tabs.first();
                    let cell = lane.cell_of(at);
                    if is_first {
                        let (row, x) = lane.place(cell);
                        return (row, x, colour);
                    }
                    let (row, x) = lane.place(cell - 1);
                    (row, x + strip.wide(cell - 1), colour)
                })
            }
            _ => None,
        };
        let bands = lane
            .labels
            .iter()
            .filter_map(|label| {
                let group = known.group(label.group)?;
                let cells = label.first..label.first + group.tabs.len();
                let colour = marked(group.colour, cx).unwrap_or(ink.mark);
                let rows = (0..strip.rows).filter_map(|row| {
                    let (from, to) = lane.span(cells.clone(), row)?;
                    Some((group.id * 2 + row as u64, row, from, to, colour))
                });
                Some(rows.collect::<Vec<_>>())
            })
            .flatten()
            .collect::<Vec<_>>();
        let labels = lane
            .labels
            .iter()
            .filter_map(|label| {
                let group = known.group(label.group)?;
                Some(self.label(group, label, &lane, moves, window, cx))
            })
            .collect::<Vec<_>>();
        let (plus_row, plus_x) = lane.place(count);
        let plus = Self::lands(div(), cx);
        let plus = if pane == self.editor_pane() {
            self.pointed_at("new-tab", plus, cx)
        } else {
            plus
        };
        let tabs = (0..count)
            .filter_map(|at| match lane.cells[at] {
                Cell::Tab(id) => {
                    let tab = self.tab(pane, (id, at), &lane, moves, window, cx);
                    Some(tab.into_any_element())
                }
                Cell::Folded(id) => {
                    let group = self.pane(pane).group(id)?;
                    Some(self.folded_entry(pane, (group, at), &lane, moves, window, cx))
                }
            })
            .collect::<Vec<_>>();
        div()
            .id(("strip", pane))
            .relative()
            .w_full()
            .h(px(height))
            .children(bands.into_iter().map(|(key, row, from, to, colour)| {
                let top = px(row as f32 * ROW + (ROW - PILL) / 2.);
                div()
                    .absolute()
                    .left(glide(("band-x", key), from, moves, window, cx))
                    .top(top)
                    .w(glide(("band-w", key), to - from, moves, window, cx))
                    .h(px(PILL + 3.))
                    .rounded_t(corner(7.))
                    .bg(colour.opacity(0.13))
                    .border_b_2()
                    .border_color(colour)
            }))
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
            .children(self.leaving_tab(pane, cx))
            .children(tabs)
            .children(labels)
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
            .children(caret.map(|(row, x, colour)| {
                div()
                    .absolute()
                    .left(px(x - 1.))
                    .top(px(row as f32 * ROW + (ROW - PILL) / 2.))
                    .w(px(2.))
                    .h(px(PILL))
                    .rounded_full()
                    .bg(colour)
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
                    let spot = spot.map(f32::from);
                    let inside = event.bounds.contains(&event.event.position);
                    if inside && this.held != dragged {
                        this.held = dragged;
                        cx.notify();
                    }
                    match dragged.filter(|id| this.holder(*id) == Some(pane)) {
                        Some(id) if inside => {
                            this.aim = None;
                            this.slide_along(pane, id, &lane, spot, cx);
                        }
                        _ if inside => {
                            let aim = this.strip_aim(pane, dragged, &lane, spot, cx);
                            this.aim_at(pane, Some(aim), cx);
                        }
                        _ if this.aim.is_some_and(Aim::is_on_strip) => {
                            this.aim_at(pane, None, cx);
                        }
                        _ => {}
                    }
                }),
            )
            .on_drag_move(
                cx.listener(move |this, event: &DragMoveEvent<ExternalPaths>, _, cx| {
                    if event.bounds.contains(&event.event.position) {
                        this.aim_at(pane, Some(Aim::Strip { pane, at: end }), cx);
                    } else if this.aim.is_some_and(Aim::is_on_strip) {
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
                let buttons = topmost && x + wide >= width - 1.;
                let rows = self.lane(pane, wide, buttons, window).strip.rows;
                let strip = self.strip(pane, wide, buttons, window, cx);
                height = height.max(rows as f32 * ROW);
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

fn words(text: &str, window: &Window) -> f32 {
    let style = window.text_style();
    let run = style.to_run(text.len());
    let text = SharedString::from(text.replace('\n', " "));
    let system = window.text_system();
    let line = system.shape_line(text, px(LABEL_TEXT), &[run], None);
    f32::from(line.width).ceil()
}

fn unsaved_mark(cx: &App) -> AnyElement {
    div()
        .size(px(7.))
        .m(px(2.5))
        .rounded_full()
        .bg(ink(cx).text)
        .into_any_element()
}

fn mark_of(tab: &Tab, cx: &App) -> Option<AnyElement> {
    let face = &tab.face;
    if face.unsaved {
        return Some(unsaved_mark(cx));
    }
    if face.asleep {
        return Some(drawn_mark(Mark::Asleep, false, cx));
    }
    face.look
        .filter(|(mark, _)| *mark != Mark::None)
        .map(|(mark, is_new)| drawn_mark(mark, is_new, cx))
}

pub fn window_controls() -> TitleBar {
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

    impl Workspace {
        pub fn spot_on_strip(&self, what: u64, window: &Window) -> Point<Pixels> {
            let width = f32::from(window.viewport_size().width) - RAIL;
            let lane = self.lane(self.focused, width, true, window);
            let own = |cell: &Cell| matches!(cell, Cell::Tab(id) | Cell::Folded(id) if *id == what);
            let (row, x) = match lane.labels.iter().find(|label| label.group == what) {
                Some(label) => {
                    let (row, x) = lane.place(label.first);
                    (row, x - label.wide / 2.)
                }
                None => {
                    let at = lane.cells.iter().position(own).unwrap();
                    let (row, x) = lane.place(at);
                    (row, x + lane.strip.wide(at) / 2.)
                }
            };
            point(px(RAIL + x), px((row as f32 + 0.5) * ROW))
        }
    }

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
    fn labels_push_tabs_along_and_the_pointer_still_finds_each_one() {
        for (width, buttons) in [(400., false), (760., true), (1_360., true)] {
            for count in 3..=30 {
                let labels = [(1, 90.), (2, DOT)].map(|(first, wide)| Label {
                    group: first as u64,
                    first,
                    wide,
                });
                let lane = Lane {
                    strip: Strip::of(count, 0, width - 90. - DOT, buttons),
                    cells: (0..count as u64).map(Cell::Tab).collect(),
                    starts: (0..count).collect(),
                    labels: labels.to_vec(),
                };
                for at in 0..count {
                    let (row, x) = lane.place(at);
                    let (wide, y) = (lane.strip.wide(at), row as f32 * ROW + 1.);
                    assert!(x + wide <= width - PLUS + 0.1, "{at} of {count} in {width}");
                    let hit = lane.hit(x + wide * 0.75, y);
                    assert_eq!((hit.at, hit.label), (at, None));
                    assert!((hit.share - 0.75).abs() < 0.01);
                }
                for label in &lane.labels {
                    let (row, x) = lane.place(label.first);
                    let hit = lane.hit(x - label.wide / 2., row as f32 * ROW + 1.);
                    assert_eq!((hit.at, hit.label), (label.first, Some(label.group)));
                }
            }
        }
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
