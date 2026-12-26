mod chart;
mod color;
mod fonts;
mod math;
#[cfg_attr(target_os = "linux", path = "linux/metafile.rs")]
mod metafile;
mod numbers;
mod package;
mod shapes;
mod sheets;
mod slides;
mod text;
mod word;
mod xml;

use package::Package;
use std::path::Path;

const STYLE: &str = include_str!("../assets/office/page.css");
const SCRIPT: &str = include_str!("../assets/office/page.js");
const WORD: [&str; 4] = ["docx", "docm", "dotx", "dotm"];
const SLIDES: [&str; 6] = ["pptx", "pptm", "ppsx", "ppsm", "potx", "potm"];
const SHEETS: [&str; 4] = ["xlsx", "xlsm", "xltx", "xltm"];
const OLD: [&str; 8] = ["doc", "dot", "xls", "xlt", "xlsb", "ppt", "pps", "pot"];
const RULES: &str = "default-src 'none'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self'; font-src 'self'; base-uri 'none'; form-action 'none'";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Word,
    Slides,
    Sheets,
}

pub struct Office {
    package: Package,
    page: String,
    fonts: String,
    book: Option<sheets::Book>,
    pub kind: Kind,
    pub changes: bool,
    pub count: usize,
}

pub struct Answer {
    pub kind: &'static str,
    pub body: Vec<u8>,
}

pub fn ending(path: &Path) -> String {
    path.extension()
        .map(|end| end.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

pub fn is_office(path: &Path) -> bool {
    let ending = ending(path);
    [&WORD[..], &SLIDES, &SHEETS, &OLD]
        .iter()
        .any(|kind| kind.contains(&ending.as_str()))
}

impl Kind {
    pub fn app(self) -> &'static str {
        match self {
            Self::Word => "Word",
            Self::Slides => "PowerPoint",
            Self::Sheets => "Excel",
        }
    }

    fn of(ending: &str) -> Option<Self> {
        [
            (Self::Word, &WORD[..]),
            (Self::Slides, &SLIDES),
            (Self::Sheets, &SHEETS),
        ]
        .into_iter()
        .find(|(_, endings)| endings.contains(&ending))
        .map(|(kind, _)| kind)
    }
}

impl Office {
    pub fn open(path: &Path) -> Result<Self, String> {
        let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
        std::panic::catch_unwind(|| Self::read(bytes, &ending(path)))
            .unwrap_or_else(|_| Err("Lattice could not make sense of it.".to_owned()))
    }

    fn read(bytes: Vec<u8>, ending: &str) -> Result<Self, String> {
        let Some(kind) = Kind::of(ending) else {
            return Err(format!(
                "Lattice reads the newer Office files, not .{ending}. Open it with its usual app and save it as a newer type to read it here."
            ));
        };
        if bytes.is_empty() {
            return Err("It is empty.".to_owned());
        }
        if bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
            return Err(format!(
                "It is protected with a password. Open it with {}.",
                kind.app()
            ));
        }
        let damaged = || format!("It is damaged or not a real {} file.", kind.app());
        let package = Package::read(bytes).ok_or_else(damaged)?;
        let main = package.main().ok_or_else(damaged)?;
        let mut office = Self {
            page: String::new(),
            fonts: String::new(),
            book: None,
            kind,
            changes: false,
            count: 1,
            package,
        };
        match kind {
            Kind::Word => {
                (office.page, office.changes) =
                    word::read(&office.package, &main).ok_or_else(damaged)?;
            }
            Kind::Slides => {
                (office.page, office.count) =
                    slides::read(&office.package, &main).ok_or_else(damaged)?;
            }
            Kind::Sheets => {
                let book = sheets::Book::read(&office.package, &main).ok_or_else(damaged)?;
                (office.page, office.count) = (book.page(), book.count());
                office.book = Some(book);
            }
        }
        office.fonts = fonts::faces(&office.page);
        Ok(office)
    }

    pub fn answer(&self, path: &str, looks: &str) -> Option<Answer> {
        let html = |body: String| Answer {
            kind: "text/html; charset=utf-8",
            body: body.into_bytes(),
        };
        let plain = |body: String| Answer {
            kind: "text/plain; charset=utf-8",
            body: body.into_bytes(),
        };
        let mut parts = path.trim_start_matches('/').splitn(2, '/');
        let (first, rest) = (parts.next()?, parts.next().unwrap_or_default());
        let mut numbers = rest.split('/').map(|part| part.parse::<usize>().ok());
        let mut number = || numbers.next().flatten();
        Some(match first {
            "" => html(format!(
                r#"<!DOCTYPE html><html style="{looks}"><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="{RULES}"><link rel="stylesheet" href="/page.css">{}</head><body class="{}">{}<script src="/page.js"></script></body></html>"#,
                self.fonts,
                match self.kind {
                    Kind::Word => "is-word",
                    Kind::Slides => "is-slides",
                    Kind::Sheets => "is-sheets",
                },
                self.page
            )),
            "page.css" => Answer {
                kind: "text/css",
                body: STYLE.as_bytes().to_vec(),
            },
            "page.js" => Answer {
                kind: "text/javascript",
                body: SCRIPT.as_bytes().to_vec(),
            },
            "font" => Answer {
                kind: "font/ttf",
                body: fonts::font(&decoded(rest))?,
            },
            "media" => self.media(&decoded(rest))?,
            "sheet" => html(self.book.as_ref()?.sheet(number()?)?),
            "rows" => html(self.book.as_ref()?.rows(number()?, number()?)?),
            "cell" => plain(self.book.as_ref()?.cell(number()?, number()?, number()?)?),
            "find" => plain(self.book.as_ref()?.find(&decoded(rest))),
            _ => return None,
        })
    }

    fn media(&self, part: &str) -> Option<Answer> {
        let body = self.package.part(part)?;
        let ending = part.rsplit('.').next().unwrap_or_default().to_lowercase();
        let kind = match ending.as_str() {
            "png" => "image/png",
            "jpg" | "jpeg" | "jfif" => "image/jpeg",
            "gif" => "image/gif",
            "bmp" | "dib" => "image/bmp",
            "webp" => "image/webp",
            "svg" => "image/svg+xml",
            "emf" | "wmf" => {
                return Some(Answer {
                    kind: "image/bmp",
                    body: metafile::picture(&body)?,
                });
            }
            _ => return None,
        };
        Some(Answer { kind, body })
    }
}

pub fn decoded(text: &str) -> String {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let Some((&first, after)) = rest.split_first() {
        let pair = after
            .get(..2)
            .filter(|_| first == b'%')
            .and_then(|pair| std::str::from_utf8(pair).ok())
            .and_then(|pair| u8::from_str_radix(pair, 16).ok());
        match pair {
            Some(byte) => {
                bytes.push(byte);
                rest = &after[2..];
            }
            None => {
                bytes.push(first);
                rest = after;
            }
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

#[cfg(test)]
mod tests;
