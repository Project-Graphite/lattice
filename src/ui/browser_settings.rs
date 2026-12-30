use super::bring_in::bring_in;
use super::browser_links::{Target, labelled, pictured, targets};
use super::controls::{ticks, toggle};
use super::parts::{HubExt, Pressed, button};
use super::preferences::SettingsExt;
use super::web_state::{Browsing, browsing};
use super::{Hub, Setting, segments, setting, settings_section};
use crate::browsers::{self, LinksIn};
use crate::engine::TAKES_EXTENSIONS;
use crate::settings::BookmarkBar;
use crate::theme::{corner, ink};
use gpui_kit::component::{Disableable, h_flex};
use gpui_kit::*;

pub struct BrowserSettings {
    hub: Entity<Hub>,
    browsing: Entity<Browsing>,
    _changed: Subscription,
}

impl BrowserSettings {
    pub fn new(hub: Entity<Hub>, cx: &mut Context<Self>) -> Self {
        let browsing = browsing(&hub, cx);
        if TAKES_EXTENSIONS {
            browsing.update(cx, |browsing, cx| browsing.find_extensions(cx));
        }
        Self {
            _changed: cx.observe(&browsing, |_, _, cx| cx.notify()),
            hub,
            browsing,
        }
    }

    pub fn section(&self, home_page: Option<Setting>, cx: &mut Context<Self>) -> Div {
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
                .pressable(target.label.clone(), ink)
                .role(Role::RadioButton)
                .aria_selected(settings.links_in == target.links)
                .h(px(28.))
                .px_2p5()
                .flex()
                .items_center()
                .rounded(corner(6.))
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
                    hub.change_settings(|settings| settings.links_in = links, cx);
                })
        });
        let start = self.hub.clone();
        let bar = self.hub.clone();
        let shown = self.browsing.read(cx).bar(cx);
        let marks = &self.browsing.read(cx).marks;
        let (can_take_back, is_loaded) = (marks.can_take_back(), marks.is_loaded);
        let (asked, undone) = (self.browsing.clone(), self.browsing.clone());
        let section = settings_section("Browser", cx)
            .child(
                setting("Open links in").below().child(
                    h_flex()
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
            )))
            .children(home_page)
            .child(setting("Bookmark bar").child(segments(
                &[
                    ("Always", BookmarkBar::Always),
                    ("Start page only", BookmarkBar::StartPage),
                    ("Never", BookmarkBar::Never),
                ],
                shown,
                cx,
                move |shown, cx| {
                    bar.change_settings(|settings| settings.bookmark_bar = Some(shown), cx);
                },
            )))
            .child(
                setting("Bookmarks")
                    .about("Lattice keeps its own copy. Your browser's bookmarks stay as they are.")
                    .child(
                        h_flex()
                            .gap_2()
                            .children(can_take_back.then(|| {
                                button("undo-bookmarks", "Undo").on_click(move |_, _, cx| {
                                    undone.update(cx, Browsing::take_back);
                                })
                            }))
                            .child(
                                button("bring-in-bookmarks", "Bring in…")
                                    .disabled(!is_loaded)
                                    .on_click(move |_, window, cx| bring_in(&asked, window, cx)),
                            ),
                    ),
            );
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
        let profiles = profiles
            .enumerate()
            .map(|(at, (browser, profile, folder))| {
                let hub = self.hub.clone();
                let target = Target {
                    label: format!("{}, {}", browser.installed.name, profile.name),
                    links: LinksIn::Windows,
                    icon: browser.icon.clone(),
                };
                let on = settings.suggest_from.contains(&folder);
                toggle(("suggest-from", at), on, cx, move |on, cx| {
                    let folder = folder.clone();
                    hub.change_settings(
                        |settings| {
                            if on {
                                settings.suggest_from.insert(folder);
                            } else {
                                settings.suggest_from.remove(&folder);
                            }
                        },
                        cx,
                    );
                })
                .child(labelled(&target))
                .tooltip(target.label)
            });
        let extensions = &self.browsing.read(cx).found;
        let extensions = (!extensions.is_empty()).then(|| {
            let toggles = extensions.iter().enumerate().map(|(at, (source, addon))| {
                let (hub, source) = (self.hub.clone(), source.clone());
                let on = settings.extensions.contains(&source);
                toggle(("extension", at), on, cx, move |on, cx| {
                    let source = source.clone();
                    hub.change_settings(
                        |settings| {
                            if on {
                                settings.extensions.insert(source);
                            } else {
                                settings.extensions.remove(&source);
                            }
                        },
                        cx,
                    );
                })
                .child(pictured(addon.extension.name.clone(), addon.icon.clone()))
            });
            setting("Extensions")
                .about(
                    "Extensions from your browsers start signed out and don't run in private tabs.",
                )
                .below()
                .child(ticks(toggles))
        });
        section
            .child(
                setting("Suggest addresses from")
                    .about("Lattice reads bookmarks and history without saving a copy.")
                    .below()
                    .child(ticks(profiles)),
            )
            .children(extensions)
            .children(cfg!(windows).then(|| {
                self.hub
                    .switch(
                        "Show page sound as Lattice in Sonar",
                        |now| &mut now.pages_in_sonar,
                        cx,
                    )
                    .about("Page sound is then less isolated from the rest of the browser. Restart Lattice to apply a change.")
            }))
    }
}
