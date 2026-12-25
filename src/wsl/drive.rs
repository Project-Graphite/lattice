use super::{Distro, answer, args, command, find};
use crate::agents::Agent;
use crate::agents::launch::command_name;
use crate::system::Quietly;
use std::process::Command;

const POLICY: &str = "/mnt/c/Program Files/ClaudeCode/managed-settings.json";
const HARMLESS: [&str; 3] = [
    "No such file or directory",
    "Not a directory",
    "Permission denied",
];
const MOUNTED: &str = "mounted";
const LOOK: &str = r#"
export LC_ALL=C
grep -qs ' /mnt/c ' /proc/self/mounts && echo mounted
timeout 3 stat -- "$1" 2>&1 >/dev/null
[ $? != 124 ] || echo 'it does not answer'
"#;
const REPAIR: &str = r#"
exec 2>&1
set -eu
export LC_ALL=C
old=$(grep ' /mnt/c ' /proc/self/mounts | tail -n 1 | cut -d ' ' -f 4)
options=$(printf "%s" "$old" | tr ',;' '\n\n' |
    grep -E '^(ro|noatime|nosuid|nodev|noexec|metadata|(uid|gid|umask|fmask|dmask)=[0-9]+|case=[a-z]+)$' |
    paste -s -d , -)
[ -n "$options" ] || options=$(stat -c 'noatime,uid=%u,gid=%g' "$1")
new=$(mktemp -d)
trap 'umount -l "$new" || true; rmdir "$new"' EXIT
mount -t drvfs -o "$options" C: "$new"
timeout 5 ls "$new" >/dev/null
while grep -q ' /mnt/c ' /proc/self/mounts; do umount -l /mnt/c; done
mkdir -p /mnt/c
mount --bind "$new" /mnt/c || mount -t drvfs -o "$options" C: /mnt/c
"#;
const FIND: &str = r#"for name in "$@"; do command -v "$name"; done; true"#;

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Drive {
    #[default]
    Unseen,
    Works,
    Lost(String),
}

pub(super) fn look(distro: &str, before: Drive) -> Drive {
    let mut look = command(distro, "/");
    look.args(["sh", "-c", LOOK, "sh", POLICY]);
    match answer(look) {
        Ok(Some((_, said))) => judge(&said, before),
        _ => before,
    }
}

fn judge(said: &str, before: Drive) -> Drive {
    let trouble = said
        .lines()
        .filter(|line| *line != MOUNTED)
        .find(|line| !HARMLESS.iter().any(|harmless| line.ends_with(harmless)));
    let mounted = said.lines().any(|line| line == MOUNTED);
    match (trouble, before) {
        (Some(trouble), _) => {
            let reason = trouble.rsplit(": ").next().unwrap_or(trouble);
            Drive::Lost(reason.to_lowercase())
        }
        (None, _) if mounted => Drive::Works,
        (None, Drive::Unseen) => Drive::Unseen,
        (None, _) => Drive::Lost("it is not there any more".to_owned()),
    }
}

pub(super) fn windows_programs(distro: &str) -> Vec<String> {
    let mut find = command(distro, "/");
    find.args(["bash", "-lic", FIND, "bash"])
        .args(Agent::ALL.map(command_name));
    match answer(find) {
        Ok(Some((true, said))) => said
            .lines()
            .filter(|path| path.starts_with("/mnt/"))
            .filter_map(|path| Some(path.rsplit('/').next()?.to_owned()))
            .collect(),
        _ => Vec::new(),
    }
}

pub fn trouble(distro: &str, agent: Agent) -> Option<String> {
    let Distro {
        name,
        drive,
        windows_programs,
        ..
    } = find(distro)?;
    let foreign = windows_programs
        .iter()
        .any(|program| program == command_name(agent));
    match drive {
        Drive::Lost(_) if agent == Agent::Claude => Some(format!(
            "Claude Code cannot start in {name} until drive C is back there"
        )),
        _ if foreign => Some(format!(
            "{} is not installed inside {name}. The one it finds is for Windows and does not work there",
            agent.name()
        )),
        _ => None,
    }
}

pub fn repair(distro: &str) -> Result<(), String> {
    let kept = |why: &str| {
        format!(
            "Drive C could not be repaired in {distro}: {why}. Once nothing runs in WSL, wsl --shutdown brings it back"
        )
    };
    let home = find(distro)
        .and_then(|distro| distro.home)
        .ok_or_else(|| kept("it is not running"))?;
    let mut repair = Command::new("wsl.exe");
    repair
        .args(["-u", "root"])
        .args(args(distro, "/"))
        .args(["--exec", "sh", "-c", REPAIR, "sh", &home])
        .quietly();
    let said = answer(repair).map_err(|error| kept(&error.to_string()))?;
    super::nudge();
    match said {
        Some((true, _)) => Ok(()),
        Some((false, said)) => Err(kept(said.lines().next().unwrap_or("it did not say why"))),
        None => Err(kept("it does not answer")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drive_is_lost_when_it_fails_or_goes_away_but_not_when_the_policy_is_missing() {
        let missing = "stat: cannot statx '/mnt/c/x': No such file or directory\n";
        assert_eq!(judge(missing, Drive::Unseen), Drive::Unseen);
        assert_eq!(
            judge(&format!("mounted\n{missing}"), Drive::Unseen),
            Drive::Works
        );
        assert_eq!(judge("mounted\n", Drive::Unseen), Drive::Works);
        assert_eq!(
            judge(
                "mounted\nstat: cannot statx '/mnt/c/x': Input/output error\n",
                Drive::Works
            ),
            Drive::Lost("input/output error".to_owned())
        );
        let gone = judge(missing, Drive::Works);
        assert!(matches!(&gone, Drive::Lost(_)));
        assert_eq!(judge(missing, gone.clone()), gone);
        assert_eq!(judge("mounted\n", gone), Drive::Works);
    }
}
