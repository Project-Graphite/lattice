use regex::{Captures, Regex};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Reported {
    pub file: String,
    pub line: u32,
    pub column: u32,
    pub is_error: bool,
    pub message: String,
}

macro_rules! patterns {
    ($($name:ident $pattern:literal)*) => {
        $(static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($pattern).unwrap());)*
    };
}

patterns! {
    PLACED r"^\s*(?:\d+>)?(?<file>\S.*?)[:(](?<line>\d+)(?:[:,](?<column>\d+))?(?:,\d+,\d+)?\)?\s*[:-]\s+(?:fatal )?(?<kind>error|warning)\b:?\s*(?<message>.+?)(?: \[[^\]]+proj\])?$"
    GO r"^\s*(?:vet: )?(?<file>\S+\.go):(?<line>\d+)(?::(?<column>\d+))?: (?<message>.+)$"
    LINT r"^\s+(?<line>\d+):(?<column>\d+)\s+(?<kind>error|warning)\s+(?<message>\S.*?)(?:\s{2,}(?<rule>\S+))?$"
    RUST r"^(?<kind>error|warning)(?:\[\w+\])?: (?<message>.+)$"
    RUST_PLACE r"^\s*--> (?<file>.+?):(?<line>\d+):(?<column>\d+)$"
    RUST_PANIC r"^thread .+ panicked at (?<file>.+?):(?<line>\d+):(?<column>\d+):$"
    PYTHON_FRAME r#"^\s*File "(?<file>.+)", line (?<line>\d+)"#
    PYTHON_RAISED r"^(?<message>[\w.]+(?:Error|Exception|Interrupt)\b.*)$"
    PYTEST_FRAME r"^(?<file>\S.*\.py):(?<line>\d+): in \S+$"
    PYTEST_RAISED r"^E\s+(?<message>\S.*)$"
    PYTEST_PLACE r"^(?<file>\S.*\.py):(?<line>\d+): (?<message>\w+)$"
}

impl Reported {
    fn at(file: &str, found: &Captures, message: &str) -> Option<Self> {
        let number = |name| found.name(name)?.as_str().parse::<u32>().ok();
        Some(Self {
            file: file.contains(['.', '/', '\\']).then(|| file.to_owned())?,
            line: number("line")?.max(1),
            column: number("column").unwrap_or(1).max(1),
            is_error: found
                .name("kind")
                .is_none_or(|kind| kind.as_str() == "error"),
            message: message.trim().to_owned(),
        })
    }

    pub fn path(&self, folder: &Path) -> Option<PathBuf> {
        folder
            .ancestors()
            .map(|above| above.join(&self.file).components().collect::<PathBuf>())
            .find(|path| path.is_absolute() && path.is_file())
    }
}

pub fn reported(output: &str) -> Vec<Reported> {
    let mut all = Vec::new();
    let mut heading = None;
    let mut panicked = None;
    let mut frame = None;
    let mut raised = None;
    let mut above = "";
    for line in output.lines().map(str::trim_end) {
        let read = |pattern: &Regex| pattern.captures(line);
        if let Some(place) = panicked.take() {
            all.push(Reported {
                message: line.to_owned(),
                ..place
            });
        } else if let Some(found) = read(&RUST) {
            heading = Some((&found["kind"] == "error", found["message"].to_owned()));
        } else if let Some(found) = read(&RUST_PLACE) {
            if let Some((is_error, message)) = heading.take() {
                let place = Reported::at(&found["file"], &found, &message);
                all.extend(place.map(|place| Reported { is_error, ..place }));
            }
        } else if let Some(found) = read(&RUST_PANIC) {
            panicked = Reported::at(&found["file"], &found, "");
        } else if let Some(found) = read(&PLACED).or_else(|| read(&GO)) {
            all.extend(Reported::at(&found["file"], &found, &found["message"]));
        } else if let Some(found) = read(&LINT) {
            let mut message = found["message"].to_owned();
            if let Some(rule) = found.name("rule") {
                message += &format!(" ({})", rule.as_str());
            }
            all.extend(Reported::at(above, &found, &message));
        } else if let Some(found) = read(&PYTHON_FRAME).or_else(|| read(&PYTEST_FRAME)) {
            frame = Reported::at(&found["file"], &found, "");
        } else if let Some(found) = read(&PYTEST_RAISED).or_else(|| read(&PYTHON_RAISED)) {
            let message = found["message"].to_owned();
            match frame.take() {
                Some(place) => all.push(Reported { message, ..place }),
                None => raised = raised.or(Some(message)),
            }
        } else if let Some(found) = read(&PYTEST_PLACE) {
            let message = raised.take().unwrap_or_else(|| found["message"].to_owned());
            all.extend(Reported::at(&found["file"], &found, &message));
        } else if line.starts_with(|first: char| !first.is_whitespace()) {
            above = line;
            raised = None;
        }
    }
    let mut seen = HashSet::new();
    all.retain(|one| seen.insert(one.clone()));
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    fn read(output: &str) -> Vec<String> {
        reported(output)
            .iter()
            .map(|one| {
                let kind = if one.is_error { "error" } else { "warning" };
                format!(
                    "{}|{}|{}|{kind}|{}",
                    one.file, one.line, one.column, one.message
                )
            })
            .collect()
    }

    #[test]
    fn each_tool_is_read_the_way_it_prints() {
        for (printed, wanted) in [
            (
                "error[E0308]: mismatched types\n --> src\\main.rs:4:5\n  |\n4 |     1\n  |     ^ expected `()`\n\nnote: here\n --> src\\other.rs:1:1\nwarning: unused variable: `x`\n   --> src\\main.rs:9:7\nerror: could not compile `made-up`",
                &[
                    "src\\main.rs|4|5|error|mismatched types",
                    "src\\main.rs|9|7|warning|unused variable: `x`",
                ][..],
            ),
            (
                "thread 'tests::adds' (4120) panicked at src/lib.rs:12:9:\nassertion `left == right` failed\n  left: 1",
                &["src/lib.rs|12|9|error|assertion `left == right` failed"],
            ),
            (
                "src/a.ts(3,5): error TS2322: Type 'string' is not assignable.\nsrc/b.ts:7:1 - error TS1005: ';' expected.",
                &[
                    "src/a.ts|3|5|error|TS2322: Type 'string' is not assignable.",
                    "src/b.ts|7|1|error|TS1005: ';' expected.",
                ],
            ),
            (
                "C:\\made up\\file.js\n  1:10  error    'foo' is defined but never used  no-unused-vars\n  4:2   warning  Unexpected console statement\n\n✖ 2 problems",
                &[
                    "C:\\made up\\file.js|1|10|error|'foo' is defined but never used (no-unused-vars)",
                    "C:\\made up\\file.js|4|2|warning|Unexpected console statement",
                ],
            ),
            (
                "In file included from src/main.c:1:\nsrc/main.c:5:3: error: 'x' undeclared\nsrc/main.c:5:3: note: each one is reported once\nsrc/main.c:9: warning: unused\nsrc/main.c:2:10: fatal error: no.h: No such file",
                &[
                    "src/main.c|5|3|error|'x' undeclared",
                    "src/main.c|9|1|warning|unused",
                    "src/main.c|2|10|error|no.h: No such file",
                ],
            ),
            (
                "  2>C:\\made-up\\main.cpp(5): error C2065: 'x': undeclared identifier [C:\\made-up\\app.vcxproj]\nProgram.cs(5,10): warning CS0168: never used [C:\\made-up\\app.csproj]",
                &[
                    "C:\\made-up\\main.cpp|5|1|error|C2065: 'x': undeclared identifier",
                    "Program.cs|5|10|warning|CS0168: never used",
                ],
            ),
            (
                "____ test_adds ____\n\n    def test_adds():\n>       assert 1 == 2\nE       assert 1 == 2\nE         more\n\ntests/test_a.py:4: AssertionError\n____ test_other ____\ntests/test_a.py:9: in test_other\n    run()\napp.py:3: in run\n    raise ValueError('bad')\nE   ValueError: bad\n=== 2 failed ===",
                &[
                    "tests/test_a.py|4|1|error|assert 1 == 2",
                    "app.py|3|1|error|ValueError: bad",
                ],
            ),
            (
                "Traceback (most recent call last):\n  File \"run.py\", line 9, in <module>\n    main()\n  File \"run.py\", line 3, in main\n    int('x')\nValueError: invalid literal",
                &["run.py|3|1|error|ValueError: invalid literal"],
            ),
            (
                "# made-up/app\n./main.go:5:2: undefined: x\nvet: ./main.go:8:1: expected declaration\n--- FAIL: TestAdds (0.00s)\n    main_test.go:12: got 1, want 2",
                &[
                    "./main.go|5|2|error|undefined: x",
                    "./main.go|8|1|error|expected declaration",
                    "main_test.go|12|1|error|got 1, want 2",
                ],
            ),
        ] {
            assert_eq!(read(printed), wanted, "{printed}");
        }
    }

    #[test]
    fn ordinary_output_is_not_a_problem_and_repeats_are_listed_once() {
        for printed in [
            "12:30:45 - error in the log",
            "src/main.rs:12:    let error = 1;",
            "error: the branch could not be pushed",
            "Listening on http://localhost:3000",
        ] {
            assert_eq!(read(printed), Vec::<String>::new(), "{printed}");
        }
        assert_eq!(read(&"a.c:1:2: error: bad\n".repeat(3)).len(), 1);
    }

    #[test]
    fn a_file_is_looked_for_from_the_folder_up() {
        let root = std::env::temp_dir().join(format!("lattice-reported-{}", std::process::id()));
        let inner = root.join("crates").join("one");
        std::fs::create_dir_all(&inner).unwrap();
        std::fs::write(root.join("crates").join("lib.rs"), "").unwrap();
        let place = |file: &str| reported(&format!("{file}:1:1: error: bad"))[0].path(&inner);
        assert_eq!(
            place("./crates/lib.rs"),
            Some(root.join("crates").join("lib.rs"))
        );
        assert_eq!(place("crates/gone.rs"), None);
        std::fs::remove_dir_all(root).unwrap();
    }
}
