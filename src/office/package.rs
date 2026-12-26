use super::xml::{Node, link, parse};
use flate2::read::DeflateDecoder;
use std::collections::HashMap;
use std::io::Read as _;

const MB: usize = 1024 * 1024;
const MOST_TIMES_LARGER: usize = 50;

struct Entry {
    header: usize,
    packed: usize,
    size: usize,
    deflated: bool,
}

pub struct Package {
    bytes: Vec<u8>,
    entries: HashMap<String, Entry>,
}

pub struct Link {
    pub kind: String,
    pub target: String,
    pub outside: bool,
}

pub type Links = HashMap<String, Link>;

fn number(bytes: &[u8], at: usize, length: usize) -> Option<usize> {
    Some(
        bytes
            .get(at..at + length)?
            .iter()
            .rev()
            .fold(0, |number, &byte| number << 8 | usize::from(byte)),
    )
}

impl Package {
    pub fn read(bytes: Vec<u8>) -> Option<Self> {
        let from = bytes.len().saturating_sub(66_000);
        let end = from
            + bytes[from..]
                .windows(4)
                .rposition(|mark| mark == b"PK\x05\x06")?;
        let mut at = number(&bytes, end + 16, 4)?;
        let mut room = bytes.len() + (bytes.len() * MOST_TIMES_LARGER).clamp(32 * MB, 512 * MB);
        let mut entries = HashMap::new();
        for _ in 0..number(&bytes, end + 10, 2)? {
            if bytes.get(at..at + 4)? != b"PK\x01\x02" {
                return None;
            }
            let size = number(&bytes, at + 24, 4)?;
            room = room.checked_sub(size)?;
            let name = number(&bytes, at + 28, 2)?;
            entries.insert(
                String::from_utf8_lossy(bytes.get(at + 46..at + 46 + name)?)
                    .replace('\\', "/")
                    .to_lowercase(),
                Entry {
                    header: number(&bytes, at + 42, 4)?,
                    packed: number(&bytes, at + 20, 4)?,
                    size,
                    deflated: number(&bytes, at + 10, 2)? == 8,
                },
            );
            at += 46 + name + number(&bytes, at + 30, 2)? + number(&bytes, at + 32, 2)?;
        }
        Some(Self { bytes, entries })
    }

    pub fn part(&self, name: &str) -> Option<Vec<u8>> {
        let entry = self.entries.get(&name.to_lowercase())?;
        let from = entry.header
            + 30
            + number(&self.bytes, entry.header + 26, 2)?
            + number(&self.bytes, entry.header + 28, 2)?;
        let packed = self.bytes.get(from..from + entry.packed)?;
        if !entry.deflated {
            return Some(packed.to_vec());
        }
        let mut part = Vec::new();
        DeflateDecoder::new(packed)
            .take(entry.size as u64)
            .read_to_end(&mut part)
            .ok()?;
        Some(part)
    }

    pub fn text(&self, name: &str) -> Option<String> {
        let part = self.part(name)?;
        let wide = |pair: fn([u8; 2]) -> u16| {
            let units = part[2..]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|two| pair(*two))
                .collect::<Vec<_>>();
            String::from_utf16_lossy(&units)
        };
        Some(match part.get(..2) {
            Some([0xFF, 0xFE]) => wide(u16::from_le_bytes),
            Some([0xFE, 0xFF]) => wide(u16::from_be_bytes),
            _ => String::from_utf8_lossy(part.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&part))
                .into_owned(),
        })
    }

    pub fn linked_text(&self, links: &Links, kind: &str) -> Option<String> {
        self.text(linked(links, kind)?)
    }

    pub fn links(&self, part: &str) -> Links {
        let (folder, name) = part.rsplit_once('/').unwrap_or(("", part));
        let listed = if folder.is_empty() {
            format!("_rels/{name}.rels")
        } else {
            format!("{folder}/_rels/{name}.rels")
        };
        let text = self.text(&listed).unwrap_or_default();
        let Some(document) = parse(&text) else {
            return Links::new();
        };
        document
            .root_element()
            .children()
            .filter_map(|link| {
                let target = link.attribute("Target")?;
                let outside = link.attribute("TargetMode") == Some("External");
                Some((
                    link.attribute("Id")?.to_owned(),
                    Link {
                        kind: link
                            .attribute("Type")?
                            .rsplit('/')
                            .next()
                            .unwrap_or_default()
                            .to_owned(),
                        target: if outside {
                            target.to_owned()
                        } else {
                            joined(folder, target)
                        },
                        outside,
                    },
                ))
            })
            .collect()
    }

    pub fn main(&self) -> Option<String> {
        self.links("")
            .into_values()
            .find(|link| link.kind == "officeDocument")
            .map(|link| link.target)
    }
}

pub fn linked<'a>(links: &'a Links, kind: &str) -> Option<&'a str> {
    links
        .values()
        .find(|link| link.kind == kind && !link.outside)
        .map(|link| link.target.as_str())
}

pub fn followed<'a>(links: &'a Links, node: Option<Node>) -> Option<&'a Link> {
    links.get(link(node, "id")?)
}

fn joined(folder: &str, target: &str) -> String {
    let mut parts = if target.starts_with('/') {
        Vec::new()
    } else {
        folder.split('/').filter(|part| !part.is_empty()).collect()
    };
    for part in target.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    parts.join("/")
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::io::Write as _;

    pub fn packed(parts: &[(&str, &str)]) -> Vec<u8> {
        let (mut bytes, mut list) = (Vec::new(), Vec::new());
        for (name, text) in parts {
            let mut deflater =
                flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
            deflater.write_all(text.as_bytes()).unwrap();
            let body = deflater.finish().unwrap();
            let sizes = [
                (body.len() as u32).to_le_bytes(),
                (text.len() as u32).to_le_bytes(),
            ]
            .concat();
            let length = (name.len() as u16).to_le_bytes();
            let header = bytes.len() as u32;
            bytes.extend(b"PK\x03\x04\x14\0\0\0\x08\0\0\0\0\0\0\0\0\0");
            bytes.extend(&sizes);
            bytes.extend(length);
            bytes.extend([0, 0]);
            bytes.extend(name.as_bytes());
            bytes.extend(body);
            list.extend(b"PK\x01\x02\x14\0\x14\0\0\0\x08\0\0\0\0\0\0\0\0\0");
            list.extend(&sizes);
            list.extend(length);
            list.extend([0; 12]);
            list.extend(header.to_le_bytes());
            list.extend(name.as_bytes());
        }
        let at = bytes.len() as u32;
        bytes.extend(&list);
        bytes.extend(b"PK\x05\x06\0\0\0\0");
        bytes.extend((parts.len() as u16).to_le_bytes());
        bytes.extend((parts.len() as u16).to_le_bytes());
        bytes.extend((list.len() as u32).to_le_bytes());
        bytes.extend(at.to_le_bytes());
        bytes.extend([0, 0]);
        bytes
    }

    #[test]
    fn parts_and_their_links_are_read_whatever_their_case() {
        let package = Package::read(packed(&[
            ("Word/Document.xml", "<a/>"),
            (
                "word/_rels/document.xml.rels",
                r#"<R><Relationship Id="r1" Type="x/image" Target="../media/a.png"/>
                   <Relationship Id="r2" Type="x/hyperlink" Target="https://a.test/b" TargetMode="External"/></R>"#,
            ),
        ]))
        .unwrap();
        assert_eq!(package.text("word/document.xml").unwrap(), "<a/>");
        let links = package.links("word/document.xml");
        assert_eq!(links["r1"].target, "media/a.png");
        assert!(links["r2"].outside);
        assert_eq!(linked(&links, "image"), Some("media/a.png"));
        assert!(Package::read(b"PK not a package".to_vec()).is_none());
    }

    #[test]
    fn a_small_file_that_would_fill_the_memory_is_not_read() {
        let file = |size: usize| {
            let mut file = packed(&[("a.xml", "<gate/>"), ("b.xml", "<plum/>")]);
            for at in 0..file.len() - 4 {
                if &file[at..at + 4] == b"PK\x01\x02" {
                    file[at + 24..at + 28].copy_from_slice(&(size as u32).to_le_bytes());
                }
            }
            Package::read(file)
        };
        assert_eq!(file(16 * MB).unwrap().text("b.xml").unwrap(), "<plum/>");
        assert_eq!(file(3).unwrap().text("b.xml").unwrap(), "<pl");
        assert!(file(17 * MB).is_none());
    }
}
