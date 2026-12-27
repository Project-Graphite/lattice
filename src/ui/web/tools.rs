use super::{Said, WebTab, page, theme, with_engine};
use crate::engine::{self, DOCKS_TOOLS};
use crate::theme::ink;
use gpui_kit::component::ActiveTheme;
use gpui_kit::*;
use gpui_webview::WebView;
use std::time::Duration;
use wry::NewWindowResponse;

pub(super) const SHARE: f32 = 0.45;
const NARROWEST: Pixels = px(240.);
const STARTS_WITHIN: Duration = Duration::from_secs(10);

pub(super) struct Beside {
    link: engine::Tools,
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
    pub(super) fn toggle_tools(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tools.take().is_none() {
            self.open_tools(window, cx);
        }
        cx.notify();
    }

    pub(super) fn inspect(&mut self, at: (i32, i32), window: &mut Window, cx: &mut Context<Self>) {
        if self.tools.is_none() {
            self.open_tools(window, cx);
        }
        if let Some(tools) = &self.tools {
            tools.link.inspect(at);
        }
    }

    fn open_tools(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !DOCKS_TOOLS {
            return self.open_tools_window(cx);
        }
        match self.tools_beside(window, cx) {
            Ok(tools) => {
                self.tools = Some(tools);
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

    fn tools_beside(&self, window: &mut Window, cx: &mut Context<Self>) -> Result<Beside, String> {
        let page = self.view.clone().ok_or("No page is open")?;
        let theme = theme(cx);
        let background = cx.theme().background.to_rgb();
        let [windows, ready, focus, keys] = std::array::from_fn(|_| self.said.clone());
        let private = self.private;
        let view = with_engine(&self.hub, cx, |builder, cx| {
            WebView::build(
                engine::prepared(builder, theme)
                    .with_url(super::START)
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
        .map_err(|error| error.to_string())?;
        let link = engine::Tools::link(
            page.read(cx).raw(),
            view.raw(),
            move || ready.send(Said::ToolsReady),
            move || focus.send(Said::Key("focus".to_owned())),
        )?;
        engine::on_tools_key(view.raw(), "I", move || keys.send(Said::Tools))?;
        Ok(Beside {
            link,
            view: cx.new(|_| view),
            starting: Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(STARTS_WITHIN).await;
                this.update(cx, |this, cx| {
                    this.tools = None;
                    this.open_tools_window(cx);
                    cx.notify();
                })
                .ok();
            })),
        })
    }

    pub(super) fn with_tools(&self, shown: Div, cx: &mut Context<Self>) -> Div {
        let Some(tools) = &self.tools else {
            return shown;
        };
        let ink = ink(cx);
        let own = cx.entity_id();
        div()
            .flex()
            .flex_1()
            .min_h_0()
            .on_drag_move(
                cx.listener(move |this, event: &DragMoveEvent<Edge>, _, cx| {
                    if event.drag(cx).0 == own {
                        let width = event.bounds.size.width;
                        let least = (NARROWEST / width).min(0.5);
                        let share = (event.bounds.right() - event.event.position.x) / width;
                        this.tools_share = share.clamp(least, 1. - least);
                        cx.notify();
                    }
                }),
            )
            .child(shown.h_full().min_w_0())
            .child(
                div()
                    .id("tools-edge")
                    .group("tools-edge")
                    .flex()
                    .flex_shrink_0()
                    .justify_center()
                    .w(px(7.))
                    .h_full()
                    .cursor_col_resize()
                    .child(
                        div()
                            .w(px(1.))
                            .h_full()
                            .bg(ink.outline)
                            .group_hover("tools-edge", |style| style.bg(ink.muted)),
                    )
                    .on_drag(Edge(own), |edge, _, _, cx| cx.new(|_| Edge(edge.0))),
            )
            .child(
                page(&tools.view, cx)
                    .flex_none()
                    .w(relative(self.tools_share))
                    .h_full(),
            )
    }
}
