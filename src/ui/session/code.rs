use super::diagram::{MERMAID, near};
use super::entries::copies_code;
use super::{SessionEvent, SessionTab};
use crate::theme::corner;
use crate::ui::request_body::CODE_LINE;
use crate::ui::tool;
use gpui_kit::assets::IconName;
use gpui_kit::base::text::CodeBlock;
use gpui_kit::component::button::Button;
use gpui_kit::component::{ActiveTheme, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

const LINES_KEPT: f32 = 12.5;
const TOOL: Pixels = px(20.);
const BESIDE_CODE: Pixels = px(16.);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Shape {
    Unwrapped,
    Folded,
}

fn is_command(language: Option<&str>) -> bool {
    language.is_some_and(|known| {
        matches!(
            known.to_ascii_lowercase().as_str(),
            "bash"
                | "bat"
                | "cmd"
                | "fish"
                | "powershell"
                | "ps1"
                | "pwsh"
                | "sh"
                | "shell"
                | "zsh"
        )
    })
}

impl SessionTab {
    fn is_shaped(&self, key: &str, shape: Shape) -> bool {
        let shapes = self.unfolded.shapes.get(key);
        shapes.is_some_and(|shapes| shapes.contains(&shape))
    }

    pub(super) fn code_style(&self, key: &str) -> StyleRefinement {
        let is_folded = self.is_shaped(key, Shape::Folded);
        let tools = if is_folded { TOOL * 2. } else { TOOL };
        let mut style = StyleRefinement::default()
            .text_size(self.small())
            .pr(BESIDE_CODE + tools);
        if self.is_shaped(key, Shape::Unwrapped) {
            style = style.whitespace_nowrap().pt(BESIDE_CODE + TOOL);
            style.overflow.x = Some(Overflow::Scroll);
        }
        if is_folded {
            style = style.max_h(self.small() * (CODE_LINE * LINES_KEPT));
            style.overflow.y = Some(Overflow::Hidden);
        }
        style
    }

    fn reshape(&mut self, key: &str, at: usize, shape: Shape, cx: &mut Context<Self>) {
        let shapes = self.unfolded.shapes.entry(key.to_owned()).or_default();
        if !shapes.remove(&shape) {
            shapes.insert(shape);
        }
        self.list.pause_following_tail();
        self.list.remeasure_items(at..at + 1);
        cx.notify();
    }

    pub(super) fn code_tools(
        &self,
        key: String,
        at: usize,
        draws: bool,
        cx: &Context<Self>,
    ) -> impl Fn(&CodeBlock, &mut Window, &mut App) -> Div + use<> {
        let this = cx.weak_entity();
        let is_unwrapped = self.is_shaped(&key, Shape::Unwrapped);
        let is_folded = self.is_shaped(&key, Shape::Folded);
        move |block, window, cx| {
            let code = block.code();
            let is_drawn =
                draws && block.lang().as_deref() == Some(MERMAID) && near(&this, &code, window, cx);
            let is_long = code.lines().count() > LINES_KEPT as usize;
            let is_wide = code.lines().any(|line| line.chars().count() > 90);
            let shapes = |button: Button, shape: Shape| {
                let (this, key) = (this.clone(), key.clone());
                button.on_click(move |_, _, cx| {
                    this.update(cx, |this, cx| this.reshape(&key, at, shape, cx))
                        .ok();
                })
            };
            let fold = is_long.then(|| {
                let (glyph, tip) = match is_folded {
                    true => (IconName::UnfoldVertical, "Show all code"),
                    false => (IconName::FoldVertical, "Fold long code"),
                };
                shapes(tool("fold-code", glyph, tip), Shape::Folded)
            });
            let (always, on_hover) = match is_folded {
                true => (fold, None),
                false => (None, fold),
            };
            let on_hover = h_flex()
                .absolute()
                .top_0()
                .right_full()
                .rounded(corner(6.))
                .bg(cx.theme().muted)
                .invisible()
                .group_hover("said", |style| style.visible())
                .when(is_command(block.lang().as_deref()), |tools| {
                    let (this, code) = (this.clone(), code.clone());
                    tools.child(
                        tool(
                            "insert-code",
                            IconName::SquareTerminal,
                            "Put this in a terminal, without running it",
                        )
                        .on_click(move |_, _, cx| {
                            this.update(cx, |_, cx| cx.emit(SessionEvent::Insert(code.clone())))
                                .ok();
                        }),
                    )
                })
                .when(is_wide, |tools| {
                    let tip = match is_unwrapped {
                        true => "Wrap long lines",
                        false => "Keep long lines on one line",
                    };
                    let wrap = tool("wrap-code", IconName::TextWrap, tip);
                    tools.child(shapes(wrap, Shape::Unwrapped))
                })
                .children(on_hover)
                .when(is_drawn, |tools| {
                    let (this, code) = (this.clone(), code.clone());
                    tools.child(
                        tool("show-picture", IconName::Image, "Show the picture").on_click(
                            move |_, _, cx| {
                                this.update(cx, |this, cx| this.turn_diagram(&code, at, true, cx))
                                    .ok();
                            },
                        ),
                    )
                });
            h_flex()
                .relative()
                .child(on_hover)
                .children(always)
                .child(copies_code(code.to_string()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::session::tests::Told;
    use gpui_kit::TestAppContext;
    use std::prelude::v1::test;

    #[test]
    fn only_a_command_is_offered_to_a_terminal() {
        assert!(is_command(Some("PowerShell")) && is_command(Some("sh")));
        assert!(!is_command(Some("rust")) && !is_command(None));
    }

    #[gpui_kit::test]
    fn long_code_is_folded_and_wide_code_kept_on_its_lines(cx: &mut TestAppContext) {
        let mut told = Told::new("code", cx);
        let hub = told.hub.clone();
        let tab = told.cx.update(|window, cx| {
            cx.new(|cx| SessionTab::past(hub.clone(), "gate".to_owned(), window, cx))
        });
        told.show(&tab);
        told.cx
            .update(|window, cx| tab.update(cx, |tab, cx| tab.show(true, window, cx)));
        told.until(|cx| tab.read_with(cx, |tab, _| tab.said().entries.len() == 121));
        tab.update(told.cx, |tab, cx| {
            let look = |tab: &SessionTab| {
                let style = tab.code_style("#1");
                (style.max_size.height.is_some(), style.overflow.x)
            };
            assert_eq!(look(tab), (false, None));
            tab.reshape("#1", 1, Shape::Folded, cx);
            tab.reshape("#1", 1, Shape::Unwrapped, cx);
            assert_eq!(look(tab), (true, Some(Overflow::Scroll)));
            tab.reshape("#1", 1, Shape::Folded, cx);
            assert_eq!(look(tab), (false, Some(Overflow::Scroll)));
            assert!(tab.code_style("#2").overflow.x.is_none());
        });
        drop((tab, hub));
        told.end();
    }

    #[gpui_kit::test]
    fn code_ends_before_the_buttons_that_always_show(cx: &mut TestAppContext) {
        let told = Told::new("code-room", cx);
        let hub = told.hub.clone();
        let tab = told
            .cx
            .update(|window, cx| cx.new(|cx| SessionTab::past(hub, "gate".to_owned(), window, cx)));
        tab.update(told.cx, |tab, cx| {
            let room = |tab: &SessionTab| {
                let padding = tab.code_style("#1").padding;
                (padding.right, padding.top)
            };
            let one = BESIDE_CODE + TOOL;
            assert_eq!(room(tab), (Some(one.into()), None));
            tab.reshape("#1", 0, Shape::Folded, cx);
            assert_eq!(room(tab), (Some((one + TOOL).into()), None));
            tab.reshape("#1", 0, Shape::Folded, cx);
            tab.reshape("#1", 0, Shape::Unwrapped, cx);
            assert_eq!(room(tab), (Some(one.into()), Some(one.into())));
        });
        drop(tab);
        told.end();
    }
}
