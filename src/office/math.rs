use super::xml::{Node, attr, escape, inner_text, kid, kids, name, val};
use std::fmt::Write as _;

pub fn shown(node: Node) -> String {
    let mut out = "<math>".to_owned();
    write(node, &mut out);
    out + "</math>"
}

fn row(node: Option<Node>, out: &mut String) {
    out.push_str("<mrow>");
    if let Some(node) = node {
        write(node, out);
    }
    out.push_str("</mrow>");
}

fn piece(tag: &str, node: Node, parts: &[&str], out: &mut String) {
    write!(out, "<{tag}>").ok();
    for part in parts {
        row(kid(node, part), out);
    }
    write!(out, "</{tag}>").ok();
}

fn property<'a>(node: Node<'a>, holder: &str, wanted: &str) -> Option<&'a str> {
    val(kid(node, holder)?, wanted)
}

fn sign(text: &str, out: &mut String) {
    out.push_str("<mo>");
    escape(text, out);
    out.push_str("</mo>");
}

fn write(node: Node, out: &mut String) {
    for part in kids(node) {
        match name(part) {
            "r" => {
                let text = kids(part)
                    .into_iter()
                    .filter(|node| name(*node) == "t")
                    .map(inner_text)
                    .collect::<String>();
                let mut word = String::new();
                let flush = |word: &mut String, out: &mut String| {
                    if !word.is_empty() {
                        let tag = if word.starts_with(|c: char| c.is_ascii_digit()) {
                            "mn"
                        } else {
                            "mi"
                        };
                        write!(out, "<{tag}>").ok();
                        escape(word, out);
                        write!(out, "</{tag}>").ok();
                        word.clear();
                    }
                };
                for c in text.chars() {
                    let digit = c.is_ascii_digit() || c == '.';
                    if digit || c.is_alphabetic() {
                        let was = word.chars().last().is_some_and(|c| !c.is_alphabetic());
                        if !word.is_empty() && was != digit {
                            flush(&mut word, out);
                        }
                        word.push(c);
                    } else {
                        flush(&mut word, out);
                        if !c.is_whitespace() {
                            sign(&c.to_string(), out);
                        }
                    }
                }
                flush(&mut word, out);
            }
            "f" => piece("mfrac", part, &["num", "den"], out),
            "sSup" => piece("msup", part, &["e", "sup"], out),
            "sSub" => piece("msub", part, &["e", "sub"], out),
            "sSubSup" => piece("msubsup", part, &["e", "sub", "sup"], out),
            "rad" => {
                let plain = kid(part, "deg").is_none_or(|deg| inner_text(deg).trim().is_empty());
                if plain {
                    piece("msqrt", part, &["e"], out);
                } else {
                    piece("mroot", part, &["e", "deg"], out);
                }
            }
            "nary" => {
                out.push_str("<mrow><munderover>");
                sign(property(part, "naryPr", "chr").unwrap_or("∫"), out);
                row(kid(part, "sub"), out);
                row(kid(part, "sup"), out);
                out.push_str("</munderover>");
                row(kid(part, "e"), out);
                out.push_str("</mrow>");
            }
            "d" => {
                out.push_str("<mrow>");
                sign(property(part, "dPr", "begChr").unwrap_or("("), out);
                let inside = kids(part)
                    .into_iter()
                    .filter(|node| name(*node) == "e")
                    .collect::<Vec<_>>();
                for (at, node) in inside.into_iter().enumerate() {
                    if at > 0 {
                        sign(property(part, "dPr", "sepChr").unwrap_or("|"), out);
                    }
                    row(Some(node), out);
                }
                sign(property(part, "dPr", "endChr").unwrap_or(")"), out);
                out.push_str("</mrow>");
            }
            "acc" | "bar" | "groupChr" => {
                out.push_str("<mover accent=\"true\">");
                row(kid(part, "e"), out);
                let mark = property(part, "accPr", "chr").unwrap_or(match name(part) {
                    "bar" => "¯",
                    "groupChr" => "⏞",
                    _ => "^",
                });
                sign(mark, out);
                out.push_str("</mover>");
            }
            "limLow" => piece("munder", part, &["e", "lim"], out),
            "limUpp" => piece("mover", part, &["e", "lim"], out),
            "m" if kid(part, "mr").is_some() => {
                out.push_str("<mtable>");
                for line in kids(part).into_iter().filter(|node| name(*node) == "mr") {
                    out.push_str("<mtr>");
                    for cell in kids(line) {
                        out.push_str("<mtd>");
                        write(cell, out);
                        out.push_str("</mtd>");
                    }
                    out.push_str("</mtr>");
                }
                out.push_str("</mtable>");
            }
            "eqArr" => {
                out.push_str("<mtable>");
                for line in kids(part).into_iter().filter(|node| name(*node) == "e") {
                    out.push_str("<mtr><mtd>");
                    write(line, out);
                    out.push_str("</mtd></mtr>");
                }
                out.push_str("</mtable>");
            }
            other if other.ends_with("Pr") || attr(part, "val").is_some() => {}
            _ => write(part, out),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::office::xml::parse;

    #[test]
    fn a_formula_keeps_its_structure() {
        let text = r#"<oMath><r><t>x2=</t></r><f><fPr/><num><r><t>a</t></r></num><den><r><t>b</t></r></den></f></oMath>"#;
        let document = parse(text).unwrap();
        assert_eq!(
            super::shown(document.root_element()),
            "<math><mi>x</mi><mn>2</mn><mo>=</mo><mfrac><mrow><mi>a</mi></mrow><mrow><mi>b</mi></mrow></mfrac></math>"
        );
    }
}
