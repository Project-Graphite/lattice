use crate::theme::ink;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{Sizable, WindowExt, h_flex, v_flex};
use gpui_kit::*;
use std::rc::Rc;

pub fn after_menu(
    window: &mut Window,
    cx: &mut App,
    open: impl FnOnce(&mut Window, &mut App) + 'static,
) {
    window.defer(cx, move |window, cx| window.defer(cx, open));
}

pub fn confirm(
    title: impl Into<SharedString>,
    told: String,
    ok: impl Into<SharedString>,
    then: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let then = Rc::new(then);
    let (title, ok) = (title.into(), ok.into());
    window.open_alert_dialog(cx, move |dialog, _, _| {
        let then = then.clone();
        dialog
            .title(title.clone())
            .description(told.clone())
            .ok_text(ok.clone())
            .show_cancel(true)
            .on_ok(move |_, window, cx| {
                then(window, cx);
                true
            })
    });
}

pub fn form(
    title: &'static str,
    fields: &[&'static str],
    ok: &'static str,
    hint: impl Fn(&[String]) -> Option<String> + 'static,
    then: impl Fn(Vec<String>, &mut Window, &mut App) -> bool + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let fields = fields.iter().map(|&field| (field, String::new()));
    filled(title, fields.collect(), ok, hint, then, window, cx);
}

pub fn name(
    (title, ok): (&'static str, &'static str),
    now: String,
    named: impl Fn(String, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let then = move |mut typed: Vec<String>, window: &mut Window, cx: &mut App| {
        named(typed.remove(0), window, cx);
        true
    };
    let fields = vec![("Name", now)];
    filled(title, fields, ok, |_| None, then, window, cx);
}

fn filled(
    title: &'static str,
    fields: Vec<(&'static str, String)>,
    ok: &'static str,
    hint: impl Fn(&[String]) -> Option<String> + 'static,
    then: impl Fn(Vec<String>, &mut Window, &mut App) -> bool + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let fields = fields
        .into_iter()
        .map(|(placeholder, now)| {
            cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(placeholder.to_owned())
                    .default_value(now)
            })
        })
        .collect::<Vec<_>>();
    let first = fields.first().cloned();
    let typed = move |fields: &[Entity<InputState>], cx: &App| {
        fields
            .iter()
            .map(|field| field.read(cx).value().trim().to_owned())
            .collect::<Vec<_>>()
    };
    let (hint, then) = (Rc::new(hint), Rc::new(then));
    window.open_dialog(cx, move |dialog, _, cx| {
        let ink = ink(cx);
        let done = {
            let (fields, then) = (fields.clone(), then.clone());
            move |window: &mut Window, cx: &mut App| {
                if then(typed(&fields, cx), window, cx) {
                    window.close_dialog(cx);
                }
            }
        };
        let entered = done.clone();
        dialog
            .title(title)
            .on_ok(move |_, window, cx| {
                entered(window, cx);
                false
            })
            .child(
                v_flex()
                    .gap_2()
                    .text_size(px(13.))
                    .children(fields.iter().map(Input::new))
                    .children(
                        hint(&typed(&fields, cx))
                            .map(|hint| div().text_size(px(12.)).text_color(ink.muted).child(hint)),
                    ),
            )
            .footer(
                h_flex()
                    .w_full()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("cancel")
                            .small()
                            .label("Cancel")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("ok")
                            .primary()
                            .small()
                            .label(ok)
                            .on_click(move |_, window, cx| done(window, cx)),
                    ),
            )
    });
    if let Some(first) = first {
        first.update(cx, |first, cx| first.focus(window, cx));
    }
}
