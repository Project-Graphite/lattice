use crate::browsers::{self, firefox_data, host, is_web, read_copy};
use rusqlite::Connection;
use serde_json::Value;
use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

const OTHER: &str = "Other bookmarks";
const MOBILE: &str = "Mobile bookmarks";
const TRIES: usize = 4;
const BETWEEN_TRIES: Duration = Duration::from_millis(200);
const ICON_LIMIT: usize = 64 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub browser: String,
    pub profile: String,
    pub program: PathBuf,
    pub folder: PathBuf,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub key: String,
    pub parent: Option<usize>,
    pub name: String,
    pub url: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reading {
    pub found: Vec<Found>,
    pub left_out: usize,
    keys: BTreeSet<String>,
}

struct Row {
    id: i64,
    kind: i64,
    name: String,
    url: Option<String>,
    guid: String,
}

impl Reading {
    pub fn pages(&self) -> usize {
        self.found.iter().filter(|one| one.url.is_some()).count()
    }

    pub fn folders(&self) -> usize {
        self.found.len() - self.pages()
    }

    fn push(&mut self, key: &str, parent: Option<usize>, name: &str, url: Option<&str>) -> usize {
        let mut unique = key.to_owned();
        let mut again = 1;
        while !self.keys.insert(unique.clone()) {
            again += 1;
            unique = format!("{key}#{again}");
        }
        self.found.push(Found {
            key: unique,
            parent,
            name: name.to_owned(),
            url: url.map(str::to_owned),
        });
        self.found.len() - 1
    }

    fn page(&mut self, key: &str, parent: Option<usize>, name: &str, url: &str) {
        if is_web(url) {
            self.push(key, parent, name, Some(url));
        } else {
            self.left_out += 1;
        }
    }

    fn gather(
        &mut self,
        key: &str,
        parent: Option<usize>,
        name: &str,
        fill: impl FnOnce(&mut Self, usize),
    ) {
        let at = self.push(key, parent, name, None);
        fill(self, at);
        if self.found.len() == at + 1 {
            self.found.pop();
        }
    }

    fn chromium(&mut self, folder: &Value, parent: Option<usize>) {
        for node in folder["children"].as_array().into_iter().flatten() {
            let name = node["name"].as_str().unwrap_or_default();
            let url = node["url"].as_str();
            let key = ["guid", "id"]
                .into_iter()
                .find_map(|field| node[field].as_str().filter(|key| !key.is_empty()))
                .map_or_else(
                    || format!("{parent:?}/{name}/{}", url.unwrap_or_default()),
                    str::to_owned,
                );
            if let Some(url) = url {
                self.page(&key, parent, name, url);
            } else {
                let at = self.push(&key, parent, name, None);
                self.chromium(node, Some(at));
            }
        }
    }

    fn firefox(&mut self, rows: &mut HashMap<i64, Vec<Row>>, root: i64, parent: Option<usize>) {
        let mut open = Vec::new();
        let mut inside = |id, parent, open: &mut Vec<_>| {
            open.extend(
                rows.remove(&id)
                    .into_iter()
                    .flatten()
                    .rev()
                    .map(|row| (row, parent)),
            );
        };
        inside(root, parent, &mut open);
        while let Some((row, parent)) = open.pop() {
            match (row.kind, row.url) {
                (1, Some(url)) => self.page(&row.guid, parent, &row.name, &url),
                (2, _) => {
                    let at = self.push(&row.guid, parent, &row.name, None);
                    inside(row.id, Some(at), &mut open);
                }
                _ => {}
            }
        }
    }
}

fn chromium(marks: &Value) -> Reading {
    let mut reading = Reading::default();
    let roots = &marks["roots"];
    reading.chromium(&roots["bookmark_bar"], None);
    reading.gather("other", None, OTHER, |reading, other| {
        reading.chromium(&roots["other"], Some(other));
        reading.gather("mobile", Some(other), MOBILE, |reading, mobile| {
            reading.chromium(&roots["synced"], Some(mobile));
        });
    });
    reading
}

fn firefox(database: &Path) -> rusqlite::Result<Reading> {
    let connection = Connection::open(database)?;
    let mut query = connection.prepare(
        "SELECT b.id, b.type, b.parent, b.title, p.url, b.guid
         FROM moz_bookmarks b LEFT JOIN moz_places p ON p.id = b.fk
         ORDER BY b.parent, b.position, b.id",
    )?;
    let mut rows: HashMap<i64, Vec<Row>> = HashMap::new();
    let mut found = query.query([])?;
    while let Some(row) = found.next()? {
        let id = row.get(0)?;
        rows.entry(row.get::<_, Option<i64>>(2)?.unwrap_or_default())
            .or_default()
            .push(Row {
                id,
                kind: row.get(1)?,
                name: row.get::<_, Option<String>>(3)?.unwrap_or_default(),
                url: row.get(4)?,
                guid: row
                    .get::<_, Option<String>>(5)?
                    .unwrap_or_else(|| id.to_string()),
            });
    }
    let roots = rows
        .values()
        .flatten()
        .map(|row| (row.guid.clone(), row.id))
        .collect::<HashMap<_, _>>();
    let mut reading = Reading::default();
    let mut fill = |reading: &mut Reading, guid: &str, parent| {
        if let Some(root) = roots.get(guid) {
            reading.firefox(&mut rows, *root, parent);
        }
    };
    fill(&mut reading, "toolbar_____", None);
    reading.gather("other", None, OTHER, |reading, other| {
        fill(reading, "unfiled_____", Some(other));
        for (guid, name) in [("menu________", "Bookmarks menu"), ("mobile______", MOBILE)] {
            reading.gather(guid, Some(other), name, |reading, at| {
                fill(reading, guid, Some(at));
            });
        }
    });
    Ok(reading)
}

fn marks(folder: &Path) -> PathBuf {
    let ours = folder.join("Bookmarks");
    if ours.is_file() {
        ours
    } else {
        folder.join("places.sqlite")
    }
}

fn read_once(folder: &Path, scratch: &Path) -> Result<Reading, String> {
    let file = marks(folder);
    if file.extension().is_some() {
        return read_copy(&file, scratch, firefox);
    }
    let marks = fs::read(&file).map_err(|error| error.to_string())?;
    serde_json::from_slice(&marks)
        .map(|marks| chromium(&marks))
        .map_err(|error| {
            if error.to_string().starts_with("recursion limit") {
                "folders are nested too deep".to_owned()
            } else {
                "the browser's file is damaged".to_owned()
            }
        })
}

pub fn read(folder: &Path, scratch: &Path) -> Result<Reading, String> {
    read_between(folder, scratch, || thread::sleep(BETWEEN_TRIES))
}

pub(super) fn read_between(
    folder: &Path,
    scratch: &Path,
    mut waits: impl FnMut(),
) -> Result<Reading, String> {
    let mut reading = read_once(folder, scratch);
    for _ in 1..TRIES {
        if reading.is_ok() {
            break;
        }
        waits();
        reading = read_once(folder, scratch);
    }
    reading
}

pub(super) fn firefox_profiles(list: &str, data: &Path) -> Vec<(String, PathBuf)> {
    list.split("\n[")
        .filter(|section| {
            section
                .trim_start_matches(['\u{feff}', '['])
                .starts_with("Profile")
        })
        .filter_map(|section| {
            let value = |wanted: &str| {
                section.lines().find_map(|line| {
                    let (key, value) = line.split_once('=')?;
                    (key.trim() == wanted).then(|| value.trim())
                })
            };
            let path = value("Path")?;
            let folder = if value("IsRelative") == Some("0") {
                PathBuf::from(path)
            } else {
                data.join(path)
            };
            Some((value("Name").unwrap_or(path).to_owned(), folder))
        })
        .collect()
}

pub fn sources() -> Vec<Source> {
    let mut seen = BTreeSet::new();
    browsers::installed()
        .into_iter()
        .flat_map(|browser| {
            let chromium = browser.profiles.iter().filter_map(|profile| {
                Some((
                    profile.name.clone(),
                    browsers::profile_folder(&browser.program, &profile.folder)?,
                ))
            });
            let firefox = firefox_data(&browser.program).into_iter().flat_map(|data| {
                fs::read_to_string(data.join("profiles.ini"))
                    .map(|list| firefox_profiles(&list, &data))
                    .unwrap_or_default()
            });
            chromium
                .chain(firefox)
                .map(|(profile, folder)| Source {
                    browser: browser.name.clone(),
                    profile,
                    program: browser.program.clone(),
                    folder,
                })
                .collect::<Vec<_>>()
        })
        .filter(|source| marks(&source.folder).is_file() && seen.insert(source.folder.clone()))
        .collect()
}

fn chosen_icons(
    database: &Path,
    wanted: &BTreeSet<&str>,
    pages: &str,
    picture: &str,
) -> rusqlite::Result<HashMap<String, Vec<u8>>> {
    let connection = Connection::open(database)?;
    let hosts = wanted
        .iter()
        .map(|url| host(url))
        .collect::<BTreeSet<&str>>();
    let mut query = connection.prepare(pages)?;
    let mut rows = query.query([])?;
    let mut chosen: HashMap<String, (bool, i64)> = HashMap::new();
    while let Some(row) = rows.next()? {
        let page = row.get::<_, String>(0)?;
        let is_saved = wanted.contains(page.as_str());
        let is_better = chosen
            .get(host(&page))
            .is_none_or(|(was_saved, _)| is_saved && !was_saved);
        if is_better && hosts.contains(host(&page)) {
            chosen.insert(host(&page).to_owned(), (is_saved, row.get(1)?));
        }
    }
    let mut query = connection.prepare(picture)?;
    let mut icons = HashMap::new();
    for (host, (_, icon)) in chosen {
        let found = query
            .query_map([icon], |row| row.get::<_, Vec<u8>>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        if let Some(found) = found
            .into_iter()
            .find(|found| !found.is_empty() && found.len() <= ICON_LIMIT)
        {
            icons.insert(host, found);
        }
    }
    Ok(icons)
}

pub fn icons(
    folder: &Path,
    scratch: &Path,
    reading: &Reading,
) -> Result<HashMap<String, Vec<u8>>, String> {
    let wanted = reading
        .found
        .iter()
        .filter_map(|one| one.url.as_deref())
        .collect::<BTreeSet<_>>();
    let (file, pages, picture) = if marks(folder).extension().is_some() {
        (
            "favicons.sqlite",
            "SELECT p.page_url, l.icon_id FROM moz_pages_w_icons p
             JOIN moz_icons_to_pages l ON l.page_id = p.id
             JOIN moz_icons i ON i.id = l.icon_id
             ORDER BY i.width < 32, i.width",
            "SELECT data FROM moz_icons WHERE id = ?1",
        )
    } else {
        (
            "Favicons",
            "SELECT page_url, icon_id FROM icon_mapping",
            "SELECT image_data FROM favicon_bitmaps WHERE icon_id = ?1
             ORDER BY width < 32, width",
        )
    };
    let file = folder.join(file);
    if !file.is_file() {
        return Ok(HashMap::new());
    }
    read_copy(&file, scratch, |copy| {
        chosen_icons(copy, &wanted, pages, picture)
    })
}
