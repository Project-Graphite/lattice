use super::safety::Stamp;
use super::status::item;
use super::{By, FileTab};
use crate::settings::Autosave;
use crate::theme::ink;
use crate::ui::floating::DropdownMenu;
use crate::ui::icon;
use crate::ui::parts::small_button;
use crate::ui::workspace::{Save, SaveAll};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::component::{Sizable, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::fs;

#[derive(Clone, Debug, PartialEq)]
pub enum Saving {
    Saved,
    Unsaved,
    Busy,
    Gone,
    Changed,
    Failed(SharedString),
}

impl Saving {
    fn label(&self) -> SharedString {
        match self {
            Self::Saved => "Saved".into(),
            Self::Unsaved => "Unsaved".into(),
            Self::Busy => "Saving".into(),
            Self::Gone => "Deleted on disk".into(),
            Self::Changed => "Changed on disk".into(),
            Self::Failed(problem) => format!("Not saved: {problem}").into(),
        }
    }

    fn glyph(&self) -> IconName {
        match self {
            Self::Saved => IconName::Check,
            Self::Unsaved => IconName::SquarePen,
            Self::Busy => IconName::Save,
            Self::Gone | Self::Changed | Self::Failed(_) => IconName::TriangleAlert,
        }
    }

    fn is_trouble(&self) -> bool {
        matches!(self, Self::Gone | Self::Changed | Self::Failed(_))
    }
}

impl FileTab {
    pub(super) fn saving(&self) -> Saving {
        let code = self.code();
        if self._formatting.is_some() || code.is_some_and(|code| code.writing) {
            Saving::Busy
        } else if self.gone {
            Saving::Gone
        } else if self.conflict.is_some() {
            Saving::Changed
        } else if let Some(problem) = code.and_then(|code| code.cannot_save.clone()) {
            Saving::Failed(problem)
        } else if self.unsaved {
            Saving::Unsaved
        } else {
            Saving::Saved
        }
    }

    pub fn is_saving(&self) -> bool {
        self.saving() == Saving::Busy
    }

    pub(super) fn offers_save(&self, cx: &App) -> bool {
        match self.saving() {
            Saving::Unsaved => self.autosave_here(cx) == Autosave::Off,
            Saving::Gone | Saving::Failed(_) => true,
            Saving::Saved | Saving::Busy | Saving::Changed => false,
        }
    }

    pub fn save_quietly(&mut self, cx: &mut Context<Self>) {
        self.format_and_write(By::Leaving, cx);
    }

    pub fn why_unsaved(&self) -> Option<SharedString> {
        let code = self.code().filter(|_| self.unsaved)?;
        Some(match self.saving() {
            Saving::Gone => "deleted on disk".into(),
            Saving::Changed => "changed on disk".into(),
            Saving::Failed(problem) => problem,
            _ => match fs::metadata(&self.path) {
                Ok(metadata) if Stamp::of(&metadata) == code.stamp => "edited since".into(),
                Ok(_) => "changed on disk".into(),
                Err(_) => "deleted on disk".into(),
            },
        })
    }

    pub(super) fn saving_view(&self, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let state = self.saving();
        let label = state.label();
        let tint = if state.is_trouble() {
            ink.warning
        } else {
            ink.muted
        };
        let row = h_flex().flex_shrink_0().gap_1();
        if self.code().is_none() {
            return row.child(div().pr_1().text_color(tint).child(label));
        }
        let is_wide = self.is_wide.get();
        let tip = if is_wide && !state.is_trouble() {
            "Autosave".into()
        } else {
            label.clone()
        };
        let this = cx.entity().downgrade();
        let autosave = self.settings(cx).autosave;
        let title = if self.is_saved_by_hand(cx) {
            "Autosave (not for this file)"
        } else {
            "Autosave"
        };
        let can_save = !matches!(state, Saving::Saved | Saving::Busy | Saving::Changed);
        row.when(self.offers_save(cx), |row| {
            row.child(
                small_button("save-file", "Save")
                    .primary()
                    .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
            )
        })
        .child(
            Button::new("saving")
                .debug_selector(|| "saving".to_owned())
                .ghost()
                .xsmall()
                .tooltip(tip)
                .accessibility_label(label.clone())
                .dropdown_caret(true)
                .map(|button| {
                    if is_wide {
                        button.child(
                            div()
                                .max_w(px(240.))
                                .truncate()
                                .text_color(tint)
                                .child(label),
                        )
                    } else {
                        button.child(icon(state.glyph(), 13.).text_color(tint))
                    }
                })
                .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                    let menu = menu.min_w(px(230.)).label(title);
                    Autosave::CHOICES
                        .into_iter()
                        .fold(menu, |menu, (label, choice)| {
                            menu.item(item(
                                &this,
                                label,
                                choice == autosave,
                                move |this, _, cx| {
                                    this.change_editor(move |now| now.autosave = choice, cx);
                                },
                            ))
                        })
                        .separator()
                        .item(
                            item(&this, "Save", false, |this, _, cx| this.save(cx))
                                .action(Box::new(Save))
                                .disabled(!can_save),
                        )
                        .item(PopupMenuItem::new("Save all").action(Box::new(SaveAll)))
                }),
        )
    }
}
