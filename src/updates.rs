use crate::mods::{self, Run};
use crate::settings;
use crate::versions::{self, Install};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

pub const RUNNING: &str = env!("CARGO_PKG_VERSION");
const LATEST: &str = match option_env!("LATTICE_RELEASES") {
    Some(address) => address,
    None => "https://api.github.com/repos/Project-Graphite/lattice/releases/latest",
};
const PAGE: usize = 10;
const PIECE: usize = 64 * 1024;
const LONGEST_SETUP: Duration = Duration::from_secs(10 * 60);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Release {
    pub version: String,
    pub page: String,
    pub size: u64,
    pub setup: String,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Notes {
    pub version: String,
    pub published: String,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Changelog {
    pub versions: Vec<Notes>,
    pub is_whole: bool,
}

#[derive(Deserialize)]
struct Written {
    tag_name: String,
    published_at: String,
    body: Option<String>,
}

#[derive(Deserialize)]
struct Published {
    tag_name: String,
    html_url: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    size: u64,
    digest: Option<String>,
}

fn setup_name(version: &str) -> String {
    if cfg!(windows) {
        format!("Lattice-Setup-{version}.exe")
    } else {
        format!("lattice-{version}-linux-{}.tar.gz", std::env::consts::ARCH)
    }
}

fn number(version: &str) -> Option<[u64; 3]> {
    version
        .split('.')
        .map(|part| part.parse().ok())
        .collect::<Option<Vec<_>>>()?
        .try_into()
        .ok()
}

pub fn is_newer(version: &str) -> bool {
    number(version) > number(RUNNING)
}

pub fn agent(patience: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(patience))
        .http_status_as_error(false)
        .build()
        .into()
}

pub fn newer() -> Result<Option<Release>, String> {
    newer_at(LATEST, RUNNING)
}

fn ask<T: DeserializeOwned>(address: &str) -> Result<Option<T>, String> {
    let mut answer = agent(Duration::from_secs(20))
        .get(address)
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|error| format!("GitHub unavailable: {error}"))?;
    match answer.status().as_u16() {
        200 => {}
        404 => return Ok(None),
        code => return Err(format!("GitHub returned error {code}")),
    }
    answer
        .body_mut()
        .read_json()
        .map(Some)
        .map_err(|error| format!("Couldn't read GitHub's release information: {error}"))
}

fn newer_at(address: &str, running: &str) -> Result<Option<Release>, String> {
    let Some(latest) = ask::<Published>(address)? else {
        return Ok(None);
    };
    let version = latest.tag_name.trim_start_matches('v').to_owned();
    if number(&version)
        .ok_or_else(|| format!("{} is not a version", latest.tag_name))?
        .as_slice()
        <= number(running).unwrap_or_default().as_slice()
    {
        return Ok(None);
    }
    let name = setup_name(&version);
    let (setup, sha256) = latest
        .assets
        .into_iter()
        .find(|asset| asset.name == name)
        .and_then(|asset| {
            let sha256 = asset.digest.as_ref()?.strip_prefix("sha256:")?.to_owned();
            Some((asset, sha256))
        })
        .ok_or_else(|| format!("No verifiable installer is available for Lattice {version}"))?;
    Ok(Some(Release {
        version,
        page: latest.html_url,
        size: setup.size,
        setup: setup.browser_download_url,
        sha256,
    }))
}

pub fn changelog(known: Changelog, older: bool) -> Result<Changelog, String> {
    changelog_at(LATEST.trim_end_matches("/latest"), known, older)
}

fn changelog_at(address: &str, mut known: Changelog, older: bool) -> Result<Changelog, String> {
    let page = if older {
        known.versions.len() / PAGE + 1
    } else {
        1
    };
    let found = ask::<Vec<Written>>(&format!("{address}?per_page={PAGE}&page={page}"))?
        .ok_or("GitHub has no releases")?;
    let is_last = found.len() < PAGE;
    let found = found
        .into_iter()
        .map(|release| Notes {
            version: release.tag_name.trim_start_matches('v').to_owned(),
            published: release.published_at,
            text: release
                .body
                .unwrap_or_default()
                .lines()
                .take_while(|line| line.trim_end() != "## Update")
                .collect::<Vec<_>>()
                .join("\n"),
        })
        .collect::<Vec<_>>();
    let before = known.versions.len();
    known
        .versions
        .retain(|old| found.iter().all(|new| new.version != old.version));
    if older {
        known.versions.extend(found);
    } else {
        if known.versions.len() == before {
            known = Changelog::default();
        }
        known.versions.splice(0..0, found);
    }
    known.is_whole |= is_last;
    Ok(known)
}

fn download(release: &Release, folder: &Path, received: &AtomicU64) -> Result<PathBuf, String> {
    let failed = |error: &dyn std::fmt::Display| format!("Download interrupted: {error}");
    let answer = agent(Duration::from_secs(30 * 60))
        .get(&release.setup)
        .call()
        .map_err(|error| failed(&error))?;
    if !answer.status().is_success() {
        return Err(failed(&answer.status()));
    }
    let mut body = answer.into_body().into_reader().take(release.size + 1);
    let mut bytes = Vec::with_capacity(release.size as usize);
    let mut piece = vec![0; PIECE];
    loop {
        match body.read(&mut piece).map_err(|error| failed(&error))? {
            0 => break,
            count => {
                bytes.extend_from_slice(&piece[..count]);
                received.store(bytes.len() as u64, Ordering::Relaxed);
            }
        }
    }
    if mods::sha256(&bytes) != release.sha256 {
        return Err("The download failed SHA-256 verification. Lattice didn't install it. Try downloading again".to_owned());
    }
    let setup = folder.join(setup_name(&release.version));
    fs::create_dir_all(folder)
        .and_then(|()| fs::write(&setup, bytes))
        .map_err(|error| format!("{}: {error}", setup.display()))?;
    Ok(setup)
}

pub fn install(
    release: &Release,
    data: &Path,
    saved: &[PathBuf],
    received: &AtomicU64,
) -> Result<(), String> {
    let install = Install {
        exe: versions::program().map_err(|error| error.to_string())?,
    };
    let folder = data.join("updates");
    let setup = download(release, &folder, received)?;
    let home = install.exe.parent().unwrap_or(data).to_owned();
    let run = |program: &Path, args: Vec<String>| {
        mods::run_for(
            LONGEST_SETUP,
            &Run {
                program: program.display().to_string(),
                args,
                folder: None,
            },
            &folder,
        )
    };
    for file in saved {
        settings::keep(file, false).map_err(|error| format!("{}: {error}", file.display()))?;
    }
    let spare = install
        .ready(&install.exe)
        .map_err(|error| format!("{}: {error}", install.exe.display()))?;
    let updated = install.update(|| {
        fs::rename(&spare, &install.exe)
            .map_err(|error| format!("{}: {error}", spare.display()))?;
        let set_up = if cfg!(windows) {
            run(
                &setup,
                ["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"]
                    .map(str::to_owned)
                    .into_iter()
                    .chain([format!("/DIR={}", home.display())])
                    .collect(),
            )
        } else {
            run(
                Path::new("tar"),
                ["-xzf", &setup.to_string_lossy(), "--strip-components=1"]
                    .map(str::to_owned)
                    .to_vec(),
            )
            .and_then(|_| {
                run(
                    Path::new("sh"),
                    vec!["install.sh".to_owned(), home.display().to_string()],
                )
            })
        };
        set_up.map_err(|problem| {
            format!("Installation didn't finish. Your version is unchanged. {problem}")
        })?;
        run(&install.exe, vec!["--self-check".to_owned()])
            .map(drop)
            .map_err(|problem| format!("Couldn't start update. Current version kept. {problem}"))
    });
    let _ = fs::remove_dir_all(&folder);
    updated
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::thread;

    fn serve(status: u16, body: Vec<u8>) -> String {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", server.local_addr().unwrap());
        thread::spawn(move || {
            let (mut stream, _) = server.accept().unwrap();
            let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
            while lines.next().is_some_and(|line| !line.unwrap().is_empty()) {}
            write!(
                stream,
                "HTTP/1.1 {status} x\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            )
            .unwrap();
            stream.write_all(&body).unwrap();
        });
        address
    }

    fn published(tag: &str, asset: Value) -> String {
        serve(
            200,
            json!({"tag_name": tag, "html_url": "https://example.com/notes", "assets": [asset]})
                .to_string()
                .into_bytes(),
        )
    }

    #[test]
    fn only_a_higher_version_with_a_checkable_setup_is_offered() {
        let asset = json!({
            "name": setup_name("0.10.0"),
            "browser_download_url": "https://example.com/setup.exe",
            "size": 9,
            "digest": "sha256:ab",
        });
        let found = newer_at(&published("v0.10.0", asset.clone()), "0.9.3")
            .unwrap()
            .unwrap();
        assert_eq!(found.version, "0.10.0");
        assert_eq!(found.sha256, "ab");
        for running in ["0.10.0", "0.10.1", "1.0.0"] {
            assert_eq!(
                newer_at(&published("v0.10.0", asset.clone()), running),
                Ok(None)
            );
        }
        let mut unchecked = asset.clone();
        unchecked["digest"] = Value::Null;
        assert!(newer_at(&published("v0.10.0", unchecked), "0.9.3").is_err());
        assert!(newer_at(&published("v0.11.0", asset.clone()), "0.9.3").is_err());
        assert!(newer_at(&published("nightly", asset), "0.9.3").is_err());
    }

    #[test]
    fn no_release_yet_is_not_a_problem_but_an_error_is() {
        assert_eq!(newer_at(&serve(404, Vec::new()), "0.1.0"), Ok(None));
        assert!(newer_at(&serve(500, Vec::new()), "0.1.0").is_err());
        assert!(newer_at(&serve(200, b"<html>".to_vec()), "0.1.0").is_err());
    }

    fn releases(count: usize) -> String {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", server.local_addr().unwrap());
        thread::spawn(move || {
            for stream in server.incoming() {
                let mut stream = stream.unwrap();
                let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
                let asked = lines.next().unwrap().unwrap();
                while lines.next().is_some_and(|line| !line.unwrap().is_empty()) {}
                let page = asked.split("?per_page=10&page=").nth(1).unwrap();
                let page = page.split(' ').next().unwrap().parse::<usize>().unwrap();
                let body = (0..count)
                    .rev()
                    .skip((page - 1) * 10)
                    .take(10)
                    .map(|at| {
                        json!({
                            "tag_name": format!("v1.{at}.0"),
                            "published_at": "2026-12-28T03:39:19Z",
                            "body": format!("Number {at}\r\n\r\n## New\r\n\r\n- A gate\r\n\r\n## Update\r\n\r\nOpen it."),
                        })
                    })
                    .collect::<Value>()
                    .to_string();
                write!(
                    stream,
                    "HTTP/1.1 200 x\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        address
    }

    #[test]
    fn the_changelog_grows_a_page_at_a_time_and_has_every_version_once() {
        let numbers = |known: &Changelog| {
            known
                .versions
                .iter()
                .map(|notes| number(&notes.version).unwrap()[1] as usize)
                .collect::<Vec<_>>()
        };
        let down = |from: usize, to: usize| (to..=from).rev().collect::<Vec<_>>();
        let before = releases(23);
        let known = changelog_at(&before, Changelog::default(), false).unwrap();
        assert_eq!(numbers(&known), down(22, 13));
        assert_eq!(
            known.versions[0].text.trim_end(),
            "Number 22\n\n## New\n\n- A gate"
        );
        assert!(!known.is_whole);
        let after = releases(25);
        let known = changelog_at(&after, known, false).unwrap();
        assert_eq!(numbers(&known), down(24, 13));
        let known = changelog_at(&after, known, true).unwrap();
        assert_eq!(numbers(&known), down(24, 5));
        assert!(!known.is_whole);
        let known = changelog_at(&after, known, true).unwrap();
        assert_eq!(numbers(&known), down(24, 0));
        assert!(known.is_whole);
        let known = changelog_at(&after, known, false).unwrap();
        assert!(known.is_whole && numbers(&known) == down(24, 0));
        let known = changelog_at(&releases(60), known, false).unwrap();
        assert_eq!(numbers(&known), down(59, 50));
        assert!(!known.is_whole);
        for status in [403, 404, 500] {
            assert!(changelog_at(&serve(status, Vec::new()), known.clone(), false).is_err());
        }
    }

    #[test]
    fn a_download_is_kept_only_when_it_is_what_was_released() {
        let folder = std::env::temp_dir().join(format!("lattice-updates-{}", std::process::id()));
        let body = vec![7u8; PIECE * 2 + 5];
        let release = |sent: &[u8]| Release {
            version: "2.0.0".to_owned(),
            page: String::new(),
            size: body.len() as u64,
            setup: serve(200, sent.to_vec()),
            sha256: mods::sha256(&body),
        };
        let received = AtomicU64::new(0);
        for wrong in [
            &body[1..],
            &[8; 40][..],
            &[body.as_slice(), b"more"].concat(),
        ] {
            assert!(download(&release(wrong), &folder, &received).is_err());
            assert!(!folder.exists());
        }
        let kept = download(&release(&body), &folder, &received).unwrap();
        assert_eq!(fs::read(kept).unwrap(), body);
        assert_eq!(received.into_inner(), body.len() as u64);
        fs::remove_dir_all(folder).unwrap();
    }
}
