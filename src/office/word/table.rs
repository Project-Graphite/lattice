use super::look::{Para, Run, border, pixels, shade};
use super::{DEEPEST, Word};
use crate::office::xml::{Node, attr, flag, is_on, kid, kids, name, numeric, under, val};
use std::fmt::Write as _;

const SIDES: [[&str; 2]; 6] = [
    ["top", "top"],
    ["right", "end"],
    ["bottom", "bottom"],
    ["left", "start"],
    ["insideH", "insideH"],
    ["insideV", "insideV"],
];

type Lines = [Option<String>; 6];

struct Cell<'a> {
    node: Node<'a>,
    column: usize,
    span: usize,
    joins: bool,
}

fn lines(holder: Option<Node>) -> Lines {
    SIDES.map(|names| {
        holder.and_then(|holder| {
            names
                .iter()
                .find_map(|side| kid(holder, side))
                .and_then(border)
        })
    })
}

fn over(top: Lines, below: &Lines) -> Lines {
    let mut merged = top;
    for (line, below) in merged.iter_mut().zip(below) {
        if line.is_none() {
            line.clone_from(below);
        }
    }
    merged
}

fn flat<'a>(node: Node<'a>, wanted: &str, found: &mut Vec<Node<'a>>) {
    for part in kids(node) {
        match name(part) {
            kind if kind == wanted => found.push(part),
            "sdt" => {
                if let Some(content) = kid(part, "sdtContent") {
                    flat(content, wanted, found);
                }
            }
            "customXml" | "ins" | "del" => flat(part, wanted, found),
            _ => {}
        }
    }
}

fn wide(node: Node) -> Option<String> {
    let size = numeric::<f32>(node, "w").filter(|size| *size > 0.);
    match attr(node, "type") {
        Some("pct") => {
            let part = attr(node, "w")?;
            let part = part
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
        let style = set
            .and_then(|set| val(set, "tblStyle"))
            .or_else(|| self.styles.usual.get("table").copied())
            .map(|id| self.styles.style(id, self.art.theme))
            .unwrap_or_default();
        let mut whole = lines(set.and_then(|set| kid(set, "tblBorders")));
        let mut padding = [None; 4];
        let mut pad = |holder: Option<Node>| {
            for (kept, names) in padding.iter_mut().zip(SIDES) {
                *kept = kept.or_else(|| {
                    names
                        .iter()
                        .find_map(|side| numeric::<f32>(kid(holder?, side)?, "w"))
                });
            }
        };
        pad(set.and_then(|set| kid(set, "tblCellMar")));
        for part in &style.chain {
            let set = kid(*part, "tblPr");
            whole = over(whole, &lines(set.and_then(|set| kid(set, "tblBorders"))));
            pad(set.and_then(|set| kid(set, "tblCellMar")));
        }
        let padding = [
            padding[0].unwrap_or(0.),
            padding[1].unwrap_or(108.),
            padding[2].unwrap_or(0.),
            padding[3].unwrap_or(108.),
        ];
        let look = set.and_then(|set| kid(set, "tblLook"));
        let bits = look
            .and_then(|look| attr(look, "val"))
            .and_then(|bits| u32::from_str_radix(bits, 16).ok());
        let wants = |which: &str, bit: u32| {
            look.and_then(|look| attr(look, which))
                .map(|on| is_on(Some(on)))
                .or_else(|| Some(bits? & bit != 0))
                .unwrap_or(false)
        };
        let (first_row, last_row, first_column, last_column, no_rows, no_columns) = (
            wants("firstRow", 0x20),
            wants("lastRow", 0x40),
            wants("firstColumn", 0x80),
            wants("lastColumn", 0x100),
            wants("noHBand", 0x200),
            wants("noVBand", 0x400),
        );
        let grid = kid(node, "tblGrid")
            .map(kids)
            .unwrap_or_default()
            .into_iter()
            .filter(|column| name(*column) == "gridCol")
            .map(|column| numeric::<f32>(column, "w").map_or(0., pixels))
            .collect::<Vec<_>>();
        let mut rows = Vec::new();
        flat(node, "tr", &mut rows);
        let rows = rows
            .into_iter()
            .map(|row| {
                let mut cells = Vec::new();
                flat(row, "tc", &mut cells);
                let mut column = under(row, &["trPr", "gridBefore"])
                    .and_then(|before| numeric::<usize>(before, "val"))
                    .unwrap_or(0)
                    .min(200);
                let before = column;
                let cells = cells
                    .into_iter()
                    .map(|cell| {
                        let set = kid(cell, "tcPr");
                        let span = set
                            .and_then(|set| val(set, "gridSpan"))
                            .and_then(|span| span.parse::<usize>().ok())
                            .unwrap_or(1)
                            .clamp(1, 200);
                        let at = column;
                        column += span;
                        Cell {
                            node: cell,
                            column: at,
                            span,
                            joins: set
                                .and_then(|set| kid(set, "vMerge"))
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
        let asked = set.and_then(|set| kid(set, "tblW")).and_then(wide);
        match (&asked, fixed) {
            (Some(asked), _) if asked.ends_with('%') => write!(css, "width:{asked};"),
            (_, true) => write!(css, "width:{sized:.1}px;table-layout:fixed;"),
            (Some(asked), _) => write!(css, "width:{asked};"),
            _ => Ok(()),
        }
        .ok();
        match set.and_then(|set| val(set, "jc")) {
            Some("center") => css.push_str("margin-left:auto;margin-right:auto;"),
            Some("right" | "end") => css.push_str("margin-left:auto;"),
            _ => {
                let indent = set
                    .and_then(|set| numeric::<f32>(kid(set, "tblInd")?, "w"))
                    .unwrap_or_default();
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
            let height = set
                .and_then(|set| numeric::<f32>(kid(set, "trHeight")?, "val"))
                .map(|height| format!(r#" style="height:{:.1}px""#, pixels(height)))
                .unwrap_or_default();
            let gone = set.is_some_and(|set| kid(set, "del").is_some());
            let new = set.is_some_and(|set| kid(set, "ins").is_some());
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
                let mut own = lines(set.and_then(|set| kid(set, "tcBorders")));
                let mut back = set.and_then(shade);
                let (mut run, mut para) = (Run::default(), Para::default());
                for (_, kind) in conditions.iter().filter(|(on, _)| *on) {
                    for part in &style.chain {
                        let found = kids(*part).into_iter().find(|part| {
                            name(*part) == "tblStylePr" && attr(*part, "type") == Some(kind)
                        });
                        let Some(found) = found else {
                            continue;
                        };
                        let cell = kid(found, "tcPr");
                        let mut named = lines(cell.and_then(|cell| kid(cell, "tcBorders")));
                        if named[5].is_some() && matches!(*kind, "firstRow" | "lastRow") {
                            if starts > 0 {
                                named[3] = named[5].clone();
                            }
                            if end < columns {
                                named[1] = named[5].clone();
                            }
                        }
                        own = over(own, &named);
                        back = back.or_else(|| cell.and_then(shade));
                        if let Some(set) = kid(found, "rPr") {
                            run = run.over(&Run::read(set, self.art.theme));
                        }
                        if let Some(set) = kid(found, "pPr") {
                            para = para.over(&Para::read(set));
                        }
                    }
                }
                for part in &style.chain {
                    back = back.or_else(|| kid(*part, "tcPr").and_then(shade));
                }
                self.inside = run.over(&style.run).over(&usual_run);
                self.around = para.over(&style.para).over(&usual_para);
                let mut css = String::new();
                let table = [
                    if at == 0 { &whole[0] } else { &whole[4] },
                    if end >= columns { &whole[1] } else { &whole[5] },
                    if at + deep >= count {
                        &whole[2]
                    } else {
                        &whole[4]
                    },
                    if cell.column == 0 {
                        &whole[3]
                    } else {
                        &whole[5]
                    },
                ];
                for (side, (own, table)) in own.iter().zip(table).enumerate() {
                    if let Some(line) = own.as_ref().or(table.as_ref()) {
                        write!(css, "border-{}:{line};", SIDES[side][0]).ok();
                    }
                }
                let around = set.and_then(|set| kid(set, "tcMar"));
                let padded = [0, 1, 2, 3].map(|side| {
                    pixels(
                        SIDES[side]
                            .iter()
                            .find_map(|name| numeric::<f32>(kid(around?, name)?, "w"))
                            .unwrap_or(padding[side]),
                    )
                });
                write!(
                    css,
                    "padding:{:.1}px {:.1}px {:.1}px {:.1}px;",
                    padded[0], padded[1], padded[2], padded[3]
                )
                .ok();
                if let Some(back) = back {
                    write!(css, "background:{back};").ok();
                }
                match set.and_then(|set| val(set, "vAlign")) {
                    Some("center") => css.push_str("vertical-align:middle;"),
                    Some("bottom") => css.push_str("vertical-align:bottom;"),
                    _ => {}
                }
                match set.and_then(|set| val(set, "textDirection")) {
                    Some("btLr") => css.push_str("writing-mode:sideways-lr;"),
                    Some("tbRl") => css.push_str("writing-mode:vertical-rl;"),
                    _ => {}
                }
                if set.and_then(|set| flag(set, "noWrap")) == Some(true) {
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
                self.blocks(&kids(cell.node));
                self.out.push_str("</td>");
            }
            self.out.push_str("</tr>");
        }
        self.inside = usual_run;
        self.around = usual_para;
        self.out.push_str("</table>");
    }
}
