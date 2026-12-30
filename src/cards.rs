use crate::mailbox::Mailbox;
use crate::shared_mods::Notice;
use gpui_kit::{App, Global};

const ALLOW: &str = "allow";
const DENY: &str = "deny";

#[derive(Debug, PartialEq)]
pub enum Heard {
    Pressed {
        tag: String,
        decision: Option<(u64, bool)>,
    },
    OfMod {
        tag: String,
        button: Option<usize>,
        typed: Option<String>,
    },
    #[cfg_attr(target_os = "linux", allow(dead_code))]
    Closed { tag: String },
    #[cfg_attr(target_os = "linux", allow(dead_code))]
    Moved,
}

#[derive(Clone)]
pub struct Cards(pub Mailbox<Heard>);

impl Global for Cards {}

fn decision(button: &str) -> Option<(u64, bool)> {
    let (answer, request) = button.split_once(' ')?;
    let allowed = match answer {
        ALLOW => true,
        DENY => false,
        _ => return None,
    };
    Some((request.parse().ok()?, allowed))
}

fn buttons(allowable: Option<u64>) -> impl Iterator<Item = (String, &'static str)> {
    allowable.into_iter().flat_map(|request| {
        [(ALLOW, "Allow"), (DENY, "Deny")]
            .map(|(answer, label)| (format!("{answer} {request}"), label))
    })
}

fn heard_of(tag: String, button: Option<&str>, typed: Option<String>) -> Heard {
    if Notice::mod_of(&tag).is_some() {
        Heard::OfMod {
            tag,
            button: button.and_then(|button| button.parse().ok()),
            typed,
        }
    } else {
        Heard::Pressed {
            decision: button.and_then(decision),
            tag,
        }
    }
}

#[derive(Default, PartialEq)]
pub struct ModCard {
    pub tag: String,
    pub title: String,
    pub text: String,
    pub buttons: Vec<(usize, String, bool)>,
    #[cfg_attr(target_os = "linux", allow(dead_code))]
    pub lasts: bool,
}

impl ModCard {
    pub fn of(notice: &Notice) -> Self {
        let buttons = notice.buttons.iter().enumerate();
        let buttons = buttons
            .filter(|(_, button)| !button.hold && button.confirm.is_empty())
            .filter(|(_, button)| cfg!(windows) || button.write.is_none())
            .map(|(at, button)| (at, button.title.clone(), button.write.is_some()))
            .collect::<Vec<_>>();
        Self {
            tag: notice.tag(),
            title: notice.title.clone(),
            text: notice.text.clone(),
            lasts: notice.away || !buttons.is_empty(),
            buttons,
        }
    }
}

pub fn start(cx: &mut App) {
    let heard = Mailbox::new();
    listen(heard.clone(), cx);
    cx.set_global(Cards(heard));
    #[cfg(windows)]
    {
        use crate::theme::ink;

        colours(ink(cx)).wear();
        cx.observe_global::<gpui_kit::component::Theme>(|cx| colours(ink(cx)).wear())
            .detach();
    }
}

#[cfg(windows)]
fn colours(ink: &crate::theme::Ink) -> graphite_notifications::Colours {
    use crate::shades::{mix, number_of};

    let surface = number_of(ink.overlay);
    let on_card = |colour: gpui_kit::Hsla| mix(surface, number_of(colour), colour.a);
    graphite_notifications::Colours {
        surface,
        ink: on_card(ink.text),
        muted: on_card(ink.muted),
        outline: on_card(ink.outline_strong),
        raised: on_card(ink.raised),
        pointed: mix(on_card(ink.raised), on_card(ink.text), 0.1),
        field: on_card(ink.background),
        done: on_card(ink.positive),
        warning: on_card(ink.warning),
    }
}

#[cfg(windows)]
fn listen(heard: Mailbox<Heard>, _: &mut App) {
    use graphite_notifications::Event;

    graphite_notifications::start(crate::TITLE, move |event| match event {
        Event::Opened { tag } => heard.send(heard_of(tag, None, None)),
        Event::Pressed { tag, button, reply } => {
            let typed = Some(reply).filter(|reply| !reply.is_empty());
            heard.send(heard_of(tag, Some(&button), typed));
        }
        Event::Closed { tag } => heard.send(Heard::Closed { tag }),
        Event::Moved => heard.send(Heard::Moved),
        Event::Failed { why } => eprintln!("Notification not shown: {why}"),
    });
}

#[cfg(windows)]
pub fn show(tag: String, title: String, text: String, allowable: Option<u64>, _: &App) {
    use graphite_notifications::{Button, Card, Tone};

    graphite_notifications::show(Card {
        tag,
        tone: if allowable.is_some() {
            Tone::Asks
        } else {
            Tone::News
        },
        title,
        text,
        opens: true,
        lasts: allowable.is_some(),
        buttons: buttons(allowable)
            .map(|(id, label)| Button {
                id,
                label: label.to_owned(),
                replies: false,
            })
            .collect(),
        ..Card::default()
    });
}

#[cfg(windows)]
pub fn show_for_mod(card: ModCard, _: &App) {
    use graphite_notifications::{Button, Card, Tone};

    let buttons = card.buttons.into_iter();
    graphite_notifications::show(Card {
        tag: card.tag,
        tone: if card.lasts { Tone::Asks } else { Tone::News },
        title: card.title,
        text: card.text,
        opens: true,
        lasts: card.lasts,
        buttons: buttons
            .map(|(at, label, replies)| Button {
                id: at.to_string(),
                label,
                replies,
            })
            .collect(),
        ..Card::default()
    });
}

#[cfg(windows)]
pub fn dismiss(tag: &str, _: &App) {
    graphite_notifications::dismiss(tag);
}

#[cfg(target_os = "linux")]
fn listen(heard: Mailbox<Heard>, cx: &mut App) {
    cx.on_system_notification_response(move |response, _| {
        let tag = response.tag.to_string();
        heard.send(heard_of(tag, response.action_id.as_deref(), None));
    });
}

#[cfg(target_os = "linux")]
pub fn show(tag: String, title: String, text: String, allowable: Option<u64>, cx: &App) {
    use gpui_kit::{SystemNotification, SystemNotificationAction};

    cx.show_system_notification(SystemNotification {
        tag: tag.into(),
        title: title.into(),
        body: text.into(),
        actions: buttons(allowable)
            .map(|(id, label)| SystemNotificationAction {
                id: id.into(),
                label: label.into(),
            })
            .collect(),
    });
}

#[cfg(target_os = "linux")]
pub fn show_for_mod(card: ModCard, cx: &App) {
    use gpui_kit::{SystemNotification, SystemNotificationAction};

    let buttons = card.buttons.into_iter();
    cx.show_system_notification(SystemNotification {
        tag: card.tag.into(),
        title: card.title.into(),
        body: card.text.into(),
        actions: buttons
            .map(|(at, label, _)| SystemNotificationAction {
                id: at.to_string().into(),
                label: label.into(),
            })
            .collect(),
    });
}

#[cfg(target_os = "linux")]
pub fn dismiss(tag: &str, cx: &App) {
    cx.dismiss_system_notification(tag).detach();
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[cfg(windows)]
    #[gpui_kit::test]
    fn notifications_wear_every_theme_and_stay_readable(cx: &mut gpui_kit::TestAppContext) {
        use crate::settings::{Appearance, ThemeName};
        use crate::shades::contrast;
        use crate::theme;

        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::init(Default::default(), cx);
            let mut worn = Vec::new();
            for name in ThemeName::ALL
                .into_iter()
                .filter(|name| *name != ThemeName::Own)
            {
                for appearance in [Appearance::Dark, Appearance::Light] {
                    theme::set((name, appearance), cx);
                    let card = colours(theme::ink(cx));
                    for (words, behind, least) in [
                        (card.ink, card.surface, 4.5),
                        (card.muted, card.surface, 4.5),
                        (card.ink, card.raised, 4.5),
                        (card.ink, card.pointed, 4.5),
                        (card.ink, card.field, 4.5),
                        (card.muted, card.pointed, 3.),
                        (card.done, card.surface, 3.),
                        (card.warning, card.surface, 3.),
                    ] {
                        let between = contrast(words, behind);
                        assert!(
                            between >= least,
                            "{name:?}: #{words:06X} on #{behind:06X} is {between:.2}"
                        );
                    }
                    assert!(!worn.contains(&card), "{name:?} looks like another theme");
                    worn.push(card);
                }
            }
        });
    }

    #[test]
    fn a_button_answers_the_request_it_was_shown_for() {
        assert!(buttons(None).next().is_none());
        let answers = buttons(Some(7)).map(|(id, _)| decision(&id));
        assert_eq!(
            answers.collect::<Vec<_>>(),
            [Some((7, true)), Some((7, false))]
        );
        for other in ["", "allow", "open 7", "allow it"] {
            assert_eq!(decision(other), None, "{other}");
        }
    }

    #[test]
    fn a_card_of_a_mod_offers_what_a_card_can_do_and_names_the_button_pressed() {
        let notice = Notice::read(&json!({
            "mod": "dice", "id": "a b", "title": "Four", "away": true,
            "buttons": [
                {"title": "Hold", "press": 1, "hold": true},
                {"title": "Sure", "press": 2, "confirm": "Sure?"},
                {"title": "Again", "press": 3},
                {"title": "Answer", "press": 4, "write": {"hint": "Say"}}
            ]
        }));
        let card = ModCard::of(&notice);
        assert!(card.lasts);
        assert_eq!(card.buttons[0], (2, "Again".to_owned(), false));
        assert_eq!(card.buttons.get(1).is_some(), cfg!(windows));
        assert_eq!(
            heard_of(card.tag.clone(), Some("3"), Some("Hi".to_owned())),
            Heard::OfMod {
                tag: card.tag,
                button: Some(3),
                typed: Some("Hi".to_owned())
            }
        );
        assert_eq!(
            heard_of("lattice".to_owned(), Some("allow 7"), None),
            Heard::Pressed {
                tag: "lattice".to_owned(),
                decision: Some((7, true))
            }
        );
    }
}
