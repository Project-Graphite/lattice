pub mod look;
pub mod numbering;
mod page;
mod table;

use super::chart;
use super::color::{Color, Theme};
use super::math;
use super::package::{Links, Package, linked};
use super::shapes::{Art, Fill, Place, address, pixels as emu};
use super::xml::{
    self, Node, attr, escape, escaped, inner_text, is_on, kid, kids, link, name, numeric, parse,
    under, val,
};
use look::{Para, Run, Styles, pixels};
use numbering::{Numbering, counted, symbol};
use page::{BREAK, Placed, Sheet};
use std::cell::Cell;
use std::collections::HashMap;
use std::fmt::Write as _;

const DEEPEST: usize = 40;

struct Field {
    asked: String,
    shown: bool,
    linked: bool,
}

struct Noted<'a> {
    kind: &'static str,
    id: &'a str,
    label: String,
    written: bool,
}

type Edges<'a> = HashMap<&'a str, (&'a Links, roxmltree::Document<'a>)>;

struct Word<'a> {
    art: Art<'a>,
    styles: &'a Styles<'a>,
    numbering: Numbering,
    notes: HashMap<(&'static str, &'a str), Node<'a>>,
    comments: HashMap<&'a str, Node<'a>>,
    noted: Vec<Noted<'a>>,
    commented: usize,
    pages: usize,
    shift: i64,
    edges: &'a Edges<'a>,
    in_edge: bool,
    fields: Vec<Field>,
    changes: bool,
    deep: usize,
    inside: Run,
    around: Para,
    sheet: Sheet<'a>,
    whole: bool,
    indent: f32,
    above: String,
    out: String,
}

pub struct Read {
    pub html: String,
    pub changes: bool,
}

fn measured(style: &str) -> HashMap<&str, f32> {
    style
        .split(';')
        .filter_map(|rule| {
            let (name, value) = rule.split_once(':')?;
            let value = value.trim();
            let split = value
                .find(|c: char| c.is_alphabetic())
                .unwrap_or(value.len());
            let number = value[..split].parse::<f32>().ok()?;
            Some((
                name.trim(),
                match &value[split..] {
                    "pt" => number * 96. / 72.,
                    "in" => number * 96.,
                    "cm" => number * 37.8,
                    "mm" => number * 3.78,
                    _ => number,
                },
            ))
        })
        .collect()
}

pub fn read(package: &Package, main: &str) -> Option<Read> {
    let links = package.links(main);
    let theme = Theme::read(package, linked(&links, "theme"));
    let texts = ["styles", "numbering", "footnotes", "endnotes", "comments"]
        .map(|kind| linked(&links, kind).and_then(|part| package.text(part)));
    let parts = texts.each_ref().map(|text| text.as_deref().and_then(parse));
    let [styles, numbers, footnotes, endnotes, comments] = parts
        .each_ref()
        .map(|part| part.as_ref().map(roxmltree::Document::root_element));
    let text = package.text(main)?;
    let document = parse(&text)?;
    let body = kid(document.root_element(), "body")?;
    let styles = Styles::read(styles, &theme);
    let ids = Cell::new(0);
    let mut notes = HashMap::new();
    for (kind, root) in [("f", footnotes), ("e", endnotes)] {
        for note in root.map(kids).unwrap_or_default() {
            if let Some(id) = attr(note, "id") {
                notes.insert((kind, id), note);
            }
        }
    }
    let edge_texts = links
        .values()
        .filter(|link| ["header", "footer"].contains(&link.kind.as_str()))
        .filter_map(|link| {
            Some((
                link.target.as_str(),
                package.links(&link.target),
                package.text(&link.target)?,
            ))
        })
        .collect::<Vec<_>>();
    let edges = edge_texts
        .iter()
        .filter_map(|(part, links, text)| Some((*part, (links, parse(text)?))))
        .collect::<Edges>();
    let mut word = Word {
        art: Art {
            package,
            theme: &theme,
            links: &links,
            ids: &ids,
        },
        styles: &styles,
        numbering: Numbering::read(numbers, &theme),
        notes,
        comments: comments
            .map(kids)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|comment| Some((attr(comment, "id")?, comment)))
            .collect(),
        noted: Vec::new(),
        commented: 0,
        pages: 1,
        shift: 0,
        edges: &edges,
        in_edge: false,
        fields: Vec::new(),
        changes: false,
        deep: 0,
        inside: styles.base.run.clone(),
        around: styles.base.para.clone(),
        sheet: Sheet::default(),
        whole: true,
        indent: 0.,
        above: String::new(),
        out: String::with_capacity(text.len() / 2),
    };
    write!(
        word.out,
        r#"<div class="word" style="{}">"#,
        styles.base.run.css(&Run::default())
    )
    .ok();
    let mut sections: Vec<(Option<Node>, Vec<Node>)> = vec![(None, Vec::new())];
    for node in kids(body) {
        if name(node) == "sectPr" {
            sections.last_mut()?.0 = Some(node);
            continue;
        }
        sections.last_mut()?.1.push(node);
        if let Some(edge) = under(node, &["pPr", "sectPr"]) {
            sections.last_mut()?.0 = Some(edge);
            sections.push((None, Vec::new()));
        }
    }
    sections.retain(|(_, nodes)| !nodes.is_empty());
    if sections.is_empty() {
        word.page(None);
    }
    for (at, (edge, nodes)) in sections.into_iter().enumerate() {
        let joins = at > 0 && edge.and_then(|edge| val(edge, "type")) == Some("continuous");
        if !joins {
            if at > 0 {
                word.end_page(false);
            }
            word.page(edge);
        }
        let columns = edge
            .and_then(|edge| kid(edge, "cols"))
            .and_then(|columns| numeric::<u32>(columns, "num"))
            .filter(|count| joins && (2..=8).contains(count));
        if let Some(columns) = columns {
            write!(word.out, r#"<div style="columns:{columns}">"#).ok();
            word.apart(|word| word.blocks(&nodes));
            word.out.push_str("</div>");
        } else {
            word.blocks(&nodes);
        }
    }
    word.end_page(true);
    word.out.push_str("</div>");
    Some(Read {
        html: word.out,
        changes: word.changes,
    })
}

impl<'a> Word<'a> {
    fn blocks(&mut self, nodes: &[Node<'a>]) {
        if self.deep > DEEPEST {
            return;
        }
        self.deep += 1;
        let id = |node: Option<&Node<'a>>| {
            node.filter(|node| name(**node) == "p")
                .map(|node| under(*node, &["pPr", "pStyle"]).and_then(|style| attr(style, "val")))
        };
        for (at, node) in nodes.iter().copied().enumerate() {
            match name(node) {
                "p" => {
                    let (own, above, below) = (
                        id(Some(&node)),
                        id(at.checked_sub(1).and_then(|at| nodes.get(at))),
                        id(nodes.get(at + 1)),
                    );
                    self.paragraph(node, own == above, own == below);
                }
                "tbl" => self.apart(|word| word.table(node)),
                "sdt" => {
                    if let Some(content) = kid(node, "sdtContent") {
                        self.blocks(&kids(content));
                    }
                }
                "customXml" | "smartTag" => self.blocks(&kids(node)),
                "ins" | "moveTo" | "del" | "moveFrom" => self.blocks(&kids(node)),
                "altChunk" => self.out.push_str(
                    r#"<div class="absent">Another document is embedded here. Open this file in Word to see it.</div>"#,
                ),
                _ => self.mark(node),
            }
        }
        self.deep -= 1;
    }

    fn mark(&mut self, node: Node<'a>) {
        if name(node) == "bookmarkStart"
            && let Some(name) = attr(node, "name").filter(|name| *name != "_GoBack")
        {
            write!(self.out, r#"<i id="b-{}"></i>"#, escaped(name)).ok();
        }
    }

    fn looks(&self, set: Option<Node<'a>>) -> (Para, Run, Option<&'a str>) {
        let own = set.map(Para::read).unwrap_or_default();
        let id = set
            .and_then(|set| val(set, "pStyle"))
            .or_else(|| self.styles.usual.get("paragraph").copied());
        let style = id
            .map(|id| self.styles.style(id, self.art.theme))
            .unwrap_or_default();
        let mut para = own.over(&style.para);
        if let Some(list) = para.list.as_deref().filter(|list| *list != "0") {
            let from_style = own.list.is_none();
            let level = para
                .level
                .filter(|_| !from_style || style.para.level.is_some())
                .or_else(|| self.numbering.level_of_style(list, id?))
                .unwrap_or(0);
            para.level = Some(level);
            if let Some(known) = self.numbering.level(list, level) {
                let own = Para {
                    list: None,
                    ..own.clone()
                };
                para = if from_style {
                    para.over(&known.para)
                } else {
                    Para {
                        list: para.list.clone(),
                        level: para.level,
                        ..own.over(&known.para).over(&style.para)
                    }
                };
            }
        }
        (para.over(&self.around), style.run.over(&self.inside), id)
    }

    fn paragraph(&mut self, node: Node<'a>, close_above: bool, close_below: bool) {
        let set = kid(node, "pPr");
        let (para, run, id) = self.looks(set);
        if self.whole && para.breaks == Some(true) {
            self.turn();
        }
        let start = self.out.len();
        self.indent = pixels(para.left.unwrap_or_default());
        self.write_comments(node);
        let level = id
            .and_then(|id| self.styles.heading(id))
            .or_else(|| para.outline.filter(|level| *level < 6));
        let tag = match level {
            Some(level) => ["h1", "h2", "h3", "h4", "h5", "h6"][level.min(5)],
            None => "div",
        };
        let close = para.close == Some(true);
        let mut css = para.css(close && close_above, close && close_below);
        css.push_str(&run.css(&self.inside));
        let gone = set.and_then(|set| under(set, &["rPr", "del"])).is_some();
        let new = set.and_then(|set| under(set, &["rPr", "ins"])).is_some();
        self.changes |= gone || new;
        write!(self.out, "<{tag}").ok();
        write!(
            self.out,
            r#" class="p{}""#,
            match (gone, new) {
                (true, _) => " gone",
                (_, true) => " new",
                _ => "",
            }
        )
        .ok();
        let tabbed = node.descendants().any(|node| name(node) == "tab");
        if tabbed {
            let stops = para
                .stops
                .iter()
                .flat_map(|stops| stops.iter())
                .map(|(at, kind, leader)| format!("{at:.0},{kind},{leader}"))
                .collect::<Vec<_>>()
                .join(";");
            write!(self.out, r#" data-t="{stops}""#).ok();
        }
        if !css.is_empty() {
            write!(self.out, r#" style="{}""#, css.replace('"', "'")).ok();
        }
        self.out.push('>');
        if let Some(list) = para.list.as_deref().filter(|list| *list != "0") {
            self.label(list, para.level.unwrap_or(0), &para, &run, set);
        }
        let from = self.out.len();
        let usual = std::mem::replace(&mut self.inside, run);
        self.runs(node);
        self.inside = usual;
        if self.out.len() == from {
            self.out.push_str("<br>");
        }
        write!(self.out, "</{tag}>").ok();
        if self.whole {
            self.split_pages(start);
            self.out.push_str(&std::mem::take(&mut self.above));
        }
    }

    fn label(&mut self, list: &str, level: usize, para: &Para, run: &Run, set: Option<Node<'a>>) {
        let Some(text) = self.numbering.next(list, level) else {
            return;
        };
        let Some(known) = self.numbering.level(list, level) else {
            return;
        };
        if text.is_empty() {
            return;
        }
        let marked = set
            .and_then(|set| kid(set, "rPr"))
            .map(|set| Run::read(set, self.art.theme))
            .unwrap_or_default();
        let mut look = known.run.over(&marked).over(run);
        if let Some(face) = &look.font
            && ["Symbol", "Wingdings"]
                .iter()
                .any(|kind| face.starts_with(kind))
        {
            look.font = run.font.clone();
        }
        look.underline = known.run.underline.or(Some("none"));
        let hanging = -para.first.unwrap_or_default();
        let wide = match known.after {
            "tab" if hanging > 0. => {
                format!("min-width:{:.1}px;padding-right:.35em;", pixels(hanging))
            }
            "tab" => "min-width:2.2em;padding-right:.5em;".to_owned(),
            "space" => "padding-right:.3em;".to_owned(),
            _ => String::new(),
        };
        write!(
            self.out,
            r#"<span class="n" style="{wide}{}">{}</span>"#,
            look.css(run).replace('"', "'"),
            escaped(&text)
        )
        .ok();
    }

    fn write_comments(&mut self, node: Node<'a>) {
        let found = node
            .descendants()
            .filter(|node| name(*node) == "commentReference")
            .filter_map(|node| attr(node, "id"))
            .collect::<Vec<_>>();
        for (at, id) in found.into_iter().enumerate() {
            let Some(comment) = self.comments.get(id).copied() else {
                continue;
            };
            write!(
                self.out,
                r#"<aside class="comment" id="c-{}"><b>{}</b>"#,
                self.commented + at + 1,
                escaped(attr(comment, "author").unwrap_or("Comment"))
            )
            .ok();
            if let Some(day) = attr(comment, "date").and_then(|date| date.get(..10)) {
                write!(self.out, " <time>{}</time>", escaped(day)).ok();
            }
            let lines = comment
                .descendants()
                .filter(|node| name(*node) == "p")
                .map(|line| {
                    line.descendants()
                        .filter(|node| name(*node) == "t")
                        .map(inner_text)
                        .collect::<String>()
                })
                .filter(|line| !line.is_empty())
                .collect::<Vec<_>>();
            for line in lines {
                write!(self.out, "<div>{}</div>", escaped(&line)).ok();
            }
            self.out.push_str("</aside>");
        }
    }

    fn runs(&mut self, holder: Node<'a>) {
        if self.deep > DEEPEST {
            return;
        }
        self.deep += 1;
        for node in kids(holder) {
            match name(node) {
                "r" => self.run(node),
                "hyperlink" => {
                    let address = match (
                        link(node, "id").and_then(|id| self.art.links.get(id)),
                        attr(node, "anchor"),
                    ) {
                        (Some(link), _) if link.outside => {
                            xml::safe_link(&link.target).map(escaped)
                        }
                        (_, Some(anchor)) => Some(format!("#b-{}", escaped(anchor))),
                        _ => None,
                    };
                    if let Some(address) = &address {
                        write!(self.out, r#"<a href="{address}">"#).ok();
                    }
                    self.runs(node);
                    if address.is_some() {
                        self.out.push_str("</a>");
                    }
                }
                kind @ ("ins" | "moveTo" | "del" | "moveFrom") => {
                    self.changes = true;
                    let tag = if matches!(kind, "ins" | "moveTo") {
                        "ins"
                    } else {
                        "del"
                    };
                    write!(
                        self.out,
                        r#"<{tag} title="{} {}">"#,
                        escaped(attr(node, "author").unwrap_or_default()),
                        escaped(
                            attr(node, "date")
                                .and_then(|date| date.get(..10))
                                .unwrap_or_default()
                        )
                    )
                    .ok();
                    self.runs(node);
                    write!(self.out, "</{tag}>").ok();
                }
                "sdt" => {
                    if let Some(content) = kid(node, "sdtContent") {
                        self.runs(content);
                    }
                }
                "fldSimple"
                    if self.in_edge
                        && attr(node, "instr").is_some_and(|asked| {
                            asked.split_whitespace().next() == Some("PAGE")
                        }) =>
                {
                    write!(self.out, "{}", self.pages as i64 + self.shift).ok();
                }
                "fldSimple" | "smartTag" | "customXml" | "dir" | "bdo" => self.runs(node),
                "oMath" => self.out.push_str(&math::shown(node)),
                "oMathPara" => {
                    write!(
                        self.out,
                        r#"<span class="formula">{}</span>"#,
                        math::shown(node)
                    )
                    .ok();
                }
                _ => self.mark(node),
            }
        }
        self.deep -= 1;
    }

    fn hides(&self) -> bool {
        self.fields.iter().any(|field| !field.shown)
    }

    fn field(&mut self, node: Node<'a>) {
        match attr(node, "fldCharType") {
            Some("begin") => {
                self.fields.push(Field {
                    asked: String::new(),
                    shown: false,
                    linked: false,
                });
                if let Some(checked) = under(node, &["ffData", "checkBox"]) {
                    let on = xml::flag(checked, "checked")
                        .or_else(|| xml::flag(checked, "default"))
                        .unwrap_or(false);
                    self.out.push(if on { '☒' } else { '☐' });
                }
            }
            Some("separate") => {
                if let Some(field) = self.fields.last_mut() {
                    field.shown = true;
                    let asked = field.asked.trim();
                    if self.in_edge && asked.split_whitespace().next() == Some("PAGE") {
                        field.shown = false;
                        write!(self.out, "{}", self.pages as i64 + self.shift).ok();
                        return;
                    }
                    if let Some(rest) = asked.strip_prefix("HYPERLINK") {
                        let quoted = rest.split('"').nth(1).unwrap_or_default();
                        let address = if rest.trim_start().starts_with("\\l") {
                            Some(format!("#b-{}", escaped(quoted)))
                        } else {
                            xml::safe_link(quoted).map(escaped)
                        };
                        if let Some(address) = address {
                            field.linked = true;
                            write!(self.out, r#"<a href="{address}">"#).ok();
                        }
                    }
                }
            }
            Some("end") if self.fields.pop().is_some_and(|field| field.linked) => {
                self.out.push_str("</a>");
            }
            _ => {}
        }
    }

    fn run(&mut self, node: Node<'a>) {
        let set = kid(node, "rPr");
        let look = set.map_or_else(
            || self.inside.clone(),
            |set| {
                let own = Run::read(set, self.art.theme);
                let named = val(set, "rStyle")
                    .map(|id| self.styles.style(id, self.art.theme))
                    .unwrap_or_default();
                own.over(&named.run).over(&self.inside)
            },
        );
        let css = look.css(&self.inside);
        let mut open = false;
        for part in kids(node) {
            let kind = name(part);
            match kind {
                "fldChar" => {
                    if open {
                        self.out.push_str("</span>");
                        open = false;
                    }
                    self.field(part);
                    continue;
                }
                "instrText" => {
                    if let Some(field) = self.fields.last_mut() {
                        field.asked.push_str(&inner_text(part));
                    }
                    continue;
                }
                "lastRenderedPageBreak" => {
                    if !self.passed_page() {
                        continue;
                    }
                    write!(self.out, r#"<i class="pg" data-n="{}"></i>"#, self.pages).ok();
                    continue;
                }
                "rPr" => continue,
                _ if self.hides() => continue,
                _ => {}
            }
            if !open && !css.is_empty() {
                write!(self.out, r#"<span style="{}">"#, css.replace('"', "'")).ok();
                open = true;
            }
            match kind {
                "t" | "delText" => {
                    if let Some(text) = part.text() {
                        escape(text, &mut self.out);
                    }
                }
                "tab" | "ptab" => self.out.push_str(r#"<span class="t">&#9;</span>"#),
                "br" => match attr(part, "type") {
                    Some("page") if self.whole => self.out.push(BREAK),
                    Some("page" | "column") => {}
                    _ => self.out.push_str("<br>"),
                },
                "cr" => self.out.push_str("<br>"),
                "noBreakHyphen" => self.out.push('\u{2011}'),
                "softHyphen" => self.out.push_str("&shy;"),
                "sym" => {
                    if let Some(c) = attr(part, "char")
                        .and_then(|code| u32::from_str_radix(code, 16).ok())
                        .and_then(char::from_u32)
                    {
                        escape(&symbol(c).to_string(), &mut self.out);
                    }
                }
                kind @ ("footnoteReference" | "endnoteReference") => {
                    if let Some(id) = attr(part, "id") {
                        let kind = &kind[..1];
                        let kind = if kind == "f" { "f" } else { "e" };
                        let count = self.noted.iter().filter(|note| note.kind == kind).count() + 1;
                        let label = if kind == "f" {
                            count.to_string()
                        } else {
                            counted(count as u32, "lowerRoman")
                        };
                        let at = self.noted.len() + 1;
                        write!(
                            self.out,
                            r##"<sup class="ref"><a id="r-{kind}{at}" href="#n-{kind}{at}">{label}</a></sup>"##
                        )
                        .ok();
                        self.noted.push(Noted {
                            kind,
                            id,
                            label,
                            written: false,
                        });
                    }
                }
                "commentReference" => {
                    if attr(part, "id").is_some_and(|id| self.comments.contains_key(id)) {
                        self.commented += 1;
                        write!(
                            self.out,
                            r##"<sup class="ref"><a href="#c-{0}">c{0}</a></sup>"##,
                            self.commented
                        )
                        .ok();
                    }
                }
                "drawing" => self.drawing(part),
                "pict" | "object" => self.old_picture(part),
                "ruby" => {
                    for part in ["rubyBase", "rt"].iter().filter_map(|name| kid(part, name)) {
                        self.runs(part);
                    }
                }
                _ => {}
            }
        }
        if open {
            self.out.push_str("</span>");
        }
    }

    fn drawing(&mut self, node: Node<'a>) {
        let Some(holder) = kids(node).into_iter().next() else {
            return;
        };
        let Some(size) = kid(holder, "extent") else {
            return;
        };
        let (width, height) = (
            numeric::<f32>(size, "cx").map_or(0., emu),
            numeric::<f32>(size, "cy").map_or(0., emu),
        );
        let about = kid(holder, "docPr")
            .and_then(|about| attr(about, "descr").or_else(|| attr(about, "title")))
            .unwrap_or_default();
        let place = if name(holder) == "anchor" {
            self.placed(holder, width, height)
        } else {
            Placed::Within(String::new())
        };
        let under_text = match &place {
            Placed::OnPage(_) => Some(std::mem::take(&mut self.out)),
            Placed::Within(_) => None,
        };
        let (Placed::OnPage(css) | Placed::Within(css)) = place;
        write!(
            self.out,
            r#"<span class="d" style="width:{width:.1}px;height:{height:.1}px;{css}">"#
        )
        .ok();
        if let Some(data) = under(holder, &["graphic", "graphicData"]) {
            self.graphic(data, width, height, about);
        }
        self.out.push_str("</span>");
        if let Some(text) = under_text {
            let drawn = std::mem::replace(&mut self.out, text);
            self.above.push_str(&drawn);
        }
    }

    fn graphic(&mut self, data: Node<'a>, width: f32, height: f32, about: &str) {
        let place = Place {
            width,
            height,
            ..Place::default()
        };
        for part in kids(data) {
            match name(part) {
                "pic" => {
                    let drawn = self.art.image(part, kid(part, "spPr"), &place, about);
                    if drawn.is_empty() {
                        self.out
                            .push_str(r#"<span class="absent">A linked picture</span>"#);
                    }
                    self.out.push_str(&drawn);
                }
                "wsp" => self.shape(part, width, height),
                "wgp" | "wpc" => self.grouped(part, width, height, about),
                "chart" => {
                    let drawn = link(part, "id")
                        .and_then(|id| self.art.links.get(id))
                        .and_then(|link| {
                            chart::drawn(
                                self.art.package,
                                &link.target,
                                self.art.theme,
                                width,
                                height,
                            )
                        });
                    self.out.push_str(
                        drawn
                            .as_deref()
                            .unwrap_or(r#"<span class="absent">A chart</span>"#),
                    );
                }
                "relIds" => {
                    let drawn = super::slides::diagram(&self.art, part, width, height);
                    self.out.push_str(
                        drawn
                            .as_deref()
                            .unwrap_or(r#"<span class="absent">A SmartArt drawing</span>"#),
                    );
                }
                _ => {}
            }
        }
    }

    fn grouped(&mut self, part: Node<'a>, width: f32, height: f32, about: &str) {
        let inner = under(part, &["grpSpPr", "xfrm"]);
        let numbers = |which: &str, names: [&str; 2]| {
            let held = kid(inner?, which)?;
            Some((
                emu(numeric::<f32>(held, names[0])?),
                emu(numeric::<f32>(held, names[1])?),
            ))
        };
        let from = numbers("chOff", ["x", "y"]).unwrap_or_default();
        let whole = numbers("chExt", ["cx", "cy"]).unwrap_or((width, height));
        let (across, down) = (width / whole.0.max(0.1), height / whole.1.max(0.1));
        for piece in kids(part) {
            let Some(mut at) = ["spPr", "grpSpPr", "xfrm"]
                .iter()
                .find_map(|name| kid(piece, name))
                .and_then(|looks| Place::read(kid(looks, "xfrm").unwrap_or(looks)))
            else {
                continue;
            };
            at.x = (at.x - from.0) * across;
            at.y = (at.y - from.1) * down;
            at.width *= across;
            at.height *= down;
            write!(self.out, r#"<span class="s" style="{}">"#, at.css()).ok();
            match name(piece) {
                "wsp" => self.shape(piece, at.width, at.height),
                "pic" => {
                    let drawn = self.art.image(piece, kid(piece, "spPr"), &at, about);
                    self.out.push_str(&drawn);
                }
                "grpSp" if self.deep < DEEPEST => {
                    self.deep += 1;
                    self.grouped(piece, at.width, at.height, about);
                    self.deep -= 1;
                }
                _ => {}
            }
            self.out.push_str("</span>");
        }
    }

    fn shape(&mut self, node: Node<'a>, width: f32, height: f32) {
        let style = kid(node, "style");
        if let Some(looks) = kid(node, "spPr") {
            let drawn = self
                .art
                .outline(looks, style, None::<&Fill>, (width, height), "");
            self.out.push_str(&drawn);
        }
        let Some(words) = under(node, &["txbx", "txbxContent"]) else {
            return;
        };
        let body = kid(node, "bodyPr");
        let inset = |which: &str, usual: f32| {
            body.and_then(|body| numeric::<f32>(body, which))
                .map_or(usual, emu)
        };
        let anchor = match body.and_then(|body| attr(body, "anchor")) {
            Some("ctr") => "center",
            Some("b") => "flex-end",
            _ => "flex-start",
        };
        let color = style
            .and_then(|style| kid(style, "fontRef"))
            .and_then(|font| self.art.theme.color_in(font, None))
            .map(Color::css)
            .unwrap_or_default();
        write!(
            self.out,
            r#"<span class="b" style="padding:{:.1}px {:.1}px {:.1}px {:.1}px;justify-content:{anchor};color:{color}">"#,
            inset("tIns", 4.8),
            inset("rIns", 9.6),
            inset("bIns", 4.8),
            inset("lIns", 9.6)
        )
        .ok();
        let usual = std::mem::replace(&mut self.inside, self.styles.base.run.clone());
        self.apart(|word| word.blocks(&kids(words)));
        self.inside = usual;
        self.out.push_str("</span>");
    }

    fn old_picture(&mut self, node: Node<'a>) {
        let mut boxed = false;
        for shape in node.descendants().filter(Node::is_element) {
            match name(shape) {
                "imagedata" => {
                    let around = shape
                        .parent_element()
                        .and_then(|shape| attr(shape, "style"))
                        .map(measured)
                        .unwrap_or_default();
                    let source = link(shape, "id")
                        .and_then(|id| self.art.links.get(id))
                        .filter(|link| !link.outside);
                    if let Some(source) = source {
                        write!(
                            self.out,
                            r#"<img src="{}" alt="" style="width:{:.0}px;height:{:.0}px">"#,
                            address(&source.target),
                            around.get("width").copied().unwrap_or(200.),
                            around.get("height").copied().unwrap_or(100.)
                        )
                        .ok();
                    }
                }
                "txbxContent" if !boxed => {
                    boxed = true;
                    self.out.push_str(r#"<span class="box">"#);
                    self.apart(|word| word.blocks(&kids(shape)));
                    self.out.push_str("</span>");
                }
                "rect" if attr(shape, "hr").is_some_and(|on| is_on(Some(on)) && on != "f") => {
                    self.out.push_str("<hr>");
                }
                _ => {}
            }
        }
    }
}
