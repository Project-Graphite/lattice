use crate::agents::launch::on_path;
use crate::system;
use std::path::{Path, PathBuf};

const KNOWN: [(&str, &str, Option<&str>); 13] = [
    ("google-chrome", "Google Chrome", Some("google-chrome")),
    (
        "google-chrome-stable",
        "Google Chrome",
        Some("google-chrome"),
    ),
    (
        "google-chrome-beta",
        "Google Chrome Beta",
        Some("google-chrome-beta"),
    ),
    ("chromium", "Chromium", Some("chromium")),
    ("chromium-browser", "Chromium", Some("chromium")),
    ("microsoft-edge", "Microsoft Edge", Some("microsoft-edge")),
    (
        "microsoft-edge-stable",
        "Microsoft Edge",
        Some("microsoft-edge"),
    ),
    (
        "brave-browser",
        "Brave",
        Some("BraveSoftware/Brave-Browser"),
    ),
    ("brave", "Brave", Some("BraveSoftware/Brave-Browser")),
    ("firefox", "Firefox", None),
    ("firefox-esr", "Firefox ESR", None),
    ("vivaldi", "Vivaldi", Some("vivaldi")),
    ("opera", "Opera", None),
];

pub fn programs() -> Vec<(String, PathBuf)> {
    let mut found = KNOWN
        .iter()
        .filter_map(|(command, name, _)| Some(((*name).to_owned(), on_path(command)?)))
        .collect::<Vec<_>>();
    found.dedup_by(|later, first| later.0 == first.0);
    found
}

pub fn user_data(program: &Path) -> Option<PathBuf> {
    let command = program.file_name()?;
    let (.., folder) = KNOWN.iter().find(|(known, ..)| command == *known)?;
    Some(system::config()?.join((*folder)?))
}

pub fn firefox_data(program: &Path) -> Vec<PathBuf> {
    if !matches!(
        program.file_name().and_then(|name| name.to_str()),
        Some("firefox" | "firefox-esr")
    ) {
        return Vec::new();
    }
    system::home()
        .into_iter()
        .flat_map(|home| {
            [".mozilla/firefox", "snap/firefox/common/.mozilla/firefox"]
                .map(|folder| home.join(folder))
        })
        .chain(system::config().map(|config| config.join("mozilla/firefox")))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_browser_keeps_its_profiles_in_its_own_folder() {
        assert!(
            user_data(Path::new("/usr/bin/google-chrome-stable"))
                .is_some_and(|folder| folder.ends_with("google-chrome"))
        );
        assert_eq!(user_data(Path::new("/usr/bin/firefox")), None);
        assert_eq!(user_data(Path::new("/usr/bin/other")), None);
        assert!(
            firefox_data(Path::new("/usr/bin/firefox-esr"))
                .iter()
                .any(|folder| folder.ends_with(".mozilla/firefox"))
        );
        assert!(firefox_data(Path::new("/usr/bin/chromium")).is_empty());
    }
}
