use super::{page, release};
use crate::engine::{self, FINDS_WORDS, Finding, Tally};
use crate::frame::Frame;
use crate::mailbox::Mailbox;
use crate::theme::{corner, ink};
use crate::ui::Hub;
use crate::ui::find_box::{CLEAR, FindBox, Placed, TOP, does, tally};
use crate::ui::parts::{HubExt, on_mail_in};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::v_flex;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use gpui_webview::WebView;
use serde_json::json;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

const COVERED: &str = include_str!("finding.js");
const SELECTED: &str = r"(() => {
  const chosen = getSelection();
  const text = String(chosen);
  if (text.trim() && !text.trim().includes('\n')) chosen.collapseToStart();
  return text;
})()";

type Cut = (Option<[i32; 4]>, Option<([i32; 4], i32)>, [i32; 2]);

enum Said {
    Tally(Tally),
    Selected(String),
    Covered(String),
}

pub struct Finder {
    hub: Entity<Hub>,
    view: Entity<WebView>,
    search: Option<Search>,
    hole: Rc<Cell<Option<Cut>>>,
    said: Mailbox<Said>,
    _listening: Task<()>,
}

struct Search {
    query: Entity<InputState>,
    case: bool,
    word: bool,
    told: Option<Tally>,
    asked: String,
    below: Pixels,
    placed: Placed,
    page: Placed,
    finding: Finding,
    _typed: Subscription,
}

fn within(outer: Bounds<Pixels>, inner: Bounds<Pixels>, scale: f32) -> [i32; 4] {
    let at = |length: Pixels| (f32::from(length) * scale).round() as i32;
    [
        at(inner.left() - outer.left()),
        at(inner.top() - outer.top()),
        at(inner.right() - outer.left()),
        at(inner.bottom() - outer.top()),
    ]
}

fn cut(
    page: Bounds<Pixels>,
    shown: Bounds<Pixels>,
    hole: Option<Bounds<Pixels>>,
    scale: f32,
) -> Cut {
    let hole = hole.map(|hole| hole.intersect(&page));
    (
        (shown != page).then(|| within(page, shown, scale)),
        hole.filter(|hole| !hole.is_empty()).map(|hole| {
            let round = (f32::from(corner(8.)) * 2. * scale).round() as i32;
            (within(page, hole, scale), round)
        }),
        [page.size.width, page.size.height].map(|length| (f32::from(length) * scale) as i32),
    )
}

fn covered(search: &Search, text: &str) -> Option<String> {
    let (at, count) = match search.told? {
        Some((_, 0)) => return None,
        Some(known) => known,
        None => (0, 0),
    };
    let (page, over) = (search.page.get(), search.placed.get());
    let left = (over.left() - page.left()) / page.size.width;
    let bottom = (TOP + over.size.height + CLEAR) / page.size.height;
    let is_counted = search.told.is_some_and(|told| told.is_some());
    let wanted = json!([is_counted, text, search.case, search.word, at, count]);
    Some(
        COVERED
            .replace("LEFT", &left.to_string())
            .replace("BOTTOM", &bottom.to_string())
            .replace("WANTED", &wanted.to_string()),
    )
}

impl Finder {
    pub fn new(
        hub: Entity<Hub>,
        view: Entity<WebView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let said = Mailbox::new();
        Self {
            _listening: on_mail_in(said.clone(), window, cx, |this, mail, window, cx| {
                for message in mail {
                    match message {
                        Said::Tally(told) => this.counted(told, cx),
                        Said::Selected(text) => this.selected(&text, window, cx),
                        Said::Covered(until) => this.uncover(&until, cx),
                    }
                }
            }),
            hub,
            view,
            search: None,
            hole: Rc::default(),
            said,
        }
    }

    fn told<E: ToString>(&self, done: Result<(), E>, cx: &mut Context<Self>) {
        if let Err(error) = done {
            self.hub.fail(error.to_string(), cx);
        }
    }

    pub fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.search.is_none() {
            let said = self.said.clone();
            let told = Arc::new(move |told| said.send(Said::Tally(told)));
            let finding = match Finding::begin(self.view.read(cx).raw(), told) {
                Ok(finding) => finding,
                Err(error) => {
                    return self.hub.fail(format!("Find unavailable: {error}"), cx);
                }
            };
            let query = cx.new(|cx| InputState::new(window, cx).placeholder("Find"));
            self.search = Some(Search {
                _typed: cx.subscribe_in(&query, window, |this, _, event, _, cx| match event {
                    InputEvent::Change => this.look(cx),
                    InputEvent::PressEnter { shift, .. } => this.find(*shift, cx),
                    _ => {}
                }),
                query,
                case: false,
                word: false,
                told: None,
                asked: String::new(),
                below: px(0.),
                placed: Placed::default(),
                page: Placed::default(),
                finding,
            });
        }
        self.told(release(&self.view, cx), cx);
        if let Some(search) = &mut self.search {
            search.asked = search.query.read(cx).value().to_string();
            search.query.update(cx, |query, cx| {
                query.focus(window, cx);
                query.select_all(window, cx);
            });
        }
        let said = self.said.clone();
        let page = self.view.read(cx).raw();
        let asked = page.evaluate_script_with_callback(SELECTED, move |text| {
            said.send(Said::Selected(text));
        });
        self.told(asked, cx);
        cx.notify();
    }

    fn close(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.search = None;
        self.told(self.view.read(cx).focus(), cx);
        cx.notify();
    }

    fn selected(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(search) = &self.search else {
            return;
        };
        if search.query.read(cx).value() != search.asked.as_str() {
            return;
        }
        let selected = serde_json::from_str::<String>(text).unwrap_or_default();
        let selected = selected.trim();
        if !selected.is_empty() && !selected.contains('\n') {
            search.query.update(cx, |query, cx| {
                query.set_value(selected.to_owned(), window, cx);
                query.select_all(window, cx);
            });
        }
        self.look(cx);
    }

    pub fn look(&mut self, cx: &mut Context<Self>) {
        let Some(search) = &mut self.search else {
            return;
        };
        search.told = None;
        let text = search.query.read(cx).value();
        let page = self.view.read(cx).raw();
        let looked = search.finding.look(page, &text, search.case, search.word);
        self.told(looked, cx);
        cx.notify();
    }

    fn find(&mut self, back: bool, cx: &mut Context<Self>) {
        if let Some(search) = &self.search {
            self.told(search.finding.step(self.view.read(cx).raw(), back), cx);
        }
    }

    pub fn step(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        match self.search {
            Some(_) => self.find(back, cx),
            None => self.open(window, cx),
        }
    }

    fn counted(&mut self, told: Tally, cx: &mut Context<Self>) {
        let Some(search) = &mut self.search else {
            return;
        };
        let text = search.query.read(cx).value();
        if text.is_empty() {
            return;
        }
        search.told = Some(told);
        if matches!(told, Some((_, 0))) {
            search.below = px(0.);
        }
        self.come_clear(cx);
        cx.notify();
    }

    fn come_clear(&mut self, cx: &mut Context<Self>) {
        let Some(search) = &self.search else {
            return;
        };
        let text = search.query.read(cx).value();
        if let Some(script) = covered(search, &text) {
            let said = self.said.clone();
            let page = self.view.read(cx).raw();
            let asked = page.evaluate_script_with_callback(&script, move |until| {
                said.send(Said::Covered(until));
            });
            self.told(asked, cx);
        }
    }

    fn uncover(&mut self, until: &str, cx: &mut Context<Self>) {
        if let Some(search) = &mut self.search {
            let until = until.parse::<f32>().unwrap_or_default().min(1.);
            search.below = if until > 0. {
                search.page.get().size.height * until + CLEAR - TOP
            } else {
                px(0.)
            };
            cx.notify();
        }
    }

    fn find_box(&self, cx: &mut Context<Self>) -> Option<FindBox> {
        let search = self.search.as_ref()?;
        let told = match search.told {
            Some(Some((at, count))) => tally(at, count, usize::MAX),
            _ => String::new(),
        };
        let (this, placed) = (cx.weak_entity(), search.placed.clone());
        let shown = FindBox::new(&search.query, does(cx, Self::close))
            .below(search.below)
            .switch(
                IconName::CaseSensitive,
                "Match case",
                search.case,
                does(cx, |this, _, cx| this.switch(|search| &mut search.case, cx)),
            )
            .told(told, false)
            .steps(
                ["Previous match. Shift+Enter", "Next match. Enter"],
                !matches!(search.told, None | Some(Some((_, 0)))),
                does(cx, |this, _, cx| this.find(true, cx)),
                does(cx, |this, _, cx| this.find(false, cx)),
            )
            .placed(move |bounds, cx| {
                if placed.replace(bounds) != bounds {
                    let this = this.clone();
                    cx.defer(move |cx| {
                        this.update(cx, Self::come_clear).ok();
                    });
                }
            });
        Some(shown.when(FINDS_WORDS, |shown| {
            shown.switch(
                IconName::WholeWord,
                "Whole word",
                search.word,
                does(cx, |this, _, cx| this.switch(|search| &mut search.word, cx)),
            )
        }))
    }

    fn switch(&mut self, flag: fn(&mut Search) -> &mut bool, cx: &mut Context<Self>) {
        if let Some(search) = &mut self.search {
            let flag = flag(search);
            *flag = !*flag;
            self.look(cx);
        }
    }
}

impl Render for Finder {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shown = self.find_box(cx).map(|shown| {
            if cfg!(unix) {
                deferred(shown).into_any_element()
            } else {
                shown.into_any_element()
            }
        });
        let (view, hole) = (self.view.clone(), self.hole.clone());
        let search = self.search.as_ref();
        let search = search.map(|search| (search.placed.clone(), search.page.clone()));
        v_flex()
            .relative()
            .size_full()
            .when(shown.is_some() && cfg!(windows), |this| {
                this.bg(ink(cx).background)
            })
            .when(shown.is_some(), |this| {
                this.capture_any_mouse_down(cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    let search = this.search.as_ref();
                    if search.is_some_and(|it| it.placed.get().contains(&event.position)) {
                        this.told(release(&this.view, cx), cx);
                    }
                }))
            })
            .child(page(&self.view, cx))
            .children(shown)
            .child(
                canvas(
                    move |bounds, window, cx| {
                        let view = view.read(cx);
                        if !view.visible() {
                            return;
                        }
                        let placed = search.map(|(placed, page)| {
                            page.set(bounds);
                            placed.get()
                        });
                        let now = cut(
                            bounds,
                            bounds.intersect(&window.surface_clip()),
                            placed,
                            window.scale_factor() * Frame::zoom_of(window),
                        );
                        if hole.get() == Some(now) || hole.get().is_none() && now.1.is_none() {
                            return;
                        }
                        hole.set(now.1.map(|_| now));
                        if let Err(error) = engine::cut(view.raw(), now.0, now.1) {
                            eprintln!("{error}");
                        }
                    },
                    |_, (), _, _| {},
                )
                .absolute()
                .size_full(),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::cut;
    use gpui_kit::{Bounds, point, px, size};

    fn area(left: f32, top: f32, width: f32, height: f32) -> Bounds<gpui_kit::Pixels> {
        Bounds::new(point(px(left), px(top)), size(px(width), px(height)))
    }

    #[test]
    fn the_page_is_cut_where_the_box_floats() {
        let page = area(100., 50., 400., 300.);
        let (shown, hole, _) = cut(page, page, Some(area(300., 58., 180., 32.)), 1.5);
        assert_eq!(shown, None);
        assert_eq!(hole.unwrap().0, [300, 12, 570, 60]);
        assert_eq!(cut(page, page, None, 1.5).1, None);
        assert_eq!(cut(page, page, Some(Bounds::default()), 1.5).1, None);
    }

    #[test]
    fn a_page_that_is_partly_out_of_sight_stays_so_around_the_box() {
        let page = area(0., 0., 400., 300.);
        let (shown, hole, _) = cut(
            page,
            area(0., 0., 400., 200.),
            Some(area(200., 8., 180., 32.)),
            1.,
        );
        assert_eq!(shown, Some([0, 0, 400, 200]));
        assert_eq!(hole.unwrap().0, [200, 8, 380, 40]);
    }
}
