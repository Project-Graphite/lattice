use super::{NewSession, View, Workspace};
use crate::groups::Member;
use crate::live::Activity;
use crate::theme::ink;
use crate::ui::motion::{fade, glide};
use crate::ui::{icon, state_mark, tool};
use gpui_kit::assets::IconName;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, TitleBar, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

const ROW: f32 = 36.;
const PILL: f32 = 28.;
const MARK: f32 = 44.;
const WINDOW_BUTTONS: f32 = 102.;
const PLUS: f32 = 34.;
const GRIP: f32 = 40.;
const WIDEST: f32 = 208.;
const ROOMY: f32 = 132.;
const LABELLED: f32 = 56.;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Strip {
    tab: f32,
    first: usize,
    rows: usize,
}

impl Strip {
    fn fit(count: usize, window: f32) -> Self {
        let top = window - MARK - WINDOW_BUTTONS - PLUS - GRIP;
        let bottom = window - MARK - PLUS;
        let roomy = (top / ROOMY) as usize;
        if count <= roomy {
            return Self {
                tab: (top / count.max(1) as f32).min(WIDEST),
                first: count,
                rows: 1,
            };
        }
        let first = (roomy..count)
            .find(|first| first + (bottom * *first as f32 / top) as usize >= count)
            .unwrap_or(count);
        Self {
            tab: top / first as f32,
            first,
            rows: 2,
        }
    }

    fn place(self, at: usize) -> (usize, f32) {
        let (row, column) = if self.rows == 1 || at < self.first {
            (0, at)
        } else {
            (1, at - self.first)
        };
        (row, MARK + column as f32 * self.tab)
    }

    fn at(self, x: f32, y: f32) -> usize {
        let column = ((x - MARK).max(0.) / self.tab) as usize;
        if self.rows == 2 && y >= ROW {
            self.first + column
        } else {
            column.min(self.first.saturating_sub(1))
        }
    }
}

#[derive(Clone)]
pub struct Dragged {
    id: u64,
    title: String,
    pub member: Option<Member>,
}

impl Render for Dragged {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        div()
            .px_3()
            .py_1()
            .max_w(px(WIDEST))
            .truncate()
            .rounded(px(7.))
            .bg(ink.overlay)
            .border_1()
            .border_color(ink.outline_strong)
            .shadow_lg()
            .text_size(px(12.5))
            .text_color(ink.text)
            .child(self.title.clone())
    }
}

impl Workspace {
    fn move_tab(&mut self, id: u64, to: usize, cx: &mut Context<Self>) {
        let to = to.min(self.tabs.len().saturating_sub(1));
        if let Some(from) = self.tabs.iter().position(|tab| tab.id == id)
            && from != to
        {
            let tab = self.tabs.remove(from);
            self.tabs.insert(to, tab);
            self.remember(cx);
            cx.notify();
        }
    }

    fn tab(
        &self,
        at: usize,
        strip: Strip,
        moves: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let ink = ink(cx);
        let tab = &self.tabs[at];
        let id = tab.id;
        let active = self.active == Some(id);
        let held = self.held == Some(id) && cx.has_active_drag();
        let title = tab.view.title(cx);
        let place = tab.view.place(self.hub.read(cx), cx);
        let mark = match &tab.view {
            View::Session(view) => view
                .read(cx)
                .activity(cx)
                .filter(|activity| *activity != Activity::Idle)
                .map(|activity| state_mark(activity, cx)),
            View::File(view) if view.read(cx).unsaved => Some(
                div()
                    .size(px(7.))
                    .m(px(2.5))
                    .rounded_full()
                    .bg(ink.text)
                    .into_any_element(),
            ),
            _ => None,
        };
        let has_mark = mark.is_some();
        let (row, x) = strip.place(at);
        let cell = id * 2 + row as u64;
        let pill = h_flex()
            .size_full()
            .rounded(px(7.))
            .when(!active, |this| {
                this.group_hover("tab", |style| style.bg(ink.raised).text_color(ink.text))
            })
            .map(|this| {
                if strip.tab < LABELLED {
                    return this
                        .justify_center()
                        .child(mark.unwrap_or_else(|| tab.view.icon(cx).into_any_element()));
                }
                let tight = strip.tab < ROOMY;
                this.pl_2p5()
                    .pr_1()
                    .gap_2()
                    .when(tight, |this| this.pl_2().gap_1p5())
                    .child(tab.view.icon(cx))
                    .child(div().flex_1().min_w_0().truncate().child(title.clone()))
                    .child(
                        div()
                            .relative()
                            .size(px(18.))
                            .flex_shrink_0()
                            .when(tight && !has_mark, |this| {
                                this.absolute().right(px(5.)).top(px(5.)).rounded(px(4.))
                            })
                            .children(mark.map(|mark| {
                                div()
                                    .absolute()
                                    .inset(px(3.))
                                    .group_hover("tab", |style| style.invisible())
                                    .child(mark)
                            }))
                            .child(
                                div()
                                    .id(("close-tab", id))
                                    .absolute()
                                    .inset_0()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(4.))
                                    .when(!active || has_mark || tight, |this| this.invisible())
                                    .when(tight, |this| this.bg(ink.overlay))
                                    .group_hover("tab", |style| style.visible())
                                    .hover(|style| style.bg(ink.outline_strong))
                                    .child(icon(IconName::Close, 12.))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.close(id, window, cx);
                                    })),
                            ),
                    )
            });
        fade(
            ("tab-in", cell),
            div()
                .id(("tab", id))
                .group("tab")
                .absolute()
                .occlude()
                .left(glide(("tab-x", cell), x, moves, window, cx))
                .top(px(row as f32 * ROW))
                .w(glide(("tab-w", id), strip.tab, moves, window, cx))
                .h(px(ROW))
                .px(px(2.))
                .py(px((ROW - PILL) / 2.))
                .cursor_pointer()
                .text_size(px(12.5))
                .text_color(if active { ink.text } else { ink.muted })
                .child(pill.when(held, |this| this.opacity(0.35)))
                .tooltip({
                    let title = title.clone();
                    move |window, cx| {
                        let place = place.clone();
                        let title = title.clone();
                        Tooltip::element(move |_, cx| {
                            div()
                                .max_w(px(420.))
                                .child(div().truncate().child(title.clone()))
                                .when(!place.is_empty(), |this| {
                                    this.child(
                                        div()
                                            .truncate()
                                            .text_color(crate::theme::ink(cx).muted)
                                            .child(place.clone()),
                                    )
                                })
                        })
                        .build(window, cx)
                    }
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.activate(Some(id), window, cx);
                }))
                .on_mouse_down(
                    MouseButton::Middle,
                    cx.listener(move |this, _, window, cx| this.close(id, window, cx)),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                        this.tab_menu(id, event.position, window, cx);
                    }),
                )
                .on_drag(
                    Dragged {
                        id,
                        title,
                        member: self.tab_member(id, cx),
                    },
                    |dragged, _, _, cx| cx.new(|_| dragged.clone()),
                ),
        )
    }

    pub(super) fn title_bar(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let ink = ink(cx);
        let width = window.viewport_size().width;
        let moves = self.strip_width == width;
        self.strip_width = width;
        let strip = Strip::fit(self.tabs.len(), width.into());
        let height = strip.rows as f32 * ROW;
        let home = self.active.is_none();
        let (pill_x, pill_y, pill_width) = match self.active_index() {
            Some(at) => {
                let (row, x) = strip.place(at);
                (x + 2., row as f32 * ROW + (ROW - PILL) / 2., strip.tab - 4.)
            }
            None => (5., (height - PILL) / 2., 34.),
        };
        let (plus_row, plus_x) = strip.place(self.tabs.len());
        let tabs = (0..self.tabs.len())
            .map(|at| self.tab(at, strip, moves, window, cx).into_any_element())
            .collect::<Vec<_>>();
        div()
            .id("tabs")
            .relative()
            .flex_shrink_0()
            .h(px(height))
            .bg(cx.theme().title_bar)
            .border_b_1()
            .border_color(ink.outline)
            .child(
                TitleBar::new()
                    .pl_0()
                    .h(px(ROW))
                    .border_b_0()
                    .bg(transparent_black()),
            )
            .when(strip.rows == 2, |this| {
                this.child(
                    div()
                        .h(px(ROW))
                        .window_control_area(WindowControlArea::Drag),
                )
            })
            .child(
                div()
                    .absolute()
                    .left(glide("pill-x", pill_x, moves, window, cx))
                    .top(glide("pill-y", pill_y, moves, window, cx))
                    .w(glide("pill-w", pill_width, moves, window, cx))
                    .h(px(PILL))
                    .rounded(px(7.))
                    .bg(ink.overlay)
                    .border_1()
                    .border_color(ink.outline_strong),
            )
            .child(
                div()
                    .id("overview")
                    .absolute()
                    .occlude()
                    .left_0()
                    .top_0()
                    .w(px(MARK))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .child(
                        svg()
                            .path("lattice/mark.svg")
                            .size(px(16.))
                            .text_color(if home { ink.text } else { ink.muted }),
                    )
                    .tooltip(|window, cx| Tooltip::new("Overview").build(window, cx))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.activate(None, window, cx);
                    })),
            )
            .children(tabs)
            .child(
                div()
                    .absolute()
                    .occlude()
                    .left(glide(("plus-x", plus_row), plus_x + 4., moves, window, cx))
                    .top(px(plus_row as f32 * ROW))
                    .h(px(ROW))
                    .flex()
                    .items_center()
                    .child(
                        tool("new-tab", IconName::Plus, "New tab").on_click(|_, window, cx| {
                            window.dispatch_action(Box::new(NewSession), cx);
                        }),
                    ),
            )
            .on_drag_move(
                cx.listener(move |this, event: &DragMoveEvent<Dragged>, _, cx| {
                    let spot = event.event.position - event.bounds.origin;
                    if !event.bounds.contains(&event.event.position) {
                        return;
                    }
                    let id = event.drag(cx).id;
                    if this.held != Some(id) {
                        this.held = Some(id);
                        cx.notify();
                    }
                    this.move_tab(id, strip.at(spot.x.into(), spot.y.into()), cx);
                }),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn every_tab_fits_beside_the_window_buttons_at_any_width() {
        for window in [760., 1_024., 1_360., 1_920., 3_840.] {
            for count in 0..=60 {
                let strip = Strip::fit(count, window);
                let (row, plus) = strip.place(count);
                let room = [window - WINDOW_BUTTONS - GRIP, window][row] - PLUS;
                assert!(plus <= room + 0.1, "{count} tabs in {window}: {strip:?}");
                let last_on_top = MARK + strip.first as f32 * strip.tab;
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
        assert_eq!(over.place(8), (1, MARK));
        assert_eq!(full.tab, over.tab);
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
