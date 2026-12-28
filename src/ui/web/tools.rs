use super::{Said, WebTab, page, theme, with_engine};
use crate::engine::{self, DOCKS_TOOLS};
use crate::theme::ink;
use gpui_kit::component::ActiveTheme;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use gpui_webview::WebView;
use std::time::Duration;
use wry::{NewWindowResponse, WebViewBuilder};

pub(super) const SHARE: f32 = 0.45;
const NARROWEST: Pixels = px(240.);
const STARTS_WITHIN: Duration = Duration::from_secs(10);

pub(super) enum What {
    Tools(engine::Tools),
    Extension(String),
}

pub(super) struct Beside {
    pub(super) what: What,
    pub(super) view: Entity<WebView>,
    pub(super) starting: Option<Task<()>>,
}

struct Edge(EntityId);

impl Render for Edge {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

impl WebTab {
    pub(super) fn has_tools(&self) -> bool {
        self.beside
            .as_ref()
            .is_some_and(|beside| matches!(beside.what, What::Tools(_)))
    }

    pub(super) fn toggle_tools(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.has_tools() {
            self.beside = None;
        } else {
            self.open_tools(window, cx);
        }
        cx.notify();
    }

    pub(super) fn inspect(&mut self, at: (i32, i32), window: &mut Window, cx: &mut Context<Self>) {
        if !self.has_tools() {
            self.open_tools(window, cx);
        }
        if let Some(Beside {
            what: What::Tools(link),
            ..
        }) = &self.beside
        {
            link.inspect(at);
        }
    }

    fn open_tools(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !DOCKS_TOOLS {
            return self.open_tools_window(cx);
        }
        match self.tools_beside(window, cx) {
            Ok(tools) => {
                self.beside = Some(tools);
                self.cover(cx);
            }
            Err(error) => {
                eprintln!("The developer tools open in a window: {error}");
                self.open_tools_window(cx);
            }
        }
    }

    fn open_tools_window(&mut self, cx: &mut Context<Self>) {
        self.with_view(cx, |view| engine::open_tools(view.raw()));
    }

    pub(super) fn side_view(
        &self,
        url: &str,
        fit: impl FnOnce(WebViewBuilder) -> WebViewBuilder,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<WebView, String> {
        let theme = theme(cx);
        let background = cx.theme().background.to_rgb();
        let windows = self.said.clone();
        let private = self.private;
        with_engine(&self.hub, cx, |builder, cx| {
            WebView::build(
                fit(engine::prepared(builder, theme))
                    .with_url(url)
                    .with_incognito(private)
                    .with_background_color((
                        (background.r * 255.) as u8,
                        (background.g * 255.) as u8,
                        (background.b * 255.) as u8,
                        255,
                    ))
                    .with_focused(false)
                    .with_new_window_req_handler(move |url, _| {
                        windows.send(Said::Window(url));
                        NewWindowResponse::Deny
                    }),
                window,
                cx,
            )
        })
        .map_err(|error| error.to_string())
    }

    fn tools_beside(&self, window: &mut Window, cx: &mut Context<Self>) -> Result<Beside, String> {
        let page = self.view.clone().ok_or("No page is open")?;
        let [ready, focus, keys] = std::array::from_fn(|_| self.said.clone());
        let view = self.side_view(super::START, |builder| builder, window, cx)?;
        let link = engine::Tools::link(
            page.read(cx).raw(),
            view.raw(),
            move || ready.send(Said::ToolsReady),
            move || focus.send(Said::Key("focus".to_owned())),
        )?;
        engine::on_tools_key(view.raw(), "I", move || keys.send(Said::Tools))?;
        Ok(Beside {
            what: What::Tools(link),
            view: cx.new(|_| view),
            starting: Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(STARTS_WITHIN).await;
                this.update(cx, |this, cx| {
                    this.beside = None;
                    this.open_tools_window(cx);
                    cx.notify();
                })
                .ok();
            })),
        })
    }

    pub(super) fn with_beside(&self, shown: Div, window: &Window, cx: &mut Context<Self>) -> Div {
        let Some(beside) = &self.beside else {
            return shown;
        };
        let view = page(&beside.view, cx);
        let (side, share) = match &beside.what {
            What::Tools(_) => (view, self.tools_share),
            What::Extension(id) => (self.extension_shown(id, view, cx), self.extension_share),
        };
        let ink = ink(cx);
        let own = cx.entity_id();
        let is_tall = self.hub.read(cx).is_tall(window);
        div()
            .flex()
            .when(is_tall, Styled::flex_col)
            .flex_1()
            .min_h_0()
            .on_drag_move(
                cx.listener(move |this, event: &DragMoveEvent<Edge>, _, cx| {
                    if event.drag(cx).0 == own {
                        let spot = event.bounds.bottom_right() - event.event.position;
                        let (length, share) = if is_tall {
                            (event.bounds.size.height, spot.y)
                        } else {
                            (event.bounds.size.width, spot.x)
                        };
                        let least = (NARROWEST / length).min(0.5);
                        let share = share / length;
                        let share = share.clamp(least, 1. - least);
                        if this.has_tools() {
                            this.tools_share = share;
                        } else {
                            this.extension_share = share;
                        }
                        cx.notify();
                    }
                }),
            )
            .child(match is_tall {
                true => shown.w_full(),
                false => shown.h_full().min_w_0(),
            })
            .child(
                div()
                    .id("tools-edge")
                    .group("tools-edge")
                    .flex()
                    .flex_shrink_0()
                    .justify_center()
                    .map(|this| match is_tall {
                        true => this.flex_col().h(px(7.)).cursor_row_resize(),
                        false => this.w(px(7.)).h_full().cursor_col_resize(),
                    })
                    .child(
                        div()
                            .map(|this| match is_tall {
                                true => this.h(px(1.)).w_full(),
                                false => this.w(px(1.)).h_full(),
                            })
                            .bg(ink.outline)
                            .group_hover("tools-edge", |style| style.bg(ink.muted)),
                    )
                    .on_drag(Edge(own), |edge, _, _, cx| cx.new(|_| Edge(edge.0))),
            )
            .child(match is_tall {
                true => side.flex_none().h(relative(share)).w_full(),
                false => side.flex_none().w(relative(share)).h_full(),
            })
    }
}
