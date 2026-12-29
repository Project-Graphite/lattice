use std::borrow::Cow;
use std::mem;

#[derive(Clone, Copy, Default, PartialEq)]
enum At {
    #[default]
    Text,
    Escape,
    EscapeMore,
    Control,
    Command,
    Device,
    DeviceNumbers,
    DeviceMore,
    Skipped,
    SkippedDevice,
}

#[derive(Default)]
pub struct Rest {
    at: At,
    held: Vec<u8>,
    opening: usize,
}

impl Rest {
    pub fn held(&self) -> &[u8] {
        &self.held
    }

    pub fn whole<'a>(&mut self, bytes: &'a [u8]) -> Cow<'a, [u8]> {
        let whole = if self.held.is_empty() {
            let (whole, rest) = bytes.split_at(self.scan(bytes, 0));
            self.held.extend_from_slice(rest);
            Cow::Borrowed(whole)
        } else {
            let mut held = mem::take(&mut self.held);
            let seen = if self.at == At::Text { 0 } else { held.len() };
            held.extend_from_slice(bytes);
            match self.scan(&held, seen) {
                0 => {
                    self.held = held;
                    Cow::Borrowed(&[][..])
                }
                end => {
                    self.held = held.split_off(end);
                    Cow::Owned(held)
                }
            }
        };
        if self.skips() {
            self.held.truncate(self.opening);
        }
        whole
    }

    fn skips(&self) -> bool {
        matches!(self.at, At::Skipped | At::SkippedDevice)
    }

    fn scan(&mut self, bytes: &[u8], mut index: usize) -> usize {
        let mut end = 0;
        while index < bytes.len() {
            if self.at == At::Text {
                let text = &bytes[index..];
                let Some(escape) = text.iter().position(|&byte| byte == 0x1b) else {
                    return index + finished(text);
                };
                end = index + finished(&text[..escape]);
                index += escape + 1;
                self.at = At::Escape;
                continue;
            }
            let was = self.at;
            self.at = next(was, bytes[index]);
            index += 1;
            if self.at == At::Text {
                end = index;
            } else if self.at != was && self.skips() {
                self.opening = index - end;
            }
        }
        end
    }
}

fn next(at: At, byte: u8) -> At {
    match (at, byte) {
        (At::SkippedDevice, 0x9c) | (At::Command, 0x07) | (_, 0x18 | 0x1a) => At::Text,
        (_, 0x1b) => At::Escape,
        (At::Escape, b'[') => At::Control,
        (At::Escape, b']') => At::Command,
        (At::Escape, b'P') => At::Device,
        (At::Escape, b'X' | b'^' | b'_') => At::Skipped,
        (At::Escape, 0x20..=0x2f) => At::EscapeMore,
        (At::Escape | At::EscapeMore, 0x30..=0x7e) | (At::Control, 0x40..=0x7e) => At::Text,
        (At::Device, 0x30..=0x3f) => At::DeviceNumbers,
        (At::Device | At::DeviceNumbers, 0x20..=0x2f) => At::DeviceMore,
        (At::DeviceNumbers, 0x3c..=0x3f) | (At::DeviceMore, 0x30..=0x3f) => At::Skipped,
        (At::Device | At::DeviceNumbers | At::DeviceMore, 0x40..=0x7e) => At::SkippedDevice,
        _ => at,
    }
}

fn finished(text: &[u8]) -> usize {
    let mut end = text.len();
    while let Some(start) = (end.saturating_sub(3)..end).find(|&start| {
        std::str::from_utf8(&text[start..end])
            .is_err_and(|error| error.valid_up_to() == 0 && error.error_len().is_none())
    }) {
        end = start;
    }
    end
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn a_long_code_in_small_pieces_comes_out_whole_and_once_and_stays_in_one_place() {
        let code = [b"\x1b]52;c;", "A".repeat(40_000).as_bytes(), b"\x07"].concat();
        let mut rest = Rest::default();
        let mut told = Vec::new();
        let mut places = Vec::new();
        for piece in code.chunks(100) {
            told.extend_from_slice(&rest.whole(piece));
            places.push((rest.held().as_ptr(), rest.held.capacity()));
        }
        assert_eq!(told, code);
        assert!(rest.held().is_empty());
        places.dedup_by_key(|(_, room)| *room);
        assert!(places.len() < 20, "{}", places.len());
    }
}
