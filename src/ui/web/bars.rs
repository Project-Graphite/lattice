use super::{Download, START, WebEvent, WebTab};
use crate::browsers::is_web;
use crate::engine::{self, TAKES_PICTURES};
use crate::theme::ink;
use crate::ui::browser_links::{labelled, targets};
use crate::ui::floating::DropdownMenu;
use crate::ui::parts::{HubExt, entry, one_line};
use crate::ui::{Open, icon, tool};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::{Sizable, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

fn bar(cx: &App) -> Div {
    h_flex()
        .flex_shrink_0()
        .px_2()
        .py_1p5()
        .gap_1p5()
        .flex_wrap()
        .text_size(px(12.5))
        .border_color(ink(cx).outline)
}

fn zoom_row(tab: &Entity<WebTab>, cx: &App) -> Div {
    let turns = |by: f64| {
        let tab = tab.clone();
        move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
            cx.stop_propagation();
            tab.update(cx, |tab, cx| tab.set_zoom(tab.zoom + by, cx));
            window.refresh();
        }
    };
    h_flex()
        .flex_1()
        .gap_1()
        .child(div().flex_1().child("Zoom"))
        .child(tool("web-smaller", IconName::Minus, "Zoom out").on_click(turns(-0.1)))
        .child(
            div()
                .w(px(40.))
                .text_center()
                .child(format!("{}%", (tab.read(cx).zoom * 100.).round())),
        )
        .child(tool("web-larger", IconName::Plus, "Zoom in").on_click(turns(0.1)))
}

impl WebTab {
    pub(super) fn open_in_menu(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        tool("web-out", IconName::ExternalLink, "Open in another browser")
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, cx| {
                let tab = this.read(cx);
                let is_web = is_web(&tab.url);
                let found = targets(&tab.browsing.read(cx).browsers).into_iter();
                found.fold(menu.label("Open in"), |menu, target| {
                    let (this, links) = (this.clone(), target.links.clone());
                    let name = target.label.clone();
                    menu.item(
                        PopupMenuItem::element(move |_, _| labelled(&target))
                            .accessibility_label(name)
                            .disabled(!is_web)
                            .on_click(move |_, _, cx| {
                                let tab = this.read(cx);
                                let (hub, url) = (tab.hub.clone(), tab.url.clone());
                                hub.update(cx, |hub, cx| hub.open_in(&links, &url, cx));
                            }),
                    )
                })
            })
    }

    fn screenshot(&mut self, cx: &mut Context<Self>) {
        let Some(view) = &self.view else {
            return;
        };
        let taken = engine::picture(view.read(cx).raw());
        self.hub.update(cx, |hub, cx| match taken {
            Ok(picture) => {
                cx.write_to_clipboard(ClipboardItem::new_image(&Image::from_bytes(
                    ImageFormat::Bmp,
                    picture,
                )));
                hub.say("Screenshot copied", cx);
            }
            Err(error) => hub.fail(format!("Couldn't take a screenshot: {error}"), cx),
        });
    }

    pub(super) fn page_menu(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        tool("web-more", IconName::EllipsisVertical, "Page tools").dropdown_menu_with_anchor(
            Anchor::TopRight,
            move |menu, _, cx| {
                let (blank, has_tools, can_duplicate) = {
                    let tab = this.read(cx);
                    (tab.view.is_none(), tab.has_tools(), tab.driven.is_none())
                };
                let zoomed = this.clone();
                menu.item(
                    entry(
                        &this,
                        "Find in page",
                        IconName::Search,
                        |this, window, cx| this.open_find(window, cx),
                    )
                    .disabled(blank),
                )
                .item(
                    PopupMenuItem::element(move |_, cx| zoom_row(&zoomed, cx))
                        .icon(icon(IconName::ZoomIn, 14.))
                        .accessibility_label("Zoom"),
                )
                .separator()
                .when(TAKES_PICTURES, |menu| {
                    menu.item(
                        entry(&this, "Screenshot", IconName::Camera, |this, _, cx| {
                            this.screenshot(cx);
                        })
                        .disabled(blank),
                    )
                })
                .item(
                    entry(&this, "Print", IconName::Printer, |this, _, cx| {
                        this.with_view(cx, |view| view.raw().print());
                    })
                    .disabled(blank),
                )
                .item(
                    entry(
                        &this,
                        "Developer tools",
                        IconName::Code,
                        |this, window, cx| {
                            this.toggle_tools(window, cx);
                        },
                    )
                    .checked(has_tools)
                    .disabled(blank),
                )
                .separator()
                .when(can_duplicate, |menu| {
                    let has_bar = this.read(cx).shows_bar(cx);
                    menu.item(
                        entry(&this, "Bookmark bar", IconName::Bookmark, |this, _, cx| {
                            this.toggle_bar(cx);
                        })
                        .checked(has_bar),
                    )
                })
                .when(can_duplicate, |menu| {
                    menu.item(entry(&this, "Duplicate", IconName::Copy, |_, _, cx| {
                        cx.emit(WebEvent::Duplicate);
                    }))
                })
                .item(entry(
                    &this,
                    "New private tab",
                    IconName::EyeOff,
                    |this, _, cx| {
                        this.hub.open(
                            Open::Tab {
                                url: START.to_owned(),
                                private: true,
                            },
                            cx,
                        );
                    },
                ))
            },
        )
    }

    pub(super) fn download_bar(&self, cx: &mut Context<Self>) -> Option<Div> {
        let (path, done) = match self.download.as_ref()? {
            Download::Running(path) => (path, false),
            Download::Done(path) => (path, true),
        };
        let name = crate::files::name(path);
        let path = path.clone();
        Some(
            bar(cx)
                .border_t_1()
                .child(one_line(if done {
                    format!("Downloaded {name}")
                } else {
                    format!("Downloading {name}…")
                }))
                .children(done.then(|| {
                    Button::new("show-download")
                        .small()
                        .primary()
                        .label("Show in folder")
                        .on_click(move |_, _, cx| cx.reveal_path(&path))
                }))
                .child(
                    tool("hide-download", IconName::X, "Hide").on_click(cx.listener(
                        |this, _, _, cx| {
                            this.download = None;
                            cx.notify();
                        },
                    )),
                ),
        )
    }
}
