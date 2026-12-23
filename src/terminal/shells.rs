use super::{Launch, shell_name, tags};
use crate::agents::launch::on_path;
use crate::wsl;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const POWERSHELL: &str = include_str!("shells/lattice.ps1");
const BASH: &str = include_str!("shells/lattice.bash");
const ZSH: &str = include_str!("shells/zshenv");
const IN_WSL: &str = concat!(
    r#"case "$SHELL" in "#,
    r#"*/bash) [ -r "$2/lattice.bash" ] && LATTICE_TAG=$1 LATTICE_LOGIN=1 exec "$SHELL" --rcfile "$2/lattice.bash";; "#,
    r#"*/zsh) [ -r "$2/zsh/.zshenv" ] && LATTICE_TAG=$1 ZDOTDIR=$2/zsh exec "$SHELL" -l;; "#,
    r#"esac; exec "$SHELL" -l"#
);

fn kept(data: &Path) -> io::Result<PathBuf> {
    let folder = data.join("shells");
    let zsh = folder.join("zsh");
    fs::create_dir_all(&zsh)?;
    for (path, text) in [
        (folder.join("lattice.bash"), BASH),
        (zsh.join(".zshenv"), ZSH),
    ] {
        if fs::read(&path).ok().as_deref() != Some(text.as_bytes()) {
            fs::write(path, text)?;
        }
    }
    Ok(folder)
}

fn starts_wsl(program: &str) -> bool {
    on_path(program)
        .unwrap_or_else(|| PathBuf::from(program))
        .components()
        .any(|part| part.as_os_str().eq_ignore_ascii_case("system32"))
}

pub fn tagged(mut launch: Launch, data: &Path) -> Launch {
    let tag = tags::unique();
    let args = match shell_name(&launch.program).as_deref() {
        Some("powershell" | "pwsh") => ["-NoExit", "-Command", POWERSHELL]
            .map(str::to_owned)
            .to_vec(),
        Some("bash") if starts_wsl(&launch.program) => return launch,
        Some(shell @ ("bash" | "zsh" | "wsl")) => {
            let Ok(folder) = kept(data) else {
                return launch;
            };
            let within = |name: &str| folder.join(name).to_string_lossy().into_owned();
            match shell {
                "bash" => vec!["--rcfile".to_owned(), within("lattice.bash")],
                "wsl" => ["--exec", "sh", "-c", IN_WSL, "sh"]
                    .map(str::to_owned)
                    .into_iter()
                    .chain([tag.clone(), wsl::inside(&folder)])
                    .collect(),
                _ => {
                    launch.env.insert("ZDOTDIR".to_owned(), within("zsh"));
                    if let Ok(theirs) = std::env::var("ZDOTDIR") {
                        launch.env.insert("LATTICE_ZDOTDIR".to_owned(), theirs);
                    }
                    Vec::new()
                }
            }
        }
        _ => return launch,
    };
    launch.args.extend(args);
    launch.env.insert(tags::NAME.to_owned(), tag);
    launch
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::prelude::v1::test;

    fn launch(program: &str, args: &[&str]) -> Launch {
        Launch {
            program: program.to_owned(),
            args: args.iter().map(|&arg| arg.to_owned()).collect(),
            cwd: None,
            env: HashMap::new(),
            image_paste: b"",
        }
    }

    #[test]
    fn only_shells_that_can_mark_their_prompts_are_changed() {
        let data = std::env::temp_dir().join(format!("lattice-shells-{}", std::process::id()));
        for (program, own, added) in [
            (
                "/made-up/pwsh",
                &["-NoLogo"][..],
                &["-NoExit", "-Command"][..],
            ),
            ("/made-up/bash", &[], &["--rcfile"]),
            ("/made-up/zsh", &[], &[]),
            ("/made-up/wsl", &["-d", "One"], &["--exec", "sh", "-c"]),
        ] {
            let tagged = tagged(launch(program, own), &data);
            assert_eq!(tagged.args[..own.len()], *own);
            assert_eq!(tagged.args[own.len()..][..added.len()], *added);
            assert!(tagged.env[tags::NAME].starts_with("lattice:"));
        }
        assert!(data.join("shells/zsh/.zshenv").is_file());
        assert_eq!(
            tagged(launch("/made-up/zsh", &[]), &data).env["ZDOTDIR"],
            data.join("shells").join("zsh").to_string_lossy()
        );
        for program in ["cmd.exe", "/made-up/fish", "/made-up/System32/bash.exe"] {
            let same = tagged(launch(program, &["one"]), &data);
            assert!(same.args == ["one"] && same.env.is_empty(), "{program}");
        }
        fs::remove_dir_all(data).unwrap();
    }
}
