#[derive(Debug, Default, PartialEq)]
pub struct Shown {
    pub text: String,
    pub color: Option<&'static str>,
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const DAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

pub fn built_in(id: u32) -> &'static str {
    match id {
        1 => "0",
        2 => "0.00",
        3 => "#,##0",
        4 => "#,##0.00",
        9 => "0%",
        10 => "0.00%",
        11 => "0.00E+00",
        12 => "# ?/?",
        13 => "# ??/??",
        14 => "dd/mm/yyyy",
        15 => "d-mmm-yy",
        16 => "d-mmm",
        17 => "mmm-yy",
        18 => "h:mm AM/PM",
        19 => "h:mm:ss AM/PM",
        20 => "h:mm",
        21 => "h:mm:ss",
        22 => "dd/mm/yyyy h:mm",
        37 => "#,##0;(#,##0)",
        38 => "#,##0;[Red](#,##0)",
        39 => "#,##0.00;(#,##0.00)",
        40 => "#,##0.00;[Red](#,##0.00)",
        41 => "_-* #,##0_-;-* #,##0_-;_-* \"-\"_-;_-@_-",
        43 => "_-* #,##0.00_-;-* #,##0.00_-;_-* \"-\"??_-;_-@_-",
        45 => "mm:ss",
        46 => "[h]:mm:ss",
        47 => "mm:ss.0",
        48 => "##0.0E+0",
        49 => "@",
        _ => "General",
    }
}

pub fn general(value: f64) -> String {
    if value == 0. {
        return "0".to_owned();
    }
    let size = value.abs();
    if !(1e-9..1e11).contains(&size) {
        return scientific(value, 5, 2, true);
    }
    let whole = size.log10().floor() as i32 + 1;
    let digits = (10 - whole.max(1)).clamp(0, 9) as usize;
    trimmed(&format!("{value:.digits$}"))
}

fn trimmed(text: &str) -> String {
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        text.to_owned()
    }
}

fn scientific(value: f64, digits: usize, least: usize, short: bool) -> String {
    let text = format!("{value:.digits$e}");
    let (front, power) = text.split_once('e').unwrap_or((&text, "0"));
    let front = if short {
        trimmed(front)
    } else {
        front.to_owned()
    };
    let power = power.parse::<i32>().unwrap_or_default();
    let sign = if power < 0 { '-' } else { '+' };
    format!("{front}E{sign}{:0least$}", power.abs())
}

fn sections(code: &str) -> Vec<String> {
    let (mut found, mut quoted, mut escaped) = (vec![String::new()], false, false);
    for c in code.chars() {
        if c == ';' && !quoted && !escaped {
            found.push(String::new());
            continue;
        }
        if c == '"' && !escaped {
            quoted = !quoted;
        }
        escaped = !escaped && !quoted && matches!(c, '\\' | '_' | '*');
        found.last_mut().expect("there is always one").push(c);
    }
    found
}

#[derive(Clone, Debug, PartialEq)]
enum Piece {
    Text(String),
    Digits(String),
    Date(String),
    Elapsed(char, usize),
    Half(bool),
    Value,
    Percent,
    Power(usize),
}

#[derive(Default)]
struct Section {
    pieces: Vec<Piece>,
    color: Option<&'static str>,
    only: Option<(String, f64)>,
}

fn color(name: &str) -> Option<&'static str> {
    Some(match name.to_lowercase().as_str() {
        "red" => "#e00000",
        "blue" => "#0000ff",
        "green" => "#008000",
        "yellow" => "#b8a000",
        "magenta" => "#c000c0",
        "cyan" => "#009090",
        "white" => "#ffffff",
        "black" => "#000000",
        _ => return None,
    })
}

fn read(code: &str) -> Section {
    let mut section = Section::default();
    let mut chars = code.chars().peekable();
    let text = |section: &mut Section, text: &str| match section.pieces.last_mut() {
        Some(Piece::Text(before)) => before.push_str(text),
        _ => section.pieces.push(Piece::Text(text.to_owned())),
    };
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                let quoted = chars.by_ref().take_while(|c| *c != '"').collect::<String>();
                text(&mut section, &quoted);
            }
            '\\' => {
                if let Some(next) = chars.next() {
                    text(&mut section, &next.to_string());
                }
            }
            '_' => {
                chars.next();
                text(&mut section, "\u{2002}");
            }
            '*' => {
                chars.next();
            }
            '[' => {
                let inside = chars.by_ref().take_while(|c| *c != ']').collect::<String>();
                let lower = inside.to_lowercase();
                if let Some(money) = inside.strip_prefix('$') {
                    let money = money.split('-').next().unwrap_or_default();
                    text(&mut section, money);
                } else if !lower.is_empty()
                    && ['h', 'm', 's']
                        .iter()
                        .any(|unit| lower.chars().all(|c| c == *unit))
                {
                    section.pieces.push(Piece::Elapsed(
                        lower.chars().next().unwrap_or('h'),
                        lower.len(),
                    ));
                } else if inside.starts_with(['<', '>', '=']) {
                    let at = inside.find(|c: char| !"<>=".contains(c)).unwrap_or(1);
                    if let Ok(value) = inside[at..].trim().parse() {
                        section.only = Some((inside[..at].to_owned(), value));
                    }
                } else {
                    section.color = color(&inside);
                }
            }
            '0' | '#' | '?' => {
                let mut digits = c.to_string();
                while let Some(next) = chars.next_if(|c| "0#?.,/".contains(*c)) {
                    digits.push(next);
                }
                if digits.contains('/') {
                    while let Some(next) = chars.next_if(char::is_ascii_digit) {
                        digits.push(next);
                    }
                }
                section.pieces.push(Piece::Digits(digits));
            }
            '.' if chars.peek().is_some_and(|c| "0#?".contains(*c)) => {
                let mut digits = ".".to_owned();
                while let Some(next) = chars.next_if(|c| "0#?,".contains(*c)) {
                    digits.push(next);
                }
                section.pieces.push(Piece::Digits(digits));
            }
            '%' => section.pieces.push(Piece::Percent),
            '@' => section.pieces.push(Piece::Value),
            'E' | 'e' if chars.peek().is_some_and(|c| "+-".contains(*c)) => {
                chars.next();
                let mut digits = 0;
                while chars.next_if(|c| "0#?".contains(*c)).is_some() {
                    digits += 1;
                }
                section.pieces.push(Piece::Power(digits));
            }
            'G' | 'g' if code.to_lowercase().contains("general") => {
                for _ in 0..6 {
                    chars.next();
                }
                section.pieces.push(Piece::Value);
            }
            'A' | 'a' if matches!(chars.peek(), Some('M' | 'm' | '/')) => {
                let mut short = true;
                while let Some(next) = chars.next_if(|c| "AaMmPp/".contains(*c)) {
                    short &= !matches!(next, 'M' | 'm');
                }
                section.pieces.push(Piece::Half(short));
            }
            'y' | 'Y' | 'm' | 'M' | 'd' | 'D' | 'h' | 'H' | 's' | 'S' => {
                let unit = c.to_ascii_lowercase();
                let mut part = unit.to_string();
                while chars
                    .next_if(|next| next.to_ascii_lowercase() == unit)
                    .is_some()
                {
                    part.push(unit);
                }
                section.pieces.push(Piece::Date(part));
            }
            c => text(&mut section, &c.to_string()),
        }
    }
    section
}

pub fn is_date(code: &str) -> bool {
    sections(code).first().is_some_and(|first| {
        read(first)
            .pieces
            .iter()
            .any(|piece| matches!(piece, Piece::Date(_) | Piece::Elapsed(..)))
    })
}

fn fits(only: &(String, f64), value: f64) -> bool {
    match only.0.as_str() {
        ">" => value > only.1,
        ">=" => value >= only.1,
        "<" => value < only.1,
        "<=" => value <= only.1,
        "<>" => value != only.1,
        _ => value == only.1,
    }
}

pub fn worded(text: &str, code: &str) -> String {
    let sections = sections(code);
    let last = match sections.len() {
        4 => &sections[3],
        1 if sections[0].contains('@') => &sections[0],
        _ => return text.to_owned(),
    };
    read(last)
        .pieces
        .into_iter()
        .map(|piece| match piece {
            Piece::Text(text) => text,
            Piece::Value => text.to_owned(),
            _ => String::new(),
        })
        .collect()
}

pub fn shown(value: f64, code: &str, since_1904: bool) -> Shown {
    if code.eq_ignore_ascii_case("general") || code.is_empty() || !value.is_finite() {
        return Shown {
            text: general(value),
            color: None,
        };
    }
    let mut parts = sections(code)
        .iter()
        .map(|part| read(part))
        .collect::<Vec<_>>();
    let conditional = parts.iter().any(|part| part.only.is_some());
    let at = if conditional {
        parts
            .iter()
            .take(3)
            .position(|part| part.only.as_ref().is_none_or(|only| fits(only, value)))
            .unwrap_or(0)
    } else if value < 0. && parts.len() > 1 {
        1
    } else if value == 0. && parts.len() > 2 {
        2
    } else {
        0
    };
    let signed = value < 0. && (at == 0 || conditional);
    let section = parts.swap_remove(at);
    let dated = section
        .pieces
        .iter()
        .any(|piece| matches!(piece, Piece::Date(_) | Piece::Elapsed(..)));
    let text = if dated {
        date(value, &section.pieces, since_1904)
    } else {
        let mut value = value.abs();
        for piece in &section.pieces {
            if *piece == Piece::Percent {
                value *= 100.;
            }
        }
        let text = digits(value, &section.pieces);
        if signed && text.chars().any(|c| ('1'..='9').contains(&c)) {
            format!("-{text}")
        } else {
            text
        }
    };
    Shown {
        text,
        color: section.color,
    }
}

fn digits(value: f64, pieces: &[Piece]) -> String {
    let mut out = String::new();
    let power = pieces.iter().find_map(|piece| match piece {
        Piece::Power(least) => Some(*least),
        _ => None,
    });
    let mut used = false;
    let parts = pieces
        .iter()
        .enumerate()
        .find_map(|(at, piece)| match piece {
            Piece::Digits(form) if form.contains('/') => Some((at, form)),
            _ => None,
        });
    for (at, piece) in pieces.iter().enumerate() {
        if used && parts.is_some_and(|(end, _)| at <= end) {
            continue;
        }
        match piece {
            Piece::Text(text) => out.push_str(text),
            Piece::Percent => out.push('%'),
            Piece::Value => out.push_str(&general(value)),
            Piece::Digits(form) if !used => {
                used = true;
                if let Some(least) = power {
                    let after = form
                        .split_once('.')
                        .map_or(0, |(_, after)| after.chars().filter(|c| *c != ',').count());
                    out.push_str(&scientific(value, after, least, false));
                } else if form.contains('/') {
                    out.push_str(&fraction(value, form, false));
                } else {
                    match parts {
                        Some((_, form)) => out.push_str(&fraction(value, form, true)),
                        None => out.push_str(&plain(value, form)),
                    }
                }
            }
            _ => {}
        }
    }
    out
}

fn plain(value: f64, form: &str) -> String {
    let scaled = form.trim_end_matches(',');
    let value = value / 1000f64.powi((form.len() - scaled.len()) as i32);
    let (before, after) = scaled.split_once('.').unwrap_or((scaled, ""));
    let after = after.replace(',', "");
    let rounded = format!("{:.*}", after.len().min(20), value);
    let (whole, part) = rounded.split_once('.').unwrap_or((&rounded, ""));
    let least = before.chars().filter(|c| *c == '0').count();
    let whole = if whole == "0" && least == 0 {
        ""
    } else {
        whole
    };
    let whole = format!("{whole:0>least$}");
    let mut out = String::new();
    for (at, digit) in whole.chars().enumerate() {
        if before.contains(',') && at > 0 && (whole.len() - at).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    let mut kept = part.to_owned();
    for want in after.chars().rev() {
        if want == '0' || !kept.ends_with('0') {
            break;
        }
        kept.pop();
    }
    if !kept.is_empty() || (scaled.contains('.') && after.contains('0')) {
        out.push('.');
        out.push_str(&kept);
    }
    out
}

fn fraction(value: f64, form: &str, mixed: bool) -> String {
    let below = form.rsplit('/').next().unwrap_or("?");
    let whole = if mixed { value.floor() } else { 0. };
    let rest = value - whole;
    let (top, bottom) = if let Ok(fixed) = below.parse::<u32>()
        && fixed > 0
    {
        ((rest * f64::from(fixed)).round() as u32, fixed)
    } else {
        let most = 10u32.pow(below.len().clamp(1, 3) as u32) - 1;
        (1..=most)
            .map(|bottom| ((rest * f64::from(bottom)).round() as u32, bottom))
            .min_by(|a, b| {
                let off = |(top, bottom): &(u32, u32)| {
                    (rest - f64::from(*top) / f64::from(*bottom)).abs()
                };
                off(a).total_cmp(&off(b))
            })
            .unwrap_or((0, 1))
    };
    match (top, mixed) {
        (0, true) => format!("{whole}"),
        (top, true) if top == bottom => format!("{}", whole + 1.),
        (top, true) if whole > 0. => format!("{whole} {top}/{bottom}"),
        (top, _) => format!("{top}/{bottom}"),
    }
}

pub fn calendar(day: i64) -> (i64, usize, i64) {
    let z = day + 719_468;
    let era = z.div_euclid(146_097);
    let of_era = z.rem_euclid(146_097);
    let year = (of_era - of_era / 1_460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let shifted = (5 * of_year + 2) / 153;
    let month = if shifted < 10 {
        shifted + 3
    } else {
        shifted - 9
    };
    (
        year + era * 400 + i64::from(month <= 2),
        month as usize,
        of_year - (153 * shifted + 2) / 5 + 1,
    )
}

fn date(value: f64, pieces: &[Piece], since_1904: bool) -> String {
    let decimals = pieces
        .iter()
        .enumerate()
        .find_map(|(at, piece)| match (piece, at.checked_sub(1)) {
            (Piece::Digits(form), Some(before))
                if form.starts_with('.')
                    && matches!(&pieces[before], Piece::Date(part) if part.starts_with('s')) =>
            {
                Some(form.len() - 1)
            }
            _ => None,
        })
        .unwrap_or(0);
    let grain = 10f64.powi(decimals.min(3) as i32);
    let ticks = (value * 86_400. * grain).round();
    let seconds = (ticks / grain).floor();
    let part = ((ticks - seconds * grain) / grain).max(0.);
    let days = (seconds / 86_400.).floor() as i64;
    let of_day = (seconds - days as f64 * 86_400.) as i64;
    let days_1900 = if since_1904 { days + 1_462 } else { days };
    let unix = days_1900 - 25_569 + i64::from(days_1900 < 60);
    let (year, month, day) = calendar(unix);
    let weekday = (days_1900 + 6).rem_euclid(7) as usize;
    let (hour, minute, second) = (of_day / 3_600, of_day / 60 % 60, of_day % 60);
    let half = pieces.iter().any(|piece| matches!(piece, Piece::Half(_)));
    let hours = if half { (hour + 11) % 12 + 1 } else { hour };
    let units = pieces
        .iter()
        .enumerate()
        .filter_map(|(at, piece)| match piece {
            Piece::Date(part) => part.chars().next().map(|unit| (at, unit)),
            Piece::Elapsed(unit, _) => Some((at, *unit)),
            _ => None,
        })
        .collect::<Vec<_>>();
    let is_minute = |at: usize| {
        let Some(place) = units.iter().position(|(known, _)| *known == at) else {
            return false;
        };
        place
            .checked_sub(1)
            .is_some_and(|before| units[before].1 == 'h')
            || units.get(place + 1).is_some_and(|(_, unit)| *unit == 's')
    };
    let mut out = String::new();
    for (at, piece) in pieces.iter().enumerate() {
        match piece {
            Piece::Text(text) => out.push_str(text),
            Piece::Half(short) => out.push_str(match (hour < 12, short) {
                (true, true) => "A",
                (false, true) => "P",
                (true, false) => "AM",
                (false, false) => "PM",
            }),
            Piece::Elapsed(unit, least) => {
                let count = match unit {
                    'h' => (seconds / 3_600.) as i64,
                    'm' => (seconds / 60.) as i64,
                    _ => seconds as i64,
                };
                out.push_str(&format!("{count:0>least$}"));
            }
            Piece::Digits(form) if form.starts_with('.') => {
                let shown = format!("{part:.*}", form.len() - 1);
                out.push_str(shown.trim_start_matches('0'));
            }
            Piece::Date(form) => {
                let least = form.len().min(2);
                match form.as_bytes()[0] {
                    b'y' if form.len() <= 2 => {
                        out.push_str(&format!("{:02}", year.rem_euclid(100)));
                    }
                    b'y' => out.push_str(&format!("{year:04}")),
                    b'm' if is_minute(at) => out.push_str(&format!("{minute:0>least$}")),
                    b'm' => match form.len() {
                        1 | 2 => out.push_str(&format!("{month:0>least$}")),
                        3 => out.push_str(&MONTHS[month - 1][..3]),
                        5 => out.push_str(&MONTHS[month - 1][..1]),
                        _ => out.push_str(MONTHS[month - 1]),
                    },
                    b'd' => match form.len() {
                        1 | 2 => out.push_str(&format!("{day:0>least$}")),
                        3 => out.push_str(&DAYS[weekday][..3]),
                        _ => out.push_str(DAYS[weekday]),
                    },
                    b'h' => out.push_str(&format!("{hours:0>least$}")),
                    _ => out.push_str(&format!("{second:0>least$}")),
                }
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_look_the_way_excel_shows_them() {
        for (value, code, wanted) in [
            (1234.5, "General", "1234.5"),
            (0.1 + 0.2, "General", "0.3"),
            (1e15, "General", "1E+15"),
            (1234.567, "#,##0.00", "1,234.57"),
            (-1234.567, "#,##0.00;[Red](#,##0.00)", "(1,234.57)"),
            (-5., "0", "-5"),
            (-0.001, "0.00", "0.00"),
            (0.256, "0.0%", "25.6%"),
            (0., "#,##0;(#,##0);\"-\"", "-"),
            (5., "000", "005"),
            (0.5, "#.##", ".5"),
            (1_500_000., "0.0,,\"M\"", "1.5M"),
            (12., "[$€-2] #,##0", "€ 12"),
            (12_345.678, "0.00E+00", "1.23E+04"),
            (2.5, "# ?/?", "2 1/2"),
            (2.36, "# ??/??", "2 9/25"),
            (0.75, "?/?\" cup\"", "3/4 cup"),
            (120., "[>100]\"high\";0", "high"),
            (3., "0 \"days\"", "3 days"),
        ] {
            assert_eq!(shown(value, code, false).text, wanted, "{code}");
        }
        assert_eq!(shown(-1., "0;[Red]0", false).color, Some("#e00000"));
    }

    #[test]
    fn days_and_times_come_from_excels_day_count() {
        for (value, code, wanted) in [
            (46_379., "dd/mm/yyyy", "23/12/2026"),
            (46_379., "dddd, d mmmm yy", "Wednesday, 23 December 26"),
            (1., "yyyy-mm-dd", "1900-01-01"),
            (46_379.75, "h:mm AM/PM", "6:00 PM"),
            (46_379.5, "yyyy-mm-dd hh:mm", "2026-12-23 12:00"),
            (1.5, "[h]:mm", "36:00"),
            (0.000_011_574_1 * 61.5, "mm:ss.0", "01:01.5"),
        ] {
            assert_eq!(shown(value, code, false).text, wanted, "{code}");
        }
        assert_eq!(shown(0., "yyyy-mm-dd", true).text, "1904-01-01");
        assert!(is_date("d-mmm") && !is_date("0.00") && !is_date("[Red]0"));
    }

    #[test]
    fn text_can_have_a_format_too() {
        assert_eq!(worded("Amy", "0;0;0;\"Name: \"@"), "Name: Amy");
        assert_eq!(worded("Amy", "0.00"), "Amy");
    }
}
