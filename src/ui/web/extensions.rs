use super::tools::{Beside, What};
use super::{Said, WebTab};
use crate::engine;
use crate::theme::ink;
use crate::ui::browser_links::pictured;
use crate::ui::floating::DropdownMenu;
use crate::ui::parts::{HubExt, one_line};
use crate::ui::tool;
use crate::ui::web_state::Addon;
use gpui_kit::assets::IconName;
use gpui_kit::component::h_flex;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::*;

pub(super) const SHARE: f32 = 0.32;

impl WebTab {
    pub(super) fn extend(&mut self, cx: &mut Context<Self>) {
        let Some(view) = self.view.clone().filter(|_| !self.private) else {
            return;
        };
        let Some(kept) = self
            .browsing
            .update(cx, |browsing, _| browsing.unfitted.take())
        else {
            return;
        };
        let (said, off, is_new) = (self.said.clone(), kept.off.clone(), !self.loaded);
        let extending = engine::extend(view.read(cx).raw(), kept, move |result| {
            said.send(Said::Extended(
                off.clone(),
                result.map(|has_added| has_added && is_new),
            ));
        });
        if let Err(problem) = extending {
            self.hub.fail(problem, cx);
        }
    }

    pub(super) fn extended(
        &mut self,
        off: Vec<String>,
        result: Result<bool, String>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(must_reload) => {
                self.browsing
                    .update(cx, |browsing, cx| browsing.forget_extensions(off, cx));
                if must_reload {
                    self.with_view(cx, |view| view.raw().reload());
                }
            }
            Err(problem) => self
                .hub
                .fail(format!("An extension did not start: {problem}"), cx),
        }
    }

    fn toggle_extension(&mut self, addon: &Addon, window: &mut Window, cx: &mut Context<Self>) {
        let id = &addon.extension.id;
        let was_open = matches!(
            self.beside.take().map(|beside| beside.what),
            Some(What::Extension(open)) if open == *id
        );
        if !was_open && let Some(page) = &addon.extension.opens {
            let script = format!(
                "window.latticePage = {};\n{}",
                serde_json::Value::from(self.url.as_str()),
                include_str!("extension.js")
            );
            let closes = self.said.clone();
            let built = self.side_view(
                &format!("chrome-extension://{id}/{page}"),
                |builder| {
                    builder
                        .with_initialization_script(script)
                        .with_ipc_handler(move |request| {
                            if request.body() == "close" {
                                closes.send(Said::CloseExtension);
                            }
                        })
                },
                window,
                cx,
            );
            match built {
                Ok(view) => {
                    self.beside = Some(Beside {
                        what: What::Extension(id.clone()),
                        view: cx.new(|_| view),
                        starting: None,
                    });
                    self.cover(cx);
                }
                Err(problem) => self.hub.fail(problem, cx),
            }
        }
        cx.notify();
    }

    pub(super) fn tell_extension(&self, cx: &mut Context<Self>) {
        if let Some(Beside {
            what: What::Extension(_),
            view,
            ..
        }) = &self.beside
        {
            let script = format!(
                "window.latticePage = {}",
                serde_json::Value::from(self.url.as_str())
            );
            if let Err(error) = view.read(cx).raw().evaluate_script(&script) {
                self.hub.fail(error.to_string(), cx);
            }
        }
    }

    pub(super) fn close_extension(&mut self, cx: &mut Context<Self>) {
        self.beside
            .take_if(|beside| matches!(beside.what, What::Extension(_)));
        cx.notify();
    }

    pub(super) fn extension_shown(&self, id: &str, view: Div, cx: &mut Context<Self>) -> Div {
        let addons = &self.browsing.read(cx).addons;
        let addon = addons.iter().find(|addon| addon.extension.id == id);
        div()
            .flex()
            .flex_col()
            .child(
                h_flex()
                    .flex_shrink_0()
                    .h(px(32.))
                    .pl_2()
                    .pr_1()
                    .gap_1p5()
                    .border_b_1()
                    .border_color(ink(cx).outline)
                    .text_size(px(12.5))
                    .children(addon.map(|addon| {
                        pictured(one_line(addon.extension.name.clone()), addon.icon.clone())
                            .flex_1()
                            .min_w_0()
                    }))
                    .child(
                        tool("extension-close", IconName::X, "Close")
                            .on_click(cx.listener(|this, _, _, cx| this.close_extension(cx))),
                    ),
            )
            .child(view)
    }

    pub(super) fn extensions_menu(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement + use<>> {
        let addons = self
            .browsing
            .read(cx)
            .addons
            .iter()
            .filter(|addon| addon.extension.opens.is_some())
            .cloned()
            .collect::<Vec<_>>();
        if addons.is_empty() || self.private || self.view.is_none() {
            return None;
        }
        let this = cx.entity();
        let menu = move |menu, _: &mut Window, cx: &mut Context<_>| {
            let open = match &this.read(cx).beside {
                Some(Beside {
                    what: What::Extension(id),
                    ..
                }) => Some(id.clone()),
                _ => None,
            };
            addons.iter().fold(menu, |menu: PopupMenu, addon| {
                let (this, shown, addon) = (this.clone(), addon.clone(), addon.clone());
                menu.item(
                    PopupMenuItem::element(move |_, _| {
                        pictured(shown.extension.name.clone(), shown.icon.clone())
                    })
                    .accessibility_label(addon.extension.name.clone())
                    .checked(open.as_ref() == Some(&addon.extension.id))
                    .on_click(move |_, window, cx| {
                        this.update(cx, |this, cx| this.toggle_extension(&addon, window, cx));
                    }),
                )
            })
        };
        Some(
            tool("web-extensions", IconName::Puzzle, "Extensions")
                .dropdown_menu_with_anchor(Anchor::TopRight, menu),
        )
    }
}
