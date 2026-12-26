use super::{Here, NotesPanel, SEARCH_AFTER};
use crate::mailbox::locked;
use crate::settings;
use crate::strata::{Branch, Leaf, Note, Page, Pins, Written, toggle_pin, tree};
use crate::theme::ink;
use crate::ui::parts::{HubExt, Pressed, chevron, one_line, quiet, spawn_then};
use crate::ui::{HubEvent, Open, empty, heading, icon, row};
use gpui_kit::assets::IconName;
use gpui_kit::component::v_flex;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::sync::Mutex;

const PINS: &str = "strata_pins.json";
const WRITTEN: &str = "strata_written.json";

fn titled(title: &str) -> String {
    if title.is_empty() {
        "Untitled".to_owned()
    } else {
        title.to_owned()
    }
}

pub(super) fn listed(id: &'static str, rows: Vec<Stateful<Div>>) -> Stateful<Div> {
    v_flex()
        .id(id)
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .children(rows)
}

pub(super) fn as_page(note: &Note, quick: bool) -> Page {
    Page {
        id: note.id.clone(),
        slug: Some(note.slug.clone()),
        title: note.title.clone(),
        kind: "note".to_owned(),
        quick,
        has_children: false,
        space_name: None,
    }
}

impl NotesPanel {
    pub(super) fn load_kept(&mut self, cx: &mut Context<Self>) {
        let data = self.hub.read(cx).paths.data.clone();
        let loading = async move {
            (
                settings::load::<Pins>(&data.join(PINS)),
                settings::load::<Written>(&data.join(WRITTEN)),
            )
        };
        spawn_then(cx, loading, |this, (pins, written), cx| {
            match pins {
                Ok(pins) => this.pins = pins,
                Err(error) => this.problem = Some(error.to_string()),
            }
            match written {
                Ok(written) => this.written.extend(written),
                Err(error) => this.problem = Some(error.to_string()),
            }
            cx.notify();
        })
        .detach();
    }

    pub fn set_tab(&mut self, tab: Option<Here>, cx: &mut Context<Self>) {
        if self.tab != tab {
            self.tab = tab;
            cx.notify();
        }
    }

    pub(super) fn folder_here(&self, cx: &App) -> Option<Here> {
        let folder = self.desk.read(cx).folder.as_ref()?;
        Some(Here {
            key: format!("folder:{}", folder.display()),
            what: "folder",
            name: crate::files::name(folder),
        })
    }

    pub(super) fn kept_with(&self) -> Option<Here> {
        self.tab.clone().or_else(|| self.folder.clone())
    }

    pub(super) fn keep_here(&mut self, page: &Page, cx: &mut Context<Self>) {
        let Some(here) = self.kept_with() else {
            return;
        };
        let page = page.clone();
        self.change(PINS, move |pins| toggle_pin(pins, &here.key, &page), cx);
    }

    pub(super) fn remember_written(&mut self, note: &Note, cx: &mut Context<Self>) {
        let (id, at) = (note.id.clone(), note.updated_at.clone());
        self.written.insert(id.clone(), at.clone());
        let remember = move |written: &mut Written| {
            written.insert(id, at);
        };
        self.change(WRITTEN, remember, cx);
    }

    fn change<T: Default + Serialize + DeserializeOwned>(
        &self,
        name: &str,
        change: impl FnOnce(&mut T) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        static TURN: Mutex<()> = Mutex::new(());
        let file = self.hub.read(cx).paths.data.join(name);
        self.hub.update(cx, |_, cx| {
            let changing = async move {
                let _turn = locked(&TURN);
                let mut kept = settings::load(&file)?;
                change(&mut kept);
                settings::save(&file, &kept)
            };
            spawn_then(cx, changing, |hub, changed, cx| match changed {
                Ok(()) => cx.emit(HubEvent::PagesKept),
                Err(error) => hub.fail(format!("Could not keep that: {error}"), cx),
            })
            .detach();
        });
    }

    fn open_page(&mut self, page: &Page, window: &mut Window, cx: &mut Context<Self>) {
        if page.kind == "note" {
            self.edit(page.id.clone(), window, cx);
        } else {
            self.hub.open(Open::StrataPage(page.address()), cx);
        }
    }

    fn page_row(
        &self,
        group: &'static str,
        at: usize,
        page: &Page,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let ink = ink(cx);
        let opened = page.clone();
        row((group, at), false, cx)
            .pressable(titled(&page.title), ink)
            .h(px(30.))
            .flex_shrink_0()
            .cursor_pointer()
            .text_size(px(13.))
            .child(
                icon(
                    match page.kind.as_str() {
                        "task" => IconName::ListChecks,
                        "board" => IconName::Table,
                        _ => IconName::File,
                    },
                    13.,
                )
                .text_color(ink.muted),
            )
            .child(one_line(titled(&page.title)))
            .children(page.space_name.clone().map(|space| quiet(11.5, space, cx)))
            .on_click(cx.listener(move |this, _, window, cx| this.open_page(&opened, window, cx)))
    }

    pub(super) fn kept(&self, cx: &mut Context<Self>) -> Option<Div> {
        let pages = [&self.tab, &self.folder]
            .into_iter()
            .flatten()
            .filter_map(|here| Some((here, self.pins.get(&here.key)?)))
            .collect::<Vec<_>>();
        if pages.is_empty() {
            return None;
        }
        let mut shown = v_flex().pb_2();
        let mut at = 0;
        for (here, pages) in pages {
            shown = shown.child(
                heading(format!("Kept with {}", here.name), cx)
                    .px_3()
                    .py_1(),
            );
            for page in pages {
                shown = shown.child(self.page_row("kept", at, page, cx));
                at += 1;
            }
        }
        Some(shown)
    }

    pub(super) fn note_list(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.notes.is_empty() && self.loaded {
            return empty(
                IconName::NotebookPen,
                "No quick notes",
                "Notes you write here appear in Strata's quick notes.",
                None,
                cx,
            )
            .into_any_element();
        }
        let rows = self
            .notes
            .iter()
            .enumerate()
            .map(|(at, note)| {
                let page = Page {
                    space_name: note.pinned_at.as_ref().map(|_| "Pinned".to_owned()),
                    ..as_page(note, true)
                };
                self.page_row("note", at, &page, cx)
            })
            .collect::<Vec<_>>();
        v_flex()
            .flex_1()
            .min_h_0()
            .children(self.kept(cx))
            .child(listed("notes", rows))
            .into_any_element()
    }

    pub(super) fn load_branch(&mut self, branch: Branch, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let asked = branch.clone();
        let loading = async move { client.pages(&asked) };
        spawn_then(cx, loading, |this, pages, cx| match pages {
            Ok(pages) => {
                this.pages.insert(branch, pages);
                cx.notify();
            }
            Err(problem) => this.failed(problem, cx),
        })
        .detach();
    }

    fn unfold(&mut self, branch: Branch, cx: &mut Context<Self>) {
        if !self.open.remove(&branch) {
            self.open.insert(branch.clone());
            self.load_branch(branch, cx);
        }
        cx.notify();
    }

    pub(super) fn page_tree(&self, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        let rows = tree(&self.spaces, &self.open, &self.pages)
            .into_iter()
            .enumerate()
            .map(|(at, (depth, branch, leaf))| {
                let open = self.open.contains(&branch);
                let arrow = div()
                    .id(("unfold", at))
                    .named(if open { "Fold" } else { "Unfold" })
                    .size(px(18.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .child(chevron(format!("{branch:?}"), open, 12.).text_color(ink.muted))
                    .on_click(cx.listener({
                        let branch = branch.clone();
                        move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.unfold(branch.clone(), cx);
                        }
                    }));
                let line = row(("branch", at), false, cx)
                    .pressable(
                        match &leaf {
                            Leaf::Space(name) => (*name).to_owned(),
                            Leaf::Page(page) => titled(&page.title),
                        },
                        ink,
                    )
                    .h(px(28.))
                    .flex_shrink_0()
                    .pl(px(8. + 14. * depth as f32))
                    .gap_1()
                    .cursor_pointer()
                    .text_size(px(13.));
                match leaf {
                    Leaf::Space(name) => line
                        .child(arrow)
                        .child(div().flex_1().truncate().child(name.to_owned()))
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.unfold(branch.clone(), cx)),
                        ),
                    Leaf::Page(page) => {
                        let opened = page.clone();
                        line.map(|line| match page.has_children {
                            true => line.child(arrow),
                            false => line.child(div().size(px(18.)).flex_shrink_0()),
                        })
                        .child(one_line(titled(&page.title)))
                        .on_click(cx.listener(
                            move |this, _, window, cx| this.open_page(&opened, window, cx),
                        ))
                    }
                }
            })
            .collect::<Vec<_>>();
        v_flex()
            .flex_1()
            .min_h_0()
            .children(self.kept(cx))
            .child(listed("pages", rows))
            .into_any_element()
    }

    pub(super) fn search(&mut self, cx: &mut Context<Self>) {
        let typed = self.search.read(cx).value().trim().to_owned();
        let Some(client) = self.client.clone().filter(|_| !typed.is_empty()) else {
            self._searching = None;
            self.results = None;
            cx.notify();
            return;
        };
        self._searching = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SEARCH_AFTER).await;
            let found = cx
                .background_spawn(async move { client.search(&typed) })
                .await;
            this.update(cx, |this, cx| match found {
                Ok(found) => {
                    this.results = Some(found);
                    cx.notify();
                }
                Err(problem) => this.failed(problem, cx),
            })
            .ok();
        }));
    }

    pub(super) fn found(&self, results: &[Page], cx: &mut Context<Self>) -> AnyElement {
        let rows = results
            .iter()
            .enumerate()
            .map(|(at, page)| self.page_row("result", at, page, cx))
            .collect::<Vec<_>>();
        listed("results", rows)
            .when(results.is_empty(), |this| {
                this.child(quiet(12.5, "Nothing matches.", cx).px_3())
            })
            .into_any_element()
    }
}
