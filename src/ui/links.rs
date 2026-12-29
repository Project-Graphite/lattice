use super::parts::spawn_then;
use super::{Hub, Open, TerminalEvent};
use crate::files;
use crate::finder::split_position;
use crate::lsp::text;
use crate::system::is_program;
use gpui_kit::{App, ClickEvent, Context, Entity, Pixels, Point, SharedString, Window};
use std::path::{Path, PathBuf};

const PROGRAMS: [&str; 25] = [
    "bat", "chm", "cmd", "com", "cpl", "exe", "hta", "jar", "js", "jse", "lnk", "msc", "msi",
    "pif", "ps1", "py", "pyw", "reg", "scr", "sh", "url", "vbe", "vbs", "wsf", "wsh",
];

fn has_kind(path: &Path, kinds: &[&str]) -> bool {
    path.extension()
        .is_some_and(|kind| kinds.iter().any(|known| kind.eq_ignore_ascii_case(known)))
}

pub fn runs(path: &Path) -> bool {
    has_kind(path, &PROGRAMS) || cfg!(unix) && is_program(path)
}

fn leaves(url: &str) -> bool {
    let lower = url.to_lowercase();
    let page = url.split(['?', '#']).next().and_then(text::path);
    ["http://", "https://", "mailto:"]
        .iter()
        .any(|start| lower.starts_with(start))
        || page.is_some_and(|path| has_kind(&path, &["htm", "html", "pdf"]))
}

fn found(name: &str, folder: Option<&Path>) -> Option<PathBuf> {
    let written = text::path(name).map(|path| path.to_string_lossy().into_owned());
    [written, Some(name.to_owned()), text::decoded(name)]
        .into_iter()
        .flatten()
        .flat_map(|name| files::places(&name, folder))
        .find(|path| path.exists())
        .map(files::as_on_disk)
}

fn names_a_place(link: &str) -> bool {
    let scheme = link.split_once(':').map_or("", |(scheme, _)| scheme);
    let is_named = |one: u8| one.is_ascii_alphanumeric() || b"+-".contains(&one);
    let has_scheme = scheme.len() > 1 && scheme.bytes().all(is_named);
    !has_scheme && !link.starts_with('#')
}

pub fn open_link(link: &str, folder: Option<&Path>) -> Open {
    let (name, part) = link.split_once('#').unwrap_or((link, ""));
    let (name, position) = split_position(name);
    if text::path(name).is_some_and(|path| has_kind(&path, &["htm", "html"])) {
        return Open::Web(link.to_owned());
    }
    if let Some(path) = found(link, folder).filter(|path| path.is_dir()) {
        return Open::Place(path);
    }
    let Some(path) = found(name, folder) else {
        let gone = text::path(name).map(|path| path.display().to_string());
        return Open::Web(gone.unwrap_or_else(|| link.to_owned()));
    };
    if path.is_dir() {
        return Open::Place(path);
    }
    let line = part
        .strip_prefix('L')
        .and_then(|lines| lines.split('-').next()?.parse().ok());
    match line.map(|line| (line, 1)).or(position) {
        Some((line, column)) => Open::FileAt { path, line, column },
        None => Open::File(path),
    }
}

impl Hub {
    pub fn open_outside(&mut self, url: &str, cx: &mut Context<Self>) {
        if leaves(url) {
            cx.open_url(url);
        } else {
            self.fail(
                match text::decoded(url).filter(|_| names_a_place(url)) {
                    Some(place) => format!("{place} does not exist"),
                    None => format!("Cannot open {url}"),
                },
                cx,
            );
        }
    }

    pub fn follow_link(&self, link: &str, folder: Option<&Path>, cx: &mut Context<Self>) {
        let (link, folder) = (link.to_owned(), folder.map(Path::to_owned));
        let looking = async move { open_link(&link, folder.as_deref()) };
        spawn_then(cx, looking, |this, open, cx| this.open(open, cx)).detach();
    }

    pub fn offer_link(
        &self,
        link: &str,
        folder: Option<&Path>,
        at: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(screen) = self.screens.of(window.window_handle()).cloned() else {
            return;
        };
        let (link, folder) = (link.to_owned(), folder.map(Path::to_owned));
        let looking = async move { open_link(&link, folder.as_deref()) };
        spawn_then(cx, looking, move |_, open, cx| {
            screen.update(cx, move |workspace, window, cx| {
                workspace.offer_link(open, at, window, cx);
            });
        })
        .detach();
    }

    pub fn offer_from_terminal(
        &self,
        named: &TerminalEvent,
        folder: Option<&Path>,
        at: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if let TerminalEvent::OpenUrl(url) = named {
            return self.offer_link(url, folder, at, window, cx);
        }
        let screen = self.screens.of(window.window_handle()).cloned();
        if let Some((screen, open)) = screen.zip(Open::from_terminal(named)) {
            screen.update(cx, move |workspace, window, cx| {
                workspace.offer_link(open, at, window, cx);
            });
        }
    }
}

pub fn on_link(
    hub: Entity<Hub>,
    folder: Option<PathBuf>,
) -> impl Fn(&SharedString, &ClickEvent, &mut Window, &mut App) + Send + Sync + 'static {
    move |link, event, window, cx| {
        let folder = folder.as_deref();
        hub.update(cx, |hub, cx| {
            if event.is_right_click() {
                hub.offer_link(link, folder, event.position(), window, cx);
            } else {
                hub.follow_link(link, folder, cx);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_link_finds_its_file_beside_the_session_and_the_line_it_names() {
        let folder = std::env::temp_dir().join(format!("lattice-links-{}", std::process::id()));
        fs::create_dir_all(folder.join("src")).unwrap();
        for name in ["src/main.rs", "My notes.md", "page.html"] {
            fs::write(folder.join(name), "").unwrap();
        }
        let opened = |link: &str| match open_link(link, Some(&folder)) {
            Open::File(path) => format!("{}", path.strip_prefix(&folder).unwrap().display()),
            Open::FileAt { path, line, column } => {
                format!(
                    "{} {line}:{column}",
                    path.strip_prefix(&folder).unwrap().display()
                )
            }
            Open::Place(path) => {
                format!("folder {}", path.strip_prefix(&folder).unwrap().display())
            }
            Open::Web(url) => format!("web {url}"),
            _ => unreachable!(),
        };
        for (link, wanted) in [
            ("src/main.rs", "src/main.rs"),
            ("src/main.rs#L42", "src/main.rs 42:1"),
            ("src/main.rs#L42-L51", "src/main.rs 42:1"),
            ("src/main.rs:42:7", "src/main.rs 42:7"),
            ("My%20notes.md", "My notes.md"),
            ("src", "folder src"),
            ("#a-heading", "web #a-heading"),
            ("src/other.rs", "web src/other.rs"),
            ("https://a.test/src#L4", "web https://a.test/src#L4"),
            ("http://localhost:3000", "web http://localhost:3000"),
        ] {
            assert_eq!(opened(link).replace('\\', "/"), wanted, "{link}");
        }
        let written = text::uri(&folder.join("My notes.md"));
        assert_eq!(opened(&format!("{written}#L3")), "My notes.md 3:1");
        let page = text::uri(&folder.join("page.html"));
        assert_eq!(opened(&page), format!("web {page}"));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_link_finds_its_folder_however_it_is_written() {
        let folder = std::env::temp_dir().join(format!("lattice-places-{}", std::process::id()));
        let far = folder.join("Far away").join("C# notes");
        let here = folder.join("here");
        fs::create_dir_all(&far).unwrap();
        fs::create_dir_all(&here).unwrap();
        let place = |link: &str| match open_link(link, Some(&here)) {
            Open::Place(path) => path,
            _ => panic!("{link} is no folder"),
        };
        let written = far.display().to_string();
        let slashed = written.replace('\\', "/");
        let spaced = text::uri(&far).replace("%20", " ").replace("%23", "#");
        for link in [
            written.clone(),
            slashed.clone(),
            format!("{slashed}/"),
            text::uri(&far),
            format!("{}/", text::uri(&far)),
            spaced,
            slashed.replace(' ', "%20").replace('#', "%23"),
            "../Far away/C# notes".to_owned(),
            format!("{slashed}/../C%23 notes"),
        ] {
            assert_eq!(place(&link), far, "{link}");
        }
        assert_eq!(place("~"), crate::system::home().unwrap());
        assert_eq!(place("~/"), crate::system::home().unwrap());
        #[cfg(windows)]
        {
            let drive = slashed[..1].to_lowercase();
            for start in ["", "/mnt"] {
                let link = format!("{start}/{drive}{}", &slashed[2..]);
                assert_eq!(place(&link), far, "{link}");
            }
            let long = PathBuf::from(r"C:\Windows");
            assert_eq!(place("c:/WINDOWS/"), long);
            assert_eq!(place("c:/WINDOWS/").display().to_string(), r"C:\Windows");
        }
        for (link, gone) in [
            (text::uri(&folder.join("gone")), folder.join("gone")),
            (written.clone() + "x", folder.join("Far away/C# notesx")),
        ] {
            let Open::Web(url) = open_link(&link, Some(&here)) else {
                panic!("{link} is there");
            };
            assert_eq!(PathBuf::from(&url), gone);
            assert!(names_a_place(&url), "{url}");
        }
        assert!(names_a_place("~/gone") && names_a_place("src/gone"));
        assert!(!names_a_place("#a-heading") && !names_a_place("ms-settings:display"));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn only_pages_and_mail_leave_lattice() {
        for url in [
            "https://a.test",
            "HTTP://a.test",
            "mailto:a@b.test",
            "file:///C:/work/report.html",
        ] {
            assert!(leaves(url), "{url}");
        }
        for url in [
            "file:///C:/work/run.bat",
            "file:///C:/work/run.bat#page.html",
            "file:///C:/work/run.bat?page.html",
            "ms-settings:display",
            r"C:\Windows\System32\calc.exe",
        ] {
            assert!(!leaves(url), "{url}");
        }
        assert!(runs(Path::new(r"C:\work\Build.CMD")));
        assert!(!runs(Path::new(r"C:\work\notes.md")));
    }
}
