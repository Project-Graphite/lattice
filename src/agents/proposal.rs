use super::edits::{Kind, Part};
use super::steps;
use super::text::{each, of};
use serde_json::{Value, json};
use std::iter;

#[derive(Clone, Debug, PartialEq)]
enum How {
    Swap(String, String),
    SwapAll(String, String),
    Swaps(Vec<(String, String)>),
    Whole(String),
    Parts(Vec<Part>),
    Gone,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Proposed {
    pub path: String,
    pub to: Option<String>,
    how: How,
}

fn unix(text: &str) -> String {
    text.replace("\r\n", "\n")
}

pub fn claude(tool: &str, input: &Value) -> Vec<Proposed> {
    let text = |name: &str| input[name].as_str().map(unix);
    let change = || {
        let how = match tool {
            "Write" => How::Whole(text("content")?),
            "Edit" => {
                let (old, new) = (text("old_string")?, text("new_string")?);
                if input["replace_all"] == true {
                    How::SwapAll(old, new)
                } else {
                    How::Swap(old, new)
                }
            }
            _ => return None,
        };
        Some(Proposed {
            path: text("file_path")?,
            to: None,
            how,
        })
    };
    change().into_iter().collect()
}

pub fn codex(changes: &Value) -> Vec<Proposed> {
    let changes = each(changes).map(|change| {
        let diff = of(&change["diff"]);
        Proposed {
            path: of(&change["path"]).to_owned(),
            to: change["kind"]["move_path"].as_str().map(str::to_owned),
            how: match change["kind"]["type"].as_str() {
                Some("add") => How::Whole(unix(diff)),
                Some("delete") => How::Gone,
                _ => How::Parts(steps::codex_parts(diff)),
            },
        }
    });
    changes.collect()
}

pub fn antigravity(tool: &str, input: &Value) -> Vec<Proposed> {
    let how = match tool {
        "write_file" => How::Whole(unix(of(&input["Content"]))),
        "edit_file" => {
            let swaps = steps::swapped(&json!({ "args": input })).into_iter();
            How::Swaps(swaps.map(|(old, new)| (unix(&old), unix(&new))).collect())
        }
        _ => return Vec::new(),
    };
    vec![Proposed {
        path: of(&input["Path"]).to_owned(),
        to: None,
        how,
    }]
}

fn swap(now: &str, old: &str, new: &str) -> Option<String> {
    now.contains(old).then(|| now.replacen(old, new, 1))
}

fn with_part(now: &str, part: &Part) -> Option<String> {
    let mut lines = now.split_inclusive('\n').collect::<Vec<_>>();
    let without = |gone: Kind| part.lines.iter().filter(move |line| line.kind != gone);
    let old = without(Kind::Added).map(|line| line.text.trim_end_matches('\r'));
    let old = old.collect::<Vec<_>>();
    let place = part.at..part.at + old.len();
    let held = lines.get(place.clone())?.iter();
    if !held.map(|line| line.trim_end_matches('\n')).eq(old) {
        return None;
    }
    let new = without(Kind::Removed).map(|line| {
        let ending = if line.unended { "" } else { "\n" };
        format!("{}{ending}", line.text.trim_end_matches('\r'))
    });
    let new = new.collect::<Vec<_>>();
    lines.splice(place, new.iter().map(String::as_str));
    Some(lines.concat())
}

impl Proposed {
    pub fn on(&self, now: &str) -> Option<String> {
        match &self.how {
            How::Swap(old, new) => {
                let line = format!("{old}\n");
                let takes_line = new.is_empty() && !old.ends_with('\n') && now.contains(&line);
                swap(now, if takes_line { &line } else { old }, new)
            }
            How::SwapAll(old, new) => now.contains(old).then(|| now.replace(old, new)),
            How::Swaps(swaps) => swaps
                .iter()
                .try_fold(now.to_owned(), |now, (old, new)| swap(&now, old, new)),
            How::Whole(text) => Some(text.clone()),
            How::Parts(parts) => parts
                .iter()
                .try_fold(now.to_owned(), |now, part| with_part(&now, part)),
            How::Gone => Some(String::new()),
        }
    }
}

pub fn rewritten(input: &Value, now: &str, wanted: &str) -> Value {
    let mut input = input.clone();
    if let Some(content) = input["content"].as_str() {
        input["content"] = if content.contains("\r\n") {
            wanted.replace('\n', "\r\n").into()
        } else {
            wanted.into()
        };
        return input;
    }
    let split = |text| str::split_inclusive(text, '\n').collect::<Vec<_>>();
    let (old, new) = (split(now), split(wanted));
    let same = |one: &mut dyn Iterator<Item = (&&str, &&str)>| {
        one.take_while(|(old, new)| old == new).count()
    };
    let mut above = same(&mut old.iter().zip(&new));
    let mut below = same(&mut old[above..].iter().rev().zip(new[above..].iter().rev()));
    let swapped = |above: usize, below: usize| old[above..old.len() - below].concat();
    let is_found_once = |text: &str| !text.is_empty() && now.find(text) == now.rfind(text);
    let mut more = 1;
    while (above, below) != (0, 0) && !is_found_once(&swapped(above, below)) {
        above = above.saturating_sub(more);
        below = below.saturating_sub(more);
        more *= 2;
    }
    if let Some(fields) = input.as_object_mut() {
        fields.remove("replace_all");
        fields.extend(iter::zip(
            ["old_string", "new_string"].map(str::to_owned),
            [
                swapped(above, below).into(),
                new[above..new.len() - below].concat().into(),
            ],
        ));
    }
    input
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit(old: &str, new: &str) -> Value {
        json!({"file_path": "a.txt", "old_string": old, "new_string": new})
    }

    fn on(change: &[Proposed], now: &str) -> Option<String> {
        change[0].on(now)
    }

    #[test]
    fn what_claude_code_proposes_is_shown_in_the_whole_file() {
        let now = "gate\nhinge\ngate\n";
        let told = |tool: &str, input: &Value| on(&claude(tool, input), now);
        assert_eq!(
            told("Edit", &edit("hinge", "oiled hinge")).as_deref(),
            Some("gate\noiled hinge\ngate\n")
        );
        assert_eq!(
            told("Edit", &edit("hinge\r\ngate", "gate")).as_deref(),
            Some("gate\ngate\n")
        );
        assert_eq!(
            told("Edit", &edit("hinge", "")).as_deref(),
            Some("gate\ngate\n")
        );
        assert_eq!(told("Edit", &edit("plum", "pear")), None);
        let mut every = edit("gate", "door");
        every["replace_all"] = true.into();
        assert_eq!(told("Edit", &every).as_deref(), Some("door\nhinge\ndoor\n"));
        let whole = json!({"file_path": "a.txt", "content": "door\r\n"});
        assert_eq!(told("Write", &whole).as_deref(), Some("door\n"));
        assert!(claude("Bash", &json!({"command": "ls"})).is_empty());
    }

    #[test]
    fn what_codex_and_antigravity_propose_is_shown_in_the_whole_file() {
        let now = "1\n2\n3\n4\n5\n6\n7\n8\n9";
        let patch = "@@ -1,2 +1,3 @@\n+0\n 1\n 2\n@@ -7,3 +8,2 @@\n 7\n-8\n-9\n+nine\n\\ No newline at end of file\n";
        let changes = codex(&json!([
            {"path": "a.txt", "kind": {"type": "update"}, "diff": patch},
            {"path": "b.txt", "kind": {"type": "add"}, "diff": "new\n"},
            {"path": "c.txt", "kind": {"type": "delete"}, "diff": "old\n"},
            {"path": "d.txt", "kind": {"type": "update", "move_path": "e.txt"},
                "diff": "\n\nMoved to: e.txt"},
        ]));
        assert_eq!(
            (changes[3].to.as_deref(), changes[0].to.as_deref()),
            (Some("e.txt"), None)
        );
        assert_eq!(changes[3].on("gate\n").as_deref(), Some("gate\n"));
        assert_eq!(
            changes[0].on(now).as_deref(),
            Some("0\n1\n2\n3\n4\n5\n6\n7\nnine")
        );
        assert_eq!(changes[0].on("1\nplum\n"), None);
        assert_eq!(changes[1].on("").as_deref(), Some("new\n"));
        assert_eq!(changes[2].on("old\n").as_deref(), Some(""));

        let several = json!({"Path": "a.txt", "Edits": [
            {"Target": "1", "Replacement": "one"}, {"Target": "9", "Replacement": "nine"}]});
        assert_eq!(
            on(&antigravity("edit_file", &several), now).as_deref(),
            Some("one\n2\n3\n4\n5\n6\n7\n8\nnine")
        );
        assert!(antigravity("run_command", &json!({})).is_empty());
    }

    #[test]
    fn a_changed_proposal_becomes_an_edit_that_fits_one_place() {
        let now = "gate\nhinge\ngate\nplum\n";
        for wanted in [
            "gate\noiled hinge\ngate\nplum\n",
            "gate\nhinge\ndoor\nplum\n",
            "gate\nhinge\ngate\ngate\nplum\n",
            "door\nhinge\ngate\npear\n",
            "gate\nhinge\ngate\n",
            "gate\nhinge\ngate\nplum",
            "",
        ] {
            let mut asked = edit("gate", "door");
            asked["replace_all"] = true.into();
            let input = rewritten(&asked, now, wanted);
            let old = input["old_string"].as_str().unwrap();
            assert_eq!(now.matches(old).count(), 1, "{wanted}");
            assert_eq!(input.get("replace_all"), None);
            assert_eq!(on(&claude("Edit", &input), now).as_deref(), Some(wanted));
        }
        let small = rewritten(&edit("gate", "door"), now, "gate\noiled\ngate\nplum\n");
        assert_eq!(small, edit("hinge\n", "oiled\n"));
        assert_eq!(rewritten(&edit("", "gate"), "", "door"), edit("", "door"));
        let whole = json!({"file_path": "a.txt", "content": "gate\r\nhinge\r\n"});
        assert_eq!(
            rewritten(&whole, now, "gate\noiled\n")["content"],
            "gate\r\noiled\r\n"
        );
    }
}
