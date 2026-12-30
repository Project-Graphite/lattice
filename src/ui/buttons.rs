use gpui_kit::component::button::{self, ButtonVariant};
use gpui_kit::component::{Disableable, Icon, Selectable, Sizable, Size};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

pub use gpui_kit::component::button::ButtonVariants;

#[derive(IntoElement)]
pub struct Button {
    drawn: button::Button,
    is_disabled: bool,
    is_loading: bool,
}

impl Button {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            drawn: button::Button::new(id),
            is_disabled: false,
            is_loading: false,
        }
    }

    fn with(self, change: impl FnOnce(button::Button) -> button::Button) -> Self {
        Self {
            drawn: change(self.drawn),
            ..self
        }
    }

    pub fn label(self, label: impl Into<SharedString>) -> Self {
        self.with(|drawn| drawn.label(label))
    }

    pub fn icon(self, icon: impl Into<Icon>) -> Self {
        self.with(|drawn| drawn.icon(icon.into()))
    }

    pub fn tooltip(self, tip: impl Into<SharedString>) -> Self {
        self.with(|drawn| drawn.tooltip(tip))
    }

    pub fn accessibility_label(self, name: impl Into<SharedString>) -> Self {
        self.with(|drawn| drawn.accessibility_label(name))
    }

    pub fn outline(self) -> Self {
        self.with(button::Button::outline)
    }

    pub fn dropdown_caret(self, has_caret: bool) -> Self {
        self.with(|drawn| drawn.dropdown_caret(has_caret))
    }

    pub fn tab_stop(self, is_stop: bool) -> Self {
        self.with(|drawn| drawn.tab_stop(is_stop))
    }

    pub fn track_focus(self, focus: &FocusHandle) -> Self {
        self.with(|drawn| drawn.track_focus(focus))
    }

    pub fn loading(self, is_loading: bool) -> Self {
        Self {
            is_loading,
            ..self.with(|drawn| drawn.loading(is_loading))
        }
    }

    pub fn on_click(self, act: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.with(|drawn| drawn.on_click(act))
    }
}

impl Disableable for Button {
    fn disabled(self, is_disabled: bool) -> Self {
        Self {
            is_disabled,
            ..self.with(|drawn| drawn.disabled(is_disabled))
        }
    }
}

impl Selectable for Button {
    fn selected(self, is_selected: bool) -> Self {
        self.with(|drawn| drawn.selected(is_selected))
    }

    fn is_selected(&self) -> bool {
        self.drawn.is_selected()
    }

    fn open(self, is_open: bool) -> Self {
        self.with(|drawn| drawn.open(is_open))
    }

    fn is_open(&self) -> bool {
        self.drawn.is_open()
    }
}

impl Sizable for Button {
    fn with_size(self, size: impl Into<Size>) -> Self {
        self.with(|drawn| drawn.with_size(size))
    }
}

impl ButtonVariants for Button {
    fn with_variant(self, variant: ButtonVariant) -> Self {
        self.with(|drawn| drawn.with_variant(variant))
    }
}

impl Styled for Button {
    fn style(&mut self) -> &mut StyleRefinement {
        self.drawn.style()
    }
}

impl ParentElement for Button {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.drawn.extend(elements);
    }
}

impl InteractiveElement for Button {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.drawn.interactivity()
    }
}

impl RenderOnce for Button {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let is_live = !self.is_disabled && !self.is_loading;
        self.drawn.when(is_live, Styled::cursor_pointer)
    }
}
