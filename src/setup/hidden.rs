use regex::{Captures, Regex};
use std::sync::LazyLock;

const COVER: &str = "•••";
const LONG: usize = 32;
const MIXED: usize = 20;
const NAMES: &str =
    r"[\w-]*(?:key|token|secret|passw|passphrase|(?:\b|_)pass\b|pwd|auth|credential|cookie)[\w-]*";
const QUOTED: &str = r#"\\+"[^"]*"|\\+'[^']*'|"(?:\\.|[^"\\])*"|'[^']*'"#;

fn matching(pattern: &str) -> Regex {
    let pattern = pattern.replace("NAMES", NAMES).replace("QUOTED", QUOTED);
    Regex::new(&pattern).expect("the pattern is right")
}

static NAMED: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [
        r#"(?i)((?:authorization|cookie)\\*["']?\s*[=:]\s*)(QUOTED|[^"'\r\n]+)"#,
        r#"(?i)(NAMES\\*["']?\s*[=:]\s*)((?:QUOTED|\\.|[^\s"'])+|\S+)"#,
        r#"(?i)((?:^|[\s"'])-H\s*|--headers?(?:\s+|=))((?:QUOTED|\\.|[^\s"'])+|\S+)"#,
        r#"(?i)(-NAMES\s+)((?:QUOTED|\\.|[^\s"'-])(?:QUOTED|\\.|[^\s"'])*|["']\S+)"#,
        r#"(?i)(\b(?:bearer|basic)\s+)([^\s"']+)"#,
        r#"(\b[A-Z][A-Z0-9_]+\s*=\s*)((?:QUOTED|\\.|[^\s"'])+|\S+)"#,
        r#"(://)((?:[^\s"'/@]*:[^\s"'/]*|[^\s"'/@]+)@)"#,
        r#"(?i)(://[^\s"']*?hooks?\b[^\s"'/]*/)([^\s"']+)"#,
        r#"([?&][^=\s&"']+=)([^&\s"']+)"#,
    ]
    .map(matching)
    .into()
});

static LOGIN: LazyLock<Regex> =
    LazyLock::new(|| matching(r#"((?:^|\s)(?:-u|--user|--proxy-user)(?:\s+|=))(QUOTED|\S+)"#));

static FLAG: LazyLock<Regex> = LazyLock::new(|| matching("(?i)^(?:-H|--headers?|-NAMES)$"));

static OPTION: LazyLock<Regex> = LazyLock::new(|| matching("^--[a-z][a-z-]*(?:=|$)"));

static WHOLE: LazyLock<Regex> = LazyLock::new(|| {
    matching(r"^(?:(?i:-H|--headers?=|-*NAMES\s*[=:]\s*|[a-z][\w-]*:\s+)|[A-Z][A-Z0-9_]*=)")
});

static SITE: LazyLock<Regex> = LazyLock::new(|| {
    matching(
        r"(?is)^([a-z][a-z0-9+.-]*://)(?:[^/\\?#]*@)?((?:[^/\\?#@:\s]*|\[[0-9a-f:.]+\])(?::(?:\d*|\$\{\w+\}))?)(?:[/\\?#].*)?$",
    )
});

static WORDS: LazyLock<Regex> = LazyLock::new(|| matching(r"[\w+=.-]+"));

fn is_login(word: &str) -> bool {
    let word = word.trim_matches(['"', '\'', '\\']);
    let is_path = word.get(1..3).is_some_and(|at| [":/", ":\\"].contains(&at));
    word.contains(':') && !is_path
}

fn is_secret(word: &str) -> bool {
    let known = [
        "sk-",
        "sk_",
        "pk-",
        "pk_",
        "rk_",
        "ghp_",
        "gho_",
        "ghs_",
        "ghu_",
        "github_pat_",
        "xox",
        "glpat-",
        "AIza",
        "eyJ",
        "SG.",
        "GOCSPX-",
        "ya29.",
        "AKIA",
        "ASIA",
        "npm_",
        "hf_",
        "ntn_",
        "secret_",
        "lin_api_",
        "figd_",
        "shpat_",
        "dop_v1_",
        "tvly-",
    ];
    let is_random = |part: &str| {
        let has = |is: fn(&char) -> bool| part.chars().any(|letter| is(&letter));
        let is_mixed = has(char::is_ascii_uppercase) && has(char::is_ascii_lowercase);
        has(char::is_ascii_digit)
            && has(char::is_ascii_alphabetic)
            && (part.len() >= LONG || part.len() >= MIXED && is_mixed && !part.contains(['-', '_']))
    };
    word.len() > 12 && known.iter().any(|start| word.starts_with(start))
        || word.split('.').any(is_random)
}

pub fn site(address: &str) -> String {
    SITE.captures(address).map_or_else(
        || COVER.to_owned(),
        |found| format!("{}{}", &found[1], &found[2]),
    )
}

pub fn hidden(text: &str) -> String {
    let mut text = text.to_owned();
    for pattern in NAMED.iter() {
        text = pattern
            .replace_all(&text, |found: &Captures| {
                let end = if found[2].ends_with('@') { "@" } else { "" };
                format!("{}{COVER}{end}", &found[1])
            })
            .into_owned();
    }
    let text = LOGIN.replace_all(&text, |found: &Captures| match is_login(&found[2]) {
        true => format!("{}{COVER}", &found[1]),
        false => found[0].to_owned(),
    });
    WORDS
        .replace_all(&text, |found: &Captures| match is_secret(&found[0]) {
            true => COVER.to_owned(),
            false => found[0].to_owned(),
        })
        .into_owned()
}

pub fn hidden_in<'a>(words: impl Iterator<Item = &'a str>) -> String {
    let mut last = "";
    let shown = words.map(|word| {
        let before = std::mem::replace(&mut last, word);
        let is_login = is_login(word) && LOGIN.is_match(&format!("{before} x"));
        if is_login || FLAG.is_match(before) && !OPTION.is_match(word) {
            return COVER.to_owned();
        }
        match WHOLE.find(word) {
            Some(name) => format!("{}{COVER}", name.as_str()),
            None => hidden(word),
        }
    });
    shown.collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_is_shown_without_its_secrets() {
        for (said, shown) in [
            (
                "npx -y @garden/gate --root C:/garden",
                "npx -y @garden/gate --root C:/garden",
            ),
            (
                "gate --api-key plum --port 4",
                "gate --api-key ••• --port 4",
            ),
            ("gate --token=plum", "gate --token=•••"),
            (
                r#"curl -H "Authorization: Bearer plum" https://a.example"#,
                "curl -H ••• https://a.example",
            ),
            ("Authorization: Bearer plum", "Authorization: •••"),
            ("GATE_CODE=plum gate open", "GATE_CODE=••• gate open"),
            (
                "https://me:plum@garden.example/mcp?code=plum&at=2",
                "https://•••@garden.example/mcp?code=•••&at=•••",
            ),
            ("gate sk-plumplumplumplum", "gate •••"),
            ("gate 0123456789abcdef0123456789abcdef", "gate •••"),
            (
                "python check_tokens.py gate.py",
                "python check_tokens.py gate.py",
            ),
            ("python -u C:/garden/gate.py", "python -u C:/garden/gate.py"),
            ("curl -u me:plum a.example", "curl -u ••• a.example"),
            ("gate --pass plum --bypass", "gate --pass ••• --bypass"),
            ("gate --no-auth --token plum", "gate --no-auth --token •••"),
            (
                "Authorization: Digest me, plum\nnext",
                "Authorization: •••\nnext",
            ),
            ("Cookie: a=plum; b=pear", "Cookie: •••"),
            (
                "https://hooks.garden.example/services/T1/B2/plum",
                "https://hooks.garden.example/•••",
            ),
            (
                "https://garden.example/api/webhooks/12/plum",
                "https://garden.example/api/webhooks/•••",
            ),
            (
                "https://garden.example/@garden/gate",
                "https://garden.example/@garden/gate",
            ),
            ("gate SG.plumplum.pearpear", "gate •••"),
            ("gate aB3dE5fG7hI9jK1lM3nO", "gate •••"),
            (
                r#"gate {\"apiKey\":\"plum pear\",\"port\":4}"#,
                r#"gate {\"apiKey\":•••"#,
            ),
        ] {
            assert_eq!(hidden(said), shown);
        }
        let nested = r#"bash -c "curl -H \"X-Gate: plum\" --token 'pear' https://a.example""#;
        let shown = hidden(nested);
        assert!(
            !shown.contains("plum") && !shown.contains("pear"),
            "{shown}"
        );
        assert!(shown.contains("https://a.example"), "{shown}");
    }

    #[test]
    fn an_address_shows_where_it_goes_and_not_what_it_carries() {
        for (address, shown) in [
            ("https://garden.example/plum/mcp", "https://garden.example"),
            (
                "https://me:plum@garden.example:8443?a=plum",
                "https://garden.example:8443",
            ),
            ("http://[::1]:4000/plum", "http://[::1]:4000"),
            ("https://garden.example\\plum", "https://garden.example"),
            (
                "https://${GARDEN}:${PORT}/${PLUM:-plum}",
                "https://${GARDEN}:${PORT}",
            ),
            ("https://me:plum/pear@garden.example", COVER),
            ("${GARDEN:-https://me:plum@garden.example}/mcp", COVER),
            ("garden.example/plum", COVER),
        ] {
            assert_eq!(site(address), shown);
        }
    }

    #[test]
    fn an_argument_is_covered_whole() {
        for (words, shown) in [
            (
                &["gate", "--header", "X-Gate: plum pear", "--port", "4"][..],
                "gate --header ••• --port 4",
            ),
            (&["--header=X-Gate: plum pear"], "--header=•••"),
            (&["X-Gate: plum pear"], "X-Gate: •••"),
            (&["-e", "GATE_CODE=plum pear"], "-e GATE_CODE=•••"),
            (&["--token", "-plum pear"], "--token •••"),
            (&["--no-auth", "--port", "4"], "--no-auth --port 4"),
            (&["-u", "me:plum", "gate"], "-u ••• gate"),
            (&["-u", "gate.py", "node:18"], "-u gate.py node:18"),
            (
                &["-c", "curl -H 'X-Gate: plum' https://a.example"],
                "-c curl -H ••• https://a.example",
            ),
            (
                &["C:/My garden/gate.exe", "D:\\gate"],
                "C:/My garden/gate.exe D:\\gate",
            ),
        ] {
            assert_eq!(hidden_in(words.iter().copied()), shown);
        }
    }
}
