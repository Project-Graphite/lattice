use super::{Preferences, SettingsExt};
use crate::settings::{Settings, TerminalCursor};
use crate::theme::{self, corner, ink, mono};
use crate::ui::controls::pictured;
use crate::ui::parts::{HubExt, one_line, quiet};
use crate::ui::{setting, settings_row, settings_section};
use gpui_kit::component::{ActiveTheme, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

const CODE_FONTS: [&str; 16] = [
    "Cascadia Mono",
    "Cascadia Code",
    "JetBrains Mono",
    "Fira Code",
    "IBM Plex Mono",
    "Source Code Pro",
    "Geist Mono",
    "Commit Mono",
    "Iosevka",
    "Hack",
    "Consolas",
    "Lucida Console",
    "Ubuntu Mono",
    "Noto Sans Mono",
    "DejaVu Sans Mono",
    "Liberation Mono",
];

pub(super) fn code_fonts(cx: &App) -> Vec<SharedString> {
    let installed = cx.text_system().all_font_names();
    let usual = SharedString::from(theme::MONO_FONT);
    let others = CODE_FONTS
        .into_iter()
        .filter(|font| usual != *font && installed.iter().any(|known| known == font));
    std::iter::once(usual.clone())
        .chain(others.map(SharedString::from))
        .collect()
}

fn prompt(width: Pixels, height: Pixels, cx: &App) -> Div {
    let ink = ink(cx);
    h_flex()
        .px_3()
        .bg(ink.background)
        .font_family(mono(cx))
        .text_size(px(12.))
        .text_color(ink.muted)
        .child("git st")
        .child(
            h_flex()
                .h(px(16.))
                .items_end()
                .child(div().w(width).h(height).bg(ink.mark)),
        )
}

fn paper(text: Div, cx: &App) -> Div {
    let ink = ink(cx);
    settings_row(cx).child(
        text.w_full()
            .p_3()
            .rounded(corner(8.))
            .border_1()
            .border_color(ink.outline_strong)
            .bg(ink.surface),
    )
}

impl Preferences {
    pub(super) fn text(&self, cx: &mut Context<Self>) -> Vec<([usize; 2], Div)> {
        let settings = self.hub.read(cx).settings.clone();
        let size = settings.editor.text_size.to_string();
        vec![
            ([0, 0], self.terminal_text(&settings, cx)),
            ([1, 1], self.conversation_text(&settings, cx)),
            ([1, 2], self.code(size, cx)),
        ]
    }

    fn terminal_text(&self, settings: &Settings, cx: &mut Context<Self>) -> Div {
        let lines = [
            "git commit -m \"Ready\"",
            "[main 4f1c2ab] Ready",
            "3 files changed",
        ];
        settings_section("Terminal text", cx)
            .child(paper(
                v_flex()
                    .font_family(mono(cx))
                    .text_size(px(settings.terminal_font_size))
                    .line_height(relative(1.3 * settings.terminal_line_spacing))
                    .children(lines.map(one_line)),
                cx,
            ))
            .child(self.hub.sizes(
                "Text size",
                settings.terminal_font_size.to_string(),
                |now, by| {
                    now.terminal_font_size = (now.terminal_font_size + by as f32).clamp(8., 28.);
                },
                cx,
            ))
            .child(self.hub.sizes(
                "Line spacing",
                format!("{:.1}", settings.terminal_line_spacing),
                Settings::terminal_lines_by,
                cx,
            ))
            .child(
                setting("Cursor").below().child(pictured(
                    [
                        ("Block", TerminalCursor::Block, px(8.), px(16.)),
                        ("Bar", TerminalCursor::Bar, px(2.), px(16.)),
                        ("Underline", TerminalCursor::Underline, px(8.), px(2.)),
                    ]
                    .map(|(name, shape, width, height)| (name, shape, prompt(width, height, cx))),
                    size(px(112.), px(44.)),
                    settings.terminal_cursor,
                    cx,
                    self.hub.set(|now| &mut now.terminal_cursor),
                )),
            )
    }

    fn conversation_text(&self, settings: &Settings, cx: &mut Context<Self>) -> Div {
        settings_section("Conversation text", cx)
            .child(paper(
                div()
                    .text_size(px(settings.conversation_text_size))
                    .line_height(relative(settings.conversation_line_spacing))
                    .child(
                        "The gate opens again. The hinge was bent, so I replaced it and \
                         painted both posts to match.",
                    ),
                cx,
            ))
            .child(self.hub.sizes(
                "Message text size",
                settings.conversation_text_size.to_string(),
                Settings::conversation_text_by,
                cx,
            ))
            .child(self.hub.sizes(
                "Message line spacing",
                format!("{:.1}", settings.conversation_line_spacing),
                Settings::conversation_lines_by,
                cx,
            ))
    }

    fn code(&self, size: String, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let now = cx.theme().mono_font_family.clone();
        let is_new = !self.fonts.contains(&now);
        let fonts = self.fonts.iter().cloned().enumerate();
        settings_section("Code", cx)
            .child(
                self.hub
                    .sizes(
                        "Font size",
                        size,
                        |now, by| now.editor.text_size_by(by as f32),
                        cx,
                    )
                    .about("Used in the code editor"),
            )
            .child(
                setting("Code font").below().child(
                    h_flex().flex_wrap().gap_2().children(
                        fonts
                            .map(|(at, font)| (font, at == 0))
                            .chain(is_new.then(|| (now.clone(), false)))
                            .map(|(font, is_usual)| {
                                let on = font == now;
                                let picked = (!is_usual).then(|| font.to_string());
                                v_flex()
                                    .id(font.clone())
                                    .role(Role::RadioButton)
                                    .aria_label(font.clone())
                                    .aria_selected(on)
                                    .tab_index(0)
                                    .w(px(164.))
                                    .px_3()
                                    .py_2()
                                    .gap_0p5()
                                    .rounded(corner(8.))
                                    .border_1()
                                    .border_color(if on { ink.text } else { ink.outline_strong })
                                    .focus_visible(|style| style.border_color(ink.muted))
                                    .hover(|style| style.bg(ink.raised))
                                    .cursor_pointer()
                                    .child(
                                        div()
                                            .font_family(font.clone())
                                            .text_size(px(13.))
                                            .child("if (l1 != 0O) {}"),
                                    )
                                    .child(
                                        quiet(11.5, font, cx)
                                            .when(on, |this| this.text_color(ink.text)),
                                    )
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        let picked = picked.clone();
                                        this.hub.change_settings(|now| now.code_font = picked, cx);
                                    }))
                            }),
                    ),
                ),
            )
    }
}
