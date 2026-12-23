use super::look::{Para, Run};
use crate::office::color::Theme;
use crate::office::xml::{Node, attr, flag, kid, kids, name, val};
use std::collections::{HashMap, HashSet};

const LEVELS: usize = 9;

#[derive(Clone)]
pub struct Level {
    start: u32,
    kind: String,
    text: String,
    pub after: &'static str,
    pub para: Para,
    pub run: Run,
    restarts: Option<usize>,
    plain: bool,
    style: Option<String>,
}

struct List {
    family: String,
    levels: Vec<Option<Level>>,
    starts: HashMap<usize, u32>,
}

#[derive(Default)]
pub struct Numbering {
    lists: HashMap<String, List>,
    counts: HashMap<String, [Option<u32>; LEVELS]>,
    begun: HashSet<(String, usize)>,
}

fn level(node: Node, theme: &Theme) -> Level {
    Level {
        start: val(node, "start")
            .and_then(|start| start.parse().ok())
            .unwrap_or(0),
        kind: val(node, "numFmt").unwrap_or("decimal").to_owned(),
        text: val(node, "lvlText").unwrap_or_default().to_owned(),
        after: match val(node, "suff") {
            Some("space") => "space",
            Some("nothing") => "nothing",
            _ => "tab",
        },
        para: kid(node, "pPr").map(Para::read).unwrap_or_default(),
        run: kid(node, "rPr")
            .map(|run| Run::read(run, theme))
            .unwrap_or_default(),
        restarts: val(node, "lvlRestart").and_then(|level| level.parse().ok()),
        plain: flag(node, "isLgl").unwrap_or(false),
        style: val(node, "pStyle").map(str::to_owned),
    }
}

fn levels(node: Node, theme: &Theme) -> Vec<Option<Level>> {
    let mut found = vec![None; LEVELS];
    for part in kids(node).into_iter().filter(|part| name(*part) == "lvl") {
        if let Some(at) = attr(part, "ilvl")
            .and_then(|at| at.parse::<usize>().ok())
            .filter(|at| *at < LEVELS)
        {
            found[at] = Some(level(part, theme));
        }
    }
    found
}

impl Numbering {
    pub fn read(root: Option<Node>, theme: &Theme) -> Self {
        let mut numbering = Self::default();
        let Some(root) = root else {
            return numbering;
        };
        let families = kids(root)
            .into_iter()
            .filter(|node| name(*node) == "abstractNum")
            .filter_map(|node| Some((attr(node, "abstractNumId")?, node)))
            .collect::<HashMap<_, _>>();
        for list in kids(root).into_iter().filter(|node| name(*node) == "num") {
            let (Some(id), Some(mut family)) = (attr(list, "numId"), val(list, "abstractNumId"))
            else {
                continue;
            };
            if let Some(style) = families
                .get(family)
                .and_then(|node| val(*node, "numStyleLink"))
                && let Some((real, _)) = families
                    .iter()
                    .find(|(_, node)| val(**node, "styleLink") == Some(style))
            {
                family = real;
            }
            let mut found = families
                .get(family)
                .map_or_else(|| vec![None; LEVELS], |node| levels(*node, theme));
            let mut starts = HashMap::new();
            for change in kids(list)
                .into_iter()
                .filter(|node| name(*node) == "lvlOverride")
            {
                let Some(at) = attr(change, "ilvl")
                    .and_then(|at| at.parse::<usize>().ok())
                    .filter(|at| *at < LEVELS)
                else {
                    continue;
                };
                if let Some(own) = kid(change, "lvl") {
                    found[at] = Some(level(own, theme));
                }
                if let Some(start) =
                    val(change, "startOverride").and_then(|start| start.parse().ok())
                {
                    starts.insert(at, start);
                }
            }
            numbering.lists.insert(
                id.to_owned(),
                List {
                    family: family.to_owned(),
                    levels: found,
                    starts,
                },
            );
        }
        numbering
    }

    pub fn level_of_style(&self, list: &str, style: &str) -> Option<usize> {
        self.lists.get(list)?.levels.iter().position(|level| {
            level
                .as_ref()
                .is_some_and(|level| level.style.as_deref() == Some(style))
        })
    }

    pub fn level(&self, list: &str, at: usize) -> Option<&Level> {
        self.lists.get(list)?.levels.get(at)?.as_ref()
    }

    pub fn next(&mut self, list: &str, at: usize) -> Option<String> {
        let known = self.lists.get(list)?;
        let level = known.levels.get(at)?.as_ref()?;
        let counts = self.counts.entry(known.family.clone()).or_default();
        if let Some(&start) = known.starts.get(&at)
            && self.begun.insert((list.to_owned(), at))
        {
            counts[at] = Some(start);
        } else {
            counts[at] = Some(counts[at].map_or(level.start, |count| count + 1));
        }
        for deeper in at + 1..LEVELS {
            let stays = known.levels[deeper]
                .as_ref()
                .and_then(|level| level.restarts)
                .is_some_and(|after| after == 0 || at + 1 > after);
            if !stays {
                counts[deeper] = None;
            }
        }
        if level.kind == "bullet" {
            return Some(level.text.chars().map(symbol).collect());
        }
        let mut label = String::new();
        let mut chars = level.text.chars().peekable();
        while let Some(c) = chars.next() {
            let named = chars
                .peek()
                .and_then(|digit| digit.to_digit(10))
                .filter(|digit| c == '%' && (1..=LEVELS as u32).contains(digit));
            let Some(digit) = named else {
                label.push(c);
                continue;
            };
            chars.next();
            let which = digit as usize - 1;
            let Some(shown) = known.levels[which].as_ref() else {
                continue;
            };
            let kind = if level.plain && which != at {
                "decimal"
            } else {
                shown.kind.as_str()
            };
            label.push_str(&counted(counts[which].unwrap_or(shown.start), kind));
        }
        Some(label)
    }
}

pub fn symbol(c: char) -> char {
    match c as u32 & 0xFF {
        _ if !('\u{F000}'..='\u{F0FF}').contains(&c) => c,
        0xB7 | 0x9F => '•',
        0xA7 | 0x6E => '▪',
        0xD8 => '➢',
        0xE0 | 0xE8 | 0xF0 => '➔',
        0xFC | 0x50 => '✓',
        0xFB | 0x4F => '✗',
        0xA8 | 0x6F | 0x71 => '☐',
        0xFE | 0x52 => '☑',
        0xFD | 0x51 => '☒',
        0x76 | 0x75 => '❖',
        0x6C => '●',
        0x2D => '-',
        0xA9 => '©',
        0xAE => '®',
        0x22 => '∀',
        0x61 => 'α',
        0x62 => 'β',
        0xA3 => '≤',
        0xB3 => '≥',
        0xB1 => '±',
        0xB9 => '≠',
        0xD6 => '√',
        0xE5 => '∑',
        _ => '•',
    }
}

pub fn counted(number: u32, kind: &str) -> String {
    match kind {
        "none" => String::new(),
        "lowerLetter" => letters(number),
        "upperLetter" => letters(number).to_uppercase(),
        "lowerRoman" => roman(number),
        "upperRoman" => roman(number).to_uppercase(),
        "decimalZero" => format!("{number:02}"),
        "ordinal" => format!("{number}{}", ending(number)),
        "cardinalText" => sentence(&words(number)),
        "ordinalText" => sentence(&ordinal_words(number)),
        _ => number.to_string(),
    }
}

fn letters(number: u32) -> String {
    if number == 0 {
        return String::new();
    }
    let letter = (b'a' + ((number - 1) % 26) as u8) as char;
    letter
        .to_string()
        .repeat(((number - 1) / 26 + 1).min(20) as usize)
}

fn roman(mut number: u32) -> String {
    const PARTS: [(u32, &str); 13] = [
        (1000, "m"),
        (900, "cm"),
        (500, "d"),
        (400, "cd"),
        (100, "c"),
        (90, "xc"),
        (50, "l"),
        (40, "xl"),
        (10, "x"),
        (9, "ix"),
        (5, "v"),
        (4, "iv"),
        (1, "i"),
    ];
    let mut text = String::new();
    if number > 10_000 {
        return number.to_string();
    }
    for (value, letters) in PARTS {
        while number >= value {
            text.push_str(letters);
            number -= value;
        }
    }
    text
}

fn ending(number: u32) -> &'static str {
    match (number % 100, number % 10) {
        (11..=13, _) => "th",
        (_, 1) => "st",
        (_, 2) => "nd",
        (_, 3) => "rd",
        _ => "th",
    }
}

const SMALL: [&str; 20] = [
    "zero",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
];
const TENS: [&str; 10] = [
    "", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
];

fn words(number: u32) -> String {
    match number {
        0..20 => SMALL[number as usize].to_owned(),
        20..100 if number.is_multiple_of(10) => TENS[number as usize / 10].to_owned(),
        20..100 => format!(
            "{}-{}",
            TENS[number as usize / 10],
            SMALL[number as usize % 10]
        ),
        _ => number.to_string(),
    }
}

fn ordinal_words(number: u32) -> String {
    let words = words(number);
    let (start, last) = words
        .rsplit_once('-')
        .map_or(("", words.as_str()), |(start, last)| (start, last));
    let last = match last {
        "one" => "first".to_owned(),
        "two" => "second".to_owned(),
        "three" => "third".to_owned(),
        "five" => "fifth".to_owned(),
        "eight" => "eighth".to_owned(),
        "nine" => "ninth".to_owned(),
        "twelve" => "twelfth".to_owned(),
        last if last.ends_with('y') => format!("{}ieth", &last[..last.len() - 1]),
        last if last.starts_with(|c: char| c.is_ascii_digit()) => {
            format!("{last}{}", ending(number))
        }
        last => format!("{last}th"),
    };
    if start.is_empty() {
        last
    } else {
        format!("{start}-{last}")
    }
}

fn sentence(words: &str) -> String {
    let mut chars = words.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::office::xml::parse;

    #[test]
    fn a_contract_is_numbered_as_word_numbers_it() {
        let text = r#"<numbering>
            <abstractNum abstractNumId="1">
              <lvl ilvl="0"><start val="1"/><numFmt val="decimal"/><lvlText val="%1."/></lvl>
              <lvl ilvl="1"><start val="1"/><numFmt val="decimal"/><lvlText val="%1.%2"/></lvl>
              <lvl ilvl="2"><start val="1"/><numFmt val="lowerLetter"/><lvlText val="(%3)"/></lvl>
            </abstractNum>
            <num numId="5"><abstractNumId val="1"/></num>
            <num numId="6"><abstractNumId val="1"/><lvlOverride ilvl="0"><startOverride val="1"/></lvlOverride></num>
          </numbering>"#;
        let document = parse(text).unwrap();
        let mut numbering = Numbering::read(Some(document.root_element()), &Theme::default());
        let mut labels = Vec::new();
        for (list, level) in [
            ("5", 0),
            ("5", 1),
            ("5", 2),
            ("5", 2),
            ("5", 1),
            ("5", 2),
            ("5", 0),
            ("5", 1),
            ("6", 0),
            ("6", 0),
        ] {
            labels.push(numbering.next(list, level).unwrap());
        }
        assert_eq!(
            labels,
            [
                "1.", "1.1", "(a)", "(b)", "1.2", "(a)", "2.", "2.1", "1.", "2."
            ]
        );
    }

    #[test]
    fn numbers_are_written_in_every_common_way() {
        for (number, kind, wanted) in [
            (28, "lowerLetter", "bb"),
            (14, "upperRoman", "XIV"),
            (22, "ordinal", "22nd"),
            (3, "decimalZero", "03"),
            (21, "ordinalText", "Twenty-first"),
            (30, "ordinalText", "Thirtieth"),
            (12, "cardinalText", "Twelve"),
        ] {
            assert_eq!(counted(number, kind), wanted);
        }
    }
}
