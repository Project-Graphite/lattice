use super::browser_links::{Target, labelled, targets};
use super::web_state::{Browsing, browsing};
use super::{Hub, segments, setting, settings_section};
use crate::browsers::{self, LinksIn};
use crate::theme::ink;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;

pub struct BrowserSettings {
    hub: Entity<Hub>,
    browsing: Entity<Browsing>,
    _subscriptions: [Subscription; 2],
}

impl BrowserSettings {
    pub fn new(hub: Entity<Hub>, cx: &mut Context<Self>) -> Self {
        let browsing = browsing(&hub, cx);
        Self {
            _subscriptions: [
                cx.observe(&hub, |_, _, cx| cx.notify()),
                cx.observe(&browsing, |_, _, cx| cx.notify()),
            ],
            hub,
            browsing,
        }
    }
}

impl Render for BrowserSettings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let settings = self.hub.read(cx).settings.clone();
        let found = self.browsing.read(cx).browsers.clone();
        let links = [Target {
            label: "Lattice".to_owned(),
            links: LinksIn::Lattice,
            icon: None,
        }]
        .into_iter()
        .chain(targets(&found))
        .enumerate()
        .map(|(at, target)| {
            let (hub, links) = (self.hub.clone(), target.links.clone());
            div()
                .id(("links-in", at))
                .h(px(28.))
                .px_2p5()
                .flex()
                .items_center()
                .rounded(px(6.))
                .border_1()
                .border_color(if settings.links_in == target.links {
                    ink.text
                } else {
                    ink.outline
                })
                .cursor_pointer()
                .child(labelled(&target))
                .on_click(move |_, _, cx| {
                    let links = links.clone();
                    hub.update(cx, |hub, cx| {
                        hub.change_settings(|settings| settings.links_in = links, cx)
                    });
                })
        });
        let start = self.hub.clone();
        let mut section = settings_section("Browser", cx)
            .child(
                setting("Open links in").items_start().child(
                    h_flex()
                        .flex_1()
                        .gap_2()
                        .flex_wrap()
                        .text_size(px(12.5))
                        .children(links),
                ),
            )
            .child(setting("New web tab shows").child(segments(
                &[("Start page", true), ("Home page", false)],
                settings.start_page,
                cx,
                move |shown, cx| {
                    start.update(cx, |hub, cx| {
                        hub.change_settings(|settings| settings.start_page = shown, cx)
                    });
                },
            )));
        let profiles = found.iter().flat_map(|browser| {
            browser
                .installed
                .profiles
                .iter()
                .filter_map(move |profile| {
                    Some((
                        browser,
                        profile,
                        browsers::profile_folder(&browser.installed.program, &profile.folder)?,
                    ))
                })
        });
        let mut rows = v_flex().gap_1();
        for (at, (browser, profile, folder)) in profiles.enumerate() {
            let hub = self.hub.clone();
            let target = Target {
                label: format!("{}, {}", browser.installed.name, profile.name),
                links: LinksIn::Windows,
                icon: browser.icon.clone(),
            };
            rows = rows.child(
                h_flex()
                    .id(("suggest-from", at))
                    .gap_3()
                    .text_size(px(12.5))
                    .child(segments(
                        &[("Off", false), ("On", true)],
                        settings.suggest_from.contains(&folder),
                        cx,
                        move |on, cx| {
                            let folder = folder.clone();
                            hub.update(cx, |hub, cx| {
                                hub.change_settings(
                                    |settings| {
                                        if on {
                                            settings.suggest_from.insert(folder);
                                        } else {
                                            settings.suggest_from.remove(&folder);
                                        }
                                    },
                                    cx,
                                )
                            });
                        },
                    ))
                    .child(labelled(&target)),
            );
        }
        section = section.child(
            setting("Suggest addresses from").items_start().child(
                v_flex().flex_1().gap_2().child(rows).child(
                    div()
                        .text_size(px(12.))
                        .text_color(ink.muted)
                        .child("Reads bookmarks and history only, and keeps no copy."),
                ),
            ),
        );
        section
    }
}
