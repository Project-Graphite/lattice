use super::format::Shape;
use super::lines::{self, Hunk};
use super::text::{self, Code};
use super::{Body, FileTab};
use crate::git;
use crate::theme::ink;
use crate::ui::{ago, tool};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::Button;
use gpui_kit::component::diff::{DiffFile, DiffMode, DiffState};
use gpui_kit::component::input::{
    EditorState, GutterColumn, GutterDecoration, GutterDecorationCollection, InputHitArea,
    OverviewRulerDecoration, OverviewRulerDecorationCollection, OverviewRulerLane, RopeExt,
};
use gpui_kit::component::{ActiveTheme as _, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::sync::Arc;
use std::time::Duration;

const SHOWN_OLD_LINES: usize = 12;

pub struct History {
    pub base: Option<Arc<str>>,
    pub hunks: Vec<Hunk>,
    pub open: Option<usize>,
    gutter: GutterDecorationCollection,
    ruler: OverviewRulerDecorationCollection,
    note: Option<(usize, SharedString)>,
    loading: Option<Task<()>>,
    marking: Option<Task<()>>,
    blaming: Option<Task<()>>,
}

impl History {
    pub fn new(editor: &Entity<EditorState>, cx: &mut Context<FileTab>) -> Self {
        let (gutter, ruler) = editor.update(cx, |editor, cx| {
            (
                editor.create_gutter_decorations_collection(Vec::new(), cx),
                editor.create_overview_ruler_decorations_collection(Vec::new(), cx),
            )
        });
        Self {
            base: None,
            hunks: Vec::new(),
            open: None,
            gutter,
            ruler,
            note: None,
            loading: None,
            marking: None,
            blaming: None,
        }
    }
}

fn credit(porcelain: &str) -> Option<String> {
    let field = |name: &str| {
        porcelain
            .lines()
            .find_map(|line| line.strip_prefix(name))
            .unwrap_or_default()
    };
    if porcelain.starts_with("0000000") {
        return Some("Not committed yet".to_owned());
    }
    let when: u64 = field("author-time ").parse().ok()?;
    let when = match ago(when * 1_000).as_str() {
        "now" => "just now".to_owned(),
        past => format!("{past} ago"),
    };
    Some(format!(
        "{}, {when}: {}",
        field("author "),
        field("summary ")
    ))
}

impl FileTab {
    pub(super) fn load_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let path = self.path.clone();
        let Some(code) = self.code_mut() else {
            return;
        };
        let reading = cx.background_spawn(async move {
            let bytes = git::committed(&path)?;
            Shape::read(&bytes).map(|(text, _)| Arc::<str>::from(text))
        });
        code.history.loading = Some(cx.spawn_in(window, async move |this, cx| {
            let base = reading.await;
            this.update_in(cx, |this, window, cx| {
                if let Some(code) = this.code_mut()
                    && code.history.base != base
                {
                    code.history.base = base;
                    this.mark_changes(window, cx);
                    cx.notify();
                }
            })
            .ok();
        }));
    }

    pub(super) fn mark_changes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(code) = self.code_mut() else {
            return;
        };
        let Some(base) = code.history.base.clone() else {
            code.history.marking = None;
            if !code.history.hunks.is_empty() {
                self.paint_changes(Vec::new(), cx);
            }
            return;
        };
        let text = code.editor.read(cx).text().clone();
        code.history.marking = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(120))
                .await;
            let hunks = cx
                .background_spawn(async move { lines::hunks(&base, &text.to_string()) })
                .await;
            this.update(cx, |this, cx| this.paint_changes(hunks, cx))
                .ok();
        }));
    }

    fn paint_changes(&mut self, hunks: Vec<Hunk>, cx: &mut Context<Self>) {
        let ink = ink(cx);
        let Some(code) = self.code_mut() else {
            return;
        };
        let text = code.editor.read(cx).text().clone();
        let at = |line: usize| {
            if line >= text.lines_len() {
                text.len()
            } else {
                text.line_start_offset(line)
            }
        };
        let (mut gutter, mut ruler) = (Vec::new(), Vec::new());
        for hunk in &hunks {
            let color = if hunk.old.is_empty() {
                ink.positive
            } else if hunk.new.is_empty() {
                ink.danger
            } else {
                ink.warning
            };
            let end = if hunk.new.is_empty() {
                at(hunk.new.start)
            } else {
                at(hunk.new.end - 1).max(at(hunk.new.start))
                    + text
                        .slice_line(hunk.new.end.min(text.lines_len()) - 1)
                        .len()
            };
            let range = at(hunk.new.start)..end.min(text.len());
            gutter.push(GutterDecoration::new(range.clone()).with_color(color));
            ruler.push(
                OverviewRulerDecoration::new(range)
                    .with_lane(OverviewRulerLane::Left)
                    .with_color(color),
            );
        }
        code.history.gutter.set(gutter, cx);
        code.history.ruler.set(ruler, cx);
        code.history.open = code.history.open.filter(|&open| open < hunks.len());
        code.history.hunks = hunks;
        cx.notify();
    }

    fn show_change(&mut self, at: usize, cx: &mut Context<Self>) {
        let Some(code) = self.code_mut() else {
            return;
        };
        let Some(line) = code.history.hunks.get(at).map(|hunk| hunk.new.start) else {
            return;
        };
        code.history.open = Some(at);
        code.editor.update(cx, |editor, cx| {
            let line = line.min(editor.text().lines_len().saturating_sub(1));
            let offset = editor.text().line_start_offset(line);
            editor.set_selected_range(offset..offset, cx);
            text::reveal(editor, line, cx);
        });
        cx.notify();
    }

    pub(super) fn jump_to_change(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(code) = self.code() else {
            return;
        };
        let line = code.editor.read(cx).cursor_position().line as usize;
        let hunks = &code.history.hunks;
        let found = if forward {
            hunks
                .iter()
                .position(|hunk| hunk.new.start > line)
                .or((!hunks.is_empty()).then_some(0))
        } else {
            hunks
                .iter()
                .rposition(|hunk| hunk.new.start < line)
                .or(hunks.len().checked_sub(1))
        };
        if let Some(found) = found {
            self.show_change(found, cx);
        }
    }

    pub(super) fn clicked_gutter(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(code) = self.code_mut() else {
            return;
        };
        let Some(hit) = code.editor.read(cx).hit_test(position) else {
            return;
        };
        let InputHitArea::Gutter { column, .. } = hit.area else {
            return;
        };
        if column == Some(GutterColumn::FoldIcons) {
            return;
        }
        let found = hit.row.and_then(|row| {
            code.history.hunks.iter().position(|hunk| {
                hunk.new.contains(&row) || hunk.new.is_empty() && hunk.new.start == row
            })
        });
        code.history.open = found.filter(|&found| code.history.open != Some(found));
        cx.notify();
    }

    fn undo_change(&mut self, hunk: Hunk, window: &mut Window, cx: &mut Context<Self>) {
        let Some(base) = self.code().and_then(|code| code.history.base.clone()) else {
            return;
        };
        self.change_text(
            |value, _| {
                let mut kept = lines::split(value);
                let old = lines::split(&base);
                kept.splice(hunk.new.clone(), old[hunk.old.clone()].iter().copied());
                let text = kept.concat();
                let at = kept[..hunk.new.start].iter().map(|line| line.len()).sum();
                super::edit::difference(value, &text, vec![(at..at, false)])
            },
            window,
            cx,
        );
    }

    fn stage_change(&mut self, hunk: Hunk, window: &mut Window, cx: &mut Context<Self>) {
        let path = self.path.clone();
        let Some(code) = self.code() else {
            return;
        };
        let (text, shape) = (code.editor.read(cx).value(), code.shape);
        let staging = cx.background_spawn(async move {
            let staged = git::indexed(&path)
                .and_then(|bytes| Shape::read(&bytes))
                .ok_or("Git does not track this file")?
                .0;
            let next = lines::apply(&staged, &text, &hunk.new);
            git::stage_content(&path, &shape.write(&next)?)
        });
        cx.spawn_in(window, async move |this, cx| {
            let staged: Result<(), String> = staging.await;
            this.update(cx, |this, cx| {
                this.hub.update(cx, |hub, cx| match staged {
                    Ok(()) => hub.say("Staged this change", cx),
                    Err(error) => hub.fail(format!("Not staged: {error}"), cx),
                });
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn compare(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = crate::files::name(&self.path);
        let Body::Text(code) = &mut self.body else {
            return;
        };
        if code.comparing.take().is_none() {
            let Some(base) = &code.history.base else {
                return;
            };
            let value = code.editor.read(cx).value();
            let files = DiffFile::parse(&lines::patch(&name, base, &value)).unwrap_or_default();
            code.comparing =
                Some(cx.new(|cx| DiffState::new(files, cx).with_mode(DiffMode::Split)));
            window.focus(&self.focus, cx);
        } else {
            self.focus(window, cx);
        }
        cx.notify();
    }

    pub(super) fn change_popover(&self, code: &Code, cx: &mut Context<Self>) -> Option<Div> {
        let at = code.history.open?;
        let hunk = code.history.hunks.get(at)?.clone();
        let base = code.history.base.as_ref()?;
        let ink = ink(cx);
        let editor = code.editor.read(cx);
        let line = hunk.new.end.saturating_sub(1).max(hunk.new.start);
        let line = line.min(editor.text().lines_len().saturating_sub(1));
        let offset = editor.text().line_start_offset(line);
        let area = code.area.get();
        let top = editor
            .range_to_bounds(&(offset..offset))
            .map_or(px(0.), |bounds| bounds.bottom() - area.origin.y)
            .clamp(px(0.), (area.size.height - px(230.)).max(px(0.)));
        let old = lines::split(base);
        let old = &old[hunk.old.clone()];
        let more = old.len().saturating_sub(SHOWN_OLD_LINES);
        let (undone, staged) = (hunk.clone(), hunk.clone());
        let button = |id: &'static str, label: &'static str| Button::new(id).xsmall().label(label);
        Some(
            v_flex()
                .absolute()
                .top(top)
                .left(px(48.))
                .right(px(24.))
                .occlude()
                .rounded(px(8.))
                .border_1()
                .border_color(ink.outline_strong)
                .bg(ink.overlay)
                .shadow_lg()
                .child(
                    h_flex()
                        .px_2()
                        .py_1()
                        .gap_1()
                        .text_size(px(12.))
                        .child(div().flex_1().text_color(ink.muted).child(format!(
                            "Change {} of {}",
                            at + 1,
                            code.history.hunks.len()
                        )))
                        .child(
                            button("ask-about-change", "Ask an agent")
                                .on_click(cx.listener(|this, _, _, cx| this.ask(cx))),
                        )
                        .child(button("undo-change", "Undo").on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.undo_change(undone.clone(), window, cx);
                            },
                        )))
                        .child(button("stage-change", "Stage").on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.stage_change(staged.clone(), window, cx);
                            },
                        )))
                        .child(
                            tool("previous-change", IconName::ArrowUp, "Previous change").on_click(
                                cx.listener(|this, _, _, cx| this.jump_to_change(false, cx)),
                            ),
                        )
                        .child(
                            tool("next-change", IconName::ArrowDown, "Next change").on_click(
                                cx.listener(|this, _, _, cx| this.jump_to_change(true, cx)),
                            ),
                        )
                        .child(tool("close-change", IconName::Close, "Close").on_click(
                            cx.listener(|this, _, _, cx| {
                                if let Some(code) = this.code_mut() {
                                    code.history.open = None;
                                    cx.notify();
                                }
                            }),
                        )),
                )
                .child(
                    v_flex()
                        .id("old-lines")
                        .max_h(px(180.))
                        .overflow_hidden()
                        .px_2()
                        .pb_2()
                        .font_family(cx.theme().mono_font_family.clone())
                        .text_size(px(12.))
                        .when(old.is_empty(), |this| {
                            this.child(
                                div()
                                    .text_color(ink.muted)
                                    .child("These lines are new since the last commit"),
                            )
                        })
                        .children(old.iter().take(SHOWN_OLD_LINES).map(|line| {
                            div()
                                .whitespace_nowrap()
                                .child(line.trim_end().replace('\t', "    "))
                        }))
                        .when(more > 0, |this| {
                            this.child(
                                div()
                                    .text_color(ink.muted)
                                    .child(format!("{more} more lines")),
                            )
                        }),
                ),
        )
    }

    pub(super) fn blame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let wanted = self.settings(cx).blame;
        let path = self.path.clone();
        let Some(code) = self.code_mut() else {
            return;
        };
        if !wanted || code.history.base.is_none() {
            code.history.note = None;
            code.history.blaming = None;
            return;
        }
        let line = code.editor.read(cx).cursor_position().line as usize;
        let (editor, shape) = (code.editor.clone(), code.shape);
        code.history.note = None;
        code.history.blaming = Some(cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(300))
                .await;
            let text = editor.read_with(cx, |editor, _| editor.value());
            let asked = cx.background_spawn(async move {
                let bytes = shape.write(&text).ok()?;
                credit(&git::blame(&path, line + 1, &bytes)?)
            });
            let Some(found) = asked.await else {
                return;
            };
            this.update(cx, |this, cx| {
                if let Some(code) = this.code_mut() {
                    code.history.note = Some((line, found.into()));
                    cx.notify();
                }
            })
            .ok();
        }));
    }

    pub(super) fn blame_note(&self, code: &Code, cx: &mut Context<Self>) -> Option<Div> {
        let (line, note) = code.history.note.as_ref()?;
        let editor = code.editor.read(cx);
        if *line >= editor.text().lines_len() {
            return None;
        }
        let end = editor.text().line_end_offset(*line);
        let at = editor.range_to_bounds(&(end..end))?;
        let area = code.area.get();
        let top = at.origin.y - area.origin.y;
        if top < px(0.) || top + at.size.height > area.size.height {
            return None;
        }
        Some(
            div()
                .absolute()
                .top(top)
                .left(at.origin.x - area.origin.x + px(32.))
                .right(px(16.))
                .h(at.size.height)
                .flex()
                .items_center()
                .truncate()
                .text_size(px(11.5))
                .text_color(ink(cx).faint)
                .child(note.clone()),
        )
    }
}
