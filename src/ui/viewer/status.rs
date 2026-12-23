use super::format::{Encoding, Indent};
use super::text::{self, Code};
use super::{Body, FileTab};
use crate::theme::ink;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::{DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_kit::component::{Sizable, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

const LANGUAGES: [(&str, &str); 26] = [
    ("text", "Plain text"),
    ("bash", "Shell script"),
    ("c", "C"),
    ("cpp", "C++"),
    ("csharp", "C#"),
    ("cmake", "CMake"),
    ("css", "CSS"),
    ("diff", "Diff"),
    ("go", "Go"),
    ("html", "HTML and XML"),
    ("java", "Java"),
    ("javascript", "JavaScript"),
    ("json", "JSON"),
    ("kotlin", "Kotlin"),
    ("lua", "Lua"),
    ("make", "Makefile"),
    ("markdown", "Markdown"),
    ("php", "PHP"),
    ("python", "Python"),
    ("ruby", "Ruby"),
    ("rust", "Rust"),
    ("toml", "TOML"),
    ("tsx", "TSX"),
    ("typescript", "TypeScript"),
    ("yaml", "YAML"),
    ("powershell", "PowerShell"),
];

fn language_name(language: &str) -> &'static str {
    match language {
        "dockerfile" => "Dockerfile",
        "ini" => "Settings file",
        language => LANGUAGES
            .iter()
            .find(|(id, _)| *id == language)
            .map_or("Plain text", |(_, name)| name),
    }
}

fn item(
    this: &WeakEntity<FileTab>,
    label: impl Into<SharedString>,
    checked: bool,
    act: impl Fn(&mut FileTab, &mut Window, &mut Context<FileTab>) + 'static,
) -> PopupMenuItem {
    let this = this.clone();
    PopupMenuItem::new(label)
        .checked(checked)
        .on_click(move |_, window, cx| {
            this.update(cx, |this, cx| act(this, window, cx)).ok();
        })
}

fn chip(id: &'static str, label: impl Into<SharedString>, tip: &'static str) -> Button {
    Button::new(id).ghost().xsmall().label(label).tooltip(tip)
}

impl FileTab {
    fn set_indent(&mut self, indent: Indent, cx: &mut Context<Self>) {
        if let Some(code) = self.code_mut() {
            code.indent = indent;
            text::set_indent(&code.editor.clone(), indent, cx);
            cx.notify();
        }
    }

    fn set_language(&mut self, language: &'static str, cx: &mut Context<Self>) {
        if let Some(code) = self.code_mut() {
            code.language = language;
            code.editor
                .update(cx, |editor, cx| editor.set_highlighter(language, cx));
            self.colour_brackets(cx);
            cx.notify();
        }
    }

    fn position(&self, code: &Code, cx: &App) -> String {
        let editor = code.editor.read(cx);
        let at = editor.cursor_position();
        let mut text = format!("Ln {}, Col {}", at.line + 1, at.character + 1);
        let selections = editor.selections();
        let chosen: usize = selections
            .iter()
            .map(|(range, _)| editor.text().slice(range.clone()).len_chars())
            .sum();
        if selections.len() > 1 {
            text = format!("{} cursors", selections.len());
        }
        if chosen > 0 {
            text = format!("{text} ({chosen} selected)");
        }
        text
    }

    pub(super) fn status(&self, cx: &mut Context<Self>) -> Option<Div> {
        let Body::Text(code) = &self.body else {
            return None;
        };
        let ink = ink(cx);
        let this = cx.entity().downgrade();
        let (indent, shape, language) = (code.indent, code.shape, code.language);
        let endings = if shape.windows_lines { "CRLF" } else { "LF" };
        let indents = this.clone();
        let encodings = this.clone();
        let lines = this.clone();
        let languages = this.clone();
        let (place, notes) = code.help.update(cx, |help, cx| help.status(cx));
        Some(
            h_flex()
                .h(px(26.))
                .flex_shrink_0()
                .px_2()
                .gap_1()
                .justify_end()
                .border_t_1()
                .border_color(ink.outline)
                .text_size(px(11.5))
                .text_color(ink.muted)
                .child(place)
                .children(notes)
                .child(
                    chip("status-position", self.position(code, cx), "Go to line")
                        .on_click(cx.listener(|this, _, window, cx| this.open_go_to(window, cx))),
                )
                .child(
                    chip("status-indent", indent.name(), "Indentation").dropdown_menu_with_anchor(
                        Anchor::BottomRight,
                        move |menu: PopupMenu, _, _| {
                            let mut menu = menu;
                            for tabs in [false, true] {
                                for width in [2, 4, 8] {
                                    let next = Indent { tabs, width };
                                    menu = menu.item(item(
                                        &indents,
                                        next.name(),
                                        next == indent,
                                        move |this, _, cx| this.set_indent(next, cx),
                                    ));
                                }
                            }
                            menu
                        },
                    ),
                )
                .child(
                    chip("status-encoding", shape.encoding.name(), "Encoding")
                        .dropdown_menu_with_anchor(Anchor::BottomRight, move |menu, _, _| {
                            let mut menu: PopupMenu = menu;
                            for encoding in Encoding::ALL {
                                menu = menu.item(item(
                                    &encodings,
                                    format!("Save as {}", encoding.name()),
                                    encoding == shape.encoding,
                                    move |this, _, cx| {
                                        let mut next = shape;
                                        next.encoding = encoding;
                                        this.convert(next, cx);
                                    },
                                ));
                            }
                            menu = menu.separator();
                            for encoding in Encoding::ALL {
                                menu = menu.item(item(
                                    &encodings,
                                    format!("Read again as {}", encoding.name()),
                                    false,
                                    move |this, window, cx| this.reopen_as(encoding, window, cx),
                                ));
                            }
                            menu
                        }),
                )
                .child(
                    chip("status-endings", endings, "Line endings").dropdown_menu_with_anchor(
                        Anchor::BottomRight,
                        move |menu: PopupMenu, _, _| {
                            let mut menu = menu;
                            for (label, windows) in [("LF (Unix)", false), ("CRLF (Windows)", true)]
                            {
                                menu = menu.item(item(
                                    &lines,
                                    label,
                                    windows == shape.windows_lines,
                                    move |this, _, cx| {
                                        let mut next = shape;
                                        next.windows_lines = windows;
                                        this.convert(next, cx);
                                    },
                                ));
                            }
                            menu
                        },
                    ),
                )
                .child(
                    chip("status-language", language_name(language), "Language")
                        .dropdown_menu_with_anchor(Anchor::BottomRight, move |menu, _, _| {
                            let mut menu: PopupMenu = menu.max_h(px(360.)).scrollable(true);
                            for (id, name) in LANGUAGES {
                                menu = menu.item(item(
                                    &languages,
                                    name,
                                    id == language,
                                    move |this, _, cx| this.set_language(id, cx),
                                ));
                            }
                            menu
                        }),
                )
                .when(!code.editor.read(cx).is_editable(), |this| {
                    this.child("Read only")
                }),
        )
    }
}
