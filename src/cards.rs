use crate::mailbox::Mailbox;
use gpui_kit::{App, Global};

const ALLOW: &str = "allow";
const DENY: &str = "deny";

#[derive(Debug, PartialEq)]
pub enum Heard {
    Pressed {
        tag: String,
        decision: Option<(u64, bool)>,
    },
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

pub fn start(cx: &mut App) {
    let heard = Mailbox::new();
    listen(heard.clone(), cx);
    cx.set_global(Cards(heard));
}

#[cfg(windows)]
fn listen(heard: Mailbox<Heard>, _: &mut App) {
    use graphite_notifications::Event;

    graphite_notifications::start(crate::TITLE, move |event| match event {
        Event::Opened { tag } => heard.send(Heard::Pressed {
            tag,
            decision: None,
        }),
        Event::Pressed { tag, button, .. } => heard.send(Heard::Pressed {
            decision: decision(&button),
            tag,
        }),
        Event::Moved => heard.send(Heard::Moved),
        Event::Failed { why } => eprintln!("A notification could not be shown: {why}"),
        Event::Closed { .. } => {}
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
pub fn dismiss(tag: &str, _: &App) {
    graphite_notifications::dismiss(tag);
}

#[cfg(target_os = "linux")]
fn listen(heard: Mailbox<Heard>, cx: &mut App) {
    cx.on_system_notification_response(move |response, _| {
        heard.send(Heard::Pressed {
            tag: response.tag.to_string(),
            decision: response.action_id.as_deref().and_then(decision),
        });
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
pub fn dismiss(tag: &str, cx: &App) {
    cx.dismiss_system_notification(tag).detach();
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
