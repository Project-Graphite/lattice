use super::answers::{self, Place, Texts};
use super::list::{Kind, Row};
use super::pool::Link;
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
    pub(super) fn peek_places(&mut self, what: &str, window: &mut Window, cx: &mut Context<Self>) {
        let line = self.editor.read(cx).cursor_position().line as usize;
        if let Some(found) = self.found(what, cx) {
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
        self.when_found(
            found,
            window,
            cx,
            move |this, (places, texts), window, cx| {
                this.peek(line, places, texts, window, cx);
            },
        );
    }

    fn found(&mut self, what: &str, cx: &mut Context<Self>) -> Option<Found> {
        let mut params = json!({ "position": self.here(cx) });
        if what == "references" {
            params["context"] = json!({ "includeDeclaration": true });
        }
        let (link, reply) = self.provide.ask(what, params).next()?;
        let mut texts = link.texts();
        Some(cx.background_spawn(async move {
            let places = answers::places(&reply.within(LONG_ANSWER).await?, &mut texts);
            Ok((places, texts))
        }))
    }

    pub(super) fn places(
        &mut self,
        kind: Kind,
        what: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(found) = self.found(what, cx) else {
            return;
        };
        let folder = self.folder.clone().unwrap_or_default();
        self.when_found(found, window, cx, move |this, (places, _), window, cx| {
            if let [only] = places.as_slice()
                && kind != Kind::References
            {
                return this.go(only.spot.clone(), cx);
            }
            let rows = places
                .into_iter()
                .map(|place| Row {
                    label: format!("{}:{}", inside(&place.spot.path, &folder), place.spot.line),
                    detail: place.preview,
                    depth: 0,
                    spot: Some(place.spot),
                })
                .collect();
            this.show(kind, rows, window, cx);
        });
    }

    pub(super) fn mark_same(&mut self, cx: &mut Context<Self>) {
        self._marking = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(MARKED_AFTER).await;
            let Ok(asked) = this.update(cx, |this, cx| {
                let editor = this.editor.read(cx);
                let selections = editor.selections();
                let (text, held) = (editor.text().clone(), selections[0].0.clone());
                if selections.len() > 1 || text.len() > LARGEST {
                    return None;
                }
                let reply = if held.is_empty() {
                    this.tell_servers(cx);
                    this.provide.at("documentHighlight", held.start).next()
                } else {
                    None
                };
                Some((text, selections, reply))
            }) else {
                return;
            };
            let found = match asked {
                Some((text, selections, reply)) => {
                    cx.background_executor()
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
                            reply
                                .within(ANSWER)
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
            None => self.say("No available language server can organise imports", cx),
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
            let reply = link.request(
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
        Some(cx.spawn(async move |this, cx| {
            let done = async {
                let found = reply.within(ANSWER).await?;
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
}
