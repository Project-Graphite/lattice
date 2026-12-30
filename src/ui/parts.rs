use super::motion::turned;
use super::{Hub, Open, dialogs, icon};
use crate::custom::Custom;
use crate::mailbox::Mailbox;
use crate::settings::Settings;
use crate::theme::{DISPLAY_FONT, Ink, corner, ink};
use crate::ui::buttons::Button;
use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ElementExt, Icon, Sizable, StyledExt, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::cell::Cell;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::rc::Rc;

pub fn on_mail<T: 'static, V: 'static>(
    mailbox: Mailbox<T>,
    cx: &mut Context<V>,
    hear: impl Fn(&mut V, VecDeque<T>, &mut Context<V>) + 'static,
) -> Task<()> {
    cx.spawn(async move |this, cx| {
        loop {
            let mail = mailbox.receive().await;
            if this.update(cx, |this, cx| hear(this, mail, cx)).is_err() {
                break;
            }
        }
    })
}

pub fn on_mail_in<T: 'static, V: 'static>(
    mailbox: Mailbox<T>,
    window: &Window,
    cx: &mut Context<V>,
    hear: impl Fn(&mut V, VecDeque<T>, &mut Window, &mut Context<V>) + 'static,
) -> Task<()> {
    cx.spawn_in(window, async move |this, cx| {
        loop {
            let mail = mailbox.receive().await;
            let heard = this.update_in(cx, |this, window, cx| hear(this, mail, window, cx));
            if heard.is_err() {
                break;
            }
        }
    })
}

pub fn after<T: 'static, V: 'static>(
    work: impl Future<Output = T> + 'static,
    cx: &Context<V>,
    then: impl FnOnce(&mut V, T, &mut Context<V>) + 'static,
) -> Task<()> {
    cx.spawn(async move |this, cx| {
        let done = work.await;
        this.update(cx, |this, cx| then(this, done, cx)).ok();
    })
}

pub fn after_in<T: 'static, V: 'static>(
    work: impl Future<Output = T> + 'static,
    window: &Window,
    cx: &Context<V>,
    then: impl FnOnce(&mut V, T, &mut Window, &mut Context<V>) + 'static,
) -> Task<()> {
    cx.spawn_in(window, async move |this, cx| {
        let done = work.await;
        this.update_in(cx, |this, window, cx| then(this, done, window, cx))
            .ok();
    })
}

pub fn follow_width<V: 'static>(
    panel: Div,
    least: Pixels,
    wide: &Rc<Cell<bool>>,
    cx: &Context<V>,
) -> Div {
    follow_size(panel, move |size| size.width >= least, wide, cx)
}

pub fn follow_size<T: Copy + PartialEq + 'static, V: 'static>(
    panel: Div,
    fits: impl Fn(Size<Pixels>) -> T + 'static,
    held: &Rc<Cell<T>>,
    cx: &Context<V>,
) -> Div {
    let (held, owner) = (held.clone(), cx.entity_id());
    panel.on_prepaint(move |bounds, _, cx| {
        let now = fits(bounds.size);
        if held.replace(now) != now {
            cx.defer(move |cx| cx.notify(owner));
        }
    })
}

pub fn spawn_then<T: 'static, R: Send + 'static>(
    cx: &mut Context<T>,
    work: impl Future<Output = R> + Send + 'static,
    then: impl FnOnce(&mut T, R, &mut Context<T>) + 'static,
) -> Task<()> {
    after(cx.background_spawn(work), cx, then)
}

pub fn spawn_then_in<T: 'static, R: Send + 'static>(
    window: &Window,
    cx: &mut Context<T>,
    work: impl Future<Output = R> + Send + 'static,
    then: impl FnOnce(&mut T, R, &mut Window, &mut Context<T>) + 'static,
) -> Task<()> {
    after_in(cx.background_spawn(work), window, cx, then)
}

pub fn ask_for_folders<T: 'static>(
    cx: &mut Context<T>,
    prompt: &'static str,
    multiple: bool,
    then: impl FnOnce(&mut T, Vec<PathBuf>, &mut Context<T>) + 'static,
) {
    let chosen = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple,
        prompt: Some(prompt.into()),
    });
    cx.spawn(async move |this, cx| {
        if let Ok(Ok(Some(folders))) = chosen.await {
            this.update(cx, |this, cx| then(this, folders, cx)).ok();
        }
    })
    .detach();
}

pub fn picks<T: 'static, V, F: Fn(&mut T, V, &mut Context<T>) + Clone + 'static>(
    cx: &Context<T>,
    pick: F,
) -> impl Fn(V, &mut App) + Clone + use<T, V, F> {
    let this = cx.weak_entity();
    move |picked, cx| {
        this.update(cx, |this, cx| pick(this, picked, cx)).ok();
    }
}

pub trait HubExt {
    fn open(&self, open: Open, cx: &mut App);
    fn say(&self, text: impl Into<SharedString>, cx: &mut App);
    fn fail(&self, text: impl Into<SharedString>, cx: &mut App);
    fn change_settings(&self, change: impl FnOnce(&mut Settings), cx: &mut App);
    fn change_custom(&self, change: impl FnOnce(&mut Custom), cx: &mut App);
}

impl HubExt for Entity<Hub> {
    fn open(&self, open: Open, cx: &mut App) {
        self.update(cx, |hub, cx| hub.open(open, cx));
    }

    fn say(&self, text: impl Into<SharedString>, cx: &mut App) {
        self.update(cx, |hub, cx| hub.say(text, cx));
    }

    fn fail(&self, text: impl Into<SharedString>, cx: &mut App) {
        self.update(cx, |hub, cx| hub.fail(text, cx));
    }

    fn change_settings(&self, change: impl FnOnce(&mut Settings), cx: &mut App) {
        self.update(cx, |hub, cx| hub.change_settings(change, cx));
    }

    fn change_custom(&self, change: impl FnOnce(&mut Custom), cx: &mut App) {
        self.update(cx, |hub, cx| hub.change_custom(change, cx));
    }
}

pub fn confirm<T: 'static>(
    this: &Entity<T>,
    title: impl Into<SharedString>,
    told: String,
    ok: impl Into<SharedString>,
    then: impl Fn(&mut T, &mut Window, &mut Context<T>) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let this = this.clone();
    dialogs::confirm(
        title,
        told,
        ok,
        move |window, cx| this.update(cx, |this, cx| then(this, window, cx)),
        window,
        cx,
    );
}

pub fn grows(menu: PopupMenu, window: &Window) -> PopupMenu {
    menu.max_h(window.viewport_size().height * 0.8)
        .scrollable(true)
}

pub fn menu_item<T: 'static>(
    this: &WeakEntity<T>,
    label: impl Into<SharedString>,
    glyph: impl Into<Icon>,
    act: impl Fn(&mut T, &mut Window, &mut Context<T>) + 'static,
) -> PopupMenuItem {
    let this = this.clone();
    PopupMenuItem::new(label)
        .icon(glyph.into().size(px(14.)).flex_shrink_0())
        .on_click(move |_, window, cx| {
            this.update(cx, |this, cx| act(this, window, cx)).ok();
        })
}

pub fn copies(label: impl Into<SharedString>, text: String) -> PopupMenuItem {
    PopupMenuItem::new(label)
        .icon(icon(IconName::Copy, 14.))
        .on_click(move |_, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
        })
}

pub fn entry<T: 'static>(
    this: &Entity<T>,
    label: impl Into<SharedString>,
    glyph: IconName,
    run: impl Fn(&mut T, &mut Window, &mut Context<T>) + 'static,
) -> PopupMenuItem {
    menu_item(&this.downgrade(), label, glyph, run)
}

pub fn afterwards<T: 'static>(
    this: &Entity<T>,
    label: &'static str,
    glyph: IconName,
    run: impl Fn(&mut T, &mut Window, &mut Context<T>) + Clone + 'static,
) -> PopupMenuItem {
    entry(this, label, glyph, move |_, window, cx| {
        let run = run.clone();
        cx.defer_in(window, |_, window, cx| cx.defer_in(window, run));
    })
}

pub fn dispatches(action: impl Action) -> impl Fn(&ClickEvent, &mut Window, &mut App) {
    move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx)
}

pub fn opens(hub: &Entity<Hub>, open: Open) -> impl Fn(&ClickEvent, &mut Window, &mut App) + use<> {
    let hub = hub.clone();
    move |_, _, cx| hub.update(cx, |hub, cx| hub.open(open.clone(), cx))
}

pub fn button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    Button::new(id).small().label(label)
}

pub fn small_button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    Button::new(id).xsmall().label(label)
}

pub fn link(id: &'static str, label: &'static str, cx: &App) -> Stateful<Div> {
    let ink = ink(cx);
    div()
        .id(id)
        .pressable(label, ink)
        .px_2()
        .rounded(corner(4.))
        .underline()
        .text_size(px(13.))
        .text_color(ink.muted)
        .hover(|style| style.text_color(ink.text))
        .child(label)
}

pub fn choice_button(id: &'static str, on: bool, cx: &App) -> Stateful<Div> {
    let ink = ink(cx);
    h_flex()
        .id(id)
        .rounded(corner(6.))
        .cursor_pointer()
        .text_color(if on { ink.text } else { ink.muted })
        .when(on, |this| this.bg(ink.overlay))
        .hover(|style| style.text_color(ink.text))
}

pub fn one_line(child: impl IntoElement) -> Div {
    div().flex_1().min_w_0().truncate().child(child)
}

pub fn tinted(size: f32, color: Hsla, child: impl IntoElement) -> Div {
    div().text_size(px(size)).text_color(color).child(child)
}

pub fn headline(size: f32, text: impl Into<SharedString>) -> Div {
    div()
        .font_family(DISPLAY_FONT)
        .font_semibold()
        .text_size(px(size))
        .child(text.into())
}

pub fn quiet(size: f32, child: impl IntoElement, cx: &App) -> Div {
    tinted(size, ink(cx).muted, child)
}

pub fn chip(text: impl Into<SharedString>, cx: &App) -> Div {
    quiet(11., text.into(), cx)
        .flex_shrink_0()
        .px_1p5()
        .rounded(corner(4.))
        .bg(ink(cx).overlay)
}

#[derive(IntoElement)]
pub struct Chevron {
    key: ElementId,
    open: bool,
    size: f32,
    color: Option<Hsla>,
}

pub fn chevron(key: impl Into<ElementId>, open: bool, size: f32) -> Chevron {
    Chevron {
        key: key.into(),
        open,
        size,
        color: None,
    }
}

impl Chevron {
    pub fn text_color(self, color: Hsla) -> Self {
        Self {
            color: Some(color),
            ..self
        }
    }
}

impl RenderOnce for Chevron {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        turned(self.key, self.open, self.size, window, cx)
            .when_some(self.color, |icon, color| icon.text_color(color))
    }
}

pub fn tip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView {
    let text = text.into();
    move |window, cx| Tooltip::new(text.clone()).build(window, cx)
}

pub trait Pressed: StatefulInteractiveElement + Styled {
    fn named(self, name: impl Into<SharedString>) -> Self {
        self.role(Role::Button).aria_label(name)
    }

    fn pressable(self, name: impl Into<SharedString>, ink: &Ink) -> Self {
        let line = BoxShadow::new(px(0.), px(0.), ink.text)
            .spread_radius(px(1.5))
            .inset();
        self.named(name)
            .tab_index(0)
            .cursor_pointer()
            .focus_visible(|style| style.border_color(ink.text).shadow(vec![line]))
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
    }
}

impl Pressed for Stateful<Div> {}

pub fn cross(id: impl Into<ElementId>, ink: &Ink) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .rounded(corner(4.))
        .cursor_pointer()
        .hover(|style| style.bg(ink.outline_strong))
        .child(icon(IconName::Close, 12.))
}

pub fn plural(count: usize, one: &str) -> String {
    if count == 1 {
        format!("1 {one}")
    } else {
        format!("{count} {one}s")
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::ui::buttons::Button;
    use crate::ui::controls::{stilled, switch, toggle};
    use gpui_kit::component::Disableable;
    use std::prelude::v1::test;

    pub fn cursor_at(
        at: Point<Pixels>,
        held: impl Into<Option<MouseButton>>,
        cx: &mut VisualTestContext,
    ) -> CursorStyle {
        cx.simulate_mouse_move(at, held, Modifiers::none());
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let shown = cx.update(|window, cx| (window.window_handle(), cx.active_drag_cursor_style()));
        let state = cx.cx.update(|cx| cx.debug_state());
        let id = serde_json::json!(shown.0.window_id().as_u64());
        let windows = state["windows"].as_array().unwrap();
        let seen =
            windows.iter().find(|window| window["id"] == id).unwrap()["cursor_style"].clone();
        shown
            .1
            .or(serde_json::from_value(seen).unwrap())
            .unwrap_or_default()
    }

    struct Bench {
        focus: FocusHandle,
        pressed: usize,
    }

    impl Render for Bench {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .child(
                    div()
                        .id("gate")
                        .pressable("Open the gate", ink(cx))
                        .size(px(40.))
                        .on_click(cx.listener(|this, _, _, _| this.pressed += 1)),
                )
                .child(div().track_focus(&self.focus).size(px(40.)))
        }
    }

    #[gpui_kit::test]
    fn a_pressable_element_works_by_keyboard_and_a_click_leaves_the_focus(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::component::init(cx);
            crate::theme::init(Default::default(), cx);
        });
        let (bench, cx) = cx.add_window_view(|window, cx| {
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
            Bench { focus, pressed: 0 }
        });
        cx.run_until_parked();
        cx.simulate_click(point(px(20.), px(20.)), Modifiers::default());
        bench.update_in(cx, |bench, window, cx| {
            assert_eq!(bench.pressed, 1);
            assert!(bench.focus.is_focused(window));
            window.focus_next(cx);
            assert!(!bench.focus.is_focused(window));
        });
        cx.run_until_parked();
        let keystroke = Keystroke::parse("enter").unwrap();
        cx.simulate_event(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        cx.simulate_event(KeyUpEvent { keystroke });
        bench.read_with(cx, |bench, _| assert_eq!(bench.pressed, 2));
    }

    struct Row;

    impl Render for Row {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let ink = ink(cx);
            let turns = |id: &'static str| switch(id, id, true, cx);
            let cells = [
                div()
                    .id("own")
                    .pressable("Own", ink)
                    .size_full()
                    .into_any_element(),
                cross("cross", ink).size_full().into_any_element(),
                Button::new("live").label("Live").into_any_element(),
                toggle("toggle", true, cx, |_, _| {}).into_any_element(),
                turns("switch").into_any_element(),
                stilled(false, turns("free")).into_any_element(),
                stilled(true, turns("still").disabled(true)).into_any_element(),
                Button::new("off")
                    .label("Off")
                    .disabled(true)
                    .into_any_element(),
                Button::new("busy")
                    .label("Busy")
                    .loading(true)
                    .into_any_element(),
                div().size_full().child("Text").into_any_element(),
            ];
            let cells = cells.map(|cell| div().flex().w(px(100.)).h(px(40.)).child(cell));
            div().size_full().children(cells)
        }
    }

    #[gpui_kit::test]
    fn only_what_can_be_pressed_shows_the_hand(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::component::init(cx);
            crate::theme::init(Default::default(), cx);
        });
        let (_, cx) = cx.add_window_view(|_, _| Row);
        cx.run_until_parked();
        let seen: Vec<_> = (0..10)
            .map(|row| cursor_at(point(px(12.), px(12. + 40. * row as f32)), None, cx))
            .collect();
        let expected = [
            vec![CursorStyle::PointingHand; 6],
            vec![CursorStyle::Arrow; 4],
        ]
        .concat();
        assert_eq!(seen, expected);
    }
}
