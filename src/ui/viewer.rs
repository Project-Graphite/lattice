use super::{Hub, empty, icon, tool};
use crate::files;
use crate::theme::{MONO_FONT, ink};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Editor, EditorState, InputEvent, Position, RopeExt};
use gpui_kit::component::text::TextView;
use gpui_kit::component::{Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

const LARGEST: u64 = 4 * 1024 * 1024;
const IMAGES: [&str; 8] = ["png", "jpg", "jpeg", "gif", "webp", "bmp", "ico", "svg"];
const BOM: char = '\u{feff}';

#[derive(Clone, Copy, Debug, PartialEq)]
struct Shape {
    bom: bool,
    windows_lines: bool,
}

struct Text {
    text: String,
    shape: Shape,
    modified: SystemTime,
}

enum Read {
    Text(Text),
    Binary,
    Large(u64),
}

enum Body {
    Waiting,
    Text {
        editor: Entity<EditorState>,
        shape: Shape,
        modified: SystemTime,
        _changes: Subscription,
    },
    Image,
    Other(&'static str, String),
}

pub struct FileTab {
    hub: Entity<Hub>,
    pub path: PathBuf,
    body: Body,
    pub unsaved: bool,
    preview: bool,
    changed_outside: bool,
    going_to: Option<(u32, u32)>,
    focus: FocusHandle,
    _working: Option<Task<()>>,
}

pub enum FileEvent {
    Changed,
}

impl EventEmitter<FileEvent> for FileTab {}

impl FileTab {
    pub fn selection(&self, cx: &App) -> Option<String> {
        let Body::Text { editor, .. } = &self.body else {
            return None;
        };
        let editor = editor.read(cx);
        editor
            .value()
            .get(editor.selected_range())
            .map(str::to_owned)
    }
}

fn centre_cursor(editor: &mut EditorState, cx: &mut Context<EditorState>) {
    let cursor = editor.cursor();
    if let Some(at) = editor.range_to_bounds(&(cursor..cursor)) {
        let mut offset = editor.scroll_offset();
        offset.y = (offset.y + editor.input_bounds().center().y - at.center().y).min(px(0.));
        editor.set_scroll_offset(offset, cx);
    }
}

fn read(path: &Path) -> io::Result<Read> {
    let metadata = fs::metadata(path)?;
    if metadata.len() > LARGEST {
        return Ok(Read::Large(metadata.len()));
    }
    let bytes = fs::read(path)?;
    let modified = metadata.modified()?;
    Ok(match String::from_utf8(bytes) {
        Ok(text) if !text.contains('\0') => {
            let (text, shape) = open(&text);
            Read::Text(Text {
                text,
                shape,
                modified,
            })
        }
        _ => Read::Binary,
    })
}

fn open(text: &str) -> (String, Shape) {
    let bom = text.starts_with(BOM);
    let text = text.strip_prefix(BOM).unwrap_or(text);
    let windows = text.matches("\r\n").count();
    let windows_lines = windows > 0 && windows == text.matches('\n').count();
    (
        if windows_lines {
            text.replace("\r\n", "\n")
        } else {
            text.to_owned()
        },
        Shape { bom, windows_lines },
    )
}

fn close(text: &str, shape: Shape) -> String {
    let text = if shape.windows_lines {
        text.replace("\r\n", "\n").replace('\n', "\r\n")
    } else {
        text.to_owned()
    };
    if shape.bom {
        format!("{BOM}{text}")
    } else {
        text
    }
}

impl FileTab {
    pub fn new(
        hub: Entity<Hub>,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self {
            hub,
            body: Body::Waiting,
            unsaved: false,
            preview: matches!(extension(&path).as_str(), "md" | "markdown" | "mdx"),
            changed_outside: false,
            going_to: None,
            focus: cx.focus_handle(),
            path,
            _working: None,
        };
        this.load(window, cx);
        this
    }

    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if IMAGES.contains(&extension(&self.path).as_str()) {
            self.body = Body::Image;
            return;
        }
        let path = self.path.clone();
        let reading = cx.background_spawn(async move { read(&path) });
        self._working = Some(cx.spawn_in(window, async move |this, cx| {
            let read = reading.await;
            this.update_in(cx, |this, window, cx| {
                this.unsaved = false;
                this.changed_outside = false;
                this.body = match read {
                    Ok(Read::Text(text)) => this.edit(text, window, cx),
                    Ok(Read::Binary) => Body::Other(
                        "This is not a text file",
                        "Open it with its usual app instead.".to_owned(),
                    ),
                    Ok(Read::Large(size)) => Body::Other(
                        "This file is too large to edit here",
                        format!("It is {} MB.", size / 1024 / 1024),
                    ),
                    Err(error) => Body::Other("This file could not be read", error.to_string()),
                };
                if this.focus.is_focused(window) {
                    this.focus(window, cx);
                }
                cx.emit(FileEvent::Changed);
                cx.notify();
            })
            .ok();
        }));
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        match &self.body {
            Body::Text { editor, .. } if !self.preview => {
                editor.update(cx, |editor, cx| editor.focus(window, cx));
            }
            _ => window.focus(&self.focus, cx),
        }
    }

    pub fn go_to(&mut self, line: u32, column: u32, window: &mut Window, cx: &mut Context<Self>) {
        self.going_to = Some((line, column));
        self.preview = false;
        self.focus(window, cx);
        cx.notify();
    }

    fn arrive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Body::Text { editor, .. } = &self.body else {
            return;
        };
        let Some((line, column)) = self.going_to.take() else {
            return;
        };
        let editor = editor.clone();
        editor.update(cx, |editor, cx| {
            let position = Position::new(line.saturating_sub(1), column.saturating_sub(1));
            editor.unfold_at(position, cx);
            let offset = editor.text().position_to_offset(&position);
            editor.set_selected_range(offset..offset, cx);
        });
        window.on_next_frame(move |window, _| {
            window.on_next_frame(move |_, cx| editor.update(cx, centre_cursor));
        });
    }

    fn edit(&self, text: Text, window: &mut Window, cx: &mut Context<Self>) -> Body {
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language(extension(&self.path))
                .line_number(true)
                .searchable(true)
                .soft_wrap(false)
                .default_value(text.text)
        });
        Body::Text {
            _changes: cx.subscribe(&editor, |this, _, event, cx| {
                if matches!(event, InputEvent::Change) && !this.unsaved {
                    this.unsaved = true;
                    cx.emit(FileEvent::Changed);
                    cx.notify();
                }
            }),
            editor,
            shape: text.shape,
            modified: text.modified,
        }
    }

    pub fn show(&mut self, shown: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Body::Text { modified, .. } = &self.body
            && shown
            && fs::metadata(&self.path)
                .and_then(|metadata| metadata.modified())
                .is_ok_and(|now| now != *modified)
        {
            if self.unsaved {
                self.changed_outside = true;
                cx.notify();
            } else {
                self.load(window, cx);
            }
        }
    }

    pub fn save(&mut self, cx: &mut Context<Self>) {
        if self.unsaved {
            self.write(false, cx);
        }
    }

    fn write(&mut self, replace: bool, cx: &mut Context<Self>) {
        let Body::Text {
            editor,
            shape,
            modified,
            ..
        } = &self.body
        else {
            return;
        };
        let text = close(&editor.read(cx).value(), *shape);
        let (path, known) = (self.path.clone(), *modified);
        self.unsaved = false;
        let writing = cx.background_spawn(async move {
            let current = fs::metadata(&path).and_then(|metadata| metadata.modified());
            if !replace && current.is_ok_and(|current| current != known) {
                return Ok(None);
            }
            fs::write(&path, text)?;
            fs::metadata(&path)?.modified().map(Some)
        });
        self._working = Some(cx.spawn(async move |this, cx| {
            let written = writing.await;
            this.update(cx, |this, cx| {
                match written {
                    Ok(Some(now)) => {
                        if let Body::Text { modified, .. } = &mut this.body {
                            *modified = now;
                        }
                        this.changed_outside = false;
                        let name = files::name(&this.path);
                        this.hub
                            .update(cx, |hub, cx| hub.say(format!("Saved {name}"), cx));
                    }
                    Ok(None) => {
                        this.unsaved = true;
                        this.changed_outside = true;
                    }
                    Err(error) => {
                        this.unsaved = true;
                        this.hub
                            .update(cx, |hub, cx| hub.fail(format!("Not saved: {error}"), cx));
                    }
                }
                cx.emit(FileEvent::Changed);
                cx.notify();
            })
            .ok();
        }));
        cx.emit(FileEvent::Changed);
        cx.notify();
    }
}

fn extension(path: &Path) -> String {
    path.extension()
        .map(|end| end.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

impl Render for FileTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.going_to.is_some()
            && let Body::Text { editor, .. } = &self.body
        {
            if editor.read(cx).line_height().is_some() {
                cx.defer_in(window, Self::arrive);
            } else {
                window.request_animation_frame();
            }
        }
        let ink = ink(cx);
        let markdown = matches!(extension(&self.path).as_str(), "md" | "markdown" | "mdx");
        let (reveal, usual) = (self.path.clone(), self.path.clone());
        v_flex()
            .track_focus(&self.focus)
            .size_full()
            .child(
                h_flex()
                    .h(px(38.))
                    .flex_shrink_0()
                    .px_3()
                    .gap_1()
                    .border_b_1()
                    .border_color(ink.outline)
                    .text_size(px(12.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(ink.muted)
                            .child(self.hub.read(cx).short(&self.path)),
                    )
                    .when(self.unsaved, |this| {
                        this.child(
                            Button::new("save-file")
                                .xsmall()
                                .primary()
                                .label("Save")
                                .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                        )
                    })
                    .when(markdown, |this| {
                        this.child(
                            tool(
                                "preview",
                                if self.preview {
                                    IconName::Code
                                } else {
                                    IconName::Eye
                                },
                                if self.preview { "Edit" } else { "Preview" },
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.preview = !this.preview;
                                cx.notify();
                            })),
                        )
                    })
                    .child(
                        tool("reveal", IconName::FolderOpen, "Show in Explorer")
                            .on_click(move |_, _, cx| cx.reveal_path(&reveal)),
                    )
                    .child(
                        tool(
                            "usual-app",
                            IconName::ExternalLink,
                            "Open with its usual app",
                        )
                        .on_click(move |_, _, cx| cx.open_with_system(&usual)),
                    ),
            )
            .when(self.changed_outside, |this| {
                this.child(
                    h_flex()
                        .px_4()
                        .py_2()
                        .gap_2()
                        .bg(ink.raised)
                        .text_size(px(12.5))
                        .child(icon(IconName::TriangleAlert, 13.).text_color(ink.warning))
                        .child(
                            div()
                                .flex_1()
                                .child("Something else changed this file since you opened it"),
                        )
                        .child(
                            Button::new("theirs")
                                .xsmall()
                                .label("Load the new version")
                                .on_click(cx.listener(|this, _, window, cx| this.load(window, cx))),
                        )
                        .child(
                            Button::new("mine")
                                .xsmall()
                                .danger()
                                .label("Save mine over it")
                                .on_click(cx.listener(|this, _, _, cx| this.write(true, cx))),
                        ),
                )
            })
            .map(|this| match &self.body {
                Body::Waiting => this,
                Body::Image => this.child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .p_6()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            img(self.path.clone())
                                .max_w_full()
                                .max_h_full()
                                .object_fit(ObjectFit::ScaleDown),
                        ),
                ),
                Body::Other(title, detail) => {
                    this.child(empty(IconName::File, *title, detail.clone(), None, cx))
                }
                Body::Text { editor, .. } if self.preview => {
                    let hub = self.hub.clone();
                    let folder = self.path.parent().map(Path::to_owned).unwrap_or_default();
                    let text = editor.read(cx).value();
                    let embeds_images = text.contains("data:image");
                    let images = folder.clone();
                    this.child(
                        div().id("preview").flex_1().min_h_0().child(
                            TextView::markdown("preview-text", text)
                                .when(!embeds_images, |view| {
                                    view.image_source(move |link| {
                                        if link.contains("://") {
                                            link.clone().into()
                                        } else {
                                            images.join(link.as_ref()).into()
                                        }
                                    })
                                })
                                .selectable(true)
                                .scrollable(true)
                                .on_link_click(move |link, _, _, cx| {
                                    let beside =
                                        folder.join(link.split('#').next().unwrap_or_default());
                                    let open = if !link.contains("://") && beside.is_file() {
                                        super::Open::File(beside)
                                    } else {
                                        super::Open::Web(link.to_string())
                                    };
                                    hub.update(cx, |hub, cx| hub.open(open, cx));
                                })
                                .px_8()
                                .py_6()
                                .text_size(px(14.))
                                .line_height(relative(1.6)),
                        ),
                    )
                }
                Body::Text { editor, .. } => this.child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .font_family(MONO_FONT)
                        .text_size(px(13.))
                        .child(Editor::new(editor).appearance(false).h(relative(1.))),
                ),
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::TestAppContext;
    use std::prelude::v1::test;

    #[test]
    fn a_file_keeps_its_line_endings_and_its_mark() {
        for text in [
            "one\r\ntwo\r\n",
            "one\ntwo\n",
            "one\r\ntwo\nthree",
            "\u{feff}one\r\ntwo",
            "",
        ] {
            let (shown, shape) = open(text);
            assert_eq!(close(&shown, shape), text);
        }
        assert_eq!(open("a\r\nb").0, "a\nb");
    }

    #[gpui_kit::test]
    fn a_file_opens_at_a_line_and_column(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let folder = std::env::temp_dir().join(format!("lattice-position-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("a.txt");
        fs::write(&path, "one\ntwo\nthree\n".repeat(200)).unwrap();
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(Default::default(), cx);
        });
        let paths = super::super::Paths {
            home: folder.clone(),
            beacon: folder.join("beacon"),
            data: folder.clone(),
            settings: folder.join("settings.json"),
            state: folder.join("state.json"),
        };
        let mut file = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let hub = cx.new(|cx| {
                Hub::new(
                    paths,
                    Default::default(),
                    Default::default(),
                    false,
                    false,
                    cx,
                )
            });
            let view = cx.new(|cx| FileTab::new(hub, path.clone(), window, cx));
            file = Some(view.clone());
            gpui_kit::component::Root::new(view, window, cx)
        });
        let file = file.unwrap();
        cx.update(|window, cx| file.update(cx, |file, cx| file.go_to(302, 3, window, cx)));
        cx.run_until_parked();
        file.read_with(cx, |file, cx| {
            let Body::Text { editor, .. } = &file.body else {
                panic!("the file was not read");
            };
            assert_eq!(editor.read(cx).cursor_position(), Position::new(301, 2));
        });
        cx.update(|window, _| window.remove_window());
        cx.run_until_parked();
        fs::remove_dir_all(folder).ok();
    }
}
