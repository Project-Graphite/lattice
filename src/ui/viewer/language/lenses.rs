use super::answers::{self, range};
use super::pool::{Link, within};
use super::{ANSWER, Language, OUTLINE_AFTER};
use crate::lsp::text;
use gpui_kit::*;
use serde_json::{Value, json};
use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

const SCROLLED: Duration = Duration::from_millis(150);

#[derive(Clone)]
pub struct Lens {
    line: usize,
    link: Arc<Link>,
    raw: Value,
}

impl Lens {
    fn places(&self) -> Option<&Value> {
        let command = &self.raw["command"];
        command["command"]
            .as_str()
            .filter(|name| name.ends_with(".showReferences"))?;
        Some(&command["arguments"][2]).filter(|places| places.is_array())
    }

    fn unresolved(&self) -> bool {
        self.raw["command"].is_null()
            && self.link.capabilities["codeLensProvider"]["resolveProvider"] == true
    }
}

async fn resolved(
    lenses: &[Lens],
    rows: &Range<usize>,
    executor: &BackgroundExecutor,
) -> Vec<(Value, Value)> {
    let asked = lenses
        .iter()
        .filter(|lens| rows.contains(&lens.line) && lens.unresolved())
        .map(|lens| {
            let raw = lens.raw.clone();
            let reply = lens
                .link
                .connection
                .request("codeLens/resolve", raw.clone());
            (raw, reply)
        })
        .collect::<Vec<_>>();
    let mut answers = Vec::new();
    for (raw, reply) in asked {
        if let Ok(answer) = within(reply.receive(), ANSWER, executor.clone()).await {
            answers.push((raw, answer));
        }
    }
    answers
}

fn settle(lenses: &mut [Lens], answers: Vec<(Value, Value)>) {
    for (raw, answer) in answers {
        for lens in lenses.iter_mut().filter(|lens| lens.raw == raw) {
            lens.raw = answer.clone();
        }
    }
}

impl Language {
    fn lines_in_view(&self, cx: &App) -> Range<usize> {
        let editor = self.editor.read(cx);
        let map = editor.display_map();
        editor.visible_row_range().map_or(0..0, |rows| {
            map.display_row_to_buffer_line(rows.start)
                ..map.display_row_to_buffer_line(rows.end.saturating_sub(1)) + 1
        })
    }

    pub(super) fn look_for_lenses(&mut self, cx: &mut Context<Self>) {
        if !self.hub.read(cx).settings.language.code_lens {
            self.lenses.clear();
            self._lenses = None;
            return;
        }
        let executor = cx.background_executor().clone();
        self._lenses = Some(cx.spawn(async move |this, cx| {
            executor.timer(OUTLINE_AFTER).await;
            let Ok((asked, rows)) = this.update(cx, |this, cx| {
                let asked = this.provide.ask(
                    "codeLensProvider",
                    "textDocument/codeLens",
                    |uri| json!({ "textDocument": { "uri": uri } }),
                );
                (asked, this.lines_in_view(cx))
            }) else {
                return;
            };
            let mut lenses = Vec::new();
            for (link, reply) in asked {
                if let Ok(Value::Array(found)) =
                    within(reply.receive(), ANSWER, executor.clone()).await
                {
                    lenses.extend(found.into_iter().map(|raw| Lens {
                        line: range(&raw["range"]).start.line as usize,
                        link: link.clone(),
                        raw,
                    }));
                }
            }
            let answers = resolved(&lenses, &rows, &executor).await;
            settle(&mut lenses, answers);
            this.update(cx, |this, cx| {
                this.lenses = lenses;
                this.looked_at = rows;
                this.resolve_lenses(cx);
                cx.notify();
            })
            .ok();
        }));
    }

    pub(super) fn resolve_lenses(&mut self, cx: &mut Context<Self>) {
        let rows = self.lines_in_view(cx);
        if self.looked_at == rows || self.lenses.is_empty() {
            return;
        }
        self.looked_at = rows.clone();
        let executor = cx.background_executor().clone();
        self._resolving = Some(cx.spawn(async move |this, cx| {
            executor.timer(SCROLLED).await;
            let Ok(lenses) = this.update(cx, |this, _| this.lenses.clone()) else {
                return;
            };
            let answers = resolved(&lenses, &rows, &executor).await;
            this.update(cx, |this, cx| {
                settle(&mut this.lenses, answers);
                cx.notify();
            })
            .ok();
        }));
    }

    pub(super) fn shift_lenses(&mut self, after: &str) {
        if self.lenses.is_empty() {
            return;
        }
        let before = self.provide.document.borrow().text.clone();
        let Some((range, inserted)) = text::change(&before, after) else {
            return;
        };
        let gone = (range.end.line - range.start.line) as usize;
        for lens in &mut self.lenses {
            if (range.start.line, range.start.character) <= (lens.line as u32, 0) {
                lens.line = (lens.line + inserted.matches('\n').count()).saturating_sub(gone);
            }
        }
    }

    pub fn lenses(&self) -> impl Iterator<Item = (usize, usize, &str)> {
        self.lenses.iter().enumerate().filter_map(|(at, lens)| {
            lens.places()?;
            Some((at, lens.line, lens.raw["command"]["title"].as_str()?))
        })
    }

    pub fn hinted(&self, line: usize) -> usize {
        let ends = self.provide.ends.borrow();
        ends.get(&line).copied().unwrap_or_default()
    }

    pub fn follow_lens(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lens) = self.lenses.get(at) else {
            return;
        };
        let Some(places) = lens.places().cloned() else {
            return;
        };
        let (line, mut texts) = (lens.line, lens.link.texts());
        let found = cx.background_spawn(async move {
            let places = answers::places(&places, &mut texts);
            Ok((places, texts))
        });
        self.peek_when(line, found, window, cx);
    }

    pub(super) fn toggle_code_lens(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.hub.update(cx, |hub, cx| {
            hub.change_settings(|settings| settings.language.code_lens ^= true, cx);
            let on = hub.settings.language.code_lens;
            hub.say(
                format!("Code lens is {}", if on { "on" } else { "off" }),
                cx,
            );
        });
    }
}
