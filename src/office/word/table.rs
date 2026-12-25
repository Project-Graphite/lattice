use super::look::{Para, Run, SIDES, borders, pixels, shade};
use super::{DEEPEST, Word};
use crate::office::xml::{Node, attr, flag, is_on, kid, kids, name, named, numeric, val, valued};
use std::fmt::Write as _;

type Lines = [Option<String>; 6];

struct Cell<'a> {
    node: Node<'a>,
    column: usize,
    span: usize,
    joins: bool,
}

fn over(top: Lines, below: Lines) -> Lines {
    let mut below = below.into_iter();
    top.map(|line| line.or(below.next().flatten()))
}

fn gap(holder: Option<Node>, side: usize) -> Option<f32> {
    SIDES[side]
        .iter()
        .find_map(|name| numeric(kid(holder, name), "w"))
}

fn flat<'a>(node: Option<Node<'a>>, wanted: &str) -> Vec<Node<'a>> {
    kids(node)
        .flat_map(|part| match name(part) {
            kind if kind == wanted => vec![part],
            "sdt" => flat(kid(part, "sdtContent"), wanted),
            "customXml" | "ins" | "del" => flat(Some(part), wanted),
            _ => Vec::new(),
        })
        .collect()
}

fn wide(node: Option<Node>) -> Option<String> {
    let size = numeric::<f32>(node, "w").filter(|size| *size > 0.);
    match attr(node, "type") {
        Some("pct") => {
            let part = attr(node, "w")?
                .strip_suffix('%')
                .and_then(|part| part.parse::<f32>().ok())
                .or_else(|| Some(size? / 50.))?;
            Some(format!("{part:.1}%"))
        }
        Some("dxa") | None => Some(format!("{:.1}px", pixels(size?))),
        _ => None,
    }
}

impl<'a> Word<'a> {
    pub(super) fn table(&mut self, node: Node<'a>) {
        if self.deep > DEEPEST {
            return;
        }
        let set = kid(node, "tblPr");
        let style = val(set, "tblStyle")
            .or_else(|| self.styles.usual.get("table").copied())
            .map(|id| self.styles.style(id, self.art.theme))
            .unwrap_or_default();
        let mut whole: Lines = borders(kid(set, "tblBorders"));
        let mut padding = [0, 1, 2, 3].map(|side| gap(kid(set, "tblCellMar"), side));
        for part in &style.chain {
            let set = kid(*part, "tblPr");
            whole = over(whole, borders(kid(set, "tblBorders")));
            for (side, kept) in padding.iter_mut().enumerate() {
                *kept = kept.or_else(|| gap(kid(set, "tblCellMar"), side));
            }
        }
        let look = kid(set, "tblLook");
        let bits = attr(look, "val").and_then(|bits| u32::from_str_radix(bits, 16).ok());
        let [
            first_row,
            last_row,
            first_column,
            last_column,
            no_rows,
            no_columns,
        ] = [
            ("firstRow", 0x20),
            ("lastRow", 0x40),
            ("firstColumn", 0x80),
            ("lastColumn", 0x100),
            ("noHBand", 0x200),
            ("noVBand", 0x400),
        ]
        .map(|(which, bit)| {
            attr(look, which).map_or(bits.is_some_and(|bits| bits & bit != 0), |on| {
                is_on(Some(on))
            })
        });
        let grid = named(kid(node, "tblGrid"), "gridCol")
            .map(|column| numeric::<f32>(column, "w").map_or(0., pixels))
            .collect::<Vec<_>>();
        let rows = flat(Some(node), "tr")
            .into_iter()
            .map(|row| {
                let mut column = valued::<usize>(kid(row, "trPr"), "gridBefore")
                    .unwrap_or(0)
                    .min(200);
                let before = column;
                let cells = flat(Some(row), "tc")
                    .into_iter()
                    .map(|cell| {
                        let set = kid(cell, "tcPr");
                        let span = valued::<usize>(set, "gridSpan").unwrap_or(1).clamp(1, 200);
                        let at = column;
                        column += span;
                        Cell {
                            node: cell,
                            column: at,
                            span,
                            joins: kid(set, "vMerge")
                                .is_some_and(|merge| attr(merge, "val") != Some("restart")),
                        }
                    })
                    .collect::<Vec<_>>();
                (row, before, cells, column)
            })
            .collect::<Vec<_>>();
        let columns = rows
            .iter()
            .map(|(.., end)| *end)
            .max()
            .unwrap_or_default()
            .max(grid.len());
        let sized = grid.iter().sum::<f32>();
        let fixed = sized > 0. && grid.len() == columns;
        let mut css = String::new();
        let asked = wide(kid(set, "tblW"));
        match (&asked, fixed) {
            (Some(asked), _) if asked.ends_with('%') => write!(css, "width:{asked};"),
            (_, true) => write!(css, "width:{sized:.1}px;table-layout:fixed;"),
            (Some(asked), _) => write!(css, "width:{asked};"),
            _ => Ok(()),
        }
        .ok();
        match val(set, "jc") {
            Some("center") => css.push_str("margin-left:auto;margin-right:auto;"),
            Some("right" | "end") => css.push_str("margin-left:auto;"),
            _ => {
                let indent = numeric::<f32>(kid(set, "tblInd"), "w").unwrap_or_default();
                if indent != 0. {
                    write!(css, "margin-left:{:.1}px;", pixels(indent)).ok();
                }
            }
        }
        write!(self.out, r#"<table style="{css}">"#).ok();
        if fixed {
            self.out.push_str("<colgroup>");
            for width in &grid {
                write!(self.out, r#"<col style="width:{width:.1}px">"#).ok();
            }
            self.out.push_str("</colgroup>");
        }
        let count = rows.len();
        let (usual_run, usual_para) = (self.inside.clone(), self.around.clone());
        for (at, (row, before, cells, _)) in rows.iter().enumerate() {
            let set = kid(*row, "trPr");
            let height = valued::<f32>(set, "trHeight")
                .map(|height| format!(r#" style="height:{:.1}px""#, pixels(height)))
                .unwrap_or_default();
            let (gone, new) = (kid(set, "del").is_some(), kid(set, "ins").is_some());
            self.changes |= gone || new;
            write!(
                self.out,
                "<tr{height}{}>",
                match (gone, new) {
                    (true, _) => r#" class="gone""#,
                    (_, true) => r#" class="new""#,
                    _ => "",
                }
            )
            .ok();
            if *before > 0 {
                write!(self.out, r#"<td class="none" colspan="{before}"></td>"#).ok();
            }
            for cell in cells.iter().filter(|cell| !cell.joins || at == 0) {
                let deep = rows[at + 1..]
                    .iter()
                    .take_while(|(.., cells, _)| {
                        cells
                            .iter()
                            .any(|below| below.column == cell.column && below.joins)
                    })
                    .count()
                    + 1;
                let end = cell.column + cell.span;
                let banded = at - usize::from(first_row && at > 0);
                let conditions = [
                    (
                        at == 0 && first_row && cell.column == 0 && first_column,
                        "nwCell",
                    ),
                    (first_row && at == 0, "firstRow"),
                    (last_row && at + deep == count && count > 1, "lastRow"),
                    (first_column && cell.column == 0, "firstCol"),
                    (last_column && end == columns, "lastCol"),
                    (!no_rows && banded % 2 == 0, "band1Horz"),
                    (!no_rows && banded % 2 == 1, "band2Horz"),
                    (!no_columns && cell.column % 2 == 0, "band1Vert"),
                    (!no_columns && cell.column % 2 == 1, "band2Vert"),
                    (true, "wholeTable"),
                ];
                let starts = cell.column;
                let set = kid(cell.node, "tcPr");
                let mut own: Lines = borders(kid(set, "tcBorders"));
                let mut back = shade(set);
                let (mut run, mut para) = (Run::default(), Para::default());
                for (_, kind) in conditions.iter().filter(|(on, _)| *on) {
                    for part in &style.chain {
                        let found = kids(*part).find(|part| {
                            name(*part) == "tblStylePr" && attr(*part, "type") == Some(kind)
                        });
                        let Some(found) = found else {
                            continue;
                        };
                        let cell = kid(found, "tcPr");
                        let mut named: Lines = borders(kid(cell, "tcBorders"));
                        if named[5].is_some() && matches!(*kind, "firstRow" | "lastRow") {
                            if starts > 0 {
                                named[3] = named[5].clone();
                            }
                            if end < columns {
                                named[1] = named[5].clone();
                            }
                        }
                        own = over(own, named);
                        back = back.or_else(|| shade(cell));
                        run = run.over(&Run::read(kid(found, "rPr"), self.art.theme));
                        para = para.over(&Para::read(kid(found, "pPr")));
                    }
                }
                for part in &style.chain {
                    back = back.or_else(|| shade(kid(*part, "tcPr")));
                }
                self.inside = run.over(&style.run).over(&usual_run);
                self.around = para.over(&style.para).over(&usual_para);
                let mut css = String::new();
                let table = [
                    if at == 0 { 0 } else { 4 },
                    if end >= columns { 1 } else { 5 },
                    if at + deep >= count { 2 } else { 4 },
                    if cell.column == 0 { 3 } else { 5 },
                ];
                for (([side, _], own), table) in SIDES.iter().zip(&own).zip(table) {
                    if let Some(line) = own.as_ref().or(whole[table].as_ref()) {
                        write!(css, "border-{side}:{line};").ok();
                    }
                }
                css.push_str("padding:");
                for (side, usual) in [0., 108., 0., 108.].into_iter().enumerate() {
                    let own = gap(kid(set, "tcMar"), side).or(padding[side]);
                    let space = if side == 0 { "" } else { " " };
                    write!(css, "{space}{:.1}px", pixels(own.unwrap_or(usual))).ok();
                }
                css.push(';');
                if let Some(back) = back {
                    write!(css, "background:{back};").ok();
                }
                match val(set, "vAlign") {
                    Some("center") => css.push_str("vertical-align:middle;"),
                    Some("bottom") => css.push_str("vertical-align:bottom;"),
                    _ => {}
                }
                match val(set, "textDirection") {
                    Some("btLr") => css.push_str("writing-mode:sideways-lr;"),
                    Some("tbRl") => css.push_str("writing-mode:vertical-rl;"),
                    _ => {}
                }
                if flag(set, "noWrap") == Some(true) {
                    css.push_str("white-space:nowrap;");
                }
                css.push_str(&self.inside.css(&usual_run));
                self.out.push_str("<td");
                for (which, count) in [("colspan", cell.span), ("rowspan", deep)] {
                    if count > 1 {
                        write!(self.out, r#" {which}="{count}""#).ok();
                    }
                }
                write!(self.out, r#" style="{}">"#, css.replace('"', "'")).ok();
                self.inner(cell.node);
                self.out.push_str("</td>");
            }
            self.out.push_str("</tr>");
        }
        self.inside = usual_run;
        self.around = usual_para;
        self.out.push_str("</table>");
    }
}
