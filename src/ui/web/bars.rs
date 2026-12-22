use super::{Download, START, WebTab};
use crate::browsers::is_web;
use crate::pictures;
use crate::theme::ink;
use crate::ui::browser_links::{labelled, targets};
use crate::ui::{Open, tool};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::{Disableable, Sizable, h_flex};
use gpui_kit::*;
use wry::WebViewExtWindows;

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

impl WebTab {
    pub(super) fn reload_or_stop(&mut self, cx: &mut Context<Self>) {
        let loading = std::mem::replace(&mut self.loading, false);
        self.with_view(cx, |view| {
            if loading {
                unsafe { view.raw().webview().Stop() }.map_err(|error| error.to_string())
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
        self.with_view(cx, |view| {
            view.raw()
                .evaluate_script(&script)
                .map_err(|error| error.to_string())
        });
    }

    fn screenshot(&mut self, cx: &mut Context<Self>) {
        let Some(view) = &self.view else {
            return;
        };
        let window = view.read(cx).raw().hwnd().0 as isize;
        let taken = pictures::window(window);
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

    pub(super) fn tools_strip(&self, cx: &mut Context<Self>) -> Div {
        let blank = self.view.is_none();
        let small = |id: &'static str, label: &'static str, glyph: IconName| {
            Button::new(id).small().icon(glyph).label(label)
        };
        bar(cx)
            .border_b_1()
            .child(
                div()
                    .w(px(200.))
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
                tool("web-smaller", IconName::Minus, "Zoom out")
                    .on_click(cx.listener(|this, _, _, cx| this.set_zoom(this.zoom - 0.1, cx))),
            )
            .child(format!("{}%", (self.zoom * 100.).round()))
            .child(
                tool("web-larger", IconName::Plus, "Zoom in")
                    .on_click(cx.listener(|this, _, _, cx| this.set_zoom(this.zoom + 0.1, cx))),
            )
            .child(
                small("web-picture", "Screenshot", IconName::Camera)
                    .disabled(blank)
                    .on_click(cx.listener(|this, _, _, cx| this.screenshot(cx))),
            )
            .child(
                small("web-print", "Print", IconName::Printer)
                    .disabled(blank)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.with_view(cx, |view| {
                            view.raw().print().map_err(|error| error.to_string())
                        });
                    })),
            )
            .child(
                small("web-developer", "Developer tools", IconName::Code)
                    .disabled(blank)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.with_view(cx, |view| {
                            unsafe { view.raw().webview().OpenDevToolsWindow() }
                                .map_err(|error| error.to_string())
                        });
                    })),
            )
            .child(
                small("web-private", "New private tab", IconName::EyeOff).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.strip = None;
                        this.hub.update(cx, |hub, cx| {
                            hub.open(
                                Open::Tab {
                                    url: START.to_owned(),
                                    private: true,
                                },
                                cx,
                            )
                        });
                        cx.notify();
                    },
                )),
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
                .child(div().flex_1().min_w_0().truncate().child(if done {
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
