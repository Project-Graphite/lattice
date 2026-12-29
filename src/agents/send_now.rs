use serde_json::Value;
use std::path::Path;

const ACTION: &str = "chat:sendNow";
const USUAL: &str = "ctrl+x ctrl+s";

fn stroke(written: &str) -> Vec<String> {
    let parts = written.split('+').map(|part| match part {
        "control" => "ctrl",
        "opt" | "option" | "meta" => "alt",
        "return" => "enter",
        "esc" => "escape",
        part => part,
    });
    let mut parts = parts.map(str::to_owned).collect::<Vec<_>>();
    let key = parts.pop().unwrap_or_default();
    parts.sort();
    parts.push(key);
    parts
}

fn chord(written: &str) -> Vec<Vec<String>> {
    let written = written.to_lowercase();
    written.split_whitespace().map(stroke).collect()
}

fn typed(stroke: &[String]) -> Option<Vec<u8>> {
    let (key, held) = stroke.split_last()?;
    let is = |name: &str| held.iter().any(|part| part == name);
    if !held
        .iter()
        .all(|part| ["alt", "ctrl"].contains(&part.as_str()))
    {
        return None;
    }
    let key = match key.as_str() {
        letter if is("ctrl") => match letter.as_bytes() {
            [letter @ b'a'..=b'z'] => vec![letter & 0x1f],
            _ => return None,
        },
        "enter" => vec![b'\r'],
        "tab" => vec![b'\t'],
        "space" => vec![b' '],
        "escape" => vec![0x1b],
        one if one.chars().count() == 1 => one.as_bytes().to_vec(),
        _ => return None,
    };
    let before = is("alt").then_some(0x1b);
    Some(before.into_iter().chain(key).collect())
}

fn chosen(settings: &Value) -> Option<Vec<u8>> {
    let mut chords = vec![chord(USUAL)];
    let blocks = settings["bindings"].as_array().into_iter().flatten();
    let blocks = blocks.filter(|block| block["context"] == "Chat");
    let bindings = blocks.filter_map(|block| block["bindings"].as_object());
    for (written, action) in bindings.flatten() {
        let bound = chord(written);
        chords.retain(|known| *known != bound);
        if action == ACTION {
            chords.push(bound);
        }
    }
    let mut keys = chords.iter().filter_map(|chord| {
        let strokes = chord.iter().map(|stroke| typed(stroke));
        Some(strokes.collect::<Option<Vec<_>>>()?.concat())
    });
    keys.find(|keys| !keys.is_empty())
}

pub fn keys(settings: &Path) -> Option<Vec<u8>> {
    let settings = std::fs::read(settings).unwrap_or_default();
    chosen(&serde_json::from_slice(&settings).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_key_that_sends_at_once_is_the_one_you_chose() {
        let keys = |context: &str, bindings: Value| {
            chosen(&json!({"bindings": [{"context": context, "bindings": bindings}]}))
        };
        let usual = Some(b"\x18\x13".to_vec());
        assert_eq!(chosen(&Value::Null), usual);
        assert_eq!(keys("Chat", json!({"ctrl+g": null})), usual);
        assert_eq!(keys("Settings", json!({"ctrl+x ctrl+s": null})), usual);
        assert_eq!(keys("Chat", json!({"ctrl+x ctrl+s": null})), None);
        assert_eq!(
            keys("Chat", json!({"Control+X  ctrl+s": "chat:stash"})),
            None
        );
        let moved = |chord: &str| {
            let bindings = json!({"ctrl+x ctrl+s": null, chord: "chat:sendNow"});
            keys("Chat", bindings)
        };
        for (chord, typed) in [
            ("ctrl+k n", &b"\x0bn"[..]),
            ("meta+s", b"\x1bs"),
            ("alt+ctrl+s", b"\x1b\x13"),
            ("enter", b"\r"),
        ] {
            assert_eq!(moved(chord).as_deref(), Some(typed), "{chord}");
        }
        for chord in ["ctrl+enter", "f5", "cmd+s", "shift+s", ""] {
            assert_eq!(moved(chord), None, "{chord}");
        }
    }

    #[test]
    fn a_file_that_is_missing_or_broken_leaves_the_usual_key() {
        let folder = std::env::temp_dir().join(format!("lattice-send-now-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("keybindings.json");
        assert_eq!(keys(&file), Some(b"\x18\x13".to_vec()));
        std::fs::write(&file, "{").unwrap();
        assert_eq!(keys(&file), Some(b"\x18\x13".to_vec()));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
