use crate::{files, system, wsl};
use roxmltree::{Document, ParsingOptions};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Component, Path, PathBuf, Prefix};
use std::time::SystemTime;

const HEAVIEST: u64 = 16 << 20;
const MOST_PIXELS: u64 = 24_000_000;
const LONGEST_SIDE: u64 = 16_384;
const MOST_LINKS: usize = 16;

pub const NOT_LOCAL: &str = "Only a picture file on this PC can be shown";
pub const OUTSIDE: &str = "This file is outside the session's folders";
pub const MISSING: &str = "File not found";
pub const ASLEEP: &str = "WSL isn't running";
pub const NO_PICTURE: &str = "This file isn't a picture Lattice can show";
pub const TOO_LARGE: &str = "This picture is too large to show";

#[derive(Clone, Debug, Default)]
pub struct Reach {
    pub folders: Vec<PathBuf>,
    pub temp: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    path: PathBuf,
    changed: Option<SystemTime>,
    weight: u64,
}

fn added(args: &[String]) -> Vec<&str> {
    let mut is_added = false;
    let folders = args.iter().filter_map(|arg| {
        if let Some(folder) = arg.strip_prefix("--add-dir=") {
            is_added = false;
            return Some(folder);
        }
        if arg.starts_with('-') {
            is_added = arg == "--add-dir";
            return None;
        }
        is_added.then_some(arg.as_str())
    });
    folders.collect()
}

fn placed(folder: &Path, file: &str) -> PathBuf {
    let on_a_drive = file.strip_prefix("/mnt/").filter(|_| cfg!(windows));
    let path = on_a_drive.and_then(wsl::on_a_drive);
    files::resolved(&path.unwrap_or_else(|| wsl::joined(folder, file)))
}

impl Reach {
    pub fn of(folder: Option<&Path>, args: &[String], has_own_temp: bool) -> Self {
        let Some(folder) = folder else {
            return Self::default();
        };
        let inside = wsl::split(folder);
        let own = match &inside {
            Some((distro, inside)) => wsl::unc(distro, inside),
            None => folder.to_owned(),
        };
        let given = added(args).into_iter().map(|given| placed(&own, given));
        let temp = has_own_temp.then(|| match &inside {
            Some((distro, _)) => wsl::unc(distro, "/tmp"),
            None => std::env::temp_dir(),
        });
        Self {
            folders: [own.clone()].into_iter().chain(given).collect(),
            temp,
        }
    }

    fn holds(&self, real: &Path) -> bool {
        let mut folders = self.folders.iter().filter(|folder| is_local(folder));
        folders.any(|folder| real.starts_with(files::real(folder)))
            || self.temp.as_ref().is_some_and(|temp| {
                let is_numbered = cfg!(not(windows)) || wsl::split(temp).is_some();
                let rest = real.strip_prefix(files::real(temp));
                rest.is_ok_and(|rest| is_claude_codes(rest, is_numbered))
            })
    }
}

fn is_claude_codes(rest: &Path, is_numbered: bool) -> bool {
    let mut parts = rest.components();
    let folder = parts.next().map(|part| part.as_os_str().to_string_lossy());
    let is_own = folder.is_some_and(|name| match name.strip_prefix("claude-") {
        Some(user) => is_numbered && user.parse::<u32>().is_ok_and(|id| id.to_string() == user),
        None => name == "claude",
    });
    is_own && parts.next().is_some()
}

pub fn is_local(path: &Path) -> bool {
    wsl::is_on_this_pc(path) && (wsl::split(path).is_some() || !system::is_remote(path))
}

fn is_a_volume(path: &Path) -> bool {
    matches!(
        path.components().next(),
        Some(Component::Prefix(prefix)) if matches!(
            prefix.kind(),
            Prefix::Verbatim(name) if name.to_string_lossy().starts_with("Volume{")
        )
    )
}

pub fn stays_on_this_pc(path: &Path) -> bool {
    let mut path = path.to_owned();
    for _ in 0..MOST_LINKS {
        if !is_local(&path) {
            return false;
        }
        if cfg!(not(windows)) || wsl::split(&path).is_some() {
            return true;
        }
        let parts = path.ancestors().collect::<Vec<_>>();
        let link = parts.into_iter().rev().find_map(|part| {
            let to = fs::read_link(part).ok().filter(|to| !is_a_volume(to))?;
            let rest = path.strip_prefix(part).ok()?;
            Some(files::resolved(&part.parent()?.join(to).join(rest)))
        });
        match link {
            Some(next) => path = next,
            None => return true,
        }
    }
    false
}

pub fn find(file: &str, reach: &Reach) -> Result<Found, &'static str> {
    let own = reach.folders.first().ok_or(OUTSIDE)?;
    if file.contains("://") || file.starts_with("data:") {
        return Err(NOT_LOCAL);
    }
    let path = placed(own, file);
    if !is_local(&path) {
        return Err(NOT_LOCAL);
    }
    if wsl::asleep(&path) {
        return Err(ASLEEP);
    }
    if !stays_on_this_pc(&path) {
        return Err(NOT_LOCAL);
    }
    let real = files::resolved(&files::real(&path));
    if !is_local(&real) || !reach.holds(&real) {
        return Err(OUTSIDE);
    }
    let about = fs::metadata(&real).map_err(|_| MISSING)?;
    if !about.is_file() {
        return Err(NO_PICTURE);
    }
    if about.len() > HEAVIEST {
        return Err(TOO_LARGE);
    }
    Ok(Found {
        path: real,
        changed: about.modified().ok(),
        weight: about.len(),
    })
}

impl Found {
    pub fn changed_after(&self, ms: u64) -> bool {
        let since = self
            .changed
            .map(|at| at.duration_since(SystemTime::UNIX_EPOCH));
        since.is_some_and(|since| since.is_ok_and(|since| since.as_millis() > ms.into()))
    }

    pub fn read(&self) -> Result<Vec<u8>, &'static str> {
        let mut bytes = Vec::new();
        File::open(&self.path)
            .and_then(|file| file.take(HEAVIEST + 1).read_to_end(&mut bytes))
            .map_err(|_| MISSING)?;
        if bytes.len() as u64 > HEAVIEST {
            return Err(TOO_LARGE);
        }
        let (width, height, frames) = measured(&bytes).unwrap_or_default();
        let is_large = width.max(height) > LONGEST_SIDE
            || width.saturating_mul(height).saturating_mul(frames) > MOST_PIXELS;
        match is_large {
            true => Err(TOO_LARGE),
            false => Ok(bytes),
        }
    }
}

fn little(bytes: &[u8], at: usize, count: usize) -> Option<u64> {
    let bytes = bytes.get(at..at + count)?.iter().rev();
    Some(bytes.fold(0, |sum, byte| sum << 8 | u64::from(*byte)))
}

fn big(bytes: &[u8], at: usize, count: usize) -> Option<u64> {
    let bytes = bytes.get(at..at + count)?.iter();
    Some(bytes.fold(0, |sum, byte| sum << 8 | u64::from(*byte)))
}

fn measured(bytes: &[u8]) -> Option<(u64, u64, u64)> {
    match bytes {
        [0x89, b'P', b'N', b'G', ..] => Some((big(bytes, 16, 4)?, big(bytes, 20, 4)?, 1)),
        [b'B', b'M', ..] => {
            let height = little(bytes, 22, 4)? as u32 as i32;
            Some((little(bytes, 18, 4)?, height.unsigned_abs().into(), 1))
        }
        [0xff, 0xd8, ..] => in_a_jpeg(bytes),
        [b'G', b'I', b'F', ..] => Some((
            little(bytes, 6, 2)?,
            little(bytes, 8, 2)?,
            gif_frames(bytes),
        )),
        [b'R', b'I', b'F', b'F', ..] => in_a_webp(bytes),
        _ => None,
    }
}

fn length(text: &str, whole: f32) -> Option<f32> {
    let units = [
        ("px", 1.),
        ("in", 96.),
        ("cm", 96. / 2.54),
        ("mm", 96. / 25.4),
        ("pt", 96. / 72.),
        ("pc", 16.),
        ("em", 12.),
        ("ex", 6.),
        ("%", whole / 100.),
        ("", 1.),
    ];
    let text = text.trim();
    let (number, unit) = units
        .iter()
        .find_map(|(name, unit)| Some((text.strip_suffix(name)?, unit)))?;
    let length = number.trim().parse::<f32>().ok()? * unit;
    (length.is_finite() && length > 0.).then_some(length)
}

pub fn size_of_drawing(drawing: &[u8]) -> Option<(f32, f32)> {
    let options = ParsingOptions {
        allow_dtd: true,
        ..ParsingOptions::default()
    };
    let drawing = std::str::from_utf8(drawing).ok()?;
    let document = Document::parse_with_options(drawing, options).ok()?;
    let root = document.root_element();
    let view = root.attribute("viewBox").and_then(|view| {
        let parts = view.split([',', ' ', '\t', '\r', '\n']);
        let parts = parts.filter(|part| !part.is_empty()).map(str::parse::<f32>);
        match parts.collect::<Result<Vec<_>, _>>().ok()?[..] {
            [_, _, width, height] if width > 0. && height > 0. => Some((width, height)),
            _ => None,
        }
    });
    let (wide, high) = view.unwrap_or((100., 100.));
    let side = |name, whole| length(root.attribute(name)?, whole);
    Some(match (side("width", wide), side("height", high)) {
        (Some(width), None) if view.is_some() => (width, high * width / wide),
        (None, Some(height)) if view.is_some() => (wide * height / high, height),
        (width, height) => (width.unwrap_or(wide), height.unwrap_or(high)),
    })
}

fn in_a_jpeg(bytes: &[u8]) -> Option<(u64, u64, u64)> {
    let mut at = 2;
    loop {
        let marker = *bytes.get(at + 1)?;
        match marker {
            0xff => at += 1,
            0xc0..=0xcf if ![0xc4, 0xc8, 0xcc].contains(&marker) => {
                return Some((big(bytes, at + 7, 2)?, big(bytes, at + 5, 2)?, 1));
            }
            _ => at += 2 + big(bytes, at + 2, 2)? as usize,
        }
    }
}

fn gif_frames(bytes: &[u8]) -> u64 {
    let table = |flags: u8| match flags & 0x80 {
        0 => 0,
        _ => 3 << ((flags & 7) + 1),
    };
    let past_blocks = |mut at: usize| {
        while let Some(&length) = bytes.get(at).filter(|length| **length > 0) {
            at += 1 + usize::from(length);
        }
        at + 1
    };
    let mut at = 13 + bytes.get(10).map_or(0, |flags| table(*flags));
    let mut frames = 0;
    loop {
        match bytes.get(at) {
            Some(0x21) => at = past_blocks(at + 2),
            Some(0x2c) => {
                frames += 1;
                at = past_blocks(at + 11 + bytes.get(at + 9).map_or(0, |flags| table(*flags)));
            }
            _ => return frames,
        }
    }
}

fn in_a_webp(bytes: &[u8]) -> Option<(u64, u64, u64)> {
    let inside = 20;
    match bytes.get(12..16)? {
        b"VP8 " => Some((
            little(bytes, inside + 6, 2)? & 0x3fff,
            little(bytes, inside + 8, 2)? & 0x3fff,
            1,
        )),
        b"VP8L" => {
            let sides = little(bytes, inside + 1, 4)?;
            Some(((sides & 0x3fff) + 1, (sides >> 14 & 0x3fff) + 1, 1))
        }
        _ => {
            let (mut at, mut frames) = (12, 0);
            while let Some(length) = little(bytes, at + 4, 4) {
                frames += u64::from(&bytes[at..at + 4] == b"ANMF");
                at += 8 + length as usize + length as usize % 2;
            }
            let side = |at| Some(little(bytes, at, 3)? + 1);
            Some((side(inside + 4)?, side(inside + 7)?, frames.max(1)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("lattice-{name}-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        bytes.extend(width.to_be_bytes());
        bytes.extend(height.to_be_bytes());
        bytes
    }

    fn told(file: &str, reach: &Reach) -> Result<usize, &'static str> {
        find(file, reach)?.read().map(|bytes| bytes.len())
    }

    #[test]
    fn a_picture_tells_whether_it_changed_after_a_moment() {
        let root = folder("board-changed-after");
        fs::write(root.join("plum.png"), png(4, 3)).unwrap();
        let picture = File::options().append(true).open(root.join("plum.png"));
        let at = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(9);
        picture.unwrap().set_modified(at).unwrap();
        let found = find("plum.png", &Reach::of(Some(&root), &[], false)).unwrap();
        assert!(found.changed_after(8_999) && !found.changed_after(9_000));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_picture_is_read_only_from_the_folders_of_the_session() {
        let root = folder("board-reach");
        let (own, given, other) = (root.join("own"), root.join("given"), root.join("other"));
        for place in [&own.join("docs"), &given, &other] {
            fs::create_dir_all(place).unwrap();
            fs::write(place.join("plum.png"), png(4, 3)).unwrap();
        }
        let args = [
            "--model",
            "fast",
            "--add-dir",
            "../given",
            "../none",
            "--print",
        ];
        let args = args.map(str::to_owned);
        let reach = Reach::of(Some(&own), &args, false);
        let absolute = given.join("plum.png").display().to_string();
        for file in [
            "docs/plum.png",
            "docs/../docs/plum.png",
            "../given/plum.png",
            &absolute,
        ] {
            assert_eq!(told(file, &reach), Ok(24), "{file}");
        }
        for (file, problem) in [
            ("docs/fig.png", MISSING),
            ("docs", NO_PICTURE),
            ("../other/plum.png", OUTSIDE),
            ("docs/../../other/plum.png", OUTSIDE),
            ("https://gate.test/plum.png", NOT_LOCAL),
            ("file://gate.test/share/plum.png", NOT_LOCAL),
            ("data:image/png;base64,AAAA", NOT_LOCAL),
        ] {
            assert_eq!(told(file, &reach), Err(problem), "{file}");
        }
        assert_eq!(
            told("docs/plum.png", &Reach::of(None, &[], true)),
            Err(OUTSIDE)
        );
        let joined = Reach::of(
            Some(&own),
            &[format!("--add-dir={}", other.display())],
            false,
        );
        assert_eq!(told("../other/plum.png", &joined), Ok(24));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    #[cfg(windows)]
    fn a_path_that_leaves_this_pc_is_refused_before_it_is_opened() {
        let root = folder("board-away");
        let reach = Reach::of(Some(&root), &[], true);
        for file in [
            r"\\gate.test\share\plum.png",
            "//gate.test/share/plum.png",
            r"\\?\UNC\gate.test\share\plum.png",
            r"\\.\UNC\gate.test\share\plum.png",
            r"\\?\GLOBALROOT\Device\Mup\gate.test\share\plum.png",
        ] {
            assert_eq!(told(file, &reach), Err(NOT_LOCAL), "{file}");
        }
        let shared = Reach::of(Some(Path::new(r"\\gate.test\share")), &[], false);
        assert_eq!(told("plum.png", &shared), Err(NOT_LOCAL));
        let elsewhere = r"\\wsl.localhost\Nowhere\home\me\plum.png";
        assert_eq!(told(elsewhere, &reach), Err(ASLEEP));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    #[cfg(windows)]
    fn a_link_leads_no_further_than_the_folders_of_the_session() {
        let root = folder("board-links");
        let (own, other) = (root.join("own"), root.join("other"));
        for place in [&own.join("docs"), &other] {
            fs::create_dir_all(place).unwrap();
            fs::write(place.join("plum.png"), png(4, 3)).unwrap();
        }
        let joins = |link: &str, to: &Path| {
            let made = std::process::Command::new("cmd")
                .args(["/c", "mklink", "/J"])
                .args([&own.join(link), to])
                .output();
            assert!(made.unwrap().status.success());
        };
        joins("near", &own.join("docs"));
        joins("far", &other);
        let reach = Reach::of(Some(&own), &[], false);
        assert_eq!(told("near/plum.png", &reach), Ok(24));
        assert_eq!(told("far/plum.png", &reach), Err(OUTSIDE));
        let away = own.join("away.png");
        if std::os::windows::fs::symlink_file(r"\\gate.test\share\plum.png", &away).is_ok() {
            assert_eq!(told("away.png", &reach), Err(NOT_LOCAL));
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn claude_code_reaches_its_own_temporary_folder_and_no_other() {
        let root = folder("board-temp");
        let own = root.join("own");
        for place in [
            &own,
            &root.join("temp/claude/pad"),
            &root.join("temp/claude-backup"),
            &root.join("temp/plums"),
        ] {
            fs::create_dir_all(place).unwrap();
            fs::write(place.join("plum.png"), png(4, 3)).unwrap();
        }
        let mut reach = Reach::of(Some(&own), &[], false);
        fs::write(root.join("temp/claude-private.png"), png(4, 3)).unwrap();
        assert_eq!(told("../temp/claude/pad/plum.png", &reach), Err(OUTSIDE));
        reach.temp = Some(root.join("temp"));
        assert_eq!(told("../temp/claude/pad/plum.png", &reach), Ok(24));
        for other in [
            "plums/plum.png",
            "claude-private.png",
            "claude-backup/plum.png",
        ] {
            let file = format!("../temp/{other}");
            assert_eq!(told(&file, &reach), Err(OUTSIDE), "{file}");
        }
        fs::remove_dir_all(root).unwrap();
        for (file, on_windows, on_linux) in [
            ("claude/pad/plum.png", true, true),
            ("claude-1000/plum.png", false, true),
            ("claude", false, false),
            ("claude-1000", false, false),
            ("claude-/plum.png", false, false),
            ("claude-+7/plum.png", false, false),
            ("claude-7b/plum.png", false, false),
            ("claudette/plum.png", false, false),
        ] {
            let is_own = |is_numbered| is_claude_codes(Path::new(file), is_numbered);
            assert_eq!(
                (is_own(false), is_own(true)),
                (on_windows, on_linux),
                "{file}"
            );
        }
    }

    #[test]
    #[cfg(windows)]
    fn a_session_in_wsl_reaches_its_own_folders_there() {
        let home = wsl::unc("Orchard", "/home/me/app");
        let args = ["--add-dir".to_owned(), "../shed".to_owned()];
        let reach = Reach::of(Some(&home), &args, true);
        assert_eq!(
            reach.folders,
            [home.clone(), wsl::unc("Orchard", "/home/me/shed")]
        );
        assert_eq!(reach.temp, Some(wsl::unc("Orchard", "/tmp")));
        assert_eq!(
            placed(&home, "docs/plum.png"),
            wsl::unc("Orchard", "/home/me/app/docs/plum.png")
        );
        assert_eq!(
            placed(&home, "/tmp/plum.png"),
            wsl::unc("Orchard", "/tmp/plum.png")
        );
        let on_c = Path::new(r"C:\work\plum.png");
        assert_eq!(placed(&home, "/mnt/c/work/plum.png"), on_c);
        assert_eq!(placed(Path::new(r"C:\work"), "/mnt/c/work/plum.png"), on_c);
    }

    #[test]
    fn a_picture_that_would_fill_the_memory_is_refused_before_it_is_drawn() {
        let root = folder("board-large");
        let reach = Reach::of(Some(&root), &[], false);
        let mut heavy = png(4, 3);
        heavy.resize(HEAVIEST as usize + 1, 0);
        for (name, bytes, is_shown) in [
            ("screen.png", png(3_840, 2_160), true),
            ("wide.png", png(20_000, 10), false),
            ("many.png", png(9_000, 9_000), false),
            ("heavy.png", heavy, false),
        ] {
            fs::write(root.join(name), bytes).unwrap();
            assert_eq!(told(name, &reach).is_ok(), is_shown, "{name}");
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_picture_that_grows_after_it_was_found_is_not_read_whole() {
        let root = folder("board-grows");
        let reach = Reach::of(Some(&root), &[], false);
        let file = root.join("plum.png");
        fs::write(&file, png(4, 3)).unwrap();
        let found = find("plum.png", &reach).unwrap();
        let grows = |to| File::options().write(true).open(&file).unwrap().set_len(to);
        grows(HEAVIEST).unwrap();
        assert_eq!(found.read().map(|bytes| bytes.len() as u64), Ok(HEAVIEST));
        grows(HEAVIEST + 1).unwrap();
        assert_eq!(found.read(), Err(TOO_LARGE));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_picture_is_measured_without_drawing_it() {
        assert_eq!(measured(&png(640, 480)), Some((640, 480, 1)));
        let jpeg = [
            0xff, 0xd8, 0xff, 0xe0, 0, 4, 1, 2, 0xff, 0xc4, 0, 3, 9, 0xff, 0xff, 0xc2, 0, 11, 8, 1,
            0xe0, 2, 0x80,
        ];
        assert_eq!(measured(&jpeg), Some((640, 480, 1)));
        let frame = [
            0x2c, 0, 0, 0, 0, 2, 0, 1, 0, 0x80, 0, 0, 0, 0, 0, 0, 2, 2, 1, 1, 0,
        ];
        let gif = [
            &b"GIF89a\x02\0\x01\0\x80\0\0"[..],
            &[0; 6],
            &[0x21, 0xf9, 4, 0, 0, 0, 0, 0],
            &frame,
            &frame,
            &[0x3b],
        ];
        assert_eq!(measured(&gif.concat()), Some((2, 1, 2)));
        let moving = [
            &b"RIFF\0\0\0\0WEBPVP8X\x0a\0\0\0\x02\0\0\0\x7f\x02\0\xdf\x01\0"[..],
            b"ANMF\x03\0\0\0abc\0",
            b"ANMF\x02\0\0\0ab",
        ];
        assert_eq!(measured(&moving.concat()), Some((640, 480, 2)));
        let still = b"RIFF\0\0\0\0WEBPVP8 \0\0\0\0\0\0\0\x9d\x01\x2a\x80\x02\xe0\x01";
        assert_eq!(measured(still), Some((640, 480, 1)));
        let sides = (639_u32 | 479 << 14).to_le_bytes();
        let exact = [&b"RIFF\0\0\0\0WEBPVP8L\0\0\0\0\x2f"[..], &sides].concat();
        assert_eq!(measured(&exact), Some((640, 480, 1)));
        assert_eq!(measured(b"RIFF"), None);
        assert_eq!(measured(b"<svg/>"), None);
    }
}
