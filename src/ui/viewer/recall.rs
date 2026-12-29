use super::{Body, By, FileTab, Shown, safety, text};
use crate::files;
use crate::git;
use crate::local_history::{self, Why};
use crate::ui::Open;
use crate::ui::parts::HubExt;
use gpui_kit::component::WindowExt;
use gpui_kit::component::input::Rope;
use gpui_kit::*;
use std::io;

fn no_copy(error: io::Error) -> String {
    format!("Couldn't save a copy in file history: {error}")
}

impl FileTab {
    pub(super) fn show_history(&mut self, cx: &mut Context<Self>) {
        let path = self.path.clone();
        self.hub.open(Open::History { path, lines: None }, cx);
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
            None => hub.fail("Uncommitted lines", cx),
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
            Some("Resolve the file conflict first")
        } else if self.editor().is_none() {
            Some("File cannot be changed here")
        } else {
            None
        };
        if let Some(refused) = refused {
            self.fail(refused, cx);
        } else if self.unsaved {
            let this = cx.entity();
            window.open_alert_dialog(cx, move |dialog, _, _| {
                let (this, text) = (this.clone(), text.clone());
                dialog
                    .title("Replace your unsaved text?")
                    .description("Restoring replaces your unsaved edits. Use Undo to recover them.")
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
        self.hub.say("Restore version. Use Undo to revert", cx);
        cx.notify();
    }

    pub fn save_to_close(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(code) = self.code().filter(|_| self.unsaved) else {
            return true;
        };
        let changed = || "the file changed on disk".to_owned();
        let written = match self.conflict {
            Some(_) => Err(changed()),
            None => code.outgoing(By::Leaving, cx).and_then(|outgoing| {
                let (disk, bytes) = (&code.disk, &outgoing.bytes);
                let stamp = safety::save(disk, &self.path, bytes, code.stamp, None, true, true)
                    .map_err(|error| error.to_string())?;
                Ok((outgoing, stamp.ok_or_else(changed)?))
            }),
        };
        let (outgoing, stamp) = match written {
            Ok(written) => written,
            Err(problem) => {
                let name = files::name(&self.path);
                self.fail(
                    format!("Couldn't save {name}, so it stays open: {problem}"),
                    cx,
                );
                return false;
            }
        };
        self.keep_saved(outgoing.bytes, cx);
        self.gone = false;
        if let Some(code) = self.code_mut() {
            code.stamp = stamp;
            code.shape = outgoing.shape;
            code.converted = false;
            code.saved = Rope::from(outgoing.tidied.as_str());
            code.help.update(cx, |help, _| help.saved());
            if outgoing.tidied != outgoing.before.as_ref() {
                code.tidied = Some(outgoing.tidied);
            }
        }
        self.settle(cx);
        self.hub.update(cx, |hub, cx| hub.reread_settings(cx));
        true
    }

    pub(super) fn keep_saved(&self, bytes: Vec<u8>, cx: &mut Context<Self>) {
        let path = self.path.clone();
        self.hub.update(cx, |hub, cx| {
            let data = hub.paths.data.clone();
            hub.in_background(
                move || {
                    local_history::keep_bytes(&data, &path, &bytes, Why::Saved).map_err(no_copy)
                },
                cx,
            );
        });
    }

    pub(super) fn not_copied(&self, kept: io::Result<()>, cx: &mut Context<Self>) {
        if let Err(error) = kept {
            self.fail(no_copy(error), cx);
        }
    }
}
