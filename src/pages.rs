use crate::board::pictures::{is_local, stays_on_this_pc};
use crate::engine;
use crate::local_history::secret_name;
use crate::lsp::text;
use crate::office::{ending, picture_type};
use crate::wsl;
use std::fs;
use std::path::{Component, Path, PathBuf};
use wry::http::{Response, Uri};

const HEAVIEST: u64 = 64 << 20;
const CLOSED: &str = "accelerometer=(), ambient-light-sensor=(), bluetooth=(), camera=(), clipboard-read=(), clipboard-write=(), display-capture=(), geolocation=(), gyroscope=(), hid=(), idle-detection=(), local-fonts=(), local-network=(), local-network-access=(), loopback-network=(), magnetometer=(), microphone=(), midi=(), payment=(), publickey-credentials-get=(), screen-wake-lock=(), serial=(), storage-access=(), usb=(), window-management=()";

pub enum Heard {
    Focus,
    Release,
    Press { key: String, shift: bool, alt: bool },
    Link(String),
}

pub struct Pages {
    path: PathBuf,
    root: PathBuf,
    above: usize,
}

fn kind_of(ending: &str) -> Option<&'static str> {
    Some(match ending {
        "htm" | "html" => "text/html",
        "css" => "text/css",
        "js" | "mjs" => "text/javascript",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "otf" => "font/otf",
        "ttf" => "font/ttf",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        _ => return picture_type(ending),
    })
}

fn named(part: &str) -> Option<String> {
    let name = text::decoded(part)?;
    let mut parts = Path::new(&name).components();
    let is_one = matches!(parts.next(), Some(Component::Normal(only)) if *only == *name)
        && parts.next().is_none()
        && !name.contains('\\')
        && !(cfg!(windows) && name.contains(':'));
    is_one.then_some(name)
}

impl Pages {
    pub fn new(path: PathBuf, project: Option<PathBuf>) -> Self {
        let root = project
            .filter(|project| path.starts_with(project))
            .or_else(|| path.parent().map(Path::to_owned))
            .unwrap_or_default();
        Self {
            above: root.ancestors().count() - 1,
            path,
            root,
        }
    }

    pub fn address(&self) -> String {
        let inside = self.path.strip_prefix(&self.root);
        let parts = inside
            .expect("the root holds the page")
            .components()
            .map(|part| text::escaped(&part.as_os_str().to_string_lossy()));
        let above = std::iter::repeat_n("_".to_owned(), self.above);
        engine::PAGES.to_owned() + &above.chain(parts).collect::<Vec<_>>().join("/")
    }

    fn place(&self, address: &str) -> Option<PathBuf> {
        let parts = address.split('/').filter(|part| !part.is_empty());
        let mut parts = parts.peekable();
        let mut down = 0;
        while down < self.above && parts.next_if_eq(&"_").is_some() {
            down += 1;
        }
        let from = self.root.ancestors().nth(self.above - down)?;
        parts.try_fold(from.to_owned(), |place, part| {
            Some(place.join(named(part)?))
        })
    }

    pub fn link(&self, url: &str) -> Option<String> {
        if let Some(own) = url.strip_prefix(engine::PAGES) {
            let (address, part) = own.split_once('#').unwrap_or((own, ""));
            let address = address.split('?').next().unwrap_or_default();
            let link = text::uri(&self.place(address)?);
            return Some(match part {
                "" => link,
                part => format!("{link}#{part}"),
            });
        }
        let is_known = ["http://", "https://", "mailto:"]
            .iter()
            .any(|start| url.starts_with(start));
        is_known.then(|| url.to_owned())
    }

    fn read(&self, place: &Path) -> Option<(&'static str, Vec<u8>)> {
        if secret_name(place) || wsl::asleep(place) {
            return None;
        }
        if is_local(&self.root) && !stays_on_this_pc(place) {
            return None;
        }
        let real = fs::canonicalize(place).ok()?;
        if !real.starts_with(fs::canonicalize(&self.root).ok()?) || secret_name(&real) {
            return None;
        }
        let kind = kind_of(&ending(&real))?;
        let about = fs::metadata(&real).ok()?;
        if !about.is_file() || about.len() > HEAVIEST {
            return None;
        }
        Some((kind, fs::read(&real).ok()?))
    }

    pub fn answer(&self, asked: &Uri, text: &str) -> Response<Vec<u8>> {
        let place = (asked.host() == Some("localhost"))
            .then(|| self.place(asked.path()))
            .flatten();
        let found = place.and_then(|place| match place == self.path {
            true => Some(("text/html; charset=utf-8", text.as_bytes().to_vec())),
            false => self.read(&place),
        });
        let (status, kind, body) = found.map_or((404, "text/plain", Vec::new()), |(kind, body)| {
            (200, kind, body)
        });
        let own = engine::PAGES.trim_end_matches('/');
        let mut response = Response::builder()
            .status(status)
            .header("content-type", kind)
            .header("cache-control", "no-store")
            .header("x-content-type-options", "nosniff")
            .header("referrer-policy", "no-referrer")
            .header("permissions-policy", CLOSED)
            .header(
                "content-security-policy",
                format!("sandbox allow-scripts allow-forms allow-popups; default-src {own} https: data: blob: 'unsafe-inline' 'unsafe-eval'; connect-src https: wss: data: blob:; form-action 'none'"),
            );
        if kind == "text/javascript" || kind.starts_with("font/") {
            response = response.header("access-control-allow-origin", "*");
        }
        response
            .body(body)
            .expect("the headers are fixed and valid")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::prelude::v1::test;

    const INSIDE: [&str; 9] = [
        "docs/style.css",
        "docs/a b.png",
        "docs/deep/chart.js",
        "docs/deep/caf\u{e9}.svg",
        "docs/other.html",
        "shared/type.woff2",
        "shared/100%.gif",
        "shared/_/logo.jpg",
        "top.css",
    ];
    const REFUSED: [&str; 12] = [
        "docs/notes.txt",
        "docs/data.json",
        "docs/plain",
        ".env",
        ".env.css",
        "docs/.env.js",
        ".git/config",
        ".git/hooks/look.js",
        "docs/.ssh/key.png",
        "docs/server.pem",
        "shared/id_rsa.css",
        "docs/.npmrc",
    ];
    const OUTSIDE: [&str; 4] = [
        "../beside.css",
        "../private/tax.png",
        "../private/look.js",
        "../project-two/style.css",
    ];
    const WORDS: [&str; 34] = [
        "_",
        "..",
        ".",
        "%2e%2e",
        "..%2f",
        "..%5C",
        "%2F",
        "\\",
        "C:",
        "c%3A",
        "docs",
        "DOCS",
        "deep",
        "shared",
        "private",
        "out",
        "in",
        "project-two",
        "style.css",
        "style.css.",
        "style.css%20",
        "style.css::$DATA",
        "a%20b.png",
        "chart.js",
        "look.js",
        "tax.png",
        "beside.css",
        "logo.jpg",
        ".git",
        ".env",
        ".env.css",
        "hooks",
        "%",
        "%00",
    ];

    struct Random(u64);

    impl Random {
        fn below(&mut self, most: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 11) as usize % most
        }
    }

    struct Tree {
        folder: PathBuf,
        pages: Pages,
    }

    impl Drop for Tree {
        fn drop(&mut self) {
            for link in ["project/docs/out", "project/docs/in", "project/look"] {
                fs::remove_dir(self.folder.join(link)).ok();
            }
            fs::remove_dir_all(&self.folder).ok();
        }
    }

    fn link(from: &Path, to: &Path) {
        #[cfg(windows)]
        let made = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .args([from, to].map(crate::files::resolved))
            .output()
            .is_ok_and(|made| made.status.success());
        #[cfg(unix)]
        let made = std::os::unix::fs::symlink(to, from).is_ok();
        assert!(made);
    }

    fn tree(name: &str, is_project: bool) -> Tree {
        let folder = std::env::temp_dir();
        let folder = folder.join(format!("lattice-{name}-{}", std::process::id()));
        fs::remove_dir_all(&folder).ok();
        let project = folder.join("project");
        for (files, word) in [
            (&INSIDE[..], "allowed"),
            (&REFUSED, "refused"),
            (&OUTSIDE, "outside"),
        ] {
            for file in files {
                let path = crate::files::resolved(&project.join(file));
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, format!("{word} {file}")).unwrap();
            }
        }
        link(&project.join("docs/out"), &folder.join("private"));
        link(&project.join("docs/in"), &project.join("shared"));
        link(&project.join("look"), &project.join(".git/hooks"));
        let page = project.join("docs").join("page.html");
        fs::write(&page, "saved").unwrap();
        Tree {
            pages: Pages::new(page, is_project.then_some(project)),
            folder,
        }
    }

    fn asked(pages: &Pages, address: &str) -> Option<(String, String)> {
        let uri = format!("lattice-page://localhost/{address}");
        let response = pages.answer(&uri.parse().ok()?, "typed");
        let kind = response.headers()["content-type"].to_str().unwrap();
        let answered = (
            kind.to_owned(),
            String::from_utf8(response.body().clone()).unwrap(),
        );
        (response.status() == 200).then_some(answered)
    }

    fn up(pages: &Pages) -> String {
        "_/".repeat(pages.above)
    }

    fn written(file: &str) -> String {
        let parts = file.split('/').map(text::escaped);
        parts.collect::<Vec<_>>().join("/")
    }

    #[test]
    fn a_page_reads_nothing_but_the_files_it_may() {
        let whole = tree("page-reads", true);
        let alone = tree("page-reads-alone", false);
        let files = [&INSIDE[..], &REFUSED, &OUTSIDE].concat();
        let mut random = Random(0x5eed);
        let mut reached = BTreeSet::new();
        for turn in 0..12_000 {
            let is_whole = turn % 2 == 0;
            let pages = if is_whole { &whole.pages } else { &alone.pages };
            let mut address = match random.below(4) {
                0 => "_/".repeat(random.below(pages.above + 2)),
                1 if !is_whole => up(pages) + "../",
                _ => up(pages),
            };
            let file = files[random.below(files.len())];
            let mut parts = file.split('/').map(text::escaped).collect::<Vec<_>>();
            for _ in 0..random.below(4) {
                let at = random.below(parts.len());
                let word = WORDS[random.below(WORDS.len())].to_owned();
                match random.below(3) {
                    0 => parts.insert(at, word),
                    1 => parts[at] = word,
                    _ => parts[at] += &word,
                }
            }
            address += &parts.join(["/", "/", "//"][random.below(3)]);
            address += ["", "", "?v=1"][random.below(3)];
            let Some((_, body)) = asked(pages, &address) else {
                continue;
            };
            assert!(body.starts_with("allowed "), "{address} gave {body}");
            assert!(
                is_whole || body.starts_with("allowed docs/"),
                "{address} left the folder with {body}"
            );
            reached.insert(body);
        }
        assert_eq!(reached.len(), INSIDE.len(), "{reached:?}");
    }

    #[test]
    fn every_kind_beside_the_page_is_read_and_the_rest_is_not() {
        let tree = tree("page-kinds", true);
        let pages = &tree.pages;
        for file in INSIDE {
            let address = up(pages) + &written(file);
            let (_, body) = asked(pages, &address).unwrap_or_else(|| panic!("{file}"));
            assert_eq!(body, format!("allowed {file}"));
        }
        for file in REFUSED {
            assert_eq!(asked(pages, &(up(pages) + &written(file))), None, "{file}");
        }
        let joined = up(pages) + "docs/in/type.woff2";
        assert_eq!(asked(pages, &joined).unwrap().0, "font/woff2");
        for leaves in ["docs/out/tax.png", "look/look.js", "docs/out/look.js"] {
            assert_eq!(asked(pages, &(up(pages) + leaves)), None, "{leaves}");
        }
        let far = up(pages).replacen("_/", "", 1);
        assert_eq!(asked(pages, &(far.clone() + "beside.css")), None);
        assert_eq!(asked(pages, &(far + "project-two/style.css")), None);
        assert_eq!(asked(pages, "docs"), None);
    }

    #[test]
    fn the_page_is_what_is_typed_and_its_address_names_no_folder_above() {
        let tree = tree("page-typed", true);
        let address = tree.pages.address();
        let own = address.strip_prefix(engine::PAGES).unwrap();
        assert_eq!(own, up(&tree.pages) + "docs/page.html");
        let typed = ("text/html; charset=utf-8".to_owned(), "typed".to_owned());
        assert_eq!(asked(&tree.pages, own), Some(typed));
        let elsewhere = format!("lattice-page://a.test/{own}").parse().unwrap();
        assert_eq!(tree.pages.answer(&elsewhere, "typed").status(), 404);
    }

    #[test]
    fn a_link_leads_to_the_file_it_names() {
        let tree = tree("page-links", true);
        let pages = &tree.pages;
        let address = pages.address();
        let near = address.strip_suffix("docs/page.html").unwrap();
        let file = |path: &str| text::uri(&tree.folder.join(path));
        for (url, wanted) in [
            (
                format!("{near}docs/other.html?a#part"),
                Some(file("project/docs/other.html") + "#part"),
            ),
            (
                format!("{near}docs/a%20b.png"),
                Some(file("project/docs/a b.png")),
            ),
            (
                near.replacen("_/", "", 1) + "beside.css",
                Some(file("beside.css")),
            ),
            (
                "https://a.test/b".to_owned(),
                Some("https://a.test/b".to_owned()),
            ),
            (
                "mailto:fern@a.test".to_owned(),
                Some("mailto:fern@a.test".to_owned()),
            ),
            ("javascript:alert(1)".to_owned(), None),
            ("file:///C:/a.txt".to_owned(), None),
            (format!("{near}docs/..%5Ca"), None),
        ] {
            let found = pages.link(&url).map(|link| link.replace('\\', "/"));
            assert_eq!(found, wanted, "{url}");
        }
    }
}
