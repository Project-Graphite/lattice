use super::WebTab;
use super::agent::{answer, run};
use crate::direct::PageAct;
use crate::engine;
use gpui_kit::*;
use serde::Deserialize;
use serde_json::{Value, json};
use std::time::Duration;

const DRAGS_AFTER: Duration = Duration::from_millis(150);
const MOVED_AFTER: Duration = Duration::from_millis(50);
const MOVES: usize = 5;
const STEPS: u32 = 5;
const LEFT_SIDE: u8 = 1;
const HELD: [(&str, u8); 4] = [("alt", 1), ("control", 2), ("meta", 4), ("shift", 8)];
const NAMED: [(&str, u32); 14] = [
    ("Enter", 13),
    ("Tab", 9),
    ("Escape", 27),
    ("Backspace", 8),
    ("Delete", 46),
    ("Space", 32),
    ("ArrowLeft", 37),
    ("ArrowUp", 38),
    ("ArrowRight", 39),
    ("ArrowDown", 40),
    ("Home", 36),
    ("End", 35),
    ("PageUp", 33),
    ("PageDown", 34),
];

#[derive(Deserialize)]
struct Point {
    problem: Option<String>,
    #[serde(default)]
    x: f64,
    #[serde(default)]
    y: f64,
    #[serde(default, rename = "isReachable")]
    is_reachable: bool,
}

#[derive(Deserialize)]
struct Pair {
    problem: Option<String>,
    #[serde(default)]
    ends: [(f64, f64); 2],
}

#[derive(Deserialize)]
struct Done {
    problem: Option<String>,
}

type Calls = Vec<(&'static str, Value)>;

fn mouse(kind: &str, (x, y): (f64, f64), buttons: u8) -> (&'static str, Value) {
    let button = if kind == "mouseMoved" && buttons == 0 {
        "none"
    } else {
        "left"
    };
    let clicks = u8::from(kind != "mouseMoved");
    (
        "Input.dispatchMouseEvent",
        json!({"type": kind, "x": x, "y": y, "button": button, "buttons": buttons, "clickCount": clicks}),
    )
}

fn drag(kind: &str, (x, y): (f64, f64), data: &Value) -> (&'static str, Value) {
    (
        "Input.dispatchDragEvent",
        json!({"type": kind, "x": x, "y": y, "data": data}),
    )
}

fn keys(written: &str) -> Result<Calls, String> {
    let unknown = || format!("There is no key {written}. Write it like Enter, a or Control+K");
    let (held, name) = match written.strip_suffix("++") {
        Some(held) => (held, "+"),
        None => written
            .rsplit_once('+')
            .filter(|_| written != "+")
            .unwrap_or(("", written)),
    };
    let mut modifiers = 0;
    for name in held.split('+').filter(|name| !name.is_empty()) {
        let name = name.trim().to_lowercase();
        let name = if name == "ctrl" { "control" } else { &name };
        let known = HELD.iter().find(|(known, _)| *known == name);
        modifiers |= known.ok_or_else(unknown)?.1;
    }
    let is_plain = modifiers & 7 == 0;
    let named = NAMED
        .iter()
        .find(|(known, _)| known.eq_ignore_ascii_case(name));
    let mut letters = name.chars();
    let (key, code, number, text) = match (named, letters.next(), letters.next()) {
        (Some(("Space", number)), ..) => (
            " ".to_owned(),
            "Space".to_owned(),
            *number,
            Some(" ".to_owned()),
        ),
        (Some(("Enter", number)), ..) => (
            "Enter".to_owned(),
            "Enter".to_owned(),
            *number,
            Some("\r".to_owned()),
        ),
        (Some((name, number)), ..) => ((*name).to_owned(), (*name).to_owned(), *number, None),
        (None, Some(letter), None) => {
            let upper = letter.to_ascii_uppercase();
            let code = match letter {
                _ if upper.is_ascii_uppercase() => format!("Key{upper}"),
                '0'..='9' => format!("Digit{letter}"),
                _ => String::new(),
            };
            let letter = match modifiers {
                0 => letter,
                _ if modifiers & 8 == 0 => letter.to_ascii_lowercase(),
                _ => upper,
            };
            let number = if upper.is_ascii_alphanumeric() {
                u32::from(upper)
            } else {
                0
            };
            (letter.to_string(), code, number, Some(letter.to_string()))
        }
        (None, Some('F' | 'f'), Some(_)) => {
            let number = name[1..].parse::<u32>().ok();
            let number = number
                .filter(|number| (1..=12).contains(number))
                .ok_or_else(unknown)?;
            (
                format!("F{number}"),
                format!("F{number}"),
                111 + number,
                None,
            )
        }
        _ => return Err(unknown()),
    };
    let text = text.filter(|_| is_plain);
    let mut down = json!({"type": if text.is_some() { "keyDown" } else { "rawKeyDown" }, "key": key,
        "code": code, "windowsVirtualKeyCode": number, "modifiers": modifiers, "location": LEFT_SIDE});
    let mut up = down.clone();
    up["type"] = "keyUp".into();
    if let Some(text) = text {
        down["text"] = text.into();
    }
    let method = "Input.dispatchKeyEvent";
    Ok(vec![(method, down), (method, up)])
}

async fn call(
    this: &WeakEntity<WebTab>,
    cx: &mut AsyncWindowContext,
    calls: Calls,
) -> Result<(), String> {
    let done = answer::<Value>(this, cx, |view, answers| {
        engine::perform(view.raw(), calls, answers)
    });
    done.await.map(|_| ())
}

fn zoom(this: &WeakEntity<WebTab>, cx: &mut AsyncWindowContext) -> Result<f64, String> {
    let zoom = this.read_with(cx, |this, cx| {
        let view = this.view.as_ref();
        view.map_or(1., |view| engine::zoom(view.read(cx).raw()))
    });
    zoom.map_err(|_| "The tab was closed".to_owned())
}

async fn point(
    this: &WeakEntity<WebTab>,
    cx: &mut AsyncWindowContext,
    at: Option<u64>,
) -> Result<Option<(f64, f64)>, String> {
    let point = answer::<Point>(this, cx, run(&json!({"do": "point", "at": at}))).await?;
    if let Some(problem) = point.problem {
        return Err(problem);
    }
    let zoom = zoom(this, cx)?;
    Ok(point
        .is_reachable
        .then_some((point.x * zoom, point.y * zoom)))
}

async fn carry(
    this: &WeakEntity<WebTab>,
    cx: &mut AsyncWindowContext,
    from: Option<u64>,
    to: Option<u64>,
) -> Result<(), String> {
    let (Some(from), Some(to)) = (from, to) else {
        return Err("Say in at what to drag and in to where".to_owned());
    };
    let pair = json!({"do": "pair", "at": from, "to": to});
    let pair = answer::<Pair>(this, cx, run(&pair)).await?;
    if let Some(problem) = pair.problem {
        return Err(problem);
    }
    let zoom = zoom(this, cx)?;
    let [start, end] = pair.ends.map(|(x, y)| (x * zoom, y * zoom));
    let between = |step: u32| {
        let share = f64::from(step) / f64::from(STEPS);
        (
            start.0 + (end.0 - start.0) * share,
            start.1 + (end.1 - start.1) * share,
        )
    };
    let intercepts = |is_on: bool| ("Input.setInterceptDrags", json!({"enabled": is_on}));
    let mut calls = vec![
        intercepts(true),
        mouse("mouseMoved", start, 0),
        mouse("mousePressed", start, 1),
    ];
    calls.extend((1..=STEPS).map(|step| mouse("mouseMoved", between(step), 1)));
    let carried = call(this, cx, calls).await;
    cx.background_executor().timer(DRAGS_AFTER).await;
    let data = this.read_with(cx, |this, _| this.guests.watch.as_ref()?.dragged());
    let mut calls = match data.ok().flatten() {
        Some(data) => ["dragEnter", "dragOver", "drop"]
            .map(|kind| drag(kind, end, &data))
            .to_vec(),
        None => Vec::new(),
    };
    calls.extend([mouse("mouseReleased", end, 0), intercepts(false)]);
    call(this, cx, calls).await.and(carried)
}

pub(super) async fn perform(
    this: &WeakEntity<WebTab>,
    cx: &mut AsyncWindowContext,
    act: &PageAct,
    to: Option<u64>,
) -> Result<(), String> {
    let is_real = engine::TAKES_INPUT;
    match act.what.as_str() {
        "drag" if is_real => return carry(this, cx, act.at, to).await,
        "drag" => return Err("Lattice cannot drag in a page on Linux".to_owned()),
        "press" if is_real => {
            let calls = keys(act.text.as_deref().unwrap_or("Enter"))?;
            if act.at.is_some() {
                let focus = json!({"do": "focus", "at": act.at});
                let done = answer::<Done>(this, cx, run(&focus)).await?;
                if let Some(problem) = done.problem {
                    return Err(problem);
                }
            }
            return call(this, cx, calls).await;
        }
        "click" | "hover" if is_real => {
            let mut found = point(this, cx, act.at).await?;
            for _ in 0..MOVES {
                let Some(at) = found else { break };
                call(this, cx, vec![mouse("mouseMoved", at, 0)]).await?;
                cx.background_executor().timer(MOVED_AFTER).await;
                found = point(this, cx, act.at).await?;
                if found == Some(at) {
                    if act.what == "click" {
                        let calls = [mouse("mousePressed", at, 1), mouse("mouseReleased", at, 0)];
                        call(this, cx, calls.to_vec()).await?;
                    }
                    return Ok(());
                }
            }
        }
        _ => {}
    }
    let done = answer::<Done>(this, cx, run(&json!(act))).await?;
    done.problem.map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn a_key_is_pressed_with_the_ones_held_beside_it() {
        let down = |written: &str| keys(written).unwrap().swap_remove(0).1;
        for (written, key, number, modifiers, text) in [
            ("Enter", "Enter", 13, 0, Some("\r")),
            ("a", "a", 65, 0, Some("a")),
            ("+", "+", 0, 0, Some("+")),
            ("Shift+a", "A", 65, 8, Some("A")),
            ("Control+K", "k", 75, 2, None),
            ("ctrl+shift+ArrowLeft", "ArrowLeft", 37, 10, None),
            ("Control++", "+", 0, 2, None),
            ("F5", "F5", 116, 0, None),
        ] {
            let down = down(written);
            assert_eq!(down["key"], key, "{written}");
            assert_eq!(down["windowsVirtualKeyCode"], number, "{written}");
            assert_eq!(down["modifiers"], modifiers, "{written}");
            assert_eq!(down["location"], LEFT_SIDE, "{written}");
            assert_eq!(down["text"].as_str(), text, "{written}");
        }
        for written in ["", "Plum", "Hyper+a", "F13"] {
            assert!(keys(written).is_err(), "{written}");
        }
    }
}
