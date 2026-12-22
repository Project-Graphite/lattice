use super::{Here, NotesPanel, SEARCH_AFTER};
use crate::settings;
use crate::strata::{Branch, Leaf, Note, Page, Pins, Written, toggle_pin, tree};
use crate::theme::ink;
use crate::ui::{Open, empty, heading, icon, row};
use gpui_kit::assets::IconName;
use gpui_kit::component::v_flex;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

fn titled(title: &str) -> String {
    if title.is_empty() {
        "Untitled".to_owned()
    } else {
        title.to_owned()
    }
}

impl NotesPanel {
    pub(super) fn load_pins(&mut self, cx: &mut Context<Self>) {
        let data = self.hub.read(cx).paths.data.clone();
        let loading = cx.background_spawn(async move {
            (
                settings::load::<Pins>(&data.join("strata_pins.json")),
                settings::load::<Written>(&data.join("strata_written.json")),
            )
        });
        cx.spawn(async move |this, cx| {
            let (pins, written) = loading.await;
            this.update(cx, |this, cx| {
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
            .ok();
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
        let folder = self.hub.read(cx).state.folder.as_ref()?;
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
        toggle_pin(&mut self.pins, &here.key, page);
        self.store("strata_pins.json", self.pins.clone(), cx);
        cx.notify();
    }

    pub(super) fn remember_written(&mut self, note: &Note, cx: &mut Context<Self>) {
        self.written
            .insert(note.id.clone(), note.updated_at.clone());
        self.store("strata_written.json", self.written.clone(), cx);
    }

    fn store(
        &mut self,
        name: &str,
        value: impl serde::Serialize + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let file = self.hub.read(cx).paths.data.join(name);
        self.hub.update(cx, |hub, cx| {
            hub.in_background(
                move || {
                    settings::save(&file, &value)
                        .map_err(|error| format!("Could not keep that: {error}"))
                },
                cx,
            )
        });
    }

    fn open_page(&mut self, page: &Page, window: &mut Window, cx: &mut Context<Self>) {
        if page.kind == "note" {
            self.edit(page.id.clone(), window, cx);
        } else {
            let address = page.address();
            self.hub
                .update(cx, |hub, cx| hub.open(Open::StrataPage(address), cx));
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
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(titled(&page.title)),
            )
            .children(
                page.space_name
                    .clone()
                    .map(|space| div().text_size(px(11.5)).text_color(ink.muted).child(space)),
            )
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
                    id: note.id.clone(),
                    slug: Some(note.slug.clone()),
                    title: note.title.clone(),
                    kind: "note".to_owned(),
                    quick: true,
                    has_children: false,
                    space_name: note.pinned_at.as_ref().map(|_| "Pinned".to_owned()),
                };
                self.page_row("note", at, &page, cx)
            })
            .collect::<Vec<_>>();
        v_flex()
            .flex_1()
            .min_h_0()
            .children(self.kept(cx))
            .child(
                v_flex()
                    .id("notes")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(rows),
            )
            .into_any_element()
    }

    pub(super) fn load_branch(&mut self, branch: Branch, cx: &mut Context<Self>) {
        let Some(client) = self.client.clone() else {
            return;
        };
        let asked = branch.clone();
        let loading = cx.background_spawn(async move { client.pages(&asked) });
        cx.spawn(async move |this, cx| {
            let pages = loading.await;
            this.update(cx, |this, cx| match pages {
                Ok(pages) => {
                    this.pages.insert(branch, pages);
                    cx.notify();
                }
                Err(problem) => this.failed(problem, cx),
            })
            .ok();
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
                    .size(px(18.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .child(
                        icon(
                            if open {
                                IconName::ChevronDown
                            } else {
                                IconName::ChevronRight
                            },
                            12.,
                        )
                        .text_color(ink.muted),
                    )
                    .on_click(cx.listener({
                        let branch = branch.clone();
                        move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.unfold(branch.clone(), cx);
                        }
                    }));
                let line = row(("branch", at), false, cx)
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
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .child(titled(&page.title)),
                        )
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
            .child(
                v_flex()
                    .id("pages")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .children(rows),
            )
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
        let ink = ink(cx);
        let rows = results
            .iter()
            .enumerate()
            .map(|(at, page)| self.page_row("result", at, page, cx))
            .collect::<Vec<_>>();
        v_flex()
            .id("results")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .when(rows.is_empty(), |this| {
                this.child(
                    div()
                        .px_3()
                        .text_size(px(12.5))
                        .text_color(ink.muted)
                        .child("Nothing matches."),
                )
            })
            .children(rows)
            .into_any_element()
    }
}
