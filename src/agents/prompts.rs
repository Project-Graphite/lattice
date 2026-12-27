use crate::files;
use std::fs;
use std::path::Path;

pub struct Prompt {
    pub name: String,
    pub about: String,
    pub text: String,
}

pub fn of(folder: &Path) -> Vec<Prompt> {
    let files = files::with_ending(folder, "md").into_iter();
    files
        .filter_map(|path| {
            let whole = fs::read_to_string(&path).ok()?.replace("\r\n", "\n");
            let (head, text) = whole
                .strip_prefix("---\n")
                .and_then(|rest| rest.split_once("\n---\n"))
                .unwrap_or(("", &whole));
            let said = |key: &str| {
                let said = head.lines().find_map(|line| line.strip_prefix(key));
                said.map(|said| said.trim().trim_matches(['"', '\'']))
                    .filter(|said| !said.is_empty())
            };
            let name = path.file_stem()?.to_string_lossy().into_owned();
            (!name.contains(' ')).then(|| Prompt {
                name,
                about: said("description:")
                    .or(said("argument-hint:"))
                    .unwrap_or("Your own prompt")
                    .to_owned(),
                text: text.trim().to_owned(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_prompt_is_a_file_and_may_say_what_it_is_for() {
        let folder = std::env::temp_dir().join(format!("lattice-prompts-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let put = |name: &str, text: &str| fs::write(folder.join(name), text).unwrap();
        put(
            "prune.md",
            "---\r\ndescription: \"Cuts dead wood\"\r\nargument-hint: [tree]\r\n---\r\nPrune the tree.\r\n",
        );
        put(
            "water.md",
            "---\nargument-hint: [row]\n---\nWater this row.\n",
        );
        put("plain.md", "Look at the orchard.\n---\nThen rest.\n");
        put("notes.txt", "Not a prompt");
        put("two words.md", "Cannot be typed as a command");
        let read = of(&folder)
            .into_iter()
            .map(|prompt| (prompt.name, prompt.about, prompt.text))
            .collect::<Vec<_>>();
        fs::remove_dir_all(&folder).unwrap();
        let prompt = |name: &str, about: &str, text: &str| (name.into(), about.into(), text.into());
        assert_eq!(
            read,
            [
                prompt(
                    "plain",
                    "Your own prompt",
                    "Look at the orchard.\n---\nThen rest."
                ),
                prompt("prune", "Cuts dead wood", "Prune the tree."),
                prompt("water", "[row]", "Water this row."),
            ]
        );
        assert!(of(&folder).is_empty());
    }
}
