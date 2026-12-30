use gpui_kit::component::input::{Rope, RopeExt};
use lsp_types::{Position, Range, TextEdit};
use serde_json::Value;
use std::path::{MAIN_SEPARATOR, Path, PathBuf};

fn line_at(text: &str, line: u32) -> Option<(usize, &str)> {
    let start = match line.checked_sub(1) {
        None => 0,
        Some(before) => text.match_indices('\n').nth(before as usize)?.0 + 1,
    };
    let rest = &text[start..];
    Some((start, rest.split(['\r', '\n']).next().unwrap_or_default()))
}

fn column(line: &str, wanted: u32, width: fn(char) -> usize) -> usize {
    let mut units = 0;
    line.char_indices()
        .find(|(_, letter)| {
            units += width(*letter);
            units > wanted as usize
        })
        .map_or(line.len(), |(at, _)| at)
}

pub fn offset(text: &str, position: Position) -> usize {
    line_at(text, position.line).map_or(text.len(), |(start, line)| {
        start + column(line, position.character, char::len_utf16)
    })
}

fn place(text: &str, offset: usize, width: fn(char) -> usize) -> Position {
    let before = &text[..text.floor_char_boundary(offset)];
    let start = before.rfind('\n').map_or(0, |at| at + 1);
    Position::new(
        before.matches('\n').count() as u32,
        before[start..].chars().map(width).sum::<usize>() as u32,
    )
}

pub fn position(text: &str, offset: usize) -> Position {
    place(text, offset, char::len_utf16)
}

pub fn chars_position(text: &str, offset: usize) -> Position {
    place(text, offset, |_| 1)
}

pub fn chars_range(text: &str, range: Range) -> Range {
    Range::new(
        chars_position(text, offset(text, range.start)),
        chars_position(text, offset(text, range.end)),
    )
}

pub fn offset_in(rope: &Rope, position: Position) -> usize {
    let row = position.line as usize;
    let line = rope.slice_line(row);
    rope.line_start_offset(row)
        + line.utf16_to_byte_idx((position.character as usize).min(line.len_utf16()))
}

pub fn position_in(rope: &Rope, offset: usize) -> Position {
    let place = rope.offset_to_point(offset);
    Position::new(
        place.row as u32,
        rope.slice_line(place.row).byte_to_utf16_idx(place.column) as u32,
    )
}

pub fn alike(old: impl Iterator<Item = u8>, new: impl Iterator<Item = u8>) -> usize {
    old.zip(new).take_while(|(old, new)| old == new).count()
}

pub fn change(old: &str, new: &str) -> Option<(Range, String)> {
    if old == new {
        return None;
    }
    let mut start = alike(old.bytes(), new.bytes());
    while !old.is_char_boundary(start) || !new.is_char_boundary(start) {
        start -= 1;
    }
    if old[..start].ends_with('\r') {
        start -= 1;
    }
    let mut kept = alike(old[start..].bytes().rev(), new[start..].bytes().rev());
    while !old.is_char_boundary(old.len() - kept) || !new.is_char_boundary(new.len() - kept) {
        kept -= 1;
    }
    if old[old.len() - kept..].starts_with('\n') && old[..old.len() - kept].ends_with('\r') {
        kept -= 1;
    }
    let range = Range::new(position(old, start), position(old, old.len() - kept));
    Some((range, new[start..new.len() - kept].to_owned()))
}

pub fn apply(text: &str, edits: &[TextEdit]) -> String {
    let mut spans = edits
        .iter()
        .map(|edit| {
            let start = offset(text, edit.range.start);
            (
                start,
                offset(text, edit.range.end).max(start),
                edit.new_text.as_str(),
            )
        })
        .collect::<Vec<_>>();
    spans.sort_by_key(|(start, end, _)| (*start, *end));
    let mut made = String::with_capacity(text.len());
    let mut copied = 0;
    for (start, end, new) in spans {
        if start < copied {
            continue;
        }
        made.push_str(&text[copied..start]);
        made.push_str(new);
        copied = end;
    }
    made.push_str(&text[copied..]);
    made
}

pub fn escaped(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' | b':' => {
                escaped.push(char::from(byte));
            }
            byte => escaped.push_str(&format!("%{byte:02X}")),
        }
    }
    escaped
}

pub fn uri(path: &Path) -> String {
    let start = if cfg!(windows) { "file:///" } else { "file://" };
    start.to_owned() + &escaped(&path.to_string_lossy().replace(MAIN_SEPARATOR, "/"))
}

pub fn decoded(text: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut left = text.bytes();
    while let Some(byte) = left.next() {
        if byte == b'%' {
            let digits = [left.next()?, left.next()?];
            bytes.push(u8::from_str_radix(std::str::from_utf8(&digits).ok()?, 16).ok()?);
        } else {
            bytes.push(byte);
        }
    }
    String::from_utf8(bytes).ok()
}

pub fn path(uri: &str) -> Option<PathBuf> {
    let path = decoded(uri.strip_prefix("file://")?)?;
    if cfg!(unix) {
        return Some(PathBuf::from(path));
    }
    let mut path = path.replace('/', "\\");
    match path.strip_prefix('\\') {
        Some(local) => {
            path = local.to_owned();
            if let Some(drive) = path.get_mut(..1) {
                drive.make_ascii_uppercase();
            }
        }
        None => path.insert_str(0, r"\\"),
    }
    Some(PathBuf::from(path))
}

pub fn workspace_edit(edit: &Value) -> Result<Vec<(PathBuf, Vec<TextEdit>)>, String> {
    let mut files: Vec<(PathBuf, Vec<TextEdit>)> = Vec::new();
    let mut add = |uri: &str, edits: &Value| -> Result<(), String> {
        let path = path(uri).ok_or_else(|| format!("{uri} is not a file on this PC"))?;
        let edits = serde_json::from_value::<Vec<TextEdit>>(edits.clone())
            .map_err(|error| error.to_string())?;
        match files.iter_mut().find(|(known, _)| *known == path) {
            Some((_, known)) => known.extend(edits),
            None => files.push((path, edits)),
        }
        Ok(())
    };
    if let Some(changes) = edit["documentChanges"].as_array() {
        for change in changes {
            if change["kind"].is_string() {
                return Err("Change also creates, renames or deletes files".to_owned());
            }
            add(
                change["textDocument"]["uri"].as_str().unwrap_or_default(),
                &change["edits"],
            )?;
        }
    } else {
        for (uri, edits) in edit["changes"].as_object().into_iter().flatten() {
            add(uri, edits)?;
        }
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn edit(from: (u32, u32), to: (u32, u32), new: &str) -> TextEdit {
        TextEdit::new(
            Range::new(Position::new(from.0, from.1), Position::new(to.0, to.1)),
            new.to_owned(),
        )
    }

    #[test]
    fn columns_count_utf16_units_for_the_server_and_letters_for_the_editor() {
        let text = "a\nb😀é x\n";
        let x = text.find('x').unwrap();
        assert_eq!(position(text, x), Position::new(1, 5));
        assert_eq!(chars_position(text, x), Position::new(1, 4));
        assert_eq!(offset(text, Position::new(1, 5)), x);
        assert_eq!(offset(text, Position::new(1, 99)), text.len() - 1);
        assert_eq!(offset(text, Position::new(9, 0)), text.len());
        assert_eq!(
            chars_range(text, Range::new(Position::new(1, 1), Position::new(1, 5))),
            Range::new(Position::new(1, 1), Position::new(1, 4))
        );
    }

    #[test]
    fn a_change_is_one_range_that_rebuilds_the_new_text() {
        for (old, new) in [
            ("let a = 1;\n", "let ab = 1;\n"),
            ("one\ntwo\nthree", "one\nthree"),
            ("é😀", "é😂"),
            ("aaaa", "aa"),
            ("a\r\nb", "a\nb"),
            ("", "x\ny"),
            ("x\ny", ""),
        ] {
            let (range, inserted) = change(old, new).unwrap();
            assert_eq!(apply(old, &[TextEdit::new(range, inserted)]), new);
        }
        assert_eq!(change("same", "same"), None);
    }

    #[test]
    fn edits_apply_from_the_places_in_the_old_text() {
        assert_eq!(
            apply(
                "😀 one two\nthree",
                &[edit((1, 0), (1, 5), "3"), edit((0, 3), (0, 6), "1")]
            ),
            "😀 1 two\n3"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_path_survives_the_trip_to_an_address_and_back() {
        let made = Path::new("/made up/ü#%/a.rs");
        assert_eq!(uri(made), "file:///made%20up/%C3%BC%23%25/a.rs");
        assert_eq!(path(&uri(made)), Some(made.to_owned()));
        assert_eq!(path("untitled:one"), None);
    }

    #[cfg(windows)]
    #[test]
    fn a_path_survives_the_trip_to_an_address_and_back() {
        let made = Path::new(r"C:\made up\ü#%\a.rs");
        assert_eq!(uri(made), "file:///C:/made%20up/%C3%BC%23%25/a.rs");
        assert_eq!(path(&uri(made)), Some(made.to_owned()));
        assert_eq!(path("file:///c%3A/x.ts"), Some(PathBuf::from(r"C:\x.ts")));
        assert_eq!(path("untitled:one"), None);
    }

    #[test]
    fn edits_in_several_files_are_gathered_by_file() {
        let one = json!([{ "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 1 } }, "newText": "b" }]);
        for edit in [
            json!({ "changes": { "file:///C:/a.rs": one, "file:///C:/b.rs": one } }),
            json!({ "documentChanges": [
                { "textDocument": { "uri": "file:///C:/a.rs", "version": 1 }, "edits": one },
                { "textDocument": { "uri": "file:///C:/b.rs", "version": null }, "edits": one },
            ] }),
        ] {
            let files = workspace_edit(&edit).unwrap();
            assert_eq!(files.len(), 2);
            assert_eq!(files[0].1[0].new_text, "b");
        }
        assert!(workspace_edit(&json!({ "documentChanges": [{ "kind": "delete" }] })).is_err());
    }
}
