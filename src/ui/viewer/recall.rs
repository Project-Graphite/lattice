use super::{Body, FileTab, Shown, text};
use crate::git;
use crate::local_history::{self, Why};
use crate::ui::Open;
use gpui_kit::component::WindowExt;
use gpui_kit::*;
use std::io;

impl FileTab {
    pub(super) fn show_history(&mut self, cx: &mut Context<Self>) {
        let path = self.path.clone();
        self.hub.update(cx, |hub, cx| {
            hub.open(Open::History { path, lines: None }, cx);
        });
    }

    pub(super) fn show_line_history(&mut self, cx: &mut Context<Self>) {
        let Some(code) = self.code() else {
            return;
        };
        let editor = code.editor.read(cx);
        let (value, chosen) = (editor.value(), editor.selected_range());
        let first = value[..chosen.start].matches('\n').count() + 1;
        let last = first + value[chosen].trim_end_matches('\n').matches('\n').count();
        let changes = code
            .history
            .hunks
            .iter()
            .map(|hunk| (hunk.old.clone(), hunk.new.clone()))
            .collect::<Vec<_>>();
        let lines = git::history::committed_lines(&changes, (first, last))
            .filter(|_| code.history.base.is_some());
        let path = self.path.clone();
        self.hub.update(cx, |hub, cx| match lines {
            Some(lines) => hub.open(
                Open::History {
                    path,
                    lines: Some(lines),
                },
                cx,
            ),
            None => hub.fail("These lines have not been committed yet", cx),
        });
    }

    pub fn put_back(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.putting_back = Some(text);
        if !matches!(self.body, Body::Waiting) {
            self.put_back_waiting(window, cx);
        }
    }

    pub(super) fn put_back_waiting(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = self.putting_back.take() else {
            return;
        };
        let refused = if self.conflict.is_some() {
            Some("Settle the two versions of this file first")
        } else if self.editor().is_none() {
            Some("This file cannot be changed here")
        } else {
            None
        };
        if let Some(refused) = refused {
            self.hub.update(cx, |hub, cx| hub.fail(refused, cx));
        } else if self.unsaved {
            let this = cx.entity();
            window.open_alert_dialog(cx, move |dialog, _, _| {
                let (this, text) = (this.clone(), text.clone());
                dialog
                    .title("Replace your unsaved text?")
                    .description("This file has changes that are not saved. Undo brings them back.")
                    .show_cancel(true)
                    .on_ok(move |_, window, cx| {
                        this.update(cx, |this, cx| this.replace_with(&text, window, cx));
                        true
                    })
            });
        } else {
            self.replace_with(&text, window, cx);
        }
    }

    fn replace_with(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor() else {
            return;
        };
        if let Some(code) = self.code_mut() {
            code.comparing = None;
        }
        self.shown = Shown::Source;
        text::replace_text(&editor, text, window, cx);
        self.focus(window, cx);
        self.hub.update(cx, |hub, cx| {
            hub.say("Put this version back. Undo returns to what was there", cx);
        });
        cx.notify();
    }

    pub(super) fn keep_saved(&self, bytes: Vec<u8>, cx: &mut Context<Self>) {
        let (data, path) = (self.hub.read(cx).paths.data.clone(), self.path.clone());
        let keeping = cx.background_spawn(async move {
            local_history::keep_bytes(&data, &path, &bytes, Why::Saved)
        });
        let hub = self.hub.clone();
        cx.spawn(async move |_, cx| {
            if let Err(error) = keeping.await {
                hub.update(cx, |hub, cx| {
                    hub.fail(format!("No copy was kept in its history: {error}"), cx);
                });
            }
        })
        .detach();
    }

    pub(super) fn not_copied(&self, kept: io::Result<()>, cx: &mut Context<Self>) {
        if let Err(error) = kept {
            self.hub.update(cx, |hub, cx| {
                hub.fail(format!("No copy was kept in its history: {error}"), cx);
            });
        }
    }
}
