use super::docking::sliver;
use super::{BOTTOM, Dragged, Load, Open, Pane, View, Workspace, bring_forward, fresh};
use crate::panes::{self, GAP, Rect, Side, Tree};
use crate::settings::Accent;
use crate::theme::{corner, ink, marked};
use crate::ui::motion::{fade, glide, slide_in};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

pub(super) const NARROWEST: f32 = 240.;
const SHORTEST: f32 = 150.;
const ONE_GLIDE: f32 = 1_000.;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Aim {
    Body { pane: u64, side: Option<Side> },
    Strip { pane: u64, at: usize },
    Group { pane: u64, group: u64, at: usize },
    Space(u64),
}

#[derive(Clone, Copy)]
pub(super) struct Parts {
    pub group: u64,
    pub shown: u64,
    pub colour: Accent,
}

impl Aim {
    pub(super) fn pane(self) -> Option<u64> {
        match self {
            Self::Body { pane, .. } | Self::Strip { pane, .. } | Self::Group { pane, .. } => {
                Some(pane)
            }
            Self::Space(_) => None,
        }
    }

    pub(super) fn is_on_strip(self) -> bool {
        matches!(self, Self::Strip { .. } | Self::Group { .. })
    }
}

#[derive(Clone)]
struct Grip {
    group: Option<u64>,
    path: Vec<usize>,
    at: usize,
}

impl Render for Grip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

impl Workspace {
    pub(super) fn rects(&self, window: &Window) -> Vec<(u64, Rect)> {
        let area = if self.area.w > 0. {
            self.area
        } else {
            let size = window.viewport_size();
            Rect {
                x: 44.,
                y: 0.,
                w: f32::from(size.width) - 44.,
                h: size.height.into(),
            }
        };
        self.panes
            .rects(area)
            .into_iter()
            .map(|(pane, rect)| (pane.id, rect))
            .collect()
    }

    pub(super) fn rect_of(&self, pane: u64, window: &Window) -> Rect {
        self.rects(window)
            .into_iter()
            .find(|(known, _)| *known == pane)
            .map(|(_, rect)| rect)
            .unwrap_or_default()
    }

    pub(super) fn join_panes(&mut self) {
        let focused = self.active();
        let panes = self.panes.leaves().into_iter();
        let tabs = panes.clone().flat_map(|pane| pane.tabs.clone());
        self.panes = Tree::Pane(Pane {
            tabs: tabs.collect(),
            groups: panes.flat_map(|pane| pane.groups.clone()).collect(),
            active: focused,
            ..Pane::new(self.focused)
        });
        self.visited.clear();
    }

    pub(super) fn next_side(&self, cx: &App) -> Side {
        if self.is_tall(cx) {
            Side::Bottom
        } else {
            Side::Right
        }
    }

    pub(super) fn room(&self, pane: u64, side: Side, cx: &App) -> bool {
        pane != BOTTOM
            && self.hub.read(cx).on("panes")
            && (self.area.w == 0.
                || self
                    .panes
                    .rects(self.area)
                    .into_iter()
                    .any(|(known, rect)| {
                        known.id == pane
                            && if side.across() {
                                rect.w >= 2. * NARROWEST
                            } else {
                                rect.h >= 2. * SHORTEST
                            }
                    }))
    }

    pub(super) fn add_pane(&mut self, beside: u64, side: Side) -> u64 {
        let id = fresh();
        self.panes
            .split(&|pane: &Pane| pane.id == beside, side, Pane::new(id));
        id
    }

    pub(super) fn move_tab_to(&mut self, what: u64, pane: u64, at: Option<usize>) {
        if self.holder(what) == Some(pane) {
            if let Some(at) = at {
                let pane = self.pane_mut(pane);
                pane.leave(what);
                pane.shift(what, at);
            }
            return;
        }
        let Some((from, lifted)) = self.detach(what) else {
            return;
        };
        for &tab in &lifted.tabs {
            self.entry_mut(tab).preview = false;
        }
        self.pane_mut(pane).put(lifted, at);
        self.tidy(from);
    }

    pub(super) fn spread(&mut self, id: u64, beside: &[u64], cx: &App) {
        let rects = self.panes.rects(self.area);
        let roomiest = beside
            .iter()
            .filter_map(|&tab| self.holder(tab))
            .filter_map(|pane| {
                let (_, rect) = rects.iter().find(|(known, _)| known.id == pane)?;
                Some((pane, *rect))
            })
            .max_by(|a, b| (a.1.w * a.1.h).total_cmp(&(b.1.w * b.1.h)));
        let Some((pane, rect)) = roomiest else {
            return;
        };
        let side = if rect.w >= rect.h {
            Side::Right
        } else {
            Side::Bottom
        };
        if self.room(pane, side, cx) {
            let new = self.add_pane(pane, side);
            self.move_tab_to(id, new, None);
        }
    }

    pub(super) fn split(&mut self, side: Side, window: &mut Window, cx: &mut Context<Self>) {
        let pane = self.editor_pane();
        if !self.room(pane, side, cx) {
            self.say("No room to split pane further".into(), false, cx);
            return;
        }
        let known = self.pane(pane);
        let (active, several) = (known.active, known.tabs.len() > 1);
        let new = self.add_pane(pane, side);
        let id = match active.filter(|_| several) {
            Some(id) => {
                self.move_tab_to(id, new, None);
                id
            }
            None => {
                let cwd = match active.and_then(|id| self.view(id)) {
                    Some(View::Session(view)) => view.read(cx).folder(cx),
                    _ => None,
                };
                let cwd = cwd.or_else(|| self.desk.read(cx).folder.clone());
                let (view, subscription) = self.make(Open::Shell(cwd), window, cx);
                self.insert(new, view, subscription, None, cx)
            }
        };
        self.activate(Some(id), window, cx);
    }

    pub(super) fn move_to_pane(
        &mut self,
        id: u64,
        pane: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.move_tab_to(id, pane, None);
        self.activate(Some(id), window, cx);
    }

    pub(super) fn move_across(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let order = self.order();
        if self.holder(id) == Some(BOTTOM) {
            return;
        }
        if order.len() == 1 {
            if self.pane(order[0]).tabs.len() == 1 {
                self.say("No other pane to move tab to".into(), false, cx);
                return;
            }
            self.activate(Some(id), window, cx);
            self.split(self.next_side(cx), window, cx);
            return;
        }
        let Some(at) = order.iter().position(|&pane| Some(pane) == self.holder(id)) else {
            return;
        };
        self.move_tab_to(id, order[(at + 1) % order.len()], None);
        self.activate(Some(id), window, cx);
    }

    pub(super) fn split_tab(
        &mut self,
        id: u64,
        side: Side,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.activate(Some(id), window, cx);
        self.split(side, window, cx);
    }

    pub(super) fn focus_side(&mut self, side: Side, window: &mut Window, cx: &mut Context<Self>) {
        let mut from = self.focused;
        let layout = self.hub.read(cx).settings.layout;
        let mut rects = Vec::new();
        let below = self.tabs_below(window, cx).map(|below| (BOTTOM, below));
        for (pane, rect) in self.rects(window).into_iter().chain(below) {
            let Some((parts, tree)) = self.pane(pane).drawn_side(rect, layout) else {
                rects.push((pane, rect));
                continue;
            };
            if pane == self.focused {
                from = parts.shown;
            }
            let tree = tree.rects(rect).into_iter();
            rects.extend(tree.map(|(tab, rect)| (*tab, rect)));
        }
        let Some(there) = panes::beside(&rects, from, side) else {
            return;
        };
        if self.holder(there).is_some() {
            self.release_pages(cx);
            self.activate(Some(there), window, cx);
        } else {
            self.activate_pane(there, window, cx);
        }
    }

    fn part_at(
        &self,
        pane: u64,
        at: Point<Pixels>,
        bounds: Bounds<Pixels>,
        cx: &App,
    ) -> Option<u64> {
        let area = Rect {
            x: bounds.origin.x.into(),
            y: bounds.origin.y.into(),
            w: bounds.size.width.into(),
            h: bounds.size.height.into(),
        };
        let known = self.pane(pane);
        let (x, y) = (f32::from(at.x), f32::from(at.y));
        let under = known
            .drawn_side(area, self.hub.read(cx).settings.layout)
            .and_then(|(_, tree)| {
                let mut parts = tree.rects(area).into_iter();
                parts
                    .find(|(_, rect)| x <= rect.x + rect.w && y <= rect.y + rect.h)
                    .map(|(tab, _)| *tab)
            });
        under.or(known.active)
    }

    fn activate_pane(&mut self, pane: u64, window: &mut Window, cx: &mut Context<Self>) {
        self.release_pages(cx);
        match self.pane(pane).active {
            Some(id) => self.activate(Some(id), window, cx),
            None if self.is_vacant(pane) => {
                self.focus_pane(pane, cx);
                self.focus_active(window, cx);
            }
            None => self.activate(None, window, cx),
        }
    }

    pub(super) fn even_panes(&mut self, cx: &mut Context<Self>) {
        fn even<L>(tree: &mut Tree<L>) {
            if let Tree::Split { parts, .. } = tree {
                let share = 1. / parts.len() as f32;
                for (size, part) in parts {
                    *size = share;
                    even(part);
                }
            }
        }
        even(&mut self.panes);
        self.remember(cx);
        cx.notify();
    }

    pub(super) fn spot_for(&mut self, aim: Aim) -> (u64, Option<usize>) {
        match aim {
            Aim::Strip { pane, at } | Aim::Group { pane, at, .. } => (pane, Some(at)),
            Aim::Body { pane, side } => (side.map_or(pane, |side| self.add_pane(pane, side)), None),
            Aim::Space(_) => (self.vacancy().unwrap_or_else(|| self.editor_pane()), None),
        }
    }

    pub(super) fn land(
        &mut self,
        load: Load,
        aim: Aim,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let known = match &load {
            Load::Tab(id) => Some(*id),
            Load::Open(open) => self.tab_of(open, cx),
        };
        if let Some(id) = known
            && self.space_of(id).is_none()
        {
            let there = self.window_where(|other| other.space_of(id).is_some(), cx);
            let here = self.hub.read(cx).screens.of(self.window).cloned();
            if let Some((there, here)) = there.zip(here) {
                there.update(cx, move |other, window, cx| {
                    other.hand_tab(id, here, Some(aim), window, cx);
                });
            }
            return;
        }
        if !window.is_window_active() {
            bring_forward(window, cx);
        }
        if let Aim::Space(space) = aim {
            if let Some(id) = known.filter(|&id| self.holder(id).is_some()) {
                self.move_to_space(id, space, window, cx);
                return;
            }
            if let Some(at) = self.space_at(space) {
                self.show_space(at, window, cx);
            }
        }
        let parked = known.filter(|&id| self.holder(id).is_none());
        let (pane, at) = self.spot_for(aim);
        let id = match load {
            Load::Open(open) if parked.is_none() => self.place(open, Some(pane), window, cx),
            _ => known,
        };
        if let Some(id) = id {
            if parked.is_some() {
                self.bring(id, pane);
                for tab in self.members(id) {
                    self.claim(tab, cx);
                }
            }
            match aim {
                Aim::Group { group, .. } if self.holder(id) == Some(pane) => {
                    self.join_group(id, group, at);
                }
                Aim::Group { group, .. } => {
                    self.move_tab_to(id, pane, at);
                    self.join_group(id, group, at);
                }
                _ => self.move_tab_to(id, pane, at),
            }
        }
        self.tidy(pane);
        if let Some(front) = id.and_then(|id| self.front(id))
            && self.holder(front).is_some()
        {
            self.activate(Some(front), window, cx);
        }
    }

    pub(super) fn land_files(
        &mut self,
        paths: &ExternalPaths,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mut aim) = self.aim.take() else {
            return;
        };
        for path in paths.paths() {
            let open = if path.is_dir() {
                Open::Shell(Some(path.clone()))
            } else {
                Open::File(path.clone())
            };
            self.land(Load::Open(open), aim, window, cx);
            aim = Aim::Body {
                pane: self.focused,
                side: None,
            };
        }
    }

    pub(super) fn aim_at(&mut self, pane: u64, aim: Option<Aim>, cx: &mut Context<Self>) {
        let next = match aim {
            Some(aim) => Some(aim),
            None => self.aim.filter(|aim| aim.pane() != Some(pane)),
        };
        if next != self.aim {
            self.aim = next;
            cx.notify();
        }
    }

    fn is_message_box(
        &self,
        pane: u64,
        at: Point<Pixels>,
        bounds: Bounds<Pixels>,
        cx: &App,
    ) -> bool {
        let shown = self.part_at(pane, at, bounds, cx);
        let shown = shown.and_then(|id| self.view(id));
        matches!(shown, Some(View::Session(view)) if view.read(cx).has_box_at(at, cx))
    }

    fn aim_body(
        &mut self,
        pane: u64,
        position: Point<Pixels>,
        bounds: Bounds<Pixels>,
        dragged: Option<u64>,
        outside: bool,
        cx: &mut Context<Self>,
    ) {
        if !bounds.contains(&position) {
            if matches!(self.aim, Some(Aim::Body { .. })) {
                self.aim_at(pane, None, cx);
            }
            return;
        }
        let spot = position - bounds.origin;
        let side = panes::zone(spot.x / bounds.size.width, spot.y / bounds.size.height)
            .filter(|&side| self.room(pane, side, cx));
        let known = self.pane(pane);
        let pointless = dragged.is_some_and(|id| {
            let is_all = known.members(id).len() == known.tabs.len();
            known.holds(id) && (is_all || side.is_none())
        });
        let terminal = outside
            && matches!(
                self.part_at(pane, position, bounds, cx).and_then(|id| self.view(id)),
                Some(View::Session(view)) if view.read(cx).terminal.is_some()
            );
        self.aim_at(
            pane,
            (!pointless && !terminal).then_some(Aim::Body { pane, side }),
            cx,
        );
    }

    fn preview(
        &self,
        pane: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let ink = ink(cx);
        let Some(Aim::Body { pane: aimed, side }) = self.aim else {
            return None;
        };
        if aimed != pane || !cx.has_active_drag() {
            return None;
        }
        let (x, y, w, h) = match side {
            None => (0., 0., 1., 1.),
            Some(Side::Left) => (0., 0., 0.5, 1.),
            Some(Side::Right) => (0.5, 0., 0.5, 1.),
            Some(Side::Top) => (0., 0., 1., 0.5),
            Some(Side::Bottom) => (0., 0.5, 1., 0.5),
        };
        let mut eased = |name: &'static str, to: f32| {
            let id = ElementId::NamedInteger(name.into(), pane);
            relative(f32::from(glide(id, to * ONE_GLIDE, true, window, cx)) / ONE_GLIDE)
        };
        Some(
            fade(
                ("drop", pane),
                div()
                    .absolute()
                    .left(eased("drop-x", x))
                    .top(eased("drop-y", y))
                    .w(eased("drop-w", w))
                    .h(eased("drop-h", h))
                    .p(px(5.))
                    .child(
                        div()
                            .size_full()
                            .rounded(corner(9.))
                            .bg(ink.text.opacity(0.09))
                            .border_2()
                            .border_color(ink.text.opacity(0.45)),
                    ),
            )
            .into_any_element(),
        )
    }

    pub(super) fn clear_of_dividers(
        &self,
        pane: u64,
        area: Rect,
        window: &Window,
        cx: &App,
    ) -> Edges<Pixels> {
        let mut facing = self.pane(pane).facing().into_iter();
        if !facing.any(|id| self.view(id).is_some_and(|view| view.is_page(cx))) {
            return Edges::default();
        }
        let is_tall = self.is_tall(cx);
        let is_below = pane == BOTTOM;
        let [left, right, bottom] = self.sizes(window, cx).map(|size| size.is_some());
        let all = self.area;
        let meets = |one: f32, other: f32| (one - other).abs() < 1.;
        let gap = |is_beside: bool| px(if is_beside { 3. } else { 0. });
        Edges {
            left: gap(!is_tall && left && meets(area.x, all.x)),
            right: gap(!is_tall && right && meets(area.x + area.w, all.x + all.w)),
            bottom: gap((is_tall && (left || right) || bottom && !is_below)
                && (is_below || meets(area.y + area.h, all.y + all.h))),
            ..Edges::default()
        }
    }

    pub(super) fn body(&mut self, pane: u64, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let area = if pane == BOTTOM {
            self.tabs_below(window, cx).unwrap_or_default()
        } else {
            self.rect_of(pane, window)
        };
        let side = self
            .pane(pane)
            .drawn_side(area, self.hub.read(cx).settings.layout);
        let known = self.pane(pane);
        let view = match known.active.and_then(|id| self.view(id)) {
            _ if let Some((parts, tree)) = side => {
                self.arrange(&tree, Vec::new(), Some(parts), false, window, cx)
            }
            Some(view) if view.is_page(cx) => view.element(),
            Some(view) => slide_in(
                ("view", known.active.unwrap_or_default()),
                known.enters_from,
                div().size_full().child(view.element()),
            )
            .into_any_element(),
            None if pane == BOTTOM => self.no_terminal(cx).into_any_element(),
            None if self.is_vacant(pane) => self.vacant(pane, window, cx).into_any_element(),
            None => self.home.clone().into_any_element(),
        };
        let preview = self.preview(pane, window, cx);
        let clear = self.clear_of_dividers(pane, area, window, cx);
        div()
            .relative()
            .size_full()
            .pl(clear.left)
            .pr(clear.right)
            .pb(clear.bottom)
            .overflow_hidden()
            .on_drag_move(
                cx.listener(move |this, event: &DragMoveEvent<Dragged>, _, cx| {
                    let dragged = event.drag(cx);
                    let is_named = dragged.path().is_some();
                    let dragged = match dragged.load {
                        Load::Tab(id) => Some(id),
                        Load::Open(_) => None,
                    };
                    let at = event.event.position;
                    if is_named && this.is_message_box(pane, at, event.bounds, cx) {
                        return this.aim_at(pane, None, cx);
                    }
                    this.aim_body(pane, at, event.bounds, dragged, false, cx);
                }),
            )
            .on_drag_move(
                cx.listener(move |this, event: &DragMoveEvent<ExternalPaths>, _, cx| {
                    let at = event.event.position;
                    if this.is_message_box(pane, at, event.bounds, cx) {
                        return this.aim_at(pane, None, cx);
                    }
                    this.aim_body(pane, at, event.bounds, None, true, cx);
                }),
            )
            .map(|this| Self::lands(this, cx))
            .child(view)
            .children(preview)
    }

    pub(super) fn land_aimed(&mut self, load: &Load, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(aim) = self.aim.take() {
            self.land(load.clone(), aim, window, cx);
        }
    }

    pub(super) fn content(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let this = cx.weak_entity();
        let known = self.area;
        let measure = canvas(
            move |bounds, window, cx| {
                let area = Rect {
                    x: bounds.origin.x.into(),
                    y: bounds.origin.y.into(),
                    w: bounds.size.width.into(),
                    h: bounds.size.height.into(),
                };
                if area != known {
                    let this = this.clone();
                    window.defer(cx, move |_, cx| {
                        this.update(cx, |this, cx| {
                            this.area = area;
                            cx.notify();
                        })
                        .ok();
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        let shape = self.panes.filter_map(&mut |pane| Some(pane.id));
        let single = matches!(shape, Some(Tree::Pane(_)));
        div()
            .relative()
            .size_full()
            .overflow_hidden()
            .child(measure)
            .children(shape.map(|shape| self.arrange(&shape, Vec::new(), None, single, window, cx)))
    }

    fn arrange(
        &mut self,
        tree: &Tree<u64>,
        path: Vec<usize>,
        of: Option<Parts>,
        single: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ink = ink(cx);
        let group = of.map(|parts| parts.group);
        let (across, parts) = match tree {
            Tree::Pane(id) => {
                return match of {
                    Some(parts) => self.part_element(*id, parts, cx),
                    None => self.pane_element(*id, single, window, cx),
                };
            }
            Tree::Split { across, parts, .. } => (*across, parts),
        };
        let mut children = Vec::new();
        for (at, (share, part)) in parts.iter().enumerate() {
            if at > 0 {
                let grip = Grip {
                    group,
                    path: path.clone(),
                    at: at - 1,
                };
                let evened = path.clone();
                let owner = group.unwrap_or_default();
                let name = SharedString::from(format!("divider-{owner}-{path:?}-{at}"));
                children.push(
                    div()
                        .id(name.clone())
                        .group(name.clone())
                        .flex_shrink_0()
                        .flex()
                        .justify_center()
                        .items_center()
                        .map(|this| {
                            if across {
                                this.w(px(GAP)).h_full().cursor_col_resize()
                            } else {
                                this.h(px(GAP)).w_full().cursor_row_resize()
                            }
                        })
                        .child(
                            sliver(across, 1.)
                                .bg(ink.outline)
                                .group_hover(name, |style| style.bg(ink.muted)),
                        )
                        .on_drag(grip, |grip, _, _, cx| cx.new(|_| grip.clone()))
                        .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                            if event.click_count() == 2 {
                                match group {
                                    Some(group) => this.swap_group(group, |group| {
                                        if let Some(side) = &mut group.side {
                                            side.even(&evened);
                                        }
                                    }),
                                    None => this.panes.even(&evened),
                                }
                                this.remember(cx);
                                cx.notify();
                            }
                        }))
                        .into_any_element(),
                );
            }
            let mut inside = path.clone();
            inside.push(at);
            children.push(
                div()
                    .flex_basis(px(0.))
                    .flex_grow(*share)
                    .flex_shrink(1.)
                    .min_w_0()
                    .min_h_0()
                    .child(self.arrange(part, inside, of, single, window, cx))
                    .into_any_element(),
            );
        }
        div()
            .size_full()
            .flex()
            .when(!across, |this| this.flex_col())
            .on_drag_move(
                cx.listener(move |this, event: &DragMoveEvent<Grip>, _, cx| {
                    let grip = event.drag(cx);
                    if grip.path != path || grip.group != group {
                        return;
                    }
                    let at = grip.at;
                    let spot = event.event.position - event.bounds.origin;
                    let (spot, length, smallest) = if across {
                        (spot.x, event.bounds.size.width, NARROWEST)
                    } else {
                        (spot.y, event.bounds.size.height, SHORTEST)
                    };
                    let smallest = smallest / f32::from(length);
                    match group {
                        Some(group) => this.swap_group(group, |group| {
                            if let Some(side) = &mut group.side {
                                side.resize(&path, at, spot / length, smallest);
                            }
                        }),
                        None => this.panes.resize(&path, at, spot / length, smallest),
                    }
                    cx.notify();
                }),
            )
            .children(children)
            .into_any_element()
    }

    fn part_element(&self, tab: u64, parts: Parts, cx: &mut Context<Self>) -> AnyElement {
        let colour = marked(parts.colour, cx).unwrap_or(ink(cx).mark);
        div()
            .id(("part", tab))
            .size_full()
            .flex()
            .flex_col()
            .capture_any_mouse_down(cx.listener(move |this, _, _, cx| this.come_to(tab, cx)))
            .child(
                div()
                    .flex_shrink_0()
                    .h(px(2.))
                    .when(parts.shown == tab, |line| line.bg(colour)),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(self.entry(tab).view.element()),
            )
            .into_any_element()
    }

    fn pane_element(
        &mut self,
        pane: u64,
        single: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let focuses = cx.listener(move |this, _: &MouseDownEvent, _, cx| {
            if this.order().contains(&pane) {
                this.focus_pane(pane, cx);
            }
        });
        if single {
            let body = self.body(pane, window, cx);
            return body.capture_any_mouse_down(focuses).into_any_element();
        }
        let rect = self.rect_of(pane, window);
        let lower = rect.y > self.area.y + 1.;
        let strip = lower.then(|| self.lower_strip(pane, rect.w, window, cx));
        let body = self.body(pane, window, cx);
        div()
            .id(("pane", pane))
            .size_full()
            .flex()
            .flex_col()
            .capture_any_mouse_down(focuses)
            .children(strip)
            .child(div().flex_1().min_h_0().child(body))
            .into_any_element()
    }
}
