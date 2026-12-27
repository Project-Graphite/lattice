use crate::mods::{self, Run};
use crate::settings;
use crate::versions::{self, Install};
use serde::Deserialize;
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

fn newer_at(address: &str, running: &str) -> Result<Option<Release>, String> {
    let mut answer = agent(Duration::from_secs(20))
        .get(address)
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|error| format!("Couldn't reach GitHub: {error}"))?;
    match answer.status().as_u16() {
        200 => {}
        404 => return Ok(None),
        code => return Err(format!("GitHub returned error {code}")),
    }
    let latest: Published = answer
        .body_mut()
        .read_json()
        .map_err(|error| format!("Couldn't read GitHub's release information: {error}"))?;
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
            .map_err(|problem| {
                format!("The update couldn't start. Lattice kept your current version. {problem}")
            })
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
