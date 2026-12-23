use std::fmt::Write as _;
use std::fs;
use std::path::{Component, Path, PathBuf};

fn folder() -> Option<PathBuf> {
    let folder =
        Path::new(&std::env::var_os("LOCALAPPDATA")?).join("Microsoft/FontCache/4/CloudFonts");
    folder.is_dir().then_some(folder)
}

fn weight_and_slant(font: &[u8]) -> Option<(u16, bool)> {
    let short = |at: usize| Some(u16::from_be_bytes(font.get(at..at + 2)?.try_into().ok()?));
    let long = |at: usize| Some(u32::from_be_bytes(font.get(at..at + 4)?.try_into().ok()?));
    let table = (0..usize::from(short(4)?))
        .map(|at| 12 + at * 16)
        .find(|at| font.get(*at..*at + 4) == Some(b"OS/2"))?;
    let start = long(table + 8)? as usize;
    Some((short(start + 4)?, short(start + 62)? & 1 == 1))
}

fn faces_in(folder: &Path, page: &str) -> String {
    let mut css = String::new();
    for family in fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = family.file_name().to_string_lossy().into_owned();
        if !page.contains(&name) {
            continue;
        }
        for file in fs::read_dir(family.path()).into_iter().flatten().flatten() {
            let found = fs::read(file.path())
                .ok()
                .and_then(|font| weight_and_slant(&font));
            if let Some((weight, slanted)) = found {
                write!(
                    css,
                    r#"@font-face{{font-family:"{name}";src:url("/font/{name}/{}");font-weight:{weight};font-style:{}}}"#,
                    file.file_name().to_string_lossy(),
                    if slanted { "italic" } else { "normal" }
                )
                .ok();
            }
        }
    }
    css
}

pub fn faces(page: &str) -> String {
    folder()
        .map(|folder| faces_in(&folder, page))
        .filter(|css| !css.is_empty())
        .map(|css| format!("<style>{}</style>", css.replace("</", "")))
        .unwrap_or_default()
}

pub fn font(address: &str) -> Option<Vec<u8>> {
    let address = Path::new(address);
    let stays = address
        .components()
        .all(|part| matches!(part, Component::Normal(_)));
    fs::read(folder()?.join(address)).ok().filter(|_| stays)
}
