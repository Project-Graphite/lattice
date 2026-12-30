pub mod sources;

use crate::browsers::{Saved, is_web};
use crate::settings;
use serde::{Deserialize, Serialize};
use sources::Found;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io;
use std::path::Path;

const PATH_SHOWN: usize = 3;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub id: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<u64>,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bookmarks {
    next: u64,
    entries: Vec<Entry>,
    sources: BTreeMap<String, BTreeMap<String, u64>>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Added {
    source: String,
    keys: Vec<String>,
    ids: BTreeSet<u64>,
    pub pages: usize,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Folder {
    pub id: u64,
    pub path: String,
}

pub fn load(path: &Path) -> io::Result<Bookmarks> {
    settings::load::<Bookmarks>(path).map(Bookmarks::sound)
}

impl Bookmarks {
    fn sound(mut self) -> Self {
        let mut seen = BTreeSet::new();
        self.entries
            .retain(|entry| entry.url.as_deref().is_none_or(is_web) && seen.insert(entry.id));
        let mut children: HashMap<Option<u64>, Vec<u64>> = HashMap::new();
        for entry in &self.entries {
            children.entry(entry.parent).or_default().push(entry.id);
        }
        let folders = self
            .entries
            .iter()
            .filter(|entry| entry.url.is_none())
            .map(|entry| entry.id)
            .collect::<BTreeSet<_>>();
        let mut reached = BTreeSet::new();
        let mut open = children.remove(&None).unwrap_or_default();
        while let Some(id) = open.pop() {
            reached.insert(id);
            if folders.contains(&id) {
                open.extend(children.remove(&Some(id)).unwrap_or_default());
            }
        }
        self.entries.retain(|entry| reached.contains(&entry.id));
        self.next = seen.last().map_or(0, |last| last + 1).max(self.next);
        self
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn get(&self, id: u64) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.id == id)
    }

    pub fn children(&self, parent: Option<u64>) -> impl Iterator<Item = &Entry> {
        self.entries
            .iter()
            .filter(move |entry| entry.parent == parent)
    }

    pub fn pages(&self, folder: u64) -> Vec<String> {
        self.children(Some(folder))
            .filter_map(|entry| entry.url.clone())
            .collect()
    }

    pub fn addresses(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().filter_map(|entry| entry.url.as_deref())
    }

    pub fn saved(&self, url: &str) -> Option<&Entry> {
        self.entries
            .iter()
            .find(|entry| entry.url.as_deref() == Some(url))
    }

    pub fn suggestions(&self) -> Vec<Saved> {
        self.entries
            .iter()
            .filter_map(|entry| {
                Some(Saved {
                    url: entry.url.clone()?,
                    title: entry.name.clone(),
                    weight: 0,
                    bookmark: true,
                })
            })
            .collect()
    }

    pub fn folders(&self) -> Vec<Folder> {
        let mut inside: HashMap<Option<u64>, Vec<&Entry>> = HashMap::new();
        for entry in self.entries.iter().filter(|entry| entry.url.is_none()) {
            inside.entry(entry.parent).or_default().push(entry);
        }
        let mut open = inside.remove(&None).unwrap_or_default();
        open.reverse();
        let mut found = Vec::new();
        while let Some(folder) = open.pop() {
            found.push(Folder {
                id: folder.id,
                path: self.path(folder),
            });
            open.extend(inside.remove(&Some(folder.id)).into_iter().flatten().rev());
        }
        found
    }

    fn path(&self, folder: &Entry) -> String {
        let mut names = vec![folder_name(&folder.name)];
        let mut above = folder.parent;
        while let Some(parent) = above.and_then(|id| self.get(id)) {
            if names.len() == PATH_SHOWN {
                names.push("…".to_owned());
                break;
            }
            names.push(folder_name(&parent.name));
            above = parent.parent;
        }
        names.reverse();
        names.join(" / ")
    }

    fn standing(&self, folder: Option<u64>) -> Option<u64> {
        folder.filter(|id| self.get(*id).is_some_and(|entry| entry.url.is_none()))
    }

    pub fn add(&mut self, parent: Option<u64>, name: &str, url: Option<String>) -> u64 {
        let parent = self.standing(parent);
        let id = self.next;
        self.next += 1;
        self.entries.push(Entry {
            id,
            parent,
            name: name.trim().to_owned(),
            url,
        });
        id
    }

    pub fn edit(&mut self, id: u64, name: &str, url: Option<String>) {
        if let Some(entry) = self.entries.iter_mut().find(|entry| entry.id == id) {
            entry.name = name.trim().to_owned();
            entry.url = url;
        }
    }

    pub fn is_within(&self, id: u64, folder: u64) -> bool {
        let mut above = Some(id);
        while let Some(at) = above {
            if at == folder {
                return true;
            }
            above = self.get(at).and_then(|entry| entry.parent);
        }
        false
    }

    pub fn place(&mut self, id: u64, parent: Option<u64>, before: Option<u64>) -> bool {
        let parent = self.standing(parent);
        if before == Some(id) || parent.is_some_and(|parent| self.is_within(parent, id)) {
            return false;
        }
        let Some(at) = self.entries.iter().position(|entry| entry.id == id) else {
            return false;
        };
        let mut entry = self.entries.remove(at);
        entry.parent = parent;
        let to = before
            .and_then(|before| self.entries.iter().position(|entry| entry.id == before))
            .unwrap_or(self.entries.len());
        self.entries.insert(to, entry);
        true
    }

    pub fn step(&mut self, id: u64, forward: bool) -> bool {
        let Some(parent) = self.get(id).map(|entry| entry.parent) else {
            return false;
        };
        let row = self
            .children(parent)
            .map(|entry| entry.id)
            .collect::<Vec<_>>();
        let at = row.iter().position(|other| *other == id).unwrap_or(0);
        if forward {
            at + 1 < row.len() && self.place(id, parent, row.get(at + 2).copied())
        } else {
            at > 0 && self.place(id, parent, Some(row[at - 1]))
        }
    }

    pub fn remove(&mut self, id: u64) {
        let mut inside: HashMap<Option<u64>, Vec<u64>> = HashMap::new();
        for entry in &self.entries {
            inside.entry(entry.parent).or_default().push(entry.id);
        }
        let mut gone = BTreeSet::new();
        let mut open = vec![id];
        while let Some(id) = open.pop() {
            gone.insert(id);
            open.extend(inside.remove(&Some(id)).unwrap_or_default());
        }
        self.entries.retain(|entry| !gone.contains(&entry.id));
    }

    pub fn bring_in(&mut self, source: &str, found: &[Found]) -> Added {
        let known = self.sources.entry(source.to_owned()).or_default();
        let homes = self
            .entries
            .iter()
            .map(|entry| (entry.id, entry.parent))
            .collect::<HashMap<_, _>>();
        let linked = found
            .iter()
            .filter_map(|one| known.get(&one.key).copied())
            .collect::<BTreeSet<_>>();
        let mut alike: HashMap<_, Vec<u64>> = HashMap::new();
        for entry in self.entries.iter().rev() {
            if !linked.contains(&entry.id) {
                alike
                    .entry((entry.parent, sameness(&entry.name, entry.url.as_deref())))
                    .or_default()
                    .push(entry.id);
            }
        }
        let mut added = Added {
            source: source.to_owned(),
            ..Added::default()
        };
        let mut next = self.next;
        let mut placed: Vec<Option<u64>> = Vec::with_capacity(found.len());
        let mut last: HashMap<Option<usize>, u64> = HashMap::new();
        let mut waiting: BTreeMap<Option<usize>, Vec<Entry>> = BTreeMap::new();
        let mut before: HashMap<u64, Vec<Entry>> = HashMap::new();
        let mut after: HashMap<u64, Vec<Entry>> = HashMap::new();
        for one in found {
            let into = match one.parent {
                None => Some(None),
                Some(at) => placed[at].map(Some),
            };
            let old = match known.get(&one.key) {
                Some(id) if !homes.contains_key(id) => {
                    placed.push(None);
                    continue;
                }
                Some(id) => Some(*id),
                None => {
                    let Some(into) = into else {
                        placed.push(None);
                        continue;
                    };
                    let same = alike
                        .get_mut(&(into, sameness(&one.name, one.url.as_deref())))
                        .and_then(Vec::pop);
                    known.insert(one.key.clone(), same.unwrap_or(next));
                    added.keys.push(one.key.clone());
                    same
                }
            };
            if let Some(id) = old {
                placed.push(Some(id));
                if Some(homes[&id]) == into {
                    before
                        .entry(id)
                        .or_default()
                        .append(&mut waiting.remove(&one.parent).unwrap_or_default());
                    last.insert(one.parent, id);
                }
                continue;
            }
            placed.push(Some(next));
            added.ids.insert(next);
            added.pages += usize::from(one.url.is_some());
            last.get(&one.parent)
                .map_or_else(
                    || waiting.entry(one.parent).or_default(),
                    |id| after.entry(*id).or_default(),
                )
                .push(Entry {
                    id: next,
                    parent: into.flatten(),
                    name: one.name.clone(),
                    url: one.url.clone(),
                });
            next += 1;
        }
        drop(alike);
        self.next = next;
        for entry in std::mem::take(&mut self.entries) {
            let id = entry.id;
            self.entries
                .extend(before.remove(&id).into_iter().flatten());
            self.entries.push(entry);
            self.entries.extend(after.remove(&id).into_iter().flatten());
        }
        self.entries.extend(waiting.into_values().flatten());
        added
    }

    pub fn news(&self, source: &str, found: &[Found]) -> usize {
        self.clone().bring_in(source, found).ids.len()
    }

    pub fn take_back(&mut self, added: &Added) {
        let homes = self
            .entries
            .iter()
            .map(|entry| (entry.id, entry.parent))
            .collect::<HashMap<_, _>>();
        let mut kept = BTreeSet::new();
        for (id, parent) in &homes {
            if added.ids.contains(id) {
                continue;
            }
            let mut above = *parent;
            while let Some(id) = above.filter(|id| kept.insert(*id)) {
                above = homes[&id];
            }
        }
        self.entries
            .retain(|entry| !added.ids.contains(&entry.id) || kept.contains(&entry.id));
        if let Some(known) = self.sources.get_mut(&added.source) {
            for key in &added.keys {
                known.remove(key);
            }
            if known.is_empty() {
                self.sources.remove(&added.source);
            }
        }
    }
}

impl Added {
    pub fn is_nothing(&self) -> bool {
        self.ids.is_empty()
    }

    pub fn folders(&self) -> usize {
        self.ids.len() - self.pages
    }
}

fn sameness(name: &str, url: Option<&str>) -> (bool, String) {
    (url.is_some(), url.unwrap_or(name).to_owned())
}

pub fn one_line(text: &str) -> String {
    text.split_whitespace()
        .flat_map(|word| [" ", word])
        .skip(1)
        .flat_map(str::chars)
        .filter(|letter| !letter.is_control())
        .take(120)
        .collect()
}

pub fn folder_name(name: &str) -> String {
    let name = one_line(name);
    if name.is_empty() {
        "Unnamed folder".to_owned()
    } else {
        name
    }
}

pub fn page_name(name: &str, url: &str) -> String {
    let name = one_line(name);
    if name.is_empty() {
        let address = url.split_once("://").map_or(url, |(_, rest)| rest);
        one_line(address.trim_end_matches('/'))
    } else {
        name
    }
}

#[cfg(test)]
mod tests;
