use super::web_state::{Browser, browsing};
use super::{Hub, HubEvent, Open};
use crate::browsers::{self, Choice, LinksIn};
use crate::system;
use gpui_kit::component::h_flex;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::sync::Arc;

pub struct Target {
    pub label: String,
    pub links: LinksIn,
    pub icon: Option<Arc<Image>>,
}

pub fn targets(found: &[Browser]) -> Vec<Target> {
    let windows = Target {
        label: system::USUAL_BROWSER.to_owned(),
        links: LinksIn::Windows,
        icon: None,
    };
    let browsers = found.iter().flat_map(|browser| {
        let installed = &browser.installed;
        let target = move |label: String, profile: Option<String>| Target {
            label,
            links: LinksIn::Browser(Choice {
                program: installed.program.clone(),
                profile,
            }),
            icon: browser.icon.clone(),
        };
        if installed.profiles.len() > 1 {
            installed
                .profiles
                .iter()
                .map(|profile| {
                    target(
                        format!("{}, {}", installed.name, profile.name),
                        Some(profile.folder.clone()),
                    )
                })
                .collect()
        } else {
            vec![target(installed.name.clone(), None)]
        }
    });
    [windows].into_iter().chain(browsers).collect()
}

pub fn labelled(target: &Target) -> Div {
    h_flex()
        .gap_1p5()
        .when_some(target.icon.clone(), |this, icon| {
            this.child(img(icon).size(px(14.)))
        })
        .child(target.label.clone())
}

pub fn open_in_menu(mut menu: PopupMenu, hub: &Entity<Hub>, url: &str, cx: &mut App) -> PopupMenu {
    let shared = browsing(hub, cx);
    for target in targets(&shared.read(cx).browsers) {
        let (hub, url, links) = (hub.clone(), url.to_owned(), target.links.clone());
        menu = menu.item(
            PopupMenuItem::element(move |_, _| {
                h_flex().gap_1().child("Open in").child(labelled(&target))
            })
            .on_click(move |_, _, cx| hub.update(cx, |hub, cx| hub.open_in(&links, &url, cx))),
        );
    }
    menu
}

impl Hub {
    pub fn open_in(&mut self, links: &LinksIn, url: &str, cx: &mut Context<Self>) {
        match links {
            LinksIn::Lattice => cx.emit(HubEvent::Open(Open::Tab {
                url: url.to_owned(),
                private: false,
            })),
            LinksIn::Windows => self.open_outside(url, cx),
            LinksIn::Browser(choice) => {
                let (choice, url) = (choice.clone(), url.to_owned());
                self.in_background(
                    move || {
                        browsers::open_in(&choice, &url)
                            .map_err(|error| format!("The browser did not open: {error}"))
                    },
                    cx,
                );
            }
        }
    }
}
