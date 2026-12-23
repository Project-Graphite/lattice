use std::fs;
use std::path::Path;

const BOM: char = '\u{feff}';
const WINDOWS_1252: [char; 32] = [
    '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}',
    '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Encoding {
    Utf8,
    Utf8Bom,
    Utf16Le,
    Utf16Be,
    Windows1252,
}

impl Encoding {
    pub const ALL: [Self; 5] = [
        Self::Utf8,
        Self::Utf8Bom,
        Self::Utf16Le,
        Self::Utf16Be,
        Self::Windows1252,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Utf8 => "UTF-8",
            Self::Utf8Bom => "UTF-8 with BOM",
            Self::Utf16Le => "UTF-16 LE",
            Self::Utf16Be => "UTF-16 BE",
            Self::Windows1252 => "Windows-1252",
        }
    }

    pub fn of(bytes: &[u8]) -> Option<Self> {
        match bytes {
            [0xEF, 0xBB, 0xBF, ..] => Some(Self::Utf8Bom),
            [0xFF, 0xFE, ..] => Some(Self::Utf16Le),
            [0xFE, 0xFF, ..] => Some(Self::Utf16Be),
            _ if bytes.contains(&0) => None,
            _ => Some(match std::str::from_utf8(bytes) {
                Ok(_) => Self::Utf8,
                Err(_) => Self::Windows1252,
            }),
        }
    }

    pub fn decode(self, bytes: &[u8]) -> Option<String> {
        match self {
            Self::Utf8 => String::from_utf8(bytes.to_vec()).ok(),
            Self::Utf8Bom => {
                String::from_utf8(bytes.strip_prefix(&[0xEF, 0xBB, 0xBF])?.to_vec()).ok()
            }
            Self::Utf16Le | Self::Utf16Be => {
                let (mark, unit): (_, fn([u8; 2]) -> u16) = if self == Self::Utf16Le {
                    ([0xFF, 0xFE], u16::from_le_bytes)
                } else {
                    ([0xFE, 0xFF], u16::from_be_bytes)
                };
                let (pairs, rest) = bytes.strip_prefix(&mark)?.as_chunks::<2>();
                if !rest.is_empty() {
                    return None;
                }
                String::from_utf16(&pairs.iter().map(|&pair| unit(pair)).collect::<Vec<_>>()).ok()
            }
            Self::Windows1252 => Some(
                bytes
                    .iter()
                    .map(|&byte| match byte {
                        0x80..=0x9F => WINDOWS_1252[usize::from(byte - 0x80)],
                        byte => char::from(byte),
                    })
                    .collect(),
            ),
        }
    }

    pub fn encode(self, text: &str) -> Result<Vec<u8>, String> {
        Ok(match self {
            Self::Utf8 => text.as_bytes().to_vec(),
            Self::Utf8Bom => format!("{BOM}{text}").into_bytes(),
            Self::Utf16Le => std::iter::once(BOM as u16)
                .chain(text.encode_utf16())
                .flat_map(u16::to_le_bytes)
                .collect(),
            Self::Utf16Be => std::iter::once(BOM as u16)
                .chain(text.encode_utf16())
                .flat_map(u16::to_be_bytes)
                .collect(),
            Self::Windows1252 => text
                .chars()
                .map(|c| {
                    match WINDOWS_1252.iter().position(|&known| known == c) {
                        Some(at) => Some(0x80 + at as u8),
                        None => u8::try_from(c).ok().filter(|b| !(0x80..=0x9F).contains(b)),
                    }
                    .ok_or_else(|| format!("{c} cannot be written as Windows-1252"))
                })
                .collect::<Result<_, _>>()?,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub encoding: Encoding,
    pub windows_lines: bool,
}

impl Shape {
    pub fn read(bytes: &[u8]) -> Option<(String, Self)> {
        let encoding = Encoding::of(bytes)?;
        Self::read_as(bytes, encoding)
    }

    pub fn read_as(bytes: &[u8], encoding: Encoding) -> Option<(String, Self)> {
        let text = encoding.decode(bytes)?;
        let windows = text.matches("\r\n").count();
        let windows_lines = windows > 0 && windows == text.matches('\n').count();
        let text = if windows_lines {
            text.replace("\r\n", "\n")
        } else {
            text
        };
        Some((
            text,
            Self {
                encoding,
                windows_lines,
            },
        ))
    }

    pub fn write(self, text: &str) -> Result<Vec<u8>, String> {
        if self.windows_lines {
            self.encoding
                .encode(&text.replace("\r\n", "\n").replace('\n', "\r\n"))
        } else {
            self.encoding.encode(text)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Indent {
    pub tabs: bool,
    pub width: usize,
}

impl Indent {
    pub fn detect(text: &str) -> Self {
        let (mut tabs, mut steps, mut previous) = (0, [0usize; 9], 0);
        let mut spaced = 0;
        for line in text.lines().take(2_000) {
            if line.trim().is_empty() {
                continue;
            }
            if line.starts_with('\t') {
                tabs += 1;
                continue;
            }
            let width = line.len() - line.trim_start_matches(' ').len();
            if width > 0 {
                spaced += 1;
            }
            if let Some(step) = steps.get_mut(width.abs_diff(previous)) {
                *step += 1;
            }
            previous = width;
        }
        let width = (2..=8)
            .filter(|&width| steps[width] > 0)
            .max_by_key(|&width| (steps[width], std::cmp::Reverse(width)))
            .unwrap_or(4);
        Self {
            tabs: tabs > spaced,
            width,
        }
    }

    pub fn unit(self) -> String {
        if self.tabs {
            "\t".to_owned()
        } else {
            " ".repeat(self.width)
        }
    }

    pub fn name(self) -> String {
        if self.tabs {
            format!("Tabs: {}", self.width)
        } else {
            format!("Spaces: {}", self.width)
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rules {
    pub tabs: Option<bool>,
    pub width: Option<usize>,
    pub windows_lines: Option<bool>,
    pub final_newline: Option<bool>,
    pub trim: Option<bool>,
    pub encoding: Option<Encoding>,
}

impl Rules {
    pub fn of(path: &Path) -> Self {
        let mut found = Vec::new();
        for folder in path.ancestors().skip(1) {
            let Ok(text) = fs::read_to_string(folder.join(".editorconfig")) else {
                continue;
            };
            let root = text
                .lines()
                .map_while(|line| (!line.trim().starts_with('[')).then_some(line))
                .filter_map(pair)
                .any(|(key, value)| key == "root" && value == "true");
            let name = path.strip_prefix(folder).unwrap_or(path);
            found.push((text, name.to_string_lossy().replace('\\', "/")));
            if root {
                break;
            }
        }
        let mut rules = Self::default();
        for (text, name) in found.iter().rev() {
            rules.apply(text, name);
        }
        rules
    }

    fn apply(&mut self, text: &str, name: &str) {
        let mut applies = false;
        for line in text.lines().map(str::trim) {
            if let Some(pattern) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                applies = covers(pattern, name);
            } else if applies && let Some((key, value)) = pair(line) {
                let flag = value.parse::<bool>().ok();
                match key.as_str() {
                    "indent_style" => self.tabs = Some(value == "tab"),
                    "indent_size" | "tab_width" => {
                        self.width = value.parse().ok().filter(|w| (1..=16).contains(w))
                    }
                    "end_of_line" => self.windows_lines = Some(value == "crlf"),
                    "insert_final_newline" => self.final_newline = flag,
                    "trim_trailing_whitespace" => self.trim = flag,
                    "charset" => {
                        self.encoding = match value.as_str() {
                            "utf-8" => Some(Encoding::Utf8),
                            "utf-8-bom" => Some(Encoding::Utf8Bom),
                            "utf-16le" => Some(Encoding::Utf16Le),
                            "utf-16be" => Some(Encoding::Utf16Be),
                            "latin1" => Some(Encoding::Windows1252),
                            _ => None,
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    pub fn tidy(&self, text: &str) -> String {
        self.tidy_around(text, &[])
    }

    pub fn tidy_around(&self, text: &str, being_typed: &[usize]) -> String {
        let mut text = if self.trim == Some(true) {
            text.split('\n')
                .enumerate()
                .map(|(row, line)| {
                    if being_typed.contains(&row) {
                        return line.to_owned();
                    }
                    let ending = if line.ends_with('\r') { "\r" } else { "" };
                    format!("{}{ending}", line.trim_end())
                })
                .collect::<Vec<_>>()
                .join("\n")
        } else {
            text.to_owned()
        };
        if self.final_newline == Some(true) && !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text
    }
}

fn pair(line: &str) -> Option<(String, String)> {
    let line = line.trim();
    if line.starts_with(['#', ';']) {
        return None;
    }
    let (key, value) = line.split_once('=')?;
    Some((key.trim().to_lowercase(), value.trim().to_lowercase()))
}

fn covers(pattern: &str, name: &str) -> bool {
    if let Some(open) = pattern.find('{')
        && let Some(close) = pattern[open..].find('}').map(|at| open + at)
    {
        return pattern[open + 1..close].split(',').any(|choice| {
            covers(
                &format!("{}{choice}{}", &pattern[..open], &pattern[close + 1..]),
                name,
            )
        });
    }
    let name = if pattern.contains('/') {
        name
    } else {
        name.rsplit('/').next().unwrap_or(name)
    };
    glob(pattern.trim_start_matches('/').as_bytes(), name.as_bytes())
}

fn glob(pattern: &[u8], text: &[u8]) -> bool {
    match pattern {
        [] => text.is_empty(),
        [b'*', b'*', b'/', rest @ ..] => {
            (0..=text.len()).any(|at| (at == 0 || text[at - 1] == b'/') && glob(rest, &text[at..]))
        }
        [b'*', b'*', rest @ ..] => (0..=text.len()).any(|at| glob(rest, &text[at..])),
        [b'*', rest @ ..] => (0..=text.len())
            .take_while(|&at| at == 0 || text[at - 1] != b'/')
            .any(|at| glob(rest, &text[at..])),
        [b'[', rest @ ..] => {
            let (Some(end), Some(&byte)) = (rest.iter().position(|&b| b == b']'), text.first())
            else {
                return false;
            };
            let (negated, set) = match &rest[..end] {
                [b'!', set @ ..] => (true, set),
                set => (false, set),
            };
            set.contains(&byte) != negated && glob(&rest[end + 1..], &text[1..])
        }
        [first, rest @ ..] => text.first().is_some_and(|&byte| {
            (byte == *first || *first == b'?' && byte != b'/') && glob(rest, &text[1..])
        }),
    }
}

pub fn language(path: &Path, text: &str) -> &'static str {
    let name = path
        .file_name()
        .map(|name| name.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    match name.as_str() {
        "makefile" | "gnumakefile" => return "make",
        "gemfile" | "rakefile" | "vagrantfile" | "brewfile" => return "ruby",
        ".bashrc" | ".bash_profile" | ".bash_aliases" | ".profile" | ".zshrc" | ".zprofile" => {
            return "bash";
        }
        "cargo.lock" | ".editorconfig" | ".gitconfig" => return "toml",
        ".prettierrc" | ".eslintrc" | ".babelrc" | ".swcrc" => return "json",
        "cmakelists.txt" => return "cmake",
        name if name == ".env" || name.starts_with(".env.") => return "bash",
        _ => {}
    }
    let extension = name.rsplit_once('.').map_or("", |(_, end)| end);
    match extension {
        "rs" => "rust",
        "js" | "mjs" | "cjs" | "jsx" => "javascript",
        "ts" | "mts" | "cts" => "typescript",
        "tsx" => "tsx",
        "json" | "jsonc" | "json5" | "ipynb" | "webmanifest" | "code-workspace" | "har" => "json",
        "html" | "htm" | "xml" | "svg" | "vue" | "xaml" | "csproj" | "props" | "targets"
        | "resx" | "plist" | "manifest" => "html",
        "css" | "scss" | "less" => "css",
        "md" | "markdown" | "mdx" => "markdown",
        "py" | "pyi" | "pyw" => "python",
        "toml" => "toml",
        "yaml" | "yml" => "yaml",
        "sh" | "bash" | "zsh" => "bash",
        "c" | "h" => "c",
        "cc" | "cpp" | "cxx" | "hpp" | "hh" | "hxx" | "ino" => "cpp",
        "cs" | "csx" => "csharp",
        "go" => "go",
        "java" => "java",
        "kt" | "kts" => "kotlin",
        "lua" => "lua",
        "php" | "phtml" => "php",
        "rb" | "rake" | "gemspec" => "ruby",
        "diff" | "patch" => "diff",
        "mk" | "mak" => "make",
        "cmake" => "cmake",
        "ps1" | "psm1" | "psd1" => "powershell",
        "ini" | "cfg" | "conf" => "ini",
        _ if name == "dockerfile" || name.starts_with("dockerfile.") => "dockerfile",
        _ => shebang(text),
    }
}

fn shebang(text: &str) -> &'static str {
    let Some(first) = text.lines().next().and_then(|line| line.strip_prefix("#!")) else {
        return "text";
    };
    [
        ("python", "python"),
        ("node", "javascript"),
        ("ruby", "ruby"),
        ("php", "php"),
        ("lua", "lua"),
        ("pwsh", "powershell"),
        ("sh", "bash"),
    ]
    .into_iter()
    .find(|(program, _)| first.contains(program))
    .map_or("text", |(_, language)| language)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_keeps_its_line_endings_its_mark_and_its_encoding() {
        for bytes in [
            &b"one\r\ntwo\r\n"[..],
            b"one\ntwo\n",
            b"one\r\ntwo\nthree",
            b"\xEF\xBB\xBFone\r\ntwo",
            b"",
            b"\xFF\xFEa\0\r\0\n\0b\0",
            b"\xFE\xFF\0a\0\n",
            b"caf\xE9 \x80 \x81\r\n",
        ] {
            let (text, shape) = Shape::read(bytes).unwrap();
            assert_eq!(shape.write(&text).unwrap(), bytes, "{text:?}");
        }
        assert_eq!(Shape::read(b"a\r\nb").unwrap().0, "a\nb");
        assert_eq!(
            Shape::read(b"caf\xE9").unwrap().1.encoding,
            Encoding::Windows1252
        );
        assert!(Shape::read(b"a\0b").is_none());
        assert!(Encoding::Windows1252.encode("π").is_err());
    }

    #[test]
    fn indentation_is_read_from_the_file() {
        let detect = |text| Indent::detect(text).name();
        assert_eq!(detect("a\n  b\n    c\n  d\n"), "Spaces: 2");
        assert_eq!(detect("a\n    b\n        c\n"), "Spaces: 4");
        assert_eq!(detect("a\n\tb\n\t\tc\n"), "Tabs: 4");
        assert_eq!(detect("a\nb\n"), "Spaces: 4");
    }

    #[test]
    fn editorconfig_sections_apply_to_the_files_they_name() {
        let mut rules = Rules::default();
        rules.apply(
            "[*]\nindent_style = space\nindent_size = 2\n[*.{rs,toml}]\nindent_size = 4\n\
             [docs/**]\ntrim_trailing_whitespace = true\ninsert_final_newline = true\n",
            "docs/a/b.rs",
        );
        assert_eq!((rules.tabs, rules.width), (Some(false), Some(4)));
        assert_eq!(rules.tidy("a  \r\nb "), "a\r\nb\n");
        assert_eq!(rules.tidy_around("a \nb \n", &[1]), "a\nb \n");
        assert!(covers("**/*.ts", "a.ts") && covers("**/*.ts", "a/b/c.ts"));
        assert!(covers("src/**/*.ts", "src/a.ts") && !covers("src/**/*.ts", "a.ts"));
        assert!(covers("*.md", "a/b/c.md") && !covers("lib/*.js", "lib/a/b.js"));
        assert!(covers("file[0-9]", "file0") || covers("file[09]", "file0"));
    }

    #[test]
    fn names_without_an_ending_find_their_language() {
        for (name, text, language_name) in [
            ("Makefile", "", "make"),
            (".env.local", "", "bash"),
            ("Dockerfile", "", "dockerfile"),
            ("tool", "#!/usr/bin/env python3\n", "python"),
            ("A.RS", "", "rust"),
            ("build.gradle.kts", "", "kotlin"),
            ("notes", "", "text"),
        ] {
            assert_eq!(language(Path::new(name), text), language_name, "{name}");
        }
    }
}
