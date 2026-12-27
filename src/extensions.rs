use crate::files;
use serde_json::Value;
use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const CHOSEN_BY_YOU: u64 = 1;
const SIDE_PAGE: &str = "sidepanel.html";

#[derive(Clone, Debug, PartialEq)]
pub struct Extension {
    pub id: String,
    pub name: String,
    pub folder: PathBuf,
    pub opens: Option<String>,
    pub icon: Option<PathBuf>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Kept {
    pub on: Vec<Extension>,
    pub fresh: BTreeSet<String>,
    pub off: Vec<String>,
}

fn worded(text: &str, folder: &Path, manifest: &Value) -> String {
    let Some(key) = text
        .strip_prefix("__MSG_")
        .and_then(|text| text.strip_suffix("__"))
    else {
        return text.to_owned();
    };
    let language = manifest["default_locale"].as_str().unwrap_or("en");
    files::json::<Value>(&folder.join("_locales").join(language).join("messages.json"))
        .and_then(|words| {
            words
                .as_object()?
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case(key))
                .and_then(|(_, word)| Some(word["message"].as_str()?.to_owned()))
        })
        .unwrap_or_else(|| key.to_owned())
}

fn opens(folder: &Path, manifest: &Value) -> Option<String> {
    let has_side = manifest["permissions"]
        .as_array()
        .is_some_and(|asked| asked.iter().any(|asked| asked == "sidePanel"));
    let side = manifest["side_panel"]["default_path"]
        .as_str()
        .or_else(|| folder.join(SIDE_PAGE).is_file().then_some(SIDE_PAGE));
    manifest["action"]["default_popup"]
        .as_str()
        .or(side.filter(|_| has_side))
        .or(manifest["options_ui"]["page"].as_str())
        .or(manifest["options_page"].as_str())
        .filter(|page| !page.is_empty())
        .map(|page| page.trim_start_matches('/').to_owned())
}

fn read(id: &str, folder: PathBuf) -> Option<Extension> {
    let manifest = files::json::<Value>(&folder.join("manifest.json"))?;
    if manifest["manifest_version"] != 3 || manifest["theme"].is_object() {
        return None;
    }
    let icon = manifest["icons"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(size, file)| Some((size.parse::<u32>().ok()?, file.as_str()?)))
        .min_by_key(|(size, _)| (*size < 32, *size))
        .map(|(_, file)| folder.join(file.trim_start_matches('/')));
    Some(Extension {
        id: id.to_owned(),
        name: worded(manifest["name"].as_str()?, &folder, &manifest),
        opens: opens(&folder, &manifest),
        icon,
        folder,
    })
}

fn newest(source: &Path) -> Option<PathBuf> {
    files::entries(source)
        .map(|entry| entry.path())
        .filter(|folder| folder.join("manifest.json").is_file())
        .max_by_key(|folder| {
            files::name(folder)
                .split(['.', '_'])
                .map(|part| part.parse::<u64>().unwrap_or_default())
                .collect::<Vec<_>>()
        })
}

pub fn installed(profiles: impl Iterator<Item = PathBuf>) -> Vec<(PathBuf, Extension)> {
    let mut found = Vec::<(PathBuf, Extension)>::new();
    for profile in profiles {
        for preferences in ["Preferences", "Secure Preferences"] {
            let preferences = files::json::<Value>(&profile.join(preferences)).unwrap_or_default();
            for (id, about) in preferences["extensions"]["settings"]
                .as_object()
                .into_iter()
                .flatten()
            {
                let source = profile.join("Extensions").join(id);
                if about["location"] == CHOSEN_BY_YOU
                    && !found.iter().any(|(_, known)| known.id == *id)
                    && let Some(extension) = newest(&source).and_then(|folder| read(id, folder))
                {
                    found.push((source, extension));
                }
            }
        }
    }
    found.sort_by_cached_key(|(_, extension)| extension.name.to_lowercase());
    found
}

fn copy(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        if entry.file_type()?.is_dir() {
            if name != "_metadata" {
                copy(&entry.path(), &to.join(name))?;
            }
        } else {
            fs::copy(entry.path(), to.join(name))?;
        }
    }
    Ok(())
}

fn keep_one(source: &Path, own: &Path) -> io::Result<bool> {
    let Some(newest) = newest(source) else {
        return Ok(false);
    };
    let version = newest.file_name().unwrap_or_default();
    let is_new = !own.join(version).exists();
    if is_new {
        let half = own.with_extension("copying");
        if half.exists() {
            fs::remove_dir_all(&half)?;
        }
        copy(&newest, &half)?;
        fs::create_dir_all(own)?;
        fs::rename(half, own.join(version))?;
    } else {
        for old in files::entries(own).filter(|old| old.file_name() != version) {
            let _ = fs::remove_dir_all(old.path());
        }
    }
    Ok(is_new)
}

pub fn keep(wanted: &BTreeSet<PathBuf>, kept: &Path) -> (Kept, Option<String>) {
    let (mut result, mut problem) = (Kept::default(), None);
    for source in wanted {
        let id = files::name(source);
        let own = kept.join(&id);
        match keep_one(source, &own) {
            Ok(true) => {
                result.fresh.insert(id.clone());
            }
            Ok(false) => {}
            Err(error) => problem = Some(format!("An extension could not be copied: {error}")),
        }
        result
            .on
            .extend(newest(&own).and_then(|folder| read(&id, folder)));
    }
    result
        .on
        .sort_by_cached_key(|extension| extension.name.to_lowercase());
    result.off = files::entries(kept)
        .map(|entry| files::name(&entry.path()))
        .filter(|id| !wanted.iter().any(|source| files::name(source) == *id))
        .collect();
    (result, problem)
}

pub fn forget(off: &[String], kept: &Path) -> io::Result<()> {
    off.iter()
        .map(|id| kept.join(id))
        .filter(|folder| folder.exists())
        .try_for_each(fs::remove_dir_all)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::prelude::v1::test;

    fn put(folder: &Path, file: &str, text: &Value) {
        let path = folder.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text.to_string()).unwrap();
    }

    #[test]
    fn only_what_you_installed_is_offered_and_a_copy_follows_its_updates() {
        let folder =
            std::env::temp_dir().join(format!("lattice-extensions-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let (profile, kept) = (folder.join("Default"), folder.join("kept"));
        put(
            &profile,
            "Secure Preferences",
            &json!({"extensions": {"settings": {
                "gate": {"location": 1}, "built": {"location": 5}, "gone": {"location": 1}}}}),
        );
        let manifest = json!({
            "manifest_version": 3,
            "name": "__MSG_Title__",
            "default_locale": "en",
            "icons": {"16": "small.png", "48": "/right.png", "128": "large.png"},
            "action": {"default_popup": "/popup.html"},
        });
        let source = profile.join("Extensions").join("gate");
        put(&source, "1.9.0_0/manifest.json", &manifest);
        put(&source, "1.9.0_0/_metadata/hashes.json", &json!({}));
        put(
            &source,
            "1.9.0_0/_locales/en/messages.json",
            &json!({"title": {"message": "The gate"}}),
        );
        put(
            &profile.join("Extensions"),
            "built/1_0/manifest.json",
            &manifest,
        );

        let found = installed([profile].into_iter());
        assert_eq!(found.len(), 1);
        let (from, extension) = &found[0];
        assert_eq!((from, extension.name.as_str()), (&source, "The gate"));
        assert_eq!(extension.opens.as_deref(), Some("popup.html"));
        assert_eq!(
            extension.icon,
            Some(source.join("1.9.0_0").join("right.png"))
        );

        let wanted = BTreeSet::from([source.clone()]);
        let own = kept.join("gate");
        let (first, problem) = keep(&wanted, &kept);
        assert_eq!(problem, None);
        assert!(first.fresh.contains("gate"));
        assert_eq!(first.on[0].folder, own.join("1.9.0_0"));
        assert!(!own.join("1.9.0_0").join("_metadata").exists());
        assert!(keep(&wanted, &kept).0.fresh.is_empty());

        put(&source, "1.10.0_0/manifest.json", &manifest);
        let (updated, _) = keep(&wanted, &kept);
        assert!(updated.fresh.contains("gate"));
        assert_eq!(updated.on[0].folder, own.join("1.10.0_0"));
        fs::remove_dir_all(&source).unwrap();
        assert_eq!(keep(&wanted, &kept).0.on, updated.on);

        let (dropped, _) = keep(&BTreeSet::new(), &kept);
        assert_eq!(
            (dropped.on.len(), dropped.off.as_slice()),
            (0, &["gate".to_owned()][..])
        );
        forget(&dropped.off, &kept).unwrap();
        assert!(!own.exists());
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn an_extension_opens_its_popup_its_side_panel_or_its_options() {
        let nowhere = Path::new("nowhere");
        for (manifest, page) in [
            (
                json!({"action": {"default_popup": "a.html"}, "options_page": "c.html"}),
                Some("a.html"),
            ),
            (
                json!({"permissions": ["sidePanel"], "side_panel": {"default_path": "b.html"}}),
                Some("b.html"),
            ),
            (json!({"options_ui": {"page": "c.html"}}), Some("c.html")),
            (json!({"action": {}}), None),
        ] {
            assert_eq!(opens(nowhere, &manifest).as_deref(), page);
        }
    }
}
