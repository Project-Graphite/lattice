use super::look::pixels;
use super::{Word, emu};
use crate::office::xml::{Node, attr, flag, inner_text, kid, kids, link, name, numeric};
use std::fmt::Write as _;

pub const BREAK: char = '\0';

#[derive(Default)]
pub struct Sheet<'a> {
    open: String,
    from: usize,
    first: bool,
    titled: bool,
    parts: [[Option<&'a str>; 2]; 2],
    edge_room: [f32; 2],
    width: f32,
    height: f32,
    edges: [f32; 4],
}

struct Spot {
    from: String,
    far: Option<f32>,
    side: Option<String>,
}

impl Spot {
    fn read(holder: Node, which: &str) -> Option<Self> {
        let held = kid(holder, which)?;
        Some(Self {
            from: attr(held, "relativeFrom").unwrap_or_default().to_owned(),
            far: kid(held, "posOffset")
                .and_then(|far| inner_text(far).trim().parse::<f32>().ok())
                .map(emu),
            side: kid(held, "align").map(inner_text),
        })
    }

    fn at(&self, page: f32, before: f32, after: f32, size: f32) -> f32 {
        let (start, room) = match self.from.as_str() {
            "page" => (0., page),
            "leftMargin" | "topMargin" | "insideMargin" => (0., before),
            "rightMargin" | "bottomMargin" | "outsideMargin" => (page - after, after),
            _ => (before, page - before - after),
        };
        start
            + match self.side.as_deref() {
                Some("center") => (room - size) / 2.,
                Some("right" | "bottom" | "outside") => room - size,
                _ => self.far.unwrap_or_default(),
            }
    }
}

pub enum Placed {
    Within(String),
    OnPage(String),
}

fn has_words(html: &str) -> bool {
    let mut inside = false;
    for (at, byte) in html.bytes().enumerate() {
        match byte {
            b'<' => {
                if ["<img", "<svg", "<table"]
                    .iter()
                    .any(|tag| html[at..].starts_with(tag))
                {
                    return true;
                }
                inside = true;
            }
            b'>' => inside = false,
            _ if !inside && !byte.is_ascii_whitespace() => return true,
            _ => {}
        }
    }
    false
}

fn follow<'t>(html: &'t str, open: &mut Vec<&'t str>) {
    let mut rest = html;
    while let Some(start) = rest.find('<') {
        let Some(end) = rest[start..].find('>') else {
            return;
        };
        let tag = &rest[start..=start + end];
        rest = &rest[start + end + 1..];
        if tag.starts_with("</") {
            open.pop();
        } else if !tag.ends_with("/>")
            && !["<br", "<img", "<hr"]
                .iter()
                .any(|void| tag.starts_with(void))
        {
            open.push(tag);
        }
    }
}

fn kind(tag: &str) -> &str {
    tag[1..].split([' ', '>']).next().unwrap_or_default()
}

impl<'a> Word<'a> {
    pub fn page(&mut self, edge: Option<Node<'a>>) {
        let size = |which: &str, name: &str, usual: f32| {
            edge.and_then(|edge| numeric::<f32>(kid(edge, which)?, name))
                .map_or(usual, |size| pixels(size.abs()))
        };
        let edges = ["top", "right", "bottom", "left"].map(|side| size("pgMar", side, 96.));
        let away = [
            size("pgMar", "header", 48.).min(edges[0]),
            size("pgMar", "footer", 48.).min(edges[2]),
        ];
        let (width, height) = (size("pgSz", "w", 794.), size("pgSz", "h", 1_123.));
        let mut parts = self.sheet.parts;
        for node in edge.map(kids).unwrap_or_default() {
            let side = match name(node) {
                "headerReference" => 0,
                "footerReference" => 1,
                _ => continue,
            };
            let which = match attr(node, "type") {
                Some("first") => 0,
                Some("even") => continue,
                _ => 1,
            };
            parts[side][which] = link(node, "id")
                .and_then(|id| self.art.links.get(id))
                .map(|link| link.target.as_str());
        }
        if let Some(start) = edge.and_then(|edge| numeric::<i64>(kid(edge, "pgNumType")?, "start"))
        {
            self.shift = start - self.pages as i64;
        }
        self.sheet = Sheet {
            open: format!(
                r#"<section class="page" style="width:{width:.0}px;min-height:{height:.0}px;padding:{:.0}px {:.0}px {:.0}px {:.0}px">"#,
                away[0], edges[1], away[1], edges[3]
            ),
            width,
            height,
            edges,
            edge_room: [edges[0] - away[0], edges[2] - away[1]],
            titled: edge.and_then(|edge| flag(edge, "titlePg")).unwrap_or(false),
            parts,
            ..Sheet::default()
        };
        self.start_page();
    }

    fn start_page(&mut self) {
        self.out.push_str(&self.sheet.open);
        self.sheet.first = true;
        self.write_edge(0);
        self.out.push_str(r#"<div class="flow">"#);
        self.sheet.from = self.out.len();
    }

    pub fn end_page(&mut self, last: bool) {
        self.out.push_str("</div>");
        self.apart(|word| word.write_notes(last));
        self.write_edge(1);
        self.out.push_str("</section>");
        self.sheet.titled = false;
        self.pages += 1;
    }

    fn write_edge(&mut self, side: usize) {
        let tag = ["header", "footer"][side];
        write!(
            self.out,
            r#"<{tag} class="edge" style="min-height:{:.0}px">"#,
            self.sheet.edge_room[side]
        )
        .ok();
        let part = self.sheet.parts[side][usize::from(!self.sheet.titled)]
            .and_then(|part| self.edges.get(part));
        if let Some((links, document)) = part {
            let usual = std::mem::replace(&mut self.art.links, links);
            self.in_edge = true;
            self.out.push_str("<div>");
            self.blocks(&kids(document.root_element()));
            self.out.push_str("</div>");
            self.in_edge = false;
            self.art.links = usual;
        }
        write!(self.out, "</{tag}>").ok();
    }

    fn write_notes(&mut self, last: bool) {
        let mut at = 0;
        let mut open = false;
        while let Some(note) = self.noted.get_mut(at) {
            at += 1;
            if note.written || (note.kind == "e" && !last) {
                continue;
            }
            note.written = true;
            let (kind, id, label) = (note.kind, note.id, note.label.clone());
            if !open {
                self.out.push_str(r#"<div class="notes">"#);
                open = true;
            }
            write!(
                self.out,
                r##"<div class="note" id="n-{kind}{at}"><a class="back" href="#r-{kind}{at}">{label}</a><div>"##
            )
            .ok();
            if let Some(note) = self.notes.get(&(kind, id)).copied() {
                self.blocks(&kids(note));
            }
            self.out.push_str("</div></div>");
        }
        if open {
            self.out.push_str("</div>");
        }
    }

    pub fn turn(&mut self) {
        if !self.in_edge && self.out.len() > self.sheet.from {
            self.end_page(false);
            self.start_page();
        }
    }

    pub fn passed_page(&mut self) -> bool {
        if self.sheet.first && !has_words(&self.out[self.sheet.from.min(self.out.len())..]) {
            return false;
        }
        self.sheet.first = false;
        self.pages += 1;
        true
    }

    pub fn apart(&mut self, write: impl FnOnce(&mut Self)) {
        let usual = std::mem::replace(&mut self.whole, false);
        write(self);
        self.whole = usual;
    }

    pub fn split_pages(&mut self, start: usize) {
        if !self.out[start..].contains(BREAK) {
            return;
        }
        let text = self.out.split_off(start);
        let mut pieces = text.split(BREAK).peekable();
        let mut open = Vec::new();
        while let Some(piece) = pieces.next() {
            self.out.push_str(piece);
            follow(piece, &mut open);
            let Some(next) = pieces.peek() else {
                return;
            };
            if !has_words(next) {
                self.out.push_str(next);
                pieces.next();
                self.turn();
                return;
            }
            for tag in open.iter().rev() {
                write!(self.out, "</{}>", kind(tag)).ok();
            }
            self.turn();
            open.iter().for_each(|tag| self.out.push_str(tag));
        }
    }

    pub fn placed(&self, holder: Node, width: f32, height: f32) -> Placed {
        let (across, down) = (
            Spot::read(holder, "positionH"),
            Spot::read(holder, "positionV"),
        );
        let wraps = kids(holder)
            .into_iter()
            .map(name)
            .find(|name| name.starts_with("wrap"))
            .unwrap_or("wrapNone");
        let [top, right, bottom, left] = self.sheet.edges;
        let x = across
            .as_ref()
            .map_or(left, |spot| spot.at(self.sheet.width, left, right, width));
        let layer = if attr(holder, "behindDoc") == Some("1") {
            -1
        } else {
            1
        };
        if matches!(wraps, "wrapSquare" | "wrapTight" | "wrapThrough") {
            return Placed::Within(
                if x + width / 2. > self.sheet.width / 2. {
                    "float:right;margin:4px 0 4px 12px;"
                } else {
                    "float:left;margin:4px 12px 4px 0;"
                }
                .to_owned(),
            );
        }
        if wraps == "wrapNone"
            && let Some(down) = &down
        {
            if matches!(down.from.as_str(), "paragraph" | "line" | "character") {
                let x = if self.whole {
                    x - left - self.indent
                } else {
                    across.and_then(|spot| spot.far).unwrap_or_default()
                };
                return Placed::Within(format!(
                    "position:absolute;left:{x:.0}px;top:{:.0}px;z-index:{layer};",
                    down.far.unwrap_or_default()
                ));
            }
            if self.whole && self.sheet.first {
                return Placed::OnPage(format!(
                    "position:absolute;left:{x:.0}px;top:{:.0}px;z-index:{layer};",
                    down.at(self.sheet.height, top, bottom, height)
                ));
            }
        }
        Placed::Within(
            match across.and_then(|spot| spot.side).as_deref() {
                Some("center") => "display:block;margin:6px auto;",
                Some("right") => "display:block;margin:6px 0 6px auto;",
                _ => "display:block;margin:6px 0;",
            }
            .to_owned(),
        )
    }
}
