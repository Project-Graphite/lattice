use std::collections::VecDeque;

const KEPT: usize = 4_000;
const UNFINISHED: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Plain,
    Warning,
    Error,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub source: String,
    pub text: String,
    pub level: Level,
}

#[derive(Default)]
pub struct LogText {
    pub lines: VecDeque<Line>,
    unfinished: Vec<(String, Vec<u8>)>,
}

impl LogText {
    pub fn add(&mut self, source: &str, bytes: &[u8]) {
        let at = self
            .unfinished
            .iter()
            .position(|(known, _)| known == source)
            .unwrap_or_else(|| {
                self.unfinished.push((source.to_owned(), Vec::new()));
                self.unfinished.len() - 1
            });
        let rest = &mut self.unfinished[at].1;
        rest.extend_from_slice(bytes);
        let end = match rest.iter().rposition(|&byte| byte == b'\n') {
            Some(end) => end + 1,
            None if rest.len() > UNFINISHED => rest.len(),
            None => return,
        };
        let complete = rest.drain(..end).collect::<Vec<_>>();
        for text in plain(&String::from_utf8_lossy(&complete)).lines() {
            if text.trim().is_empty() {
                continue;
            }
            self.lines.push_back(Line {
                source: source.to_owned(),
                level: level(text),
                text: text.trim_end().to_owned(),
            });
        }
        while self.lines.len() > KEPT {
            self.lines.pop_front();
        }
    }

    pub fn forget(&mut self, source: &str) {
        self.unfinished.retain(|(known, _)| known != source);
        self.lines.retain(|line| line.source != source);
    }

    pub fn matching(
        &self,
        query: &str,
        at_least: Level,
        hidden: impl Fn(&str) -> bool,
    ) -> Vec<Line> {
        let query = query.to_lowercase();
        self.lines
            .iter()
            .filter(|line| {
                line.level >= at_least
                    && !hidden(&line.source)
                    && (query.is_empty() || line.text.to_lowercase().contains(&query))
            })
            .cloned()
            .collect()
    }
}

pub fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(next) = chars.next() {
        match next {
            '\x1b' => match chars.next() {
                Some('[') => {
                    let mut parameters = String::new();
                    for part in chars.by_ref() {
                        if ('\x40'..='\x7e').contains(&part) {
                            match part {
                                'H' | 'f' => out.push('\n'),
                                'C' => {
                                    let by = parameters.parse().unwrap_or(1).clamp(1, 200);
                                    out.extend(std::iter::repeat_n(' ', by));
                                }
                                _ => {}
                            }
                            break;
                        }
                        parameters.push(part);
                    }
                }
                Some(']') => {
                    while let Some(part) = chars.next() {
                        if part == '\x07' || (part == '\x1b' && chars.next() == Some('\\')) {
                            break;
                        }
                    }
                }
                _ => {}
            },
            '\n' => out.push('\n'),
            '\t' => out.push_str("    "),
            other if other.is_control() || other == '\u{feff}' => {}
            other => out.push(other),
        }
    }
    out
}

pub fn level(text: &str) -> Level {
    let mut found = Level::Plain;
    for word in text.split(|c: char| !c.is_alphanumeric()) {
        if [
            "error",
            "fatal",
            "critical",
            "exception",
            "traceback",
            "panic",
            "err",
        ]
        .iter()
        .any(|known| word.eq_ignore_ascii_case(known))
            || word.ends_with("Error")
            || word.ends_with("Exception")
        {
            return Level::Error;
        }
        if word.eq_ignore_ascii_case("warn") || word.eq_ignore_ascii_case("warning") {
            found = Level::Warning;
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_codes_are_taken_out_of_a_log_line() {
        assert_eq!(
            plain("\x1b]0;title\x07\x1b[31mERROR\x1b[0m\x1b[3Cboom\r\n\x1b[2;1Hnext"),
            "ERROR   boom\n\nnext"
        );
    }

    #[test]
    fn lines_are_judged_by_the_words_they_say() {
        assert_eq!(level("12:00 ERROR could not connect"), Level::Error);
        assert_eq!(level("TypeError: x is not a function"), Level::Error);
        assert_eq!(level("[WARN] slow query"), Level::Warning);
        assert_eq!(
            level("Found 0 errors. Watching for file changes."),
            Level::Plain
        );
    }

    #[test]
    fn a_line_split_between_reads_is_kept_whole_and_filtered() {
        let mut log = LogText::default();
        log.add("api", b"started\nWARN sl");
        log.add("web", b"ready\n");
        log.add("api", b"ow\n");
        let texts = |lines: Vec<Line>| lines.into_iter().map(|line| line.text).collect::<Vec<_>>();
        assert_eq!(
            texts(log.matching("", Level::Plain, |_| false)),
            ["started", "ready", "WARN slow"]
        );
        assert_eq!(
            texts(log.matching("SLOW", Level::Warning, |_| false)),
            ["WARN slow"]
        );
        assert_eq!(
            texts(log.matching("", Level::Plain, |name| name == "api")),
            ["ready"]
        );
        log.forget("api");
        assert_eq!(texts(log.matching("", Level::Plain, |_| false)), ["ready"]);
    }
}
