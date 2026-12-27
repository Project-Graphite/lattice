use super::web_state::Browser;
use super::{Hub, HubEvent, Open};
use crate::browsers::{self, Choice, LinksIn};
use crate::system;
use gpui_kit::component::h_flex;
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

pub fn pictured(label: impl IntoElement, icon: Option<Arc<Image>>) -> Div {
    h_flex()
        .gap_1p5()
        .when_some(icon, |this, icon| {
            this.child(img(icon).flex_shrink_0().size(px(14.)))
        })
        .child(label)
}

pub fn labelled(target: &Target) -> Div {
    pictured(target.label.clone(), target.icon.clone())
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
