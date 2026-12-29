use crate::{system, wsl};
use beacon_core::accounts::{self, config_dir_of_transcript};
use std::collections::HashSet;
use std::env;
use std::fs;
use std::iter;
use std::path::{Path, PathBuf};

const CONFIG: &str = ".claude.json";

#[derive(Clone, Debug, PartialEq)]
pub struct Account {
    pub name: Option<String>,
    pub folder: PathBuf,
    pub config: PathBuf,
}

pub fn is_own(home: &Path) -> bool {
    system::home().as_deref() == Some(home)
}

fn moved(home: &Path, variable: &str) -> Option<PathBuf> {
    env::var_os(variable)
        .filter(|folder| is_own(home) && !folder.is_empty())
        .map(PathBuf::from)
}

pub fn codex_home(home: &Path) -> PathBuf {
    moved(home, "CODEX_HOME").unwrap_or_else(|| home.join(".codex"))
}

fn moved_claude(home: &Path) -> Option<PathBuf> {
    moved(home, "CLAUDE_CONFIG_DIR")
}

pub fn claude_config(home: &Path, account: Option<&Path>) -> PathBuf {
    let moved = account.map(Path::to_owned).or_else(|| moved_claude(home));
    moved.unwrap_or_else(|| home.to_owned()).join(CONFIG)
}

pub fn claude_home(home: &Path) -> PathBuf {
    moved_claude(home).unwrap_or_else(|| home.join(".claude"))
}

fn added(home: &Path) -> Vec<PathBuf> {
    beacon_core::home_dir()
        .filter(|_| is_own(home))
        .map(|beacon| accounts::list(&beacon))
        .into_iter()
        .flatten()
        .filter(|account| account.custom)
        .map(|account| account.config_dir)
        .collect()
}

fn found(home: &Path, moved: Option<&Path>, added: &[PathBuf]) -> Vec<Account> {
    let usual = home.join(".claude");
    let main = Account {
        name: None,
        folder: moved.unwrap_or(&usual).to_owned(),
        config: moved.unwrap_or(home).join(CONFIG),
    };
    if wsl::split(home).is_some() {
        return vec![main];
    }
    let others = accounts::detect(Some(home), moved, added)
        .into_iter()
        .filter(|account| account.config_dir != main.folder)
        .map(|account| Account {
            config: account.claude_json(),
            name: Some(account.name),
            folder: account.config_dir,
        })
        .collect::<Vec<_>>();
    iter::once(main).chain(others).collect()
}

pub fn claude(home: &Path) -> Vec<Account> {
    let usual = home.join(".claude");
    let mut accounts = found(home, moved_claude(home).as_deref(), &added(home));
    accounts.retain(|account| account.name.is_none() || account.folder != usual);
    accounts
}

pub fn claude_own_name(home: &Path) -> Option<String> {
    let folder = moved_claude(home)?;
    Some(folder.file_name()?.to_string_lossy().into_owned())
}

fn each_once(places: impl Iterator<Item = PathBuf>) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    places
        .filter(|place| seen.insert(fs::canonicalize(place).unwrap_or_else(|_| place.clone())))
        .collect()
}

pub fn claude_places(home: &Path, name: &str) -> Vec<PathBuf> {
    let accounts = found(home, moved_claude(home).as_deref(), &added(home));
    each_once(accounts.iter().map(|account| account.folder.join(name)))
}

pub fn claude_of(home: &Path, transcript: &Path) -> Option<PathBuf> {
    config_dir_of_transcript(transcript)
        .filter(|folder| wsl::split(folder).is_none() && *folder != claude_home(home))
        .map(Path::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(accounts: &[Account]) -> Vec<Option<&str>> {
        accounts
            .iter()
            .map(|account| account.name.as_deref())
            .collect()
    }

    #[test]
    fn every_account_is_known_wherever_its_folder_is() {
        let home = env::temp_dir().join(format!("lattice-accounts-{}", std::process::id()));
        let (usual, spare) = (home.join(".claude"), home.join(".claude-profiles/Spare"));
        let (added, moved) = (home.join("elsewhere/Orchard"), home.join("elsewhere/Moved"));
        for folder in [&usual, &spare, &added, &moved] {
            fs::create_dir_all(folder.join("projects")).unwrap();
        }
        fs::create_dir_all(home.join(".claude-profiles/notes")).unwrap();

        let accounts = found(&home, None, std::slice::from_ref(&added));
        assert_eq!(names(&accounts), [None, Some("Spare"), Some("Orchard")]);
        assert_eq!(accounts[0].folder, usual);
        assert_eq!(accounts[0].config, home.join(CONFIG));
        assert_eq!(accounts[2].config, added.join(CONFIG));

        let accounts = found(&home, Some(&moved), &[]);
        assert_eq!(names(&accounts), [None, Some("Default"), Some("Spare")]);
        assert_eq!(accounts[0].folder, moved);
        assert_eq!(accounts[0].config, moved.join(CONFIG));
        assert_eq!(names(&claude(&home)), [None, Some("Spare")]);

        let talk = |folder: &Path| folder.join("projects").join("C--work").join("a.jsonl");
        assert_eq!(claude_of(&home, &talk(&usual)), None);
        assert_eq!(claude_of(&home, &talk(&added)), Some(added));
        fs::remove_dir_all(home).unwrap();
    }

    #[test]
    fn accounts_that_share_a_folder_are_read_once() {
        let home = env::temp_dir().join(format!("lattice-shared-{}", std::process::id()));
        fs::create_dir_all(home.join("one")).unwrap();
        let places = [home.join("one"), home.join("one/../one"), home.join("gone")];
        assert_eq!(
            each_once(places.into_iter()),
            [home.join("one"), home.join("gone")]
        );
        fs::remove_dir_all(home).unwrap();
    }
}
