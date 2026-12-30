use super::sources::{Reading, firefox_profiles, icons, read, read_between};
use super::*;
use rusqlite::Connection;
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;

const TREES: u64 = 300;
const PROFILE: &str = "one";

struct Random(u64);

impl Random {
    fn below(&mut self, most: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 11) as usize % most
    }
}

#[derive(Clone)]
struct Node {
    key: String,
    name: String,
    url: Option<String>,
    inside: Vec<Node>,
}

type Shape = Vec<(usize, String, Option<String>)>;

fn node(random: &mut Random, key: usize) -> Node {
    let word = ["Docs", "Mail", "", "أخبار اليوم", "Work"][random.below(5)];
    Node {
        key: key.to_string(),
        name: word.to_owned(),
        url: (random.below(3) > 0).then(|| format!("https://{}.test/", random.below(12))),
        inside: Vec::new(),
    }
}

fn grow(random: &mut Random, nodes: &mut Vec<Node>, new: Node) {
    let folders = (0..nodes.len())
        .filter(|&at| nodes[at].url.is_none())
        .collect::<Vec<_>>();
    if !folders.is_empty() && random.below(3) > 0 {
        let at = folders[random.below(folders.len())];
        return grow(random, &mut nodes[at].inside, new);
    }
    nodes.insert(random.below(nodes.len() + 1), new);
}

fn tree(random: &mut Random, size: usize) -> Vec<Node> {
    let mut nodes = Vec::new();
    for key in 0..size {
        let new = node(random, key);
        grow(random, &mut nodes, new);
    }
    nodes
}

fn flat(nodes: &[Node], parent: Option<usize>, into: &mut Vec<Found>) {
    for node in nodes {
        into.push(Found {
            key: node.key.clone(),
            parent,
            name: node.name.clone(),
            url: node.url.clone(),
        });
        let at = into.len() - 1;
        flat(&node.inside, Some(at), into);
    }
}

fn found(nodes: &[Node]) -> Vec<Found> {
    let mut into = Vec::new();
    flat(nodes, None, &mut into);
    into
}

fn wanted(nodes: &[Node], depth: usize) -> Shape {
    nodes
        .iter()
        .flat_map(|node| {
            let own = (depth, node.name.clone(), node.url.clone());
            [own].into_iter().chain(wanted(&node.inside, depth + 1))
        })
        .collect()
}

fn shape(all: &Bookmarks, parent: Option<u64>, depth: usize) -> Shape {
    all.children(parent)
        .flat_map(|entry| {
            let own = (depth, entry.name.clone(), entry.url.clone());
            [own]
                .into_iter()
                .chain(shape(all, Some(entry.id), depth + 1))
        })
        .collect()
}

fn disturb(random: &mut Random, all: &mut Bookmarks) {
    for _ in 0..random.below(8) {
        let ids = all.entries.iter().map(|entry| entry.id).collect::<Vec<_>>();
        if ids.is_empty() {
            return;
        }
        let id = ids[random.below(ids.len())];
        let folders = all.folders();
        let into = match random.below(folders.len() + 1) {
            0 => None,
            at => Some(folders[at - 1].id),
        };
        match random.below(5) {
            0 => all.remove(id),
            1 => {
                let url = all.get(id).and_then(|entry| entry.url.clone());
                all.edit(id, "Renamed", url);
            }
            2 => {
                all.add(into, "Mine", Some("https://mine.test/".to_owned()));
            }
            3 => {
                all.step(id, random.below(2) == 0);
            }
            _ => {
                let row = all.children(into).map(|entry| entry.id).collect::<Vec<_>>();
                let before = row.get(random.below(row.len() + 1)).copied();
                all.place(id, into, before);
            }
        }
    }
}

fn each(check: impl Fn(&mut Random, Vec<Node>)) {
    for seed in 1..=TREES {
        let mut random = Random(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let size = random.below(60);
        let nodes = tree(&mut random, size);
        check(&mut random, nodes);
    }
}

#[test]
fn bookmarks_come_in_with_their_folders_and_order_and_only_once() {
    each(|_, nodes| {
        let (mut all, found) = (Bookmarks::default(), found(&nodes));
        assert_eq!(all.news(PROFILE, &found), found.len());
        let added = all.bring_in(PROFILE, &found);
        assert_eq!(added.pages + added.folders(), found.len());
        assert_eq!(shape(&all, None, 0), wanted(&nodes, 0));
        let before = all.clone();
        assert!(all.bring_in(PROFILE, &found).is_nothing());
        assert_eq!(all, before);
        assert!(all.bring_in("another browser", &found).is_nothing());
        assert_eq!(all.entries, before.entries);
    });
}

#[test]
fn what_is_new_in_the_browser_comes_to_its_place() {
    each(|random, mut nodes| {
        let mut all = Bookmarks::default();
        all.bring_in(PROFILE, &found(&nodes));
        let count = random.below(12);
        for key in 0..count {
            let new = node(random, 1_000 + key);
            grow(random, &mut nodes, new);
        }
        let added = all.bring_in(PROFILE, &found(&nodes));
        assert_eq!(added.pages + added.folders(), count);
        assert_eq!(shape(&all, None, 0), wanted(&nodes, 0));
    });
}

#[test]
fn what_was_changed_in_lattice_stays_changed() {
    each(|random, nodes| {
        let (mut all, found) = (Bookmarks::default(), found(&nodes));
        all.bring_in(PROFILE, &found);
        disturb(random, &mut all);
        let before = all.entries.clone();
        assert!(all.bring_in(PROFILE, &found).is_nothing());
        assert_eq!(all.entries, before);
    });
}

#[test]
fn a_page_added_to_a_removed_folder_stays_away() {
    let page = |key: &str| Node {
        key: key.to_owned(),
        name: key.to_owned(),
        url: Some(format!("https://{key}.test/")),
        inside: Vec::new(),
    };
    let mut nodes = vec![
        Node {
            key: "folder".to_owned(),
            name: "Old".to_owned(),
            url: None,
            inside: vec![page("a")],
        },
        page("b"),
    ];
    let mut all = Bookmarks::default();
    all.bring_in(PROFILE, &found(&nodes));
    let folder = all.children(None).next().unwrap().id;
    all.remove(folder);
    nodes[0].inside.push(page("c"));
    nodes.push(page("d"));
    assert_eq!(all.bring_in(PROFILE, &found(&nodes)).pages, 1);
    assert_eq!(shape(&all, None, 0), wanted(&[page("b"), page("d")], 0));
}

#[test]
fn one_press_takes_exactly_the_import_back() {
    each(|random, nodes| {
        let mut all = Bookmarks::default();
        let own = tree(random, 10);
        all.bring_in("own", &found(&own));
        let before = all.clone();
        let added = all.bring_in(PROFILE, &found(&nodes));
        all.take_back(&added);
        assert_eq!(all.entries, before.entries);
        if !added.keys.is_empty() {
            assert_eq!(all.sources, before.sources);
        }
        let added = all.bring_in(PROFILE, &found(&nodes));
        let folders = all.folders();
        if let Some(folder) = folders.get(random.below(folders.len().max(1))) {
            let mine = all.add(
                Some(folder.id),
                "Mine",
                Some("https://mine.test/".to_owned()),
            );
            all.take_back(&added);
            assert_eq!(all.get(mine).unwrap().parent, Some(folder.id));
            assert_eq!(all.clone().sound(), all);
            let count = before.entries.len();
            let extra = all.entries.len() - count - 1;
            let mut above = all.get(folder.id).map(|entry| entry.id);
            let mut kept = 0;
            while let Some(id) = above {
                kept += usize::from(before.get(id).is_none());
                above = all.get(id).unwrap().parent;
            }
            assert_eq!(extra, kept);
        }
    });
}

#[test]
fn moves_lose_nothing_and_no_folder_lands_in_itself() {
    each(|random, nodes| {
        let mut all = Bookmarks::default();
        all.bring_in(PROFILE, &found(&nodes));
        for _ in 0..20 {
            let count = all.entries.len();
            if count == 0 {
                return;
            }
            let id = all.entries[random.below(count)].id;
            let folders = all.folders();
            let into = folders.get(random.below(folders.len() + 1));
            let into = into.map(|folder| folder.id);
            let before = all.children(into).next().map(|entry| entry.id);
            let refused = into.is_some_and(|into| all.is_within(into, id)) || before == Some(id);
            assert_eq!(all.place(id, into, before), !refused);
            if !refused {
                assert_eq!(all.children(into).next().unwrap().id, id);
            }
            assert_eq!(shape(&all, None, 0).len(), count);
        }
    });
}

#[test]
fn nothing_is_lost_in_a_folder_that_is_gone() {
    each(|random, nodes| {
        let mut all = Bookmarks::default();
        all.bring_in(PROFILE, &found(&nodes));
        let known = all.entries.iter().map(|entry| entry.id);
        let known = known.collect::<Vec<_>>();
        for _ in 0..10 {
            if known.is_empty() {
                return;
            }
            let into = Some(known[random.below(known.len())]);
            if random.below(3) == 0 {
                all.remove(known[random.below(known.len())]);
            }
            all.place(known[random.below(known.len())], into, None);
            all.add(into, "new", None);
            assert_eq!(shape(&all, None, 0).len(), all.entries.len());
            assert_eq!(all.clone().sound(), all);
        }
    });
}

#[test]
fn a_bookmark_steps_past_its_neighbour_and_stops_at_the_ends() {
    let mut all = Bookmarks::default();
    let [a, folder, b] = [
        ("a", Some("https://a.test/")),
        ("folder", None),
        ("b", Some("https://b.test/")),
    ]
    .map(|(name, url)| all.add(None, name, url.map(str::to_owned)));
    all.add(Some(folder), "inside", Some("https://c.test/".to_owned()));
    let row = |all: &Bookmarks| all.children(None).map(|entry| entry.id).collect::<Vec<_>>();
    assert!(!all.step(a, false));
    assert!(all.step(a, true));
    assert_eq!(row(&all), [folder, a, b]);
    assert!(all.step(a, true));
    assert_eq!(row(&all), [folder, b, a]);
    assert!(!all.step(a, true));
    assert!(all.step(a, false));
    assert_eq!(row(&all), [folder, a, b]);
}

#[test]
fn a_file_with_impossible_bookmarks_still_opens() {
    let all: Bookmarks = serde_json::from_value(json!({"next": 1, "entries": [
        {"id": 1, "name": "Good", "url": "https://a.test/"},
        {"id": 2, "name": "Script", "url": "javascript:alert(1)"},
        {"id": 3, "parent": 4, "name": "Round"},
        {"id": 4, "parent": 3, "name": "and round"},
        {"id": 5, "parent": 99, "name": "Lost", "url": "https://b.test/"},
        {"id": 6, "parent": 1, "name": "Under a page", "url": "https://c.test/"},
        {"id": 1, "name": "Twice", "url": "https://d.test/"},
        {"id": 8, "parent": 7, "name": "Child first", "url": "https://e.test/"},
        {"id": 7, "name": "Folder"}]}))
    .unwrap();
    let mut all = all.sound();
    let names = shape(&all, None, 0);
    let names = names.iter().map(|(_, name, _)| name.as_str());
    assert_eq!(names.collect::<Vec<_>>(), ["Good", "Folder", "Child first"]);
    assert_eq!(all.add(None, "New", None), 9);
}

#[test]
fn names_show_on_one_line_and_never_empty() {
    assert_eq!(folder_name(" \n\t"), "Unnamed folder");
    assert_eq!(page_name("", "https://a.test/b/"), "a.test/b");
    assert_eq!(page_name(" one\r\n two\u{7} ", "https://a.test"), "one two");
    assert_eq!(page_name("أخبار اليوم", "https://a.test"), "أخبار اليوم");
    assert_eq!(folder_name(&"long ".repeat(9_000)).chars().count(), 120);
    let mut all = Bookmarks::default();
    let mut parent = None;
    for name in ["One", "", "Three", "Four"] {
        parent = Some(all.add(parent, name, None));
    }
    let paths = all.folders().into_iter().map(|folder| folder.path);
    assert_eq!(
        paths.collect::<Vec<_>>(),
        [
            "One",
            "One / Unnamed folder",
            "One / Unnamed folder / Three",
            "… / Unnamed folder / Three / Four",
        ]
    );
}

struct Profile {
    folder: PathBuf,
    scratch: PathBuf,
}

impl Profile {
    fn new(name: &str) -> Self {
        let folder =
            std::env::temp_dir().join(format!("lattice-marks-{name}-{}", std::process::id()));
        let scratch = folder.join("scratch");
        fs::create_dir_all(&scratch).unwrap();
        Self { folder, scratch }
    }

    fn write(&self, marks: &Value) {
        fs::write(self.folder.join("Bookmarks"), marks.to_string()).unwrap();
    }

    fn read(&self) -> Result<Reading, String> {
        let read = read(&self.folder, &self.scratch);
        assert_eq!(fs::read_dir(&self.scratch).unwrap().count(), 0);
        read
    }

    fn database(&self, name: &str, script: &str) -> Connection {
        let database = Connection::open(self.folder.join(name)).unwrap();
        database.execute_batch(script).unwrap();
        database
    }
}

impl Drop for Profile {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.folder).ok();
    }
}

fn names(reading: &Reading) -> Vec<(Option<usize>, &str)> {
    let found = reading.found.iter();
    found.map(|one| (one.parent, one.name.as_str())).collect()
}

fn page(name: &str, url: &str) -> Value {
    json!({"type": "url", "guid": name, "name": name, "url": url})
}

fn folder(name: &str, inside: &[Value]) -> Value {
    json!({"type": "folder", "guid": name, "name": name, "children": inside})
}

#[test]
fn a_chromium_profile_is_read_without_touching_it() {
    let profile = Profile::new("chromium");
    let marks = json!({"roots": {
        "bookmark_bar": folder("bar", &[
            page("Docs", "https://docs.test/"),
            folder("Work", &[page("Mail", "https://mail.test/"), folder("Deep", &[])]),
            page("Script", "javascript:alert(1)"),
            page("Settings", "edge://settings/"),
        ]),
        "other": folder("other", &[page("Loose", "https://loose.test/")]),
        "synced": folder("synced", &[page("Phone", "https://phone.test/")]),
        "trash": folder("trash", &[page("Gone", "https://gone.test/")]),
    }});
    profile.write(&marks);
    let before = fs::read(profile.folder.join("Bookmarks")).unwrap();
    let reading = profile.read().unwrap();
    assert_eq!(
        names(&reading),
        [
            (None, "Docs"),
            (None, "Work"),
            (Some(1), "Mail"),
            (Some(1), "Deep"),
            (None, "Other bookmarks"),
            (Some(4), "Loose"),
            (Some(4), "Mobile bookmarks"),
            (Some(6), "Phone"),
        ]
    );
    assert_eq!((reading.pages(), reading.folders()), (4, 4));
    assert_eq!(reading.left_out, 2);
    assert_eq!(fs::read(profile.folder.join("Bookmarks")).unwrap(), before);
    profile.write(
        &json!({"roots": {"bookmark_bar": folder("bar", &[page("Docs", "https://a.test/")]),
        "other": folder("other", &[page("Script", "javascript:void(0)")])}}),
    );
    assert_eq!(names(&profile.read().unwrap()), [(None, "Docs")]);
}

#[test]
fn a_firefox_profile_is_read_with_what_is_not_written_back_yet() {
    let profile = Profile::new("firefox");
    let database = profile.database(
        "places.sqlite",
        "PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 0;
         CREATE TABLE moz_places (id INTEGER PRIMARY KEY, url TEXT);
         CREATE TABLE moz_bookmarks (id INTEGER PRIMARY KEY, type INTEGER, fk INTEGER,
            parent INTEGER, position INTEGER, title TEXT, guid TEXT);
         INSERT INTO moz_places VALUES (1, 'https://docs.test/'), (2, 'place:sort=8'), (3, 'https://late.test/');
         INSERT INTO moz_bookmarks VALUES
            (1, 2, NULL, 0, 0, '', 'root________'),
            (2, 2, NULL, 1, 0, 'menu', 'menu________'),
            (3, 2, NULL, 1, 1, 'toolbar', 'toolbar_____'),
            (4, 2, NULL, 1, 2, 'tags', 'tags________'),
            (5, 2, NULL, 1, 3, 'unfiled', 'unfiled_____'),
            (6, 2, NULL, 1, 4, 'mobile', 'mobile______'),
            (7, 2, NULL, 3, 1, 'Second', 'second'),
            (8, 1, 1, 3, 0, 'First', 'first'),
            (9, 3, NULL, 7, 0, NULL, 'line'),
            (10, 1, 2, 7, 1, 'Recent', 'recent'),
            (11, 1, 1, 7, 2, NULL, 'unnamed'),
            (12, 1, 1, 4, 0, 'Tagged', 'tagged');
         PRAGMA wal_checkpoint(TRUNCATE);
         INSERT INTO moz_bookmarks VALUES (13, 1, 3, 2, 0, 'Late', 'late');",
    );
    assert!(profile.folder.join("places.sqlite-wal").is_file());
    let before = fs::read(profile.folder.join("places.sqlite")).unwrap();
    let reading = profile.read().unwrap();
    assert_eq!(
        names(&reading),
        [
            (None, "First"),
            (None, "Second"),
            (Some(1), ""),
            (None, "Other bookmarks"),
            (Some(3), "Bookmarks menu"),
            (Some(4), "Late"),
        ]
    );
    assert_eq!(reading.left_out, 1);
    let after = fs::read(profile.folder.join("places.sqlite")).unwrap();
    assert_eq!(after, before);
    drop(database);
}

#[test]
fn a_folder_that_holds_itself_ends() {
    let profile = Profile::new("round");
    drop(profile.database(
        "places.sqlite",
        "CREATE TABLE moz_places (id INTEGER PRIMARY KEY, url TEXT);
         CREATE TABLE moz_bookmarks (id INTEGER PRIMARY KEY, type INTEGER, fk INTEGER,
            parent INTEGER, position INTEGER, title TEXT, guid TEXT);
         INSERT INTO moz_bookmarks VALUES
            (3, 2, NULL, 7, 0, 'toolbar', 'toolbar_____'), (7, 2, NULL, 3, 0, 'In', 'in');",
    ));
    assert_eq!(profile.read().unwrap().folders(), 2);
}

#[test]
fn a_damaged_or_too_deep_file_is_refused_whole() {
    let profile = Profile::new("damaged");
    let file = profile.folder.join("Bookmarks");
    fs::write(&file, r#"{"roots": {"bookmark_bar": {"children": ["#).unwrap();
    assert_eq!(profile.read().unwrap_err(), "the browser's file is damaged");
    let mut deep = page("Bottom", "https://a.test/");
    for _ in 0..200 {
        deep = folder("Down", &[deep]);
    }
    profile.write(&json!({"roots": {"bookmark_bar": deep}}));
    assert_eq!(profile.read().unwrap_err(), "folders are nested too deep");
    let mut deep = page("Bottom", "https://a.test/");
    for _ in 0..50 {
        deep = folder("Down", &[deep]);
    }
    profile.write(&json!({"roots": {"bookmark_bar": deep}}));
    assert_eq!(profile.read().unwrap().pages(), 1);
    fs::remove_file(&file).unwrap();
    fs::write(profile.folder.join("places.sqlite"), "not a database").unwrap();
    assert!(profile.read().is_err());
}

#[test]
fn a_file_its_browser_is_writing_is_read_a_moment_later() {
    let profile = Profile::new("writing");
    let file = profile.folder.join("Bookmarks");
    let whole =
        json!({"roots": {"bookmark_bar": folder("bar", &[page("Docs", "https://a.test/")])}});
    let whole = whole.to_string();
    fs::write(&file, &whole[..whole.len() / 2]).unwrap();
    let mut waited = 0;
    let reading = read_between(&profile.folder, &profile.scratch, || {
        waited += 1;
        if waited == 3 {
            fs::write(&file, &whole).unwrap();
        }
    });
    assert_eq!(names(&reading.unwrap()), [(None, "Docs")]);
    assert_eq!(waited, 3);
}

#[cfg(windows)]
#[test]
fn a_locked_file_is_waited_for_and_then_reported() {
    use std::os::windows::fs::OpenOptionsExt;
    let profile = Profile::new("locked");
    profile.write(
        &json!({"roots": {"bookmark_bar": folder("bar", &[page("Docs", "https://a.test/")])}}),
    );
    let lock = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(profile.folder.join("Bookmarks"))
        .unwrap();
    assert!(profile.read().is_err());
    drop(lock);
    assert_eq!(profile.read().unwrap().pages(), 1);
}

#[test]
fn thousands_of_bookmarks_come_in_whole() {
    let profile = Profile::new("thousands");
    let folders = (0..100).map(|at| {
        let pages = (0..100).map(|page_at| {
            page(
                &format!("{at}-{page_at}"),
                &format!("https://{at}.test/{page_at}"),
            )
        });
        folder(&at.to_string(), &pages.collect::<Vec<_>>())
    });
    let bar = folder("bar", &folders.collect::<Vec<_>>());
    profile.write(&json!({"roots": {"bookmark_bar": bar}}));
    let reading = profile.read().unwrap();
    let mut all = Bookmarks::default();
    assert_eq!(all.bring_in(PROFILE, &reading.found).pages, 10_000);
    assert_eq!(all.news(PROFILE, &reading.found), 0);
    assert_eq!(all.folders().len(), 100);
}

#[test]
fn site_icons_come_from_the_browsers_own_store_for_bookmarks_only() {
    let profile = Profile::new("icons");
    profile.write(&json!({"roots": {"bookmark_bar": folder("bar", &[
        page("Docs", "https://docs.test/start"), page("New", "https://new.test/")])}}));
    let reading = profile.read().unwrap();
    assert!(
        icons(&profile.folder, &profile.scratch, &reading)
            .unwrap()
            .is_empty()
    );
    drop(profile.database(
        "Favicons",
        "CREATE TABLE icon_mapping (id INTEGER PRIMARY KEY, page_url TEXT, icon_id INTEGER);
         CREATE TABLE favicon_bitmaps (id INTEGER PRIMARY KEY, icon_id INTEGER, image_data BLOB, width INTEGER);
         INSERT INTO icon_mapping (page_url, icon_id) VALUES
            ('https://docs.test/other', 1), ('https://docs.test/start', 2), ('https://private.test/', 3);
         INSERT INTO favicon_bitmaps (icon_id, image_data, width) VALUES
            (1, x'01', 32), (2, x'10', 16), (2, x'20', 32), (2, x'40', 64), (3, x'03', 32);",
    ));
    let found = icons(&profile.folder, &profile.scratch, &reading).unwrap();
    assert_eq!(found, HashMap::from([("docs.test".to_owned(), vec![0x20])]));
    assert_eq!(fs::read_dir(&profile.scratch).unwrap().count(), 0);
    fs::remove_file(profile.folder.join("Bookmarks")).unwrap();
    drop(profile.database(
        "places.sqlite",
        "CREATE TABLE moz_places (id INTEGER PRIMARY KEY, url TEXT);",
    ));
    drop(profile.database(
        "favicons.sqlite",
        "CREATE TABLE moz_pages_w_icons (id INTEGER PRIMARY KEY, page_url TEXT);
         CREATE TABLE moz_icons_to_pages (page_id INTEGER, icon_id INTEGER);
         CREATE TABLE moz_icons (id INTEGER PRIMARY KEY, width INTEGER, data BLOB);
         INSERT INTO moz_pages_w_icons VALUES (1, 'https://docs.test/start'), (2, 'https://private.test/');
         INSERT INTO moz_icons VALUES (1, 16, x'16'), (2, 48, x'48'), (3, 65535, x'ff');
         INSERT INTO moz_icons_to_pages VALUES (1, 1), (1, 3), (1, 2), (2, 1);",
    ));
    let found = icons(&profile.folder, &profile.scratch, &reading).unwrap();
    assert_eq!(found, HashMap::from([("docs.test".to_owned(), vec![0x48])]));
}

#[test]
fn firefox_profiles_are_listed_by_their_names() {
    let list = "\u{feff}[Install4F96D1932A9F858E]\nDefault=Profiles/a.default\n\n\
        [Profile1]\r\nName=work\r\nIsRelative=0\r\nPath=/elsewhere/work\r\n\r\n\
        [Profile0]\nName=default\nIsRelative=1\nPath=Profiles/a.default\n\n[General]\nVersion=2\n";
    let data = Path::new("data");
    assert_eq!(
        firefox_profiles(list, data),
        [
            ("work".to_owned(), PathBuf::from("/elsewhere/work")),
            ("default".to_owned(), data.join("Profiles/a.default")),
        ]
    );
}
