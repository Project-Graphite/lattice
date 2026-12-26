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
}
