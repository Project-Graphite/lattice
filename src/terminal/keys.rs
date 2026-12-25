use alacritty_terminal::term::TermMode;
use gpui_kit::{Keystroke, Modifiers};
use std::borrow::Cow;

pub fn escape_sequence(keystroke: &Keystroke, mode: TermMode) -> Option<Cow<'static, [u8]>> {
    let Modifiers {
        control,
        alt,
        shift,
        platform,
        ..
    } = keystroke.modifiers;
    if platform {
        return None;
    }
    let plain = !control && !alt && !shift;
    let fixed: Option<&'static [u8]> = match keystroke.key.as_str() {
        "enter" if shift || alt => Some(b"\x1b\r"),
        "enter" if control => Some(b"\n"),
        "enter" => Some(b"\r"),
        "tab" if shift => Some(b"\x1b[Z"),
        "tab" if !control => Some(b"\t"),
        "backspace" if control => Some(b"\x17"),
        "backspace" if alt => Some(b"\x1b\x7f"),
        "backspace" => Some(b"\x7f"),
        "escape" => Some(b"\x1b"),
        "space" if control => Some(b"\0"),
        _ => None,
    };
    if let Some(bytes) = fixed {
        return Some(Cow::Borrowed(bytes));
    }
    let modifier = 1 + shift as u8 + 2 * alt as u8 + 4 * control as u8;
    let ending = match keystroke.key.as_str() {
        "up" => "A",
        "down" => "B",
        "right" => "C",
        "left" => "D",
        "home" => "H",
        "end" => "F",
        "insert" => "2~",
        "delete" => "3~",
        "pageup" => "5~",
        "pagedown" => "6~",
        "f1" => "P",
        "f2" => "Q",
        "f3" => "R",
        "f4" => "S",
        "f5" => "15~",
        "f6" => "17~",
        "f7" => "18~",
        "f8" => "19~",
        "f9" => "20~",
        "f10" => "21~",
        "f11" => "23~",
        "f12" => "24~",
        _ => "",
    };
    if !ending.is_empty() {
        let sequence = match ending.strip_suffix('~') {
            Some(code) if !plain => format!("\x1b[{code};{modifier}~"),
            None if !plain => format!("\x1b[1;{modifier}{ending}"),
            None if "PQRS".contains(ending) || mode.contains(TermMode::APP_CURSOR) => {
                format!("\x1bO{ending}")
            }
            _ => format!("\x1b[{ending}"),
        };
        return Some(Cow::Owned(sequence.into_bytes()));
    }
    let mut characters = keystroke.key.chars();
    let (Some(character), None) = (characters.next(), characters.next()) else {
        return None;
    };
    if control && !(alt && keystroke.key_char.is_some()) {
        let code = match character.to_ascii_lowercase() {
            letter @ 'a'..='z' => letter as u8 - b'a' + 1,
            '[' => 0x1b,
            '\\' => 0x1c,
            ']' => 0x1d,
            '^' | '6' => 0x1e,
            '_' | '-' | '/' => 0x1f,
            '@' | '2' => 0,
            _ => return None,
        };
        return Some(Cow::Owned(if alt { vec![0x1b, code] } else { vec![code] }));
    }
    if alt && !control {
        let character = if shift {
            character.to_ascii_uppercase()
        } else {
            character
        };
        return Some(Cow::Owned(format!("\x1b{character}").into_bytes()));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sent(keys: &'static str, mode: TermMode) -> Option<String> {
        escape_sequence(&Keystroke::parse(keys).unwrap(), mode)
            .map(|bytes| String::from_utf8(bytes.into_owned()).unwrap())
    }

    #[test]
    fn typed_characters_are_left_to_the_text_input() {
        assert_eq!(sent("a", TermMode::NONE), None);
        assert_eq!(sent("shift-a", TermMode::NONE), None);
    }

    #[test]
    fn arrows_follow_the_cursor_mode_and_carry_modifiers() {
        assert_eq!(sent("up", TermMode::NONE).unwrap(), "\x1b[A");
        assert_eq!(sent("up", TermMode::APP_CURSOR).unwrap(), "\x1bOA");
        assert_eq!(
            sent("ctrl-left", TermMode::APP_CURSOR).unwrap(),
            "\x1b[1;5D"
        );
    }

    #[test]
    fn control_and_alt_letters_become_control_codes_and_escapes() {
        assert_eq!(sent("ctrl-c", TermMode::NONE).unwrap(), "\x03");
        assert_eq!(sent("alt-b", TermMode::NONE).unwrap(), "\x1bb");
        assert_eq!(sent("shift-enter", TermMode::NONE).unwrap(), "\x1b\r");
        assert_eq!(sent("shift-tab", TermMode::NONE).unwrap(), "\x1b[Z");
    }
}
