use super::browser_links::pictured;
use super::parts::{Pressed, one_line, plural, spawn_then};
use super::scroll::Scrolls;
use super::web_state::Browsing;
use crate::bookmarks::sources::{self, Reading, Source};
use crate::theme::{corner, ink};
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Disableable, Sizable, WindowExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

type Looked = Result<(Reading, usize), String>;

pub(super) struct BringIn {
    browsing: Entity<Browsing>,
    found: Option<Vec<Source>>,
    picked: Option<usize>,
    looked: Option<Looked>,
    first: FocusHandle,
    _working: Task<()>,
}

pub fn bring_in(browsing: &Entity<Browsing>, window: &mut Window, cx: &mut App) {
    let view = cx.new(|cx| BringIn::new(browsing.clone(), sources::sources, window, cx));
    show(view, window, cx);
}

pub(super) fn show(view: Entity<BringIn>, window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, move |dialog, _, cx| {
        let is_ready = view.read(cx).has_new();
        let (entered, pressed) = (view.clone(), view.clone());
        dialog
            .title("Bring in bookmarks")
            .on_ok(move |_, _, cx| entered.update(cx, BringIn::copy))
            .child(view.clone())
            .footer(
                h_flex()
                    .w_full()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("cancel")
                            .small()
                            .label("Cancel")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("ok")
                            .primary()
                            .small()
                            .label("Bring in")
                            .disabled(!is_ready)
                            .on_click(move |_, window, cx| {
                                if pressed.update(cx, BringIn::copy) {
                                    window.close_dialog(cx);
                                }
                            }),
                    ),
            )
    });
}

fn told((reading, new): &(Reading, usize)) -> String {
    let (pages, folders) = (reading.pages(), reading.folders());
    if pages + folders == 0 {
        return "No bookmarks here".to_owned();
    }
    let mut said = plural(pages, "bookmark");
    if folders > 0 {
        said = format!("{said} in {}", plural(folders, "folder"));
    }
    match *new {
        0 => said.push_str(", nothing new"),
        new if new < pages + folders => said.push_str(&format!(", {new} new")),
        _ => {}
    }
    if reading.left_out > 0 {
        said.push_str(&format!(". Left out, not web pages: {}", reading.left_out));
    }
    said
}

impl BringIn {
    pub(super) fn new(
        browsing: Entity<Browsing>,
        find: impl FnOnce() -> Vec<Source> + Send + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            browsing,
            found: None,
            picked: None,
            looked: None,
            first: cx.focus_handle().tab_index(0).tab_stop(true),
            _working: cx.spawn_in(window, async move |this, cx| {
                let found = cx.background_spawn(async move { find() }).await;
                this.update_in(cx, |this, window, cx| {
                    if !found.is_empty() {
                        window.focus(&this.first, cx);
                    }
                    this.found = Some(found);
                    cx.notify();
                })
                .ok();
            }),
        }
    }

    fn has_new(&self) -> bool {
        matches!(&self.looked, Some(Ok((_, new))) if *new > 0)
    }

    fn pick(&mut self, at: usize, source: &Source, cx: &mut Context<Self>) {
        self.picked = Some(at);
        self.looked = None;
        let browsing = self.browsing.read(cx);
        let (all, scratch) = (browsing.marks.all.clone(), browsing.scratch(cx));
        let folder = source.folder.clone();
        let looking = async move {
            let reading = sources::read(&folder, &scratch)?;
            let new = all.news(&folder.display().to_string(), &reading.found);
            Ok((reading, new))
        };
        self._working = spawn_then(cx, looking, |this, looked, cx| {
            this.looked = Some(looked);
            cx.notify();
        });
        cx.notify();
    }

    fn copy(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.has_new() {
            return false;
        }
        let source = self
            .picked
            .and_then(|at| self.found.as_ref()?.get(at).cloned());
        let (Some(source), Some(Ok((reading, _)))) = (source, self.looked.take()) else {
            return false;
        };
        self.browsing
            .update(cx, |browsing, cx| browsing.bring_in(&source, reading, cx));
        true
    }
}

impl Render for BringIn {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let Some(found) = &self.found else {
            return div().text_color(ink.muted).child("Looking for browsers…");
        };
        if found.is_empty() {
            return div()
                .text_color(ink.muted)
                .child("No browser with bookmarks found");
        }
        let browsers = &self.browsing.read(cx).browsers;
        let rows = found.iter().enumerate().map(|(at, source)| {
            let label = format!("{}, {}", source.browser, source.profile);
            let known = browsers
                .iter()
                .find(|browser| browser.installed.program == source.program);
            let is_picked = self.picked == Some(at);
            let (chosen, called) = (source.clone(), label.clone());
            h_flex()
                .id(("bring-in-from", at))
                .debug_selector(move || called)
                .pressable(label.clone(), ink)
                .when(at == 0, |this| this.track_focus(&self.first))
                .role(Role::RadioButton)
                .aria_selected(is_picked)
                .h(px(32.))
                .flex_shrink_0()
                .px_2p5()
                .rounded(corner(7.))
                .border_1()
                .border_color(transparent_black())
                .cursor_pointer()
                .hover(|style| style.bg(ink.raised))
                .when(is_picked, |this| {
                    this.bg(ink.raised).border_color(ink.outline_strong)
                })
                .child(
                    pictured(one_line(label), known.and_then(|known| known.icon.clone()))
                        .flex_1()
                        .min_w_0(),
                )
                .on_click(cx.listener(move |this, _, _, cx| this.pick(at, &chosen, cx)))
        });
        let (said, color) = match (&self.looked, self.picked) {
            (Some(Ok(looked)), _) => (told(looked), ink.text),
            (Some(Err(problem)), _) => (format!("Couldn't read bookmarks: {problem}"), ink.danger),
            (None, Some(_)) => ("Reading bookmarks…".to_owned(), ink.muted),
            (None, None) => ("Choose a browser".to_owned(), ink.muted),
        };
        v_flex()
            .gap_3()
            .text_size(px(13.))
            .child(
                v_flex()
                    .id("bring-in-list")
                    .max_h(px(260.))
                    .gap_0p5()
                    .scrolls()
                    .children(rows),
            )
            .child(
                div()
                    .min_h(px(20.))
                    .text_size(px(12.5))
                    .text_color(color)
                    .child(said),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bookmarks::sources::Found;
    use std::prelude::v1::test;

    #[test]
    fn the_count_says_what_comes_in_and_what_does_not() {
        let found = |url: Option<&str>| Found {
            key: String::new(),
            parent: None,
            name: String::new(),
            url: url.map(str::to_owned),
        };
        let page = Some("https://a.test/");
        for (rows, left_out, new, wanted) in [
            (vec![], 0, 0, "No bookmarks here"),
            (vec![found(page)], 0, 1, "1 bookmark"),
            (
                vec![found(page), found(page), found(None)],
                0,
                3,
                "2 bookmarks in 1 folder",
            ),
            (vec![found(page), found(page)], 0, 1, "2 bookmarks, 1 new"),
            (
                vec![found(page)],
                2,
                0,
                "1 bookmark, nothing new. Left out, not web pages: 2",
            ),
        ] {
            let mut reading = Reading::default();
            reading.found = rows;
            reading.left_out = left_out;
            assert_eq!(told(&(reading, new)), wanted);
        }
    }
}
