use super::{Hub, Open};
use crate::finder::split_position;
use crate::lsp::text;
use crate::system::is_program;
use gpui_kit::Context;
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

pub fn open_link(link: &str, folder: Option<&Path>) -> Open {
    let (name, part) = link.split_once('#').unwrap_or((link, ""));
    let (name, position) = split_position(name);
    let written = text::path(name);
    if written
        .as_deref()
        .is_some_and(|path| has_kind(path, &["htm", "html"]))
    {
        return Open::Web(link.to_owned());
    }
    let found = [
        written,
        Some(PathBuf::from(name)),
        text::decoded(name).map(PathBuf::from),
    ]
    .into_iter()
    .flatten()
    .map(|path| match folder {
        Some(folder) => folder.join(path),
        None => path,
    })
    .find(|path| !name.is_empty() && path.is_absolute() && path.exists());
    let Some(path) = found else {
        return Open::Web(link.to_owned());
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
            self.fail(format!("Lattice can't open {url}"), cx);
        }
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
