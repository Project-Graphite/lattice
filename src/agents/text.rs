use std::path::PathBuf;

const TITLE_CHARS: usize = 120;

pub fn title(text: &str) -> Option<String> {
    let line = spoken(text)?
        .lines()
        .map(|line| line.trim().trim_start_matches(['#', '>', '*', '-', ' ']))
        .find(|line| !line.is_empty())?;
    let mut title = line.chars().take(TITLE_CHARS).collect::<String>();
    if line.chars().nth(TITLE_CHARS).is_some() {
        title.push('…');
    }
    Some(title)
}

pub fn spoken(text: &str) -> Option<&str> {
    let text = between(text, "<USER_REQUEST>", "</USER_REQUEST>").unwrap_or(text);
    let mut text = text.trim();
    while text.starts_with('<') {
        let name = text[1..].split(['>', ' ', '\n']).next()?;
        let close = format!("</{name}>");
        text = text[text.find(&close)? + close.len()..].trim_start();
    }
    (!text.is_empty()
        && !text.starts_with("# AGENTS.md instructions")
        && !text.starts_with("Caveat: The messages below"))
    .then_some(text)
}

fn between<'a>(text: &'a str, open: &str, close: &str) -> Option<&'a str> {
    let start = text.find(open)? + open.len();
    let end = text[start..]
        .find(close)
        .map_or(text.len(), |at| start + at);
    Some(&text[start..end])
}

pub fn path_from_uri(uri: &str) -> Option<PathBuf> {
    let path = uri.strip_prefix(if cfg!(windows) { "file:///" } else { "file://" })?;
    let mut bytes = Vec::with_capacity(path.len());
    let mut rest = path.bytes();
    while let Some(byte) = rest.next() {
        if byte == b'%' {
            let digits = [rest.next()?, rest.next()?];
            bytes.push(u8::from_str_radix(std::str::from_utf8(&digits).ok()?, 16).ok()?);
        } else {
            bytes.push(byte);
        }
    }
    Some(PathBuf::from(
        String::from_utf8(bytes)
            .ok()?
            .replace('/', std::path::MAIN_SEPARATOR_STR),
    ))
}

pub fn iso_ms(text: &str) -> Option<u64> {
    let digits = |range: std::ops::Range<usize>| text.get(range)?.parse::<i64>().ok();
    let (year, month, day) = (digits(0..4)?, digits(5..7)?, digits(8..10)?);
    let (hour, minute, second) = (digits(11..13)?, digits(14..16)?, digits(17..19)?);
    let millis = text
        .get(20..)
        .filter(|_| text.as_bytes().get(19) == Some(&b'.'))
        .map_or(0, |fraction| {
            fraction
                .bytes()
                .take_while(u8::is_ascii_digit)
                .chain(std::iter::repeat(b'0'))
                .take(3)
                .fold(0, |sum, digit| sum * 10 + i64::from(digit - b'0'))
        });
    let shifted = (month + 9) % 12;
    let year = year - i64::from(month <= 2);
    let era = year.div_euclid(400);
    let year_of_era = year.rem_euclid(400);
    let day_of_year = (153 * shifted + 2) / 5 + day - 1;
    let days = era * 146_097 + year_of_era * 365 + year_of_era / 4 - year_of_era / 100
        + day_of_year
        - 719_468;
    u64::try_from((days * 86_400 + hour * 3_600 + minute * 60 + second) * 1_000 + millis).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_skip_the_wrappers_agents_put_around_what_was_typed() {
        assert_eq!(
            title("<USER_REQUEST>\nFix the build\n</USER_REQUEST>\n<ADDITIONAL>x").as_deref(),
            Some("Fix the build")
        );
        assert_eq!(
            title("<ide_opened_file>a.rs</ide_opened_file>\n# Tidy up").as_deref(),
            Some("Tidy up")
        );
        assert_eq!(title("# AGENTS.md instructions for C:\\work"), None);
        assert_eq!(title("<command-name>/clear</command-name>"), None);
    }

    #[test]
    fn times_and_file_addresses_are_read() {
        assert_eq!(iso_ms("1970-01-02T00:00:00.5Z"), Some(86_400_500));
        assert_eq!(
            iso_ms("2026-12-22 12:46:39.8556614+00:00"),
            Some(1_797_943_599_855)
        );
        assert_eq!(iso_ms("2024-02-29T00:00:00Z"), Some(1_709_164_800_000));
        #[cfg(windows)]
        assert_eq!(
            path_from_uri("file:///c%3A/My%20Work/app"),
            Some(PathBuf::from(r"c:\My Work\app"))
        );
        #[cfg(unix)]
        assert_eq!(
            path_from_uri("file:///home/My%20Work/app"),
            Some(PathBuf::from("/home/My Work/app"))
        );
    }
}
