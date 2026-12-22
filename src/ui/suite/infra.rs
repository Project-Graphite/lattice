use super::confirm::Loss;
use super::{SuitePage, action, chip};
use crate::devsuite::{Action, Dependency};
use crate::theme::{Ink, ink};
use crate::ui::{Open, heading, icon, row, tool};
use gpui_kit::assets::IconName;
use gpui_kit::component::{Disableable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

impl SuitePage {
    fn piece(&self, piece: &Dependency, ink: &Ink, cx: &mut Context<Self>) -> Stateful<Div> {
        let name = piece.name.clone();
        let busy = self.panel.read(cx).working(&name);
        let button = |id: &str, glyph, tip, verb: Action, cx: &mut Context<Self>| {
            let name = name.clone();
            tool(SharedString::from(format!("{id}-{name}")), glyph, tip)
                .on_click(cx.listener(move |this, _, _, cx| this.act(verb, vec![name.clone()], cx)))
        };
        let (logs, native, lost) = (name.clone(), piece.logs, name.clone());
        row(SharedString::from(format!("piece-{name}")), false, cx)
            .h(px(38.))
            .rounded(px(8.))
            .child(
                icon(
                    if piece.up {
                        IconName::Check
                    } else {
                        IconName::Unplug
                    },
                    13.,
                )
                .text_color(if piece.up { ink.positive } else { ink.faint }),
            )
            .child(div().w(px(190.)).flex_shrink_0().child(name.clone()))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(11.5))
                    .text_color(ink.muted)
                    .child(piece.address.clone().unwrap_or_default()),
            )
            .child(chip(piece.mode.clone(), ink.muted, ink))
            .when(piece.mode != "off", |this| {
                this.child(
                    h_flex()
                        .w(px(120.))
                        .flex_shrink_0()
                        .justify_end()
                        .map(|this| {
                            if busy {
                                this.text_size(px(11.5))
                                    .text_color(ink.muted)
                                    .child("Working")
                            } else if piece.up {
                                this.child(button(
                                    "down",
                                    IconName::CircleStop,
                                    "Stop",
                                    Action::InfraDown,
                                    cx,
                                ))
                            } else {
                                this.child(button(
                                    "up",
                                    IconName::Play,
                                    "Start",
                                    Action::InfraUp,
                                    cx,
                                ))
                            }
                        })
                        .child(
                            tool(
                                SharedString::from(format!("logs-{name}")),
                                IconName::ScrollText,
                                "Show its log",
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    if native {
                                        this.open(Open::ServiceLog(logs.clone()), cx);
                                    } else {
                                        this.run(
                                            "dev.ps1",
                                            vec!["infra-logs".to_owned(), logs.clone()],
                                            cx,
                                        );
                                    }
                                },
                            )),
                        )
                        .child(
                            tool(
                                SharedString::from(format!("reset-{name}")),
                                IconName::Trash,
                                "Reset: delete its data",
                            )
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.confirm_loss(Loss::Piece(lost.clone()), window, cx);
                                },
                            )),
                        ),
                )
            })
    }

    pub(super) fn infra_section(&mut self, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let suite = self.panel.read(cx).suite.clone();
        if suite.infra.is_empty() {
            return v_flex().text_size(px(12.5)).text_color(ink.muted).child(
                "Start the console to see the databases and other things the services depend on.",
            );
        }
        let local = suite
            .infra
            .iter()
            .filter(|piece| piece.mode != "off")
            .map(|piece| piece.name.clone())
            .collect::<Vec<_>>();
        let pieces = suite
            .infra
            .iter()
            .map(|piece| self.piece(piece, &ink, cx))
            .collect::<Vec<_>>();
        v_flex()
            .gap_1()
            .child(
                h_flex()
                    .gap_2()
                    .child(heading("Dependencies", cx).flex_1().px_3())
                    .child(
                        action("infra-all-up", "Start all", IconName::Play).on_click(
                            cx.listener(|this, _, _, cx| this.everything(Action::InfraUp, cx)),
                        ),
                    )
                    .child(
                        action("infra-all-down", "Stop all", IconName::CircleStop).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.everything(Action::InfraDown, cx);
                            }),
                        ),
                    )
                    .child(
                        action("infra-all-reset", "Reset all", IconName::Trash)
                            .disabled(local.is_empty())
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.confirm_loss(Loss::Everything(local.clone()), window, cx);
                            })),
                    ),
            )
            .children(pieces)
            .when(suite.can("db-migrate") || suite.can("db-reset"), |this| {
                this.child(heading("Database", cx).px_3().pt_4().pb_1())
                    .child(
                        h_flex()
                            .px_3()
                            .gap_2()
                            .flex_wrap()
                            .when(suite.can("db-migrate"), |this| {
                                this.child(
                                    action(
                                        "migrate",
                                        "Apply migrations",
                                        IconName::ArrowDownToLine,
                                    )
                                    .on_click(cx.listener(
                                        |this, _, _, cx| {
                                            this.everything(Action::DbMigrate, cx);
                                        },
                                    )),
                                )
                                .child(
                                    action("studio", "Browse the database", IconName::Table)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.run("dev.ps1", vec!["db-studio".to_owned()], cx);
                                        })),
                                )
                            })
                            .when(suite.can("db-reset"), |this| {
                                this.child(
                                    action("db-reset", "Reset the database", IconName::Trash)
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.confirm_loss(Loss::Database, window, cx);
                                        })),
                                )
                            }),
                    )
            })
    }
}
