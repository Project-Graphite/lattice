use super::answers::{self, Place, Texts};
use super::list::{Kind, Row};
use super::pool::{Link, within};
use super::{ANSWER, LONG_ANSWER, Language, inside};
use crate::lsp::text;
use crate::theme::ink;
use crate::ui::viewer::edit;
use crate::ui::viewer::format::Indent;
use gpui_kit::component::input::{RangeDecoration, RangeDecorationStyle};
use gpui_kit::*;
use serde_json::json;
use std::time::Duration;

const IMPORTS: &str = "source.organizeImports";
const MARKED_AFTER: Duration = Duration::from_millis(250);
const MARKED: usize = 1_000;
const LARGEST: usize = 2 * 1024 * 1024;

type Found = Task<Result<(Vec<Place>, Texts), String>>;

fn organises(link: &Link) -> bool {
    link.capabilities["codeActionProvider"]["codeActionKinds"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|kind| kind.as_str())
        .any(|kind| kind == "source" || kind.starts_with(IMPORTS))
}

impl Language {
    pub(super) fn references(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.places(
            Kind::References,
            "referencesProvider",
            "textDocument/references",
            window,
            cx,
        );
    }

    pub(super) fn type_definition(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.places(
            Kind::Types,
            "typeDefinitionProvider",
            "textDocument/typeDefinition",
            window,
            cx,
        );
    }

    pub(super) fn implementation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.places(
            Kind::Implementations,
            "implementationProvider",
            "textDocument/implementation",
            window,
            cx,
        );
    }

    pub(super) fn peek_definition(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.peek_places("definitionProvider", "textDocument/definition", window, cx);
    }

    pub(super) fn peek_references(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.peek_places("referencesProvider", "textDocument/references", window, cx);
    }

    fn peek_places(
        &mut self,
        provider: &str,
        method: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let line = self.editor.read(cx).cursor_position().line as usize;
        if let Some(found) = self.found(provider, method, cx) {
            self.peek_when(line, found, window, cx);
        }
    }

    pub(super) fn peek_when(
        &mut self,
        line: usize,
        found: Found,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self._asking = Some(cx.spawn_in(window, async move |this, cx| {
            let found = found.await;
            this.update_in(cx, |this, window, cx| match found {
                Ok((places, texts)) => this.peek(line, places, texts, window, cx),
                Err(problem) => this.fail(problem, cx),
            })
            .ok();
        }));
    }

    fn found(&mut self, provider: &str, method: &str, cx: &mut Context<Self>) -> Option<Found> {
        self.tell_servers(cx);
        let position = text::position(
            &self.provide.document.borrow().text,
            self.editor.read(cx).cursor(),
        );
        let (link, reply) = self
            .provide
            .ask(provider, method, |uri| {
                let mut params = json!({
                    "textDocument": { "uri": uri },
                    "position": position,
                });
                if provider == "referencesProvider" {
                    params["context"] = json!({ "includeDeclaration": true });
                }
                params
            })
            .into_iter()
            .next()?;
        let mut texts = link.texts();
        let executor = cx.background_executor().clone();
        Some(cx.background_spawn(async move {
            let result = within(reply.receive(), LONG_ANSWER, executor).await?;
            let places = answers::places(&result, &mut texts);
            Ok((places, texts))
        }))
    }

    fn places(
        &mut self,
        kind: Kind,
        provider: &str,
        method: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(found) = self.found(provider, method, cx) else {
            return;
        };
        let folder = self.folder.clone().unwrap_or_default();
        self._asking = Some(cx.spawn_in(window, async move |this, cx| {
            let found = found.await.map(|(places, _)| {
                places
                    .into_iter()
                    .map(|place| Row {
                        label: format!("{}:{}", inside(&place.spot.path, &folder), place.spot.line),
                        detail: place.preview,
                        depth: 0,
                        spot: Some(place.spot),
                    })
                    .collect::<Vec<_>>()
            });
            this.update_in(cx, |this, window, cx| match found {
                Ok(rows) => match rows.as_slice() {
                    [
                        Row {
                            spot: Some(only), ..
                        },
                    ] if kind != Kind::References => this.go(only.clone(), cx),
                    _ => this.show(kind, rows, window, cx),
                },
                Err(problem) => this.fail(problem, cx),
            })
            .ok();
        }));
    }

    pub(super) fn mark_same(&mut self, cx: &mut Context<Self>) {
        self._marking = Some(cx.spawn(async move |this, cx| {
            let executor = cx.background_executor().clone();
            executor.timer(MARKED_AFTER).await;
            let Ok(asked) = this.update(cx, |this, cx| {
                let editor = this.editor.read(cx);
                let selections = editor.selections();
                let (text, held) = (editor.text().clone(), selections[0].0.clone());
                if selections.len() > 1 || text.len() > LARGEST {
                    return None;
                }
                let reply = if held.is_empty() {
                    this.tell_servers(cx);
                    this.provide
                        .at(
                            "documentHighlightProvider",
                            "textDocument/documentHighlight",
                            held.start,
                        )
                        .into_iter()
                        .next()
                } else {
                    None
                };
                Some((text, selections, reply))
            }) else {
                return;
            };
            let found = match asked {
                Some((text, selections, reply)) => {
                    executor
                        .clone()
                        .spawn(async move {
                            let Some((_, reply)) = reply else {
                                let held = text.slice(selections[0].0.clone()).to_string();
                                if held.contains('\n') || held.trim() != held {
                                    return Vec::new();
                                }
                                return edit::all_occurrences(&text.to_string(), &selections)
                                    .into_iter()
                                    .map(|(range, _)| range)
                                    .collect();
                            };
                            within(reply.receive(), ANSWER, executor)
                                .await
                                .unwrap_or_default()
                                .as_array()
                                .into_iter()
                                .flatten()
                                .map(|mark| {
                                    let range = answers::range(&mark["range"]);
                                    text::offset_in(&text, range.start)
                                        ..text::offset_in(&text, range.end)
                                })
                                .collect::<Vec<_>>()
                        })
                        .await
                }
                None => Vec::new(),
            };
            this.update(cx, |this, cx| {
                let color = ink(cx).selection.opacity(0.5);
                this.same.set(
                    found
                        .iter()
                        .filter(|_| found.len() > 1)
                        .take(MARKED)
                        .map(|range| {
                            RangeDecoration::new(range.clone())
                                .with_style(RangeDecorationStyle::Fill)
                                .with_color(color)
                        })
                        .collect(),
                    cx,
                );
            })
            .ok();
        }));
    }

    pub(super) fn organise_imports(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        match self.organising(cx) {
            Some(organising) => organising.detach(),
            None => self.say("No language server here organises imports", cx),
        }
    }

    fn organising(&mut self, cx: &mut Context<Self>) -> Option<Task<()>> {
        self.tell_servers(cx);
        let (link, reply) = {
            let document = self.provide.document.borrow();
            let link = document
                .links
                .iter()
                .find(|link| organises(link) && link.shows(&document))?;
            let reply = link.connection.request(
                "textDocument/codeAction",
                json!({
                    "textDocument": { "uri": document.uri },
                    "range": {
                        "start": { "line": 0, "character": 0 },
                        "end": text::position(&document.text, document.text.len()),
                    },
                    "context": { "diagnostics": [], "only": [IMPORTS] },
                }),
            );
            (link.clone(), reply)
        };
        let texts = link.texts();
        let executor = cx.background_executor().clone();
        Some(cx.spawn(async move |this, cx| {
            let done = async {
                let found = within(reply.receive(), ANSWER, executor).await?;
                let Some(action) = found.get(0).cloned() else {
                    return Ok(());
                };
                match this.update(cx, |this, cx| this.performing(link, texts, action, cx)) {
                    Ok(performing) => performing.await,
                    Err(_) => Ok(()),
                }
            }
            .await;
            if let Err(problem) = done {
                this.update(cx, |this, cx| {
                    this.fail(format!("Imports not organised: {problem}"), cx);
                })
                .ok();
            }
        }))
    }

    pub fn before_save(&mut self, indent: Indent, cx: &mut Context<Self>) -> Option<Task<()>> {
        let config = &self.hub.read(cx).settings.language;
        let (organise, format) = (config.organise_on_save, config.format_on_save);
        let Some(organising) = organise.then(|| self.organising(cx)).flatten() else {
            return format.then(|| self.format(indent, cx)).flatten();
        };
        Some(cx.spawn(async move |this, cx| {
            organising.await;
            if format
                && let Ok(Some(formatting)) = this.update(cx, |this, cx| this.format(indent, cx))
            {
                formatting.await;
            }
        }))
    }

    pub(super) fn toggle_organise_on_save(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.hub.update(cx, |hub, cx| {
            hub.change_settings(|settings| settings.language.organise_on_save ^= true, cx);
            let on = hub.settings.language.organise_on_save;
            hub.say(
                format!(
                    "Organise imports on save is {}",
                    if on { "on" } else { "off" }
                ),
                cx,
            );
        });
    }
}
