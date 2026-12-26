use std::ops::Range;

#[derive(Debug)]
enum Inside {
    Object(Vec<(String, Node)>),
    List(Vec<Node>),
    Value,
}

#[derive(Debug)]
struct Node {
    at: Range<usize>,
    inside: Inside,
}

struct Reader<'a> {
    text: &'a str,
    at: usize,
}

const DEEPEST: usize = 64;

impl Reader<'_> {
    fn next(&self) -> Option<u8> {
        self.text.as_bytes().get(self.at).copied()
    }

    fn skip(&mut self) -> Result<(), String> {
        loop {
            let left = &self.text[self.at..];
            let space = left.len() - left.trim_start().len();
            self.at += space;
            let left = &left[space..];
            if left.starts_with("//") {
                self.at += left.find('\n').unwrap_or(left.len());
            } else if let Some(inside) = left.strip_prefix("/*") {
                let end = inside.find("*/").ok_or("a comment does not end")?;
                self.at += end + 4;
            } else {
                return Ok(());
            }
        }
    }

    fn string(&mut self) -> Result<String, String> {
        let from = self.at;
        self.at += 1;
        loop {
            match self.next() {
                Some(b'\\') => self.at += 2,
                Some(b'"') => break,
                Some(_) => self.at += 1,
                None => return Err("a text does not end".to_owned()),
            }
        }
        self.at += 1;
        let text = self.text.get(from..self.at);
        text.and_then(|text| serde_json::from_str(text).ok())
            .ok_or_else(|| "a text is not written the way JSON wants it".to_owned())
    }

    fn node(&mut self, depth: usize) -> Result<Node, String> {
        self.skip()?;
        let from = self.at;
        let inside = match self.next() {
            _ if depth > DEEPEST => return Err("it is nested too deep".to_owned()),
            Some(open @ (b'{' | b'[')) => {
                self.at += 1;
                let (mut entries, mut items) = (Vec::new(), Vec::new());
                loop {
                    self.skip()?;
                    match self.next() {
                        Some(b'}') if open == b'{' => break,
                        Some(b']') if open == b'[' => break,
                        Some(b'"') if open == b'{' => {
                            let name = self.string()?;
                            self.skip()?;
                            if self.next() != Some(b':') {
                                return Err(format!("nothing follows the name {name}"));
                            }
                            self.at += 1;
                            entries.push((name, self.node(depth + 1)?));
                        }
                        Some(_) if open == b'[' => items.push(self.node(depth + 1)?),
                        _ => return Err("a bracket does not close".to_owned()),
                    }
                    self.skip()?;
                    match self.next() {
                        Some(b',') => self.at += 1,
                        Some(b'}' | b']') => {}
                        _ => return Err("a comma is missing".to_owned()),
                    }
                }
                self.at += 1;
                if open == b'{' {
                    Inside::Object(entries)
                } else {
                    Inside::List(items)
                }
            }
            Some(b'"') => {
                self.string()?;
                Inside::Value
            }
            _ => {
                let left = &self.text[from..];
                let end = left
                    .find(|letter: char| ",]}/".contains(letter) || letter.is_whitespace())
                    .unwrap_or(left.len());
                serde_json::from_str::<serde_json::Value>(&left[..end])
                    .map_err(|_| "a value is not written the way JSON wants it")?;
                self.at += end;
                Inside::Value
            }
        };
        Ok(Node {
            at: from..self.at,
            inside,
        })
    }
}

fn read(text: &str) -> Result<Node, String> {
    let mut reader = Reader { text, at: 0 };
    if text.starts_with('\u{feff}') {
        reader.at = '\u{feff}'.len_utf8();
    }
    let node = reader.node(0)?;
    reader.skip()?;
    if reader.at != text.len() {
        return Err("something follows its end".to_owned());
    }
    Ok(node)
}

fn plain(text: &str, node: &Node) -> serde_json::Value {
    match &node.inside {
        Inside::Object(entries) => entries
            .iter()
            .map(|(name, node)| (name.clone(), plain(text, node)))
            .collect(),
        Inside::List(items) => items.iter().map(|node| plain(text, node)).collect(),
        Inside::Value => serde_json::from_str(&text[node.at.clone()]).unwrap_or_default(),
    }
}

pub fn value(text: &str) -> Result<serde_json::Value, String> {
    if text.trim().is_empty() {
        return Ok(serde_json::json!({}));
    }
    read(text).map(|node| plain(text, &node))
}

fn indent(text: &str, at: usize) -> &str {
    let start = text[..at].rfind('\n').map_or(0, |end| end + 1);
    let line = &text[start..at];
    &line[..line.len() - line.trim_start().len()]
}

fn put(text: &str, holder: &Node, last: Option<&Node>, entry: &str) -> String {
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let outside = indent(text, holder.at.start);
    let Some(last) = last else {
        let (start, end) = (holder.at.start + 1, holder.at.end - 1);
        return format!(
            "{}{}{newline}{outside}  {entry}{newline}{outside}{}",
            &text[..start],
            text[start..end].trim_end(),
            &text[end..]
        );
    };
    let end = last.at.end;
    let mut after = Reader { text, at: end };
    let has_comma = after.skip().is_ok() && after.next() == Some(b',');
    let from = if has_comma { after.at + 1 } else { end };
    let (space, from) = if text[holder.at.start..last.at.start].contains('\n') {
        let rest = text[from..].lines().next().unwrap_or_default();
        let is_free = rest.trim().is_empty() || rest.trim_start().starts_with("//");
        let from = if is_free { from + rest.len() } else { from };
        (format!("{newline}{}", indent(text, last.at.start)), from)
    } else {
        (" ".to_owned(), from)
    };
    let (before, behind) = if has_comma { ("", ",") } else { (",", "") };
    format!(
        "{}{before}{}{space}{entry}{behind}{}",
        &text[..end],
        &text[end..from],
        &text[from..]
    )
}

fn entry<'a>(node: &'a Node, name: &str) -> Option<&'a Node> {
    match &node.inside {
        Inside::Object(entries) => entries
            .iter()
            .rev()
            .find(|(known, _)| known == name)
            .map(|(_, node)| node),
        _ => None,
    }
}

pub fn set(text: &str, path: &[&str], new: &serde_json::Value) -> Result<String, String> {
    let text = if text.trim().is_empty() { "{}" } else { text };
    let root = read(text)?;
    let mut holder = &root;
    for (at, name) in path.iter().enumerate() {
        let Inside::Object(entries) = &holder.inside else {
            return Err(format!(
                "{} is not a group of settings",
                path[..at].join(".")
            ));
        };
        match entry(holder, name) {
            Some(found) if at + 1 == path.len() => {
                return Ok(format!(
                    "{}{new}{}",
                    &text[..found.at.start],
                    &text[found.at.end..]
                ));
            }
            Some(found) => holder = found,
            None => {
                let nested = path[at + 1..].iter().rev().fold(
                    new.clone(),
                    |inside, name| serde_json::json!({*name: inside}),
                );
                let entry = format!("{}: {nested}", serde_json::Value::from(*name));
                let last = entries.last().map(|(_, node)| node);
                return Ok(put(text, holder, last, &entry));
            }
        }
    }
    Err("nothing was named".to_owned())
}

fn at<'a>(root: &'a Node, path: &[&str]) -> Option<&'a Node> {
    path.iter().try_fold(root, |node, name| entry(node, name))
}

pub fn add(text: &str, path: &[&str], item: &str) -> Result<String, String> {
    let item = serde_json::Value::from(item);
    let root = if text.trim().is_empty() {
        None
    } else {
        Some(read(text)?)
    };
    match root.as_ref().and_then(|root| at(root, path)) {
        None => set(text, path, &serde_json::json!([item])),
        Some(list) => match &list.inside {
            Inside::List(items) if items.iter().any(|known| plain(text, known) == item) => {
                Ok(text.to_owned())
            }
            Inside::List(items) => Ok(put(text, list, items.last(), &item.to_string())),
            _ => Err(format!("{} is not a list", path.join("."))),
        },
    }
}

pub fn remove(text: &str, path: &[&str], item: &str) -> Result<String, String> {
    let root = read(text)?;
    let gone = "It is not there any more";
    let Inside::List(items) = &at(&root, path).ok_or(gone)?.inside else {
        return Err(format!("{} is not a list", path.join(".")));
    };
    let place = items
        .iter()
        .position(|known| plain(text, known) == item)
        .ok_or(gone)?;
    let found = &items[place].at;
    let mut after = Reader {
        text,
        at: found.end,
    };
    after.skip()?;
    let noted = &text[found.end..after.at];
    let (cut, kept) = if after.next() == Some(b',') && !noted.trim().is_empty() {
        (
            found.start..after.at + 1,
            noted.trim_start_matches([' ', '\t']),
        )
    } else if after.next() == Some(b',') {
        let from = text[..found.start].trim_end_matches([' ', '\t']).len();
        let whole = text[..from].ends_with('\n');
        let next = &text[after.at + 1..];
        let line = next.find('\n').filter(|end| next[..*end].trim().is_empty());
        let cut = match line {
            Some(end) if whole => from..after.at + 1 + end + 1,
            _ => found.start..text.len() - next.trim_start_matches(' ').len(),
        };
        (cut, "")
    } else if let Some(before) = place.checked_sub(1) {
        let mut comma = Reader {
            text,
            at: items[before].at.end,
        };
        comma.skip()?;
        let kept = &text[comma.at + 1..found.start];
        match kept.trim() {
            "" => (comma.at..found.end, ""),
            _ => (comma.at..found.end, kept.trim_end_matches([' ', '\t'])),
        }
    } else {
        (found.clone(), "")
    };
    Ok(format!("{}{kept}{}", &text[..cut.start], &text[cut.end..]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const GARDEN: &str = r#"// the gardener's own notes
{
  "color": "moss", // keep this
  "permissions": {
    /* what may be done */
    "allow": [
      "command(git status)",
      "command(git log)", // reads only
    ],
    "deny": ["read_file(.env)"]
  },
  "sandbox": false
}
"#;

    #[test]
    fn one_setting_changes_and_everything_else_stays() {
        let changed = set(GARDEN, &["sandbox"], &json!(true)).unwrap();
        assert_eq!(changed, GARDEN.replace("false", "true"));
        let changed = set(GARDEN, &["water", "often"], &json!("daily")).unwrap();
        assert_eq!(
            changed,
            GARDEN.replace(
                "\"sandbox\": false",
                "\"sandbox\": false,\n  \"water\": {\"often\":\"daily\"}"
            )
        );
        assert_eq!(value(&changed).unwrap()["water"]["often"], "daily");
        assert_eq!(
            set("", &["sandbox"], &json!(true)).unwrap(),
            "{\n  \"sandbox\": true\n}"
        );
        assert!(set(GARDEN, &["color", "shade"], &json!(1)).is_err());
    }

    #[test]
    fn a_rule_comes_and_goes_without_touching_the_others() {
        let allow = ["permissions", "allow"];
        let added = add(GARDEN, &allow, "command(npm test)").unwrap();
        assert_eq!(
            value(&added).unwrap()["permissions"]["allow"],
            json!([
                "command(git status)",
                "command(git log)",
                "command(npm test)"
            ])
        );
        for kept in ["// reads only", "/* what may be done */", "// keep this"] {
            assert!(added.contains(kept), "{added}");
        }
        assert_eq!(add(&added, &allow, "command(npm test)").unwrap(), added);
        assert_eq!(
            value(&remove(&added, &allow, "command(npm test)").unwrap()).unwrap(),
            value(GARDEN).unwrap()
        );
        let removed = remove(GARDEN, &allow, "command(git status)").unwrap();
        assert_eq!(
            removed,
            GARDEN.replace("      \"command(git status)\",\n", "")
        );
        let removed = remove(GARDEN, &["permissions", "deny"], "read_file(.env)").unwrap();
        assert_eq!(removed, GARDEN.replace("\"read_file(.env)\"", ""));
        let asks = add(GARDEN, &["permissions", "ask"], "command(rm)").unwrap();
        assert_eq!(
            value(&asks).unwrap()["permissions"]["ask"],
            json!(["command(rm)"])
        );
        assert!(remove(GARDEN, &allow, "command(rm)").is_err());
    }

    #[test]
    fn the_last_of_several_goes_with_the_comma_before_it() {
        let text = r#"{"allow": ["a", "b"]}"#;
        assert_eq!(
            remove(text, &["allow"], "b").unwrap(),
            r#"{"allow": ["a"]}"#
        );
        assert_eq!(
            remove(text, &["allow"], "a").unwrap(),
            r#"{"allow": ["b"]}"#
        );
        assert_eq!(
            add(r#"{"allow": []}"#, &["allow"], "a").unwrap(),
            "{\"allow\": [\n  \"a\"\n]}"
        );
        let noted = "[\"a\", // first\n \"b\"]";
        let left = remove(&format!("{{\"allow\": {noted}}}"), &["allow"], "b").unwrap();
        assert!(left.contains("// first"), "{left}");
        assert_eq!(value(&left).unwrap(), json!({"allow": ["a"]}));
        for (noted, kept) in [
            (r#"["a" /* first */, "b"]"#, r#"[/* first */ "b"]"#),
            (
                "[\n \"a\" // first\n , \"b\"\n]",
                "[\n // first\n  \"b\"\n]",
            ),
            (r#"["b", "a" /* first */,]"#, r#"["b", /* first */]"#),
        ] {
            let left = remove(&format!("{{\"allow\": {noted}}}"), &["allow"], "a").unwrap();
            assert_eq!(left, format!("{{\"allow\": {kept}}}"));
            assert_eq!(value(&left).unwrap(), json!({"allow": ["b"]}));
        }
    }

    #[test]
    fn a_file_with_a_mistake_is_refused() {
        for text in [
            "{",
            "{\"a\": }",
            "{\"a\": 1} x",
            "{\"a\" 1}",
            "[1 2]",
            "/* {}",
            "/*/ {}",
        ] {
            assert!(value(text).is_err(), "{text}");
            assert!(set(text, &["b"], &json!(1)).is_err(), "{text}");
        }
    }
}
