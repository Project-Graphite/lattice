use super::SuitePage;
use crate::devsuite::Action;
use crate::theme::ink;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{Disableable, Sizable, WindowExt, h_flex, v_flex};
use gpui_kit::*;

#[derive(Clone, PartialEq)]
pub enum Loss {
    Piece(String),
    Everything(Vec<String>),
    Database,
}

impl Loss {
    fn word(&self) -> &str {
        match self {
            Self::Piece(name) => name,
            Self::Everything(_) => "everything",
            Self::Database => "database",
        }
    }

    fn title(&self) -> String {
        match self {
            Self::Piece(name) => format!("Reset {name}?"),
            Self::Everything(_) => "Reset every dependency?".to_owned(),
            Self::Database => "Reset the database?".to_owned(),
        }
    }

    fn told(&self) -> String {
        match self {
            Self::Piece(name) => format!(
                "All data {name} keeps on this PC is deleted, then it starts empty. This cannot be undone."
            ),
            Self::Everything(names) => format!(
                "All data kept on this PC by {} is deleted, then they start empty. This cannot be undone.",
                names.join(", ")
            ),
            Self::Database => "The server database is dropped and every migration applied again. Everything in it, such as users and documents, is lost."
                .to_owned(),
        }
    }

    fn accepts(&self, typed: &str) -> bool {
        typed.trim() == self.word()
    }
}

impl SuitePage {
    fn lose(&mut self, loss: &Loss, cx: &mut Context<Self>) {
        match loss {
            Loss::Piece(name) => self.act(Action::InfraReset, vec![name.clone()], cx),
            Loss::Everything(_) => self.everything(Action::InfraReset, cx),
            Loss::Database => self.everything(Action::DbReset, cx),
        }
    }

    pub(super) fn confirm_loss(&mut self, loss: Loss, window: &mut Window, cx: &mut Context<Self>) {
        let typed = cx.new(|cx| InputState::new(window, cx));
        let this = cx.entity();
        let field = typed.clone();
        window.open_dialog(cx, move |dialog, _, cx| {
            let ink = ink(cx);
            let ready = loss.accepts(&field.read(cx).value());
            let confirm = {
                let (this, loss, field) = (this.clone(), loss.clone(), field.clone());
                move |window: &mut Window, cx: &mut App| {
                    let ready = loss.accepts(&field.read(cx).value());
                    if ready {
                        this.update(cx, |this, cx| this.lose(&loss, cx));
                        window.close_dialog(cx);
                    }
                }
            };
            let entered = confirm.clone();
            dialog
                .title(loss.title())
                .on_ok(move |_, window, cx| {
                    entered(window, cx);
                    false
                })
                .child(
                    v_flex()
                        .gap_3()
                        .text_size(px(13.))
                        .child(loss.told())
                        .child(
                            div()
                                .text_color(ink.muted)
                                .child(format!("Type {} to go ahead.", loss.word())),
                        )
                        .child(Input::new(&field)),
                )
                .footer(
                    h_flex()
                        .w_full()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("keep")
                                .small()
                                .label("Keep the data")
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("delete")
                                .danger()
                                .small()
                                .label("Delete it")
                                .disabled(!ready)
                                .on_click(move |_, window, cx| confirm(window, cx)),
                        ),
                )
        });
        typed.update(cx, |typed, cx| typed.focus(window, cx));
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn data_is_only_deleted_when_its_name_is_typed_exactly() {
        let piece = Loss::Piece("store".to_owned());
        assert!(piece.accepts(" store "));
        assert!(!piece.accepts("Store"));
        assert!(!piece.accepts(""));
        let all = Loss::Everything(vec!["store".to_owned(), "queue".to_owned()]);
        assert!(all.told().contains("store, queue"));
        assert!(!all.accepts("store"));
        assert!(all.accepts("everything"));
    }
}
