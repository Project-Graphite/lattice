pub mod adapters;
pub mod client;
pub mod configs;

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub adapters: BTreeMap<String, Vec<String>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Breakpoint {
    pub line: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub condition: Option<String>,
}

pub fn expression_at(text: &str, offset: usize) -> Option<&str> {
    let part = |letter: char| letter.is_alphanumeric() || matches!(letter, '_' | '$');
    let end = offset
        + text[offset..]
            .find(|letter| !part(letter))
            .unwrap_or(text.len() - offset);
    let start = text[..offset]
        .rfind(|letter| !part(letter) && letter != '.')
        .map_or(0, |at| {
            at + text[at..].chars().next().map_or(0, char::len_utf8)
        });
    let found = &text[start..end];
    found
        .starts_with(|letter: char| part(letter) && !letter.is_numeric())
        .then_some(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_expression_under_the_pointer_ends_with_the_name_it_is_on() {
        let text = "é = self.items.count + 42;";
        let at = |name: &str| expression_at(text, text.find(name).unwrap() + 1);
        assert_eq!(at("self"), Some("self"));
        assert_eq!(at("items"), Some("self.items"));
        assert_eq!(at("count"), Some("self.items.count"));
        assert_eq!(at("42"), None);
        assert_eq!(expression_at(text, 0), Some("é"));
        assert_eq!(expression_at(text, text.len()), None);
    }
}
