use super::{START, WebTab, destination};
use crate::browsers::{Saved, host, is_local};
use crate::devsuite;
use crate::theme::ink;
use crate::ui::{heading, icon};
use gpui_kit::assets::IconName;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

const FREQUENT: usize = 8;

impl WebTab {
    pub(super) fn suggest(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let address = self.address.read(cx);
        if !address.focus_handle(cx).is_focused(window) {
            return;
        }
        let found = self.browsing.read(cx).suggest(&address.value());
        self.suggestions = (!found.is_empty()).then_some((found, None));
        self.cover(cx);
        cx.notify();
    }

    pub(super) fn stop_suggesting(&mut self, cx: &mut Context<Self>) {
        if self.suggestions.take().is_some() {
            self.cover(cx);
            cx.notify();
        }
    }

    pub(super) fn step(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let Some((found, picked)) = &mut self.suggestions else {
            return;
        };
        match event.keystroke.key.as_str() {
            "down" => *picked = Some(picked.map_or(0, |at| (at + 1).min(found.len() - 1))),
            "up" => *picked = picked.and_then(|at| at.checked_sub(1)),
            "escape" => self.stop_suggesting(cx),
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let url = match &self.suggestions {
            Some((found, Some(at))) => found[*at].url.clone(),
            _ => destination(&self.address.read(cx).value()),
        };
        if url != START && !url.is_empty() {
            self.go(url, window, cx);
        }
    }

    pub(super) fn look_around(&mut self, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        let Some(folder) = hub.settings.dev_suite.clone() else {
            return;
        };
        let cache = hub.paths.data.join("services.json");
        let reading = cx.background_spawn(async move { devsuite::read(&folder, &cache) });
        self._looking = Some(cx.spawn(async move |this, cx| {
            let suite = reading.await;
            this.update(cx, |this, cx| {
                let links = suite
                    .links
                    .into_iter()
                    .filter(|link| link.up)
                    .map(|link| (link.label, link.url));
                let services = suite
                    .services
                    .into_iter()
                    .filter(|service| service.state.is_up())
                    .filter_map(|service| Some((service.name, service.url?)));
                let mut local: Vec<Saved> = Vec::new();
                for (title, url) in links.chain(services) {
                    if !local.iter().any(|known| known.url == url) {
                        local.push(Saved {
                            url,
                            title,
                            weight: 0,
                            bookmark: false,
                        });
                    }
                }
                this.local = local;
                cx.notify();
            })
            .ok();
        }));
    }

    fn row(
        &self,
        group: &'static str,
        at: usize,
        saved: &Saved,
        picked: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let ink = ink(cx);
        let url = saved.url.clone();
        h_flex()
            .id((group, at))
            .h(px(32.))
            .px_2p5()
            .gap_2p5()
            .rounded(px(7.))
            .cursor_pointer()
            .text_size(px(13.))
            .when(picked, |this| this.bg(ink.raised))
            .hover(|style| style.bg(ink.raised))
            .child(match self.browsing.read(cx).icon(&saved.url) {
                Some(picture) => img(picture).size(px(14.)).into_any_element(),
                None => icon(
                    if saved.bookmark {
                        IconName::Star
                    } else {
                        IconName::Globe
                    },
                    14.,
                )
                .text_color(ink.muted)
                .into_any_element(),
            })
            .child(
                div()
                    .max_w(px(280.))
                    .truncate()
                    .child(if saved.title.is_empty() {
                        host(&saved.url).to_owned()
                    } else {
                        saved.title.clone()
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(ink.muted)
                    .child(saved.url.clone()),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    window.prevent_default();
                    this.go(url.clone(), window, cx);
                }),
            )
    }

    pub(super) fn suggestion_list(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some((found, picked)) = &self.suggestions else {
            return Empty.into_any_element();
        };
        v_flex()
            .flex_1()
            .p_2()
            .gap_0p5()
            .children(
                found
                    .iter()
                    .enumerate()
                    .map(|(at, saved)| self.row("suggestion", at, saved, *picked == Some(at), cx)),
            )
            .into_any_element()
    }

    pub(super) fn start_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let visits = &self.browsing.read(cx).visits;
        let mut frequent = visits
            .iter()
            .filter(|saved| !is_local(&saved.url))
            .cloned()
            .collect::<Vec<_>>();
        frequent.sort_by_key(|saved| std::cmp::Reverse(saved.weight));
        frequent.truncate(FREQUENT);
        let mut local = self.local.clone();
        let mut visited = visits
            .iter()
            .filter(|saved| is_local(&saved.url))
            .collect::<Vec<_>>();
        visited.sort_by_key(|saved| std::cmp::Reverse(saved.weight));
        for saved in visited {
            let known = local
                .iter()
                .any(|known| known.url.trim_end_matches('/') == saved.url.trim_end_matches('/'));
            if !known && local.len() < FREQUENT {
                local.push(saved.clone());
            }
        }
        let empty = frequent.is_empty() && local.is_empty();
        let mut page = v_flex().w_full().max_w(px(720.)).gap_6().py_8().px_4();
        for (group, title, rows) in [
            ("local", "On this computer", local),
            ("frequent", "Visited often", frequent),
        ] {
            if !rows.is_empty() {
                page = page.child(
                    v_flex()
                        .gap_0p5()
                        .child(heading(title, cx).px_2p5())
                        .children(
                            rows.iter()
                                .enumerate()
                                .map(|(at, saved)| self.row(group, at, saved, false, cx)),
                        ),
                );
            }
        }
        if empty {
            page = page.child(
                div()
                    .text_size(px(13.))
                    .text_color(ink(cx).muted)
                    .child("Type an address above. Pages you visit often show up here."),
            );
        }
        div()
            .id("start-page")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .justify_center()
            .child(page)
            .into_any_element()
    }
}
