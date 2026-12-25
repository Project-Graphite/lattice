use super::{BOTTOM, Dragged, Load, Open, Pane, View, Workspace, bring_forward, fresh};
use crate::panes::{self, GAP, Rect, Side, Tree};
use crate::theme::ink;
use crate::ui::motion::{fade, glide, slide_in};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

const NARROWEST: f32 = 240.;
const SHORTEST: f32 = 150.;
const ONE_GLIDE: f32 = 1_000.;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Aim {
    Body { pane: u64, side: Option<Side> },
    Strip { pane: u64, at: usize },
    Space(u64),
}

impl Aim {
    pub(super) fn pane(self) -> Option<u64> {
        match self {
            Self::Body { pane, .. } | Self::Strip { pane, .. } => Some(pane),
            Self::Space(_) => None,
        }
    }
}

#[derive(Clone)]
struct Grip {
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

    pub(super) fn join_panes(&mut self) {
        let focused = self.active();
        let tabs = self
            .panes
            .leaves()
            .into_iter()
            .flat_map(|pane| pane.tabs.clone())
            .collect();
        self.panes = Tree::Pane(Pane {
            tabs,
            active: focused,
            ..Pane::new(self.focused)
        });
        self.visited.clear();
    }

    fn room(&self, pane: u64, side: Side, cx: &App) -> bool {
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

    fn add_pane(&mut self, beside: u64, side: Side) -> u64 {
        let id = fresh();
        self.panes
            .split(&|pane: &Pane| pane.id == beside, side, Pane::new(id));
        id
    }

    fn move_tab_to(&mut self, id: u64, pane: u64, at: Option<usize>) {
        if self.holder(id) == Some(pane) {
            if let Some(at) = at {
                let tabs = &mut self.pane_mut(pane).tabs;
                tabs.retain(|&tab| tab != id);
                let at = at.min(tabs.len());
                tabs.insert(at, id);
            }
            return;
        }
        let Some(from) = self.detach(id) else {
            return;
        };
        let target = self.pane_mut(pane);
        let at = at.unwrap_or(target.tabs.len()).min(target.tabs.len());
        target.tabs.insert(at, id);
        target.active = Some(id);
        self.entry_mut(id).preview = false;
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
            self.say(
                "There is no room to split this pane further".into(),
                false,
                cx,
            );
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
                self.insert(new, view, subscription, None)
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
                self.say("There is no other side to move it to".into(), false, cx);
                return;
            }
            self.activate(Some(id), window, cx);
            self.split(Side::Right, window, cx);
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
        let mut rects = self.rects(window);
        if let Some(below) = self.tabs_below(window, cx) {
            rects.push((BOTTOM, below));
        }
        if let Some(pane) = panes::beside(&rects, self.focused, side) {
            self.activate_pane(pane, window, cx);
        }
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
            Aim::Strip { pane, at } => (pane, Some(at)),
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
            if let (None, Load::Open(open)) = (known, &load) {
                self.open(open.clone(), window, cx);
                return;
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
                self.claim(id, cx);
            }
            self.move_tab_to(id, pane, at);
        }
        self.tidy(pane);
        if let Some(id) = id.filter(|&id| self.holder(id).is_some()) {
            self.activate(Some(id), window, cx);
        }
    }

    fn land_files(&mut self, paths: &ExternalPaths, window: &mut Window, cx: &mut Context<Self>) {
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
            known.tabs.contains(&id) && (known.tabs.len() == 1 || side.is_none())
        });
        let terminal = outside
            && matches!(
                known.active.and_then(|id| self.view(id)),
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
                            .rounded(px(9.))
                            .bg(ink.text.opacity(0.09))
                            .border_2()
                            .border_color(ink.text.opacity(0.45)),
                    ),
            )
            .into_any_element(),
        )
    }

    pub(super) fn body(&mut self, pane: u64, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let known = self.pane(pane);
        let view = match known.active.and_then(|id| self.view(id)) {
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
        div()
            .relative()
            .size_full()
            .overflow_hidden()
            .on_drag_move(
                cx.listener(move |this, event: &DragMoveEvent<Dragged>, _, cx| {
                    let dragged = match event.drag(cx).load {
                        Load::Tab(id) => Some(id),
                        Load::Open(_) => None,
                    };
                    this.aim_body(pane, event.event.position, event.bounds, dragged, false, cx);
                }),
            )
            .on_drag_move(
                cx.listener(move |this, event: &DragMoveEvent<ExternalPaths>, _, cx| {
                    this.aim_body(pane, event.event.position, event.bounds, None, true, cx);
                }),
            )
            .on_drop(cx.listener(move |this, dragged: &Dragged, window, cx| {
                if let Some(aim) = this.aim.take() {
                    this.land(dragged.load.clone(), aim, window, cx);
                }
            }))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                this.land_files(paths, window, cx);
            }))
            .child(view)
            .children(preview)
    }

    pub(super) fn drop_on_strip(
        &mut self,
        load: Option<Load>,
        paths: Option<&ExternalPaths>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(paths) = paths {
            self.land_files(paths, window, cx);
        } else if let Some(load) = load
            && let Some(aim) = self.aim.take()
        {
            self.land(load, aim, window, cx);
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
            .children(shape.map(|shape| self.arrange(&shape, Vec::new(), single, window, cx)))
    }

    fn arrange(
        &mut self,
        tree: &Tree<u64>,
        path: Vec<usize>,
        single: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ink = ink(cx);
        let (across, parts) = match tree {
            Tree::Pane(pane) => return self.pane_element(*pane, single, window, cx),
            Tree::Split { across, parts } => (*across, parts),
        };
        let mut children = Vec::new();
        for (at, (share, part)) in parts.iter().enumerate() {
            if at > 0 {
                let grip = Grip {
                    path: path.clone(),
                    at: at - 1,
                };
                let evened = path.clone();
                let name = SharedString::from(format!("divider-{path:?}-{at}"));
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
                            div()
                                .bg(ink.outline)
                                .group_hover(name, |style| style.bg(ink.muted))
                                .map(|this| {
                                    if across {
                                        this.w(px(1.)).h_full()
                                    } else {
                                        this.h(px(1.)).w_full()
                                    }
                                }),
                        )
                        .on_drag(grip, |grip, _, _, cx| cx.new(|_| grip.clone()))
                        .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                            if event.click_count() == 2 {
                                this.panes.even(&evened);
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
                    .child(self.arrange(part, inside, single, window, cx))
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
                    if grip.path != path {
                        return;
                    }
                    let at = grip.at;
                    let spot = event.event.position - event.bounds.origin;
                    let (spot, length, smallest) = if across {
                        (spot.x, event.bounds.size.width, NARROWEST)
                    } else {
                        (spot.y, event.bounds.size.height, SHORTEST)
                    };
                    this.panes
                        .resize(&path, at, spot / length, smallest / f32::from(length));
                    cx.notify();
                }),
            )
            .children(children)
            .into_any_element()
    }

    fn pane_element(
        &mut self,
        pane: u64,
        single: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if single {
            return self
                .body(pane, window, cx)
                .capture_any_mouse_down(cx.listener(move |this, _, _, cx| {
                    if this.order().contains(&pane) {
                        this.focus_pane(pane, cx);
                    }
                }))
                .into_any_element();
        }
        let rect = self
            .rects(window)
            .into_iter()
            .find(|(known, _)| *known == pane)
            .map(|(_, rect)| rect)
            .unwrap_or_default();
        let lower = rect.y > self.area.y + 1.;
        let strip = lower.then(|| self.lower_strip(pane, rect.w, window, cx));
        let body = self.body(pane, window, cx);
        div()
            .id(("pane", pane))
            .size_full()
            .flex()
            .flex_col()
            .capture_any_mouse_down(cx.listener(move |this, _, _, cx| {
                if this.order().contains(&pane) {
                    this.focus_pane(pane, cx);
                }
            }))
            .children(strip)
            .child(div().flex_1().min_h_0().child(body))
            .into_any_element()
    }
}
