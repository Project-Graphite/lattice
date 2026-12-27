use super::{Download, START, Strip, WebTab};
use crate::browsers::is_web;
use crate::engine::{self, TAKES_PICTURES};
use crate::theme::ink;
use crate::ui::browser_links::{labelled, targets};
use crate::ui::parts::{HubExt, entry, one_line};
use crate::ui::{Open, icon, tool};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::{Disableable, Sizable, h_flex};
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
    pub(super) fn reload_or_stop(&mut self, cx: &mut Context<Self>) {
        let loading = std::mem::replace(&mut self.loading, false);
        self.with_view(cx, |view| {
            if loading {
                engine::stop(view.raw())
            } else {
                view.raw().reload().map_err(|error| error.to_string())
            }
        });
        cx.notify();
    }

    pub(super) fn open_in_strip(&self, cx: &mut Context<Self>) -> Div {
        let found = targets(&self.browsing.read(cx).browsers);
        let url = self.url.clone();
        bar(cx)
            .border_b_1()
            .child(div().px_1().child("Open in"))
            .children(found.into_iter().enumerate().map(|(at, target)| {
                let (url, links) = (url.clone(), target.links.clone());
                Button::new(("open-in", at))
                    .small()
                    .child(labelled(&target))
                    .disabled(!is_web(&url))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.strip = None;
                        this.hub.update(cx, |hub, cx| hub.open_in(&links, &url, cx));
                        cx.notify();
                    }))
            }))
    }

    pub(super) fn find(&mut self, back: bool, cx: &mut Context<Self>) {
        let script = format!(
            "window.find({}, false, {back}, true)",
            serde_json::Value::String(self.find.read(cx).value().to_string())
        );
        self.with_view(cx, |view| view.raw().evaluate_script(&script));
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
                hub.say("Copied a picture of the page", cx);
            }
            Err(error) => hub.fail(format!("No picture was taken: {error}"), cx),
        });
    }

    pub(super) fn find_strip(&self, cx: &mut Context<Self>) -> Div {
        bar(cx)
            .border_b_1()
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    this.show_strip(Strip::Find, cx);
                }
            }))
            .child(
                div()
                    .w(px(280.))
                    .child(Input::new(&self.find).small().text_size(px(12.5))),
            )
            .child(
                tool("find-previous", IconName::ChevronUp, "Previous match")
                    .on_click(cx.listener(|this, _, _, cx| this.find(true, cx))),
            )
            .child(
                tool("find-next", IconName::ChevronDown, "Next match")
                    .on_click(cx.listener(|this, _, _, cx| this.find(false, cx))),
            )
            .child(div().flex_1())
            .child(
                tool("find-close", IconName::X, "Close")
                    .on_click(cx.listener(|this, _, _, cx| this.show_strip(Strip::Find, cx))),
            )
    }

    pub(super) fn page_menu(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let this = cx.entity();
        tool("web-more", IconName::EllipsisVertical, "Page tools").dropdown_menu_with_anchor(
            Anchor::TopRight,
            move |menu, _, cx| {
                let (blank, has_tools) = {
                    let tab = this.read(cx);
                    (tab.view.is_none(), tab.tools.is_some())
                };
                let zoomed = this.clone();
                menu.item(
                    entry(
                        &this,
                        "Find in page",
                        IconName::Search,
                        |this, window, cx| {
                            this.strip = Some(Strip::Find);
                            this.find.update(cx, |find, cx| {
                                find.focus(window, cx);
                                find.select_all(window, cx);
                            });
                            cx.notify();
                        },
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
