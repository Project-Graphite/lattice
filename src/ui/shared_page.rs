use super::Hub;
use super::parts::follow_width;
use super::shared_panel::{SharedPanel, Spot, Turn};
use crate::shared_mods::{Part, Widget};
use crate::theme::ink;
use gpui_kit::assets::IconName;
use gpui_kit::*;
use serde_json::Value;
use std::cell::Cell;
use std::rc::Rc;

const BOTH_FIT: Pixels = px(820.);
const LIST: Pixels = px(400.);
const READABLE: Pixels = px(860.);

pub struct SharedPage {
    pub key: SharedString,
    hub: Entity<Hub>,
    list: Entity<SharedPanel>,
    beside: Option<(Entity<SharedPanel>, Subscription)>,
    is_shown: bool,
    fits_both: Rc<Cell<bool>>,
    _subscriptions: [Subscription; 2],
}

impl SharedPage {
    pub fn new(hub: Entity<Hub>, key: SharedString, cx: &mut Context<Self>) -> Self {
        let list = Self::panel(&hub, &key, Spot::List(None), cx);
        Self {
            _subscriptions: [
                cx.subscribe(&list, |this, _, turn, cx| this.turned(turn, cx)),
                cx.observe(&list, |_, _, cx| cx.notify()),
            ],
            key,
            hub,
            list,
            beside: None,
            is_shown: false,
            fits_both: Rc::default(),
        }
    }

    fn panel(
        hub: &Entity<Hub>,
        key: &str,
        spot: Spot,
        cx: &mut Context<Self>,
    ) -> Entity<SharedPanel> {
        let hub = hub.clone();
        cx.new(|cx| {
            let mut panel = SharedPanel::new(hub, key, cx);
            panel.spot = spot;
            panel
        })
    }

    fn turned(&mut self, turn: &Turn, cx: &mut Context<Self>) {
        self.beside = match turn {
            Turn::Opened(with) => {
                let panel = Self::panel(&self.hub, &self.key, Spot::Beside, cx);
                let is_shown = self.is_shown;
                panel.update(cx, |panel, cx| {
                    panel.set_watching(is_shown, cx);
                    panel.open(with.clone(), cx);
                });
                let left = cx.subscribe(&panel, |this, _, turn, cx| this.turned(turn, cx));
                Some((panel, left))
            }
            Turn::Left => {
                self.list.update(cx, |list, _| list.spot = Spot::List(None));
                None
            }
        };
        cx.notify();
    }

    pub fn open(&self, with: Value, cx: &mut Context<Self>) {
        self.list.update(cx, |list, cx| list.open(with, cx));
    }

    pub fn show(&mut self, is_shown: bool, cx: &mut Context<Self>) {
        self.is_shown = is_shown;
        let beside = self.beside.iter().map(|(panel, _)| panel);
        for panel in beside.chain([&self.list]) {
            panel.update(cx, |panel, cx| panel.set_watching(is_shown, cx));
        }
    }

    pub fn is_gone(&self, cx: &App) -> bool {
        let hub = self.hub.read(cx);
        hub.shared.read(cx).is_listed && self.widget(cx).is_none()
    }

    fn widget<'a>(&self, cx: &'a App) -> Option<&'a Widget> {
        let (mod_id, _, id) = Part::read(&self.key)?;
        self.hub.read(cx).shared_widget(mod_id, id)
    }

    pub fn title(&self, cx: &App) -> String {
        self.widget(cx)
            .map(|widget| widget.name.clone())
            .unwrap_or_default()
    }

    pub fn icon(&self, cx: &App) -> IconName {
        let (mod_id, _, id) = Part::read(&self.key).unwrap_or(("", Part::Widget, ""));
        self.hub.read(cx).shared_icon_of(mod_id, id)
    }
}

impl Render for SharedPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let line = ink(cx).outline;
        let middle = |panel: &Entity<SharedPanel>| {
            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .justify_center()
                .child(div().w_full().max_w(READABLE).h_full().child(panel.clone()))
        };
        let page = div().size_full().flex();
        let page = match &self.beside {
            None => page.child(middle(&self.list)),
            Some((beside, _)) if self.fits_both.get() => page
                .child(
                    div()
                        .w(LIST)
                        .h_full()
                        .flex_shrink_0()
                        .border_r_1()
                        .border_color(line)
                        .child(self.list.clone()),
                )
                .child(middle(beside)),
            Some((beside, _)) => page.child(middle(beside)),
        };
        follow_width(page, BOTH_FIT, &self.fits_both, cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::session::tests::Told;
    use crate::ui::shared_mods::tests::{asked, dice, hears_of};
    use gpui_kit::TestAppContext;
    use std::prelude::v1::test;

    #[gpui_kit::test]
    fn what_a_line_opens_is_beside_the_list_until_it_is_left(cx: &mut TestAppContext) {
        let told = Told::new("shared-page", cx);
        let hub = told.hub.clone();
        let shared = hub.read_with(told.cx, |hub, _| hub.shared.clone());
        shared.update(told.cx, |shared, cx| hears_of(shared, vec![dice()], cx));
        told.cx.run_until_parked();
        let key = SharedString::from(Part::Widget.key("dice", "all"));
        let page = told
            .cx
            .update(|_, cx| cx.new(|cx| SharedPage::new(hub, key, cx)));
        page.update(told.cx, |page, cx| {
            assert_eq!(page.title(cx), "All throws");
            page.show(true, cx);
            page.open("four".into(), cx);
        });
        told.cx.run_until_parked();
        let is_marked = |page: &SharedPage, cx: &App| matches!(&page.list.read(cx).spot, Spot::List(Some(with)) if with == "four");
        let beside = page.read_with(told.cx, |page, cx| {
            assert!(is_marked(page, cx));
            page.beside.as_ref().unwrap().0.clone()
        });
        let sent = shared.read_with(told.cx, |shared, _| asked(shared));
        assert_eq!(sent.last().unwrap().1["with"], "four");
        beside.update(told.cx, |beside, cx| beside.back(cx));
        told.cx.run_until_parked();
        page.read_with(told.cx, |page, cx| {
            assert!(page.beside.is_none() && !is_marked(page, cx));
        });
        drop((beside, page, shared));
        told.end();
    }
}
