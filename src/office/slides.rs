use super::chart;
use super::color::{Color, Theme};
use super::package::{Links, Package, followed, linked};
use super::shapes::{Art, Fill, Place, padding, pair, pixels};
use super::text::{Around, has_words};
use super::xml::{
    Node, attr, escaped, find, inner_text, is_on, is_set, kid, kids, link, name, named, numeric,
    parse, under, words,
};
use std::cell::Cell;
use std::fmt::Write as _;
use std::vec::IntoIter;

const DEEPEST: usize = 24;

#[derive(Clone, Copy)]
struct Zoom {
    x: f32,
    y: f32,
    across: f32,
    down: f32,
}

const WHOLE: Zoom = Zoom {
    x: 0.,
    y: 0.,
    across: 1.,
    down: 1.,
};

struct Slide<'a> {
    art: Art<'a>,
    parents: Vec<Node<'a>>,
    styles: Option<Node<'a>>,
    usual: Option<Node<'a>>,
    tables: Option<Node<'a>>,
    number: Option<usize>,
    size: f32,
}

struct Holder<'a> {
    kind: &'a str,
    index: Option<&'a str>,
}

fn about(shape: Node) -> Option<Node> {
    kids(shape).find(|node| name(*node).starts_with("nv"))
}

fn holder(shape: Node) -> Option<Holder> {
    let node = under(about(shape), &["nvPr", "ph"])?;
    Some(Holder {
        kind: match attr(node, "type").unwrap_or("body") {
            "ctrTitle" => "title",
            "subTitle" | "obj" => "body",
            kind => kind,
        },
        index: attr(node, "idx"),
    })
}

fn shapes(root: Node) -> IntoIter<Node> {
    kids(under(root, &["cSld", "spTree"]))
}

fn placed(line: &[Node], zoom: Zoom) -> Option<Place> {
    line.iter()
        .find_map(|node| Place::read(under(*node, &["spPr", "xfrm"])?))
        .map(|place| zoom.place(place))
}

fn bare(art: Art, size: f32) -> Slide {
    Slide {
        art,
        parents: Vec::new(),
        styles: None,
        usual: None,
        tables: None,
        number: None,
        size,
    }
}

impl<'a> Slide<'a> {
    fn line(&self, shape: Node<'a>) -> Vec<Node<'a>> {
        let mut found = vec![shape];
        let Some(own) = holder(shape) else {
            return found;
        };
        let mut kind = own.kind;
        for (at, parent) in self.parents.iter().enumerate() {
            let known = shapes(*parent)
                .filter_map(|shape| Some((holder(shape)?, shape)))
                .collect::<Vec<_>>();
            let by_index = known
                .iter()
                .filter(|_| at == 0 && self.parents.len() > 1 && own.index.is_some())
                .find(|(known, _)| known.index == own.index);
            let chosen = by_index.or_else(|| known.iter().find(|(known, _)| known.kind == kind));
            if let Some((known, shape)) = chosen {
                if by_index.is_some() {
                    kind = known.kind;
                }
                found.push(*shape);
            }
        }
        found
    }

    fn background(&self, root: Node) -> Option<String> {
        let back = under(root, &["cSld", "bg"])?;
        let filled = if let Some(looks) = kid(back, "bgPr") {
            self.art.fill(looks, None)
        } else {
            let reference = kid(back, "bgRef")?;
            let held = self.art.theme.color_in(reference, None);
            let index = numeric::<usize>(reference, "idx").unwrap_or(1001);
            let theme = parse(&self.art.theme.text);
            let from_theme = theme.as_ref().and_then(|theme| {
                let fills = find(theme.root_element(), "bgFillStyleLst")?;
                let fill = fills
                    .children()
                    .filter(Node::is_element)
                    .nth(index.checked_sub(1001)?)?;
                let links = self.art.package.links(&self.art.theme.part);
                let art = Art {
                    links: &links,
                    ..self.art
                };
                art.painted(fill, held)
            });
            from_theme.or(held.map(Fill::Color))
        }?;
        Some(match filled {
            Fill::None => return None,
            Fill::Color(color) => format!("background:{};", color.css()),
            Fill::Picture(address) => {
                format!("background:url('{address}') center/100% 100% no-repeat;")
            }
            Fill::Gradient(stops, angle) => {
                let stops = stops
                    .iter()
                    .map(|(at, color)| format!("{} {:.0}%", color.css(), at * 100.))
                    .collect::<Vec<_>>()
                    .join(",");
                match angle {
                    Some(angle) => {
                        format!("background:linear-gradient({:.0}deg,{stops});", angle + 90.)
                    }
                    None => format!("background:radial-gradient({stops});"),
                }
            }
        })
    }

    fn whole(&self, nodes: IntoIter<Node<'a>>, own: bool, out: &mut String) {
        self.tree(nodes, WHOLE, None, own, 0, out);
    }

    fn tree(
        &self,
        nodes: IntoIter<Node<'a>>,
        zoom: Zoom,
        group: Option<&Fill>,
        own: bool,
        deep: usize,
        out: &mut String,
    ) {
        if deep > DEEPEST {
            return;
        }
        for node in nodes {
            if is_set(kid(about(node), "cNvPr"), "hidden") || (!own && holder(node).is_some()) {
                continue;
            }
            match name(node) {
                "sp" | "cxnSp" => self.shape(node, zoom, group, out),
                "pic" => {
                    let Some(place) = placed(&self.line(node), zoom) else {
                        continue;
                    };
                    let about = attr(find(node, "cNvPr"), "descr").unwrap_or_default();
                    let drawn = self.art.image(node, kid(node, "spPr"), &place, about);
                    write!(
                        out,
                        r#"<div class="s" style="{}">{drawn}</div>"#,
                        place.css()
                    )
                    .ok();
                }
                "grpSp" => {
                    let looks = kid(node, "grpSpPr");
                    let Some(xfrm) = kid(looks, "xfrm") else {
                        self.tree(kids(node), zoom, group, own, deep + 1, out);
                        continue;
                    };
                    let Some(place) = Place::read(xfrm).map(|place| zoom.place(place)) else {
                        continue;
                    };
                    let from = pair(xfrm, "chOff", ["x", "y"]).unwrap_or_default();
                    let whole = pair(xfrm, "chExt", ["cx", "cy"])
                        .filter(|(width, height)| *width > 0. && *height > 0.)
                        .unwrap_or((place.width.max(0.1), place.height.max(0.1)));
                    let inner = Zoom {
                        x: from.0,
                        y: from.1,
                        across: place.width / whole.0,
                        down: place.height / whole.1,
                    };
                    let fill = self.art.fill(looks, None);
                    write!(
                        out,
                        r#"<div class="s" style="{}"><div class="s" style="inset:0;{}">"#,
                        place.css(),
                        place.flip()
                    )
                    .ok();
                    self.tree(
                        kids(node),
                        inner,
                        fill.as_ref().or(group),
                        own,
                        deep + 1,
                        out,
                    );
                    out.push_str("</div></div>");
                }
                "graphicFrame" => self.frame(node, zoom, out),
                _ => {}
            }
        }
    }

    fn shape(&self, node: Node<'a>, zoom: Zoom, group: Option<&Fill>, out: &mut String) {
        let line = self.line(node);
        let Some(place) = placed(&line, zoom) else {
            return;
        };
        let style = kid(node, "style");
        write!(out, r#"<div class="s" style="{}">"#, place.css()).ok();
        let looks = line
            .iter()
            .filter_map(|node| kid(*node, "spPr"))
            .find(|looks| {
                kids(*looks).any(|part| name(part).ends_with("Fill") || name(part) == "ln")
            })
            .or_else(|| kid(node, "spPr"));
        if let Some(looks) = looks {
            out.push_str(&self.art.outline(
                looks,
                style,
                group,
                (place.width, place.height),
                &place.flip(),
            ));
        }
        if let Some(text) = kid(node, "txBody").filter(|text| has_words(*text)) {
            let kind = line
                .get(1)
                .and_then(|parent| holder(*parent))
                .or_else(|| holder(node))
                .map(|holder| holder.kind);
            let list = match kind {
                Some("title") => "titleStyle",
                Some("body") => "bodyStyle",
                _ => "otherStyle",
            };
            let from_parents = |which| {
                line[1..]
                    .iter()
                    .rev()
                    .filter_map(move |parent| under(*parent, &["txBody", which]))
            };
            let around = Around {
                lists: self
                    .usual
                    .into_iter()
                    .chain(kid(self.styles, list))
                    .chain(from_parents("lstStyle"))
                    .collect(),
                bodies: from_parents("bodyPr").collect(),
                color: self.art.theme.color_in(kid(style, "fontRef"), None),
                slide: self.number,
                size: self.size,
            };
            out.push_str(&around.draw(text, &self.art));
        }
        out.push_str("</div>");
    }

    fn frame(&self, node: Node<'a>, zoom: Zoom, out: &mut String) {
        let Some(place) = kid(node, "xfrm")
            .and_then(Place::read)
            .map(|place| zoom.place(place))
            .or_else(|| placed(&self.line(node), zoom))
        else {
            return;
        };
        self.framed(node, place, out);
    }

    fn framed(&self, node: Node<'a>, place: Place, out: &mut String) {
        let Some(data) = under(node, &["graphic", "graphicData"]) else {
            return;
        };
        write!(out, r#"<div class="s" style="{}">"#, place.css()).ok();
        for part in kids(data) {
            let drawn = match name(part) {
                "tbl" => Some(self.table(part, place.width)),
                "chart" => chart::linked(&self.art, part, place.width, place.height),
                "relIds" => diagram(&self.art, part, place.width, place.height),
                "oleObj" => find(part, "pic")
                    .map(|picture| self.art.image(picture, kid(picture, "spPr"), &place, "")),
                _ => continue,
            };
            out.push_str(
                drawn
                    .filter(|drawn| !drawn.is_empty())
                    .as_deref()
                    .unwrap_or(r#"<span class="absent">Something here can only be shown by PowerPoint</span>"#),
            );
        }
        out.push_str("</div>");
    }

    fn table(&self, table: Node<'a>, width: f32) -> String {
        let set = kid(table, "tblPr");
        let on = |which| is_set(set, which);
        let id = kid(set, "tableStyleId").map(inner_text);
        let style = kids(self.tables)
            .find(|style| id.is_some() && attr(*style, "styleId") == id.as_deref().map(str::trim));
        let grid = kids(kid(table, "tblGrid"))
            .filter_map(|column| numeric::<f32>(column, "w").map(pixels))
            .collect::<Vec<_>>();
        let scale = width / grid.iter().sum::<f32>().max(1.);
        let mut out = String::from(r#"<table class="grid"><colgroup>"#);
        for column in &grid {
            write!(out, r#"<col style="width:{:.1}px">"#, column * scale).ok();
        }
        out.push_str("</colgroup>");
        let rows = named(table, "tr").collect::<Vec<_>>();
        for (at, row) in rows.iter().enumerate() {
            write!(
                out,
                r#"<tr style="height:{:.1}px">"#,
                numeric::<f32>(*row, "h").map_or(0., pixels)
            )
            .ok();
            let cells = named(*row, "tc").collect::<Vec<_>>();
            for (column, cell) in cells.iter().enumerate() {
                if is_set(*cell, "hMerge") || is_set(*cell, "vMerge") {
                    continue;
                }
                let banded = at - usize::from(on("firstRow") && at > 0);
                let parts = [
                    (on("firstRow") && at == 0, "firstRow"),
                    (on("lastRow") && at + 1 == rows.len(), "lastRow"),
                    (on("firstCol") && column == 0, "firstCol"),
                    (on("lastCol") && column + 1 == cells.len(), "lastCol"),
                    (on("bandRow") && banded.is_multiple_of(2), "band1H"),
                    (on("bandRow") && !banded.is_multiple_of(2), "band2H"),
                    (on("bandCol") && column.is_multiple_of(2), "band1V"),
                    (true, "wholeTbl"),
                ]
                .into_iter()
                .filter(|(on, _)| *on)
                .filter_map(|(_, part)| kid(style, part))
                .collect::<Vec<_>>();
                let own = kid(*cell, "tcPr");
                let mut css = String::new();
                let fill = self.art.fill(own, None).or_else(|| {
                    parts
                        .iter()
                        .find_map(|part| self.art.fill(under(*part, &["tcStyle", "fill"]), None))
                });
                if let Some(Fill::Color(color)) = fill {
                    write!(css, "background:{};", color.css()).ok();
                }
                for (side, short, inside, between) in [
                    ("left", "lnL", column > 0, "insideV"),
                    ("right", "lnR", column + 1 < cells.len(), "insideV"),
                    ("top", "lnT", at > 0, "insideH"),
                    ("bottom", "lnB", at + 1 < rows.len(), "insideH"),
                ] {
                    let line = kid(own, short).or_else(|| {
                        parts.iter().find_map(|part| {
                            let lines = under(*part, &["tcStyle", "tcBdr"])?;
                            let line = kid(lines, side)
                                .filter(|_| !inside || name(*part) != "wholeTbl")
                                .or_else(|| kid(lines, between).filter(|_| inside))?;
                            kid(line, "ln")
                        })
                    });
                    if let Some(line) = line
                        && let Some(Fill::Color(color)) = self.art.fill(line, None)
                    {
                        write!(
                            css,
                            "border-{side}:{:.1}px solid {};",
                            numeric::<f32>(line, "w").map_or(1.33, pixels).max(0.7),
                            color.css()
                        )
                        .ok();
                    }
                }
                write!(
                    css,
                    "{}vertical-align:{};",
                    padding(["marT", "marR", "marB", "marL"], |which| numeric(
                        own, which
                    )),
                    match attr(own, "anchor") {
                        Some("ctr") => "middle",
                        Some("b") => "bottom",
                        _ => "top",
                    }
                )
                .ok();
                let mut worded = parts.iter().filter_map(|part| kid(*part, "tcTxStyle"));
                let color = worded
                    .clone()
                    .find_map(|text| self.art.theme.color_in(text, None))
                    .or_else(|| self.art.theme.scheme("tx1"));
                if worded.find_map(|text| attr(text, "b")) == Some("on") {
                    css.push_str("font-weight:700;");
                }
                let span = |which: &str, called: &str| {
                    numeric::<usize>(*cell, which)
                        .filter(|count| *count > 1)
                        .map(|count| format!(r#" {called}="{count}""#))
                        .unwrap_or_default()
                };
                write!(
                    out,
                    r#"<td{}{} style="{css}">"#,
                    span("gridSpan", "colspan"),
                    span("rowSpan", "rowspan")
                )
                .ok();
                if let Some(text) = kid(*cell, "txBody") {
                    let around = Around {
                        lists: self.usual.into_iter().collect(),
                        bodies: Vec::new(),
                        color,
                        slide: self.number,
                        size: 18.,
                    };
                    out.push_str(&around.paragraphs(text, &self.art, 1., 0.));
                }
                out.push_str("</td>");
            }
            out.push_str("</tr>");
        }
        out + "</table>"
    }
}

impl Zoom {
    fn place(self, place: Place) -> Place {
        Place {
            x: (place.x - self.x) * self.across,
            y: (place.y - self.y) * self.down,
            width: place.width * self.across,
            height: place.height * self.down,
            ..place
        }
    }
}

pub fn diagram(art: &Art, ids: Node, width: f32, height: f32) -> Option<String> {
    let data = art.links.get(link(ids, "dm")?)?;
    let own = data
        .target
        .rsplit('/')
        .next()?
        .trim_start_matches(|c: char| !c.is_ascii_digit())
        .to_owned();
    let drawings = art
        .links
        .values()
        .filter(|link| link.kind == "diagramDrawing")
        .collect::<Vec<_>>();
    let part = &drawings
        .iter()
        .find(|link| link.target.ends_with(&format!("drawing{own}")))
        .or(drawings.first())?
        .target;
    let text = art.package.text(part)?;
    let document = parse(&text)?;
    let links = art.package.links(part);
    let art = Art {
        links: &links,
        ..*art
    };
    let mut out =
        format!(r#"<div class="s" style="left:0;top:0;width:{width:.1}px;height:{height:.1}px">"#);
    let nodes = kids(kid(document.root_element(), "spTree")?);
    bare(art, 18.).whole(nodes, true, &mut out);
    Some(out + "</div>")
}

pub fn drawing<'a>(
    art: Art<'a>,
    nodes: impl Iterator<Item = Node<'a>>,
    size: (f32, f32),
) -> String {
    let mut out = String::new();
    let slide = bare(art, 11.);
    for node in nodes {
        if name(node) == "graphicFrame" {
            let place = Place {
                width: size.0,
                height: size.1,
                ..Place::default()
            };
            slide.framed(node, place, &mut out);
            continue;
        }
        let looks = kid(node, "spPr").or_else(|| kid(node, "grpSpPr"));
        let zoom = kid(looks, "xfrm")
            .and_then(Place::read)
            .filter(|place| place.width > 0. && place.height > 0.)
            .map(|place| Zoom {
                x: place.x,
                y: place.y,
                across: size.0 / place.width,
                down: size.1 / place.height,
            });
        let nodes = vec![node].into_iter();
        slide.tree(nodes, zoom.unwrap_or(WHOLE), None, true, 0, &mut out);
    }
    out
}

struct Texts {
    text: String,
    links: Links,
}

impl Texts {
    fn read(package: &Package, part: &str) -> Option<Self> {
        Some(Self {
            text: package.text(part)?,
            links: package.links(part),
        })
    }
}

fn notes(package: &Package, links: &Links) -> Option<String> {
    let text = package.linked_text(links, "notesSlide")?;
    let document = parse(&text)?;
    let lines = shapes(document.root_element())
        .filter(|shape| holder(*shape).is_some_and(|holder| holder.kind == "body"))
        .flat_map(|shape| named(kid(shape, "txBody"), "p"))
        .map(words)
        .collect::<Vec<_>>();
    let text = lines.join("\n").trim().to_owned();
    (!text.is_empty()).then_some(text)
}

pub fn read(package: &Package, main: &str) -> Option<(String, usize)> {
    let links = package.links(main);
    let text = package.text(main)?;
    let document = parse(&text)?;
    let root = document.root_element();
    let size = kid(root, "sldSz");
    let far = |which: &str, usual: f32| numeric::<f32>(size, which).map_or(usual, pixels);
    let (width, height) = (far("cx", 960.), far("cy", 720.));
    let table_text = package.linked_text(&links, "tableStyles");
    let tables = table_text.as_deref().and_then(parse);
    let ids = Cell::new(0);
    let mut html = String::from(r#"<div class="slides">"#);
    let slides = kids(kid(root, "sldIdLst"))
        .filter_map(|slide| Some(&followed(&links, Some(slide))?.target))
        .collect::<Vec<_>>();
    for (at, part) in slides.iter().enumerate() {
        let drawn = slide(
            package,
            part,
            at + 1,
            &ids,
            kid(root, "defaultTextStyle"),
            tables.as_ref().map(roxmltree::Document::root_element),
        );
        let (drawn, back, skipped, notes) = drawn.unwrap_or_else(|| {
            (
                r#"<span class="absent">This slide could not be read</span>"#.to_owned(),
                String::new(),
                false,
                None,
            )
        });
        write!(
            html,
            r#"<figure id="s-{0}"{1}><div class="sheet" style="--w:{width:.0};--h:{height:.0}"><div class="slide" style="width:{width:.1}px;height:{height:.1}px;{back}">{drawn}</div></div><figcaption><b>{0}</b>{2}</figcaption></figure>"#,
            at + 1,
            if skipped { r#" class="skipped""# } else { "" },
            notes
                .map(|notes| format!("<p>{}</p>", escaped(&notes)))
                .unwrap_or_else(|| if skipped {
                    "<p>Hidden slide</p>".to_owned()
                } else {
                    String::new()
                })
        )
        .ok();
    }
    html.push_str("</div>");
    Some((html, slides.len()))
}

type Drawn = (String, String, bool, Option<String>);

fn slide(
    package: &Package,
    part: &str,
    number: usize,
    ids: &Cell<usize>,
    usual: Option<Node>,
    tables: Option<Node>,
) -> Option<Drawn> {
    let own = Texts::read(package, part)?;
    let layout_part = linked(&own.links, "slideLayout")?;
    let layout = Texts::read(package, layout_part)?;
    let master = Texts::read(package, linked(&layout.links, "slideMaster")?)?;
    let documents = [
        parse(&own.text)?,
        parse(&layout.text)?,
        parse(&master.text)?,
    ];
    let [root, layout_root, master_root] =
        documents.each_ref().map(roxmltree::Document::root_element);
    let mut theme = Theme::read(package, linked(&master.links, "theme"));
    let map = [root, layout_root]
        .iter()
        .find_map(|root| under(*root, &["clrMapOvr", "overrideClrMapping"]))
        .or_else(|| kid(master_root, "clrMap"));
    if let Some(map) = map {
        theme.map = map
            .attributes()
            .map(|entry| (entry.name().to_owned(), entry.value().to_owned()))
            .collect();
    }
    let level = |links, parents| Slide {
        parents,
        styles: kid(master_root, "txStyles"),
        usual,
        tables,
        number: Some(number),
        ..bare(
            Art {
                package,
                theme: &theme,
                links,
                ids,
            },
            18.,
        )
    };
    let levels = [
        (level(&own.links, vec![layout_root, master_root]), root),
        (level(&layout.links, vec![master_root]), layout_root),
        (level(&master.links, Vec::new()), master_root),
    ];
    let shows = |root: Node| is_on(attr(root, "showMasterSp"));
    let shown = match (shows(root), shows(layout_root)) {
        (false, _) => 1,
        (true, false) => 2,
        _ => 3,
    };
    let mut out = String::new();
    for (at, (level, root)) in levels[..shown].iter().enumerate().rev() {
        level.whole(shapes(*root), at == 0, &mut out);
    }
    let back = levels
        .iter()
        .find_map(|(level, root)| level.background(*root))
        .unwrap_or_else(|| {
            format!(
                "background:{};",
                theme
                    .scheme("bg1")
                    .unwrap_or(Color::from_number(0xFFFFFF))
                    .css()
            )
        });
    Some((
        out,
        back,
        !is_on(attr(root, "show")),
        notes(package, &own.links),
    ))
}
