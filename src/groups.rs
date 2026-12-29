use crate::agents::Agent;
use crate::files;
use crate::live::Activity;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mark {
    #[default]
    Circle,
    Square,
    Triangle,
    Diamond,
    Star,
    Heart,
}

impl Mark {
    pub const ALL: [Self; 6] = [
        Self::Circle,
        Self::Square,
        Self::Triangle,
        Self::Diamond,
        Self::Star,
        Self::Heart,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Circle => "Circle",
            Self::Square => "Square",
            Self::Triangle => "Triangle",
            Self::Diamond => "Diamond",
            Self::Star => "Star",
            Self::Heart => "Heart",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Member {
    Session {
        id: String,
        name: String,
        agent: Option<Agent>,
    },
    New {
        agent: Agent,
        folder: PathBuf,
    },
    Terminal {
        folder: PathBuf,
        command: Option<String>,
    },
    File {
        path: PathBuf,
    },
    Folder {
        path: PathBuf,
    },
    Web {
        url: String,
    },
}

impl Member {
    pub fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Session { id, .. }, Self::Session { id: theirs, .. }) => id == theirs,
            _ => self == other,
        }
    }

    pub fn is_session(&self, session: &str) -> bool {
        matches!(self, Self::Session { id, .. } if id == session)
    }

    pub fn name(&self) -> String {
        match self {
            Self::Session { name, .. } => name.clone(),
            Self::New { agent, .. } => format!("New {} session", agent.name()),
            Self::Terminal { command, .. } => {
                command.clone().unwrap_or_else(|| "Terminal".to_owned())
            }
            Self::File { path } | Self::Folder { path } => files::name(path),
            Self::Web { url } => url
                .split_once("://")
                .map_or(url.as_str(), |(_, rest)| rest)
                .trim_end_matches('/')
                .to_owned(),
        }
    }

    pub fn agent(&self) -> Option<Agent> {
        match self {
            Self::Session { agent, .. } => *agent,
            Self::New { agent, .. } => Some(*agent),
            _ => None,
        }
    }

    pub fn path(&self) -> Option<&Path> {
        match self {
            Self::New { folder, .. } | Self::Terminal { folder, .. } => Some(folder),
            Self::File { path } | Self::Folder { path } => Some(path),
            Self::Session { .. } | Self::Web { .. } => None,
        }
    }

    pub fn is_gone(&self, missing: &HashSet<PathBuf>, known: impl Fn(&str) -> bool) -> bool {
        match self {
            Self::Session { id, .. } => !known(id),
            _ => self.path().is_some_and(|path| missing.contains(path)),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Group {
    pub id: u64,
    pub name: String,
    pub mark: Mark,
    pub members: Vec<Member>,
    pub folded: bool,
    pub space: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Groups(Vec<Group>);

impl Group {
    pub fn place_of(&self, member: &Member) -> Option<usize> {
        self.members.iter().position(|known| known.same(member))
    }
}

impl Groups {
    pub fn all(&self) -> &[Group] {
        &self.0
    }

    pub fn get(&self, id: u64) -> Option<&Group> {
        self.0.iter().find(|group| group.id == id)
    }

    pub fn get_mut(&mut self, id: u64) -> Option<&mut Group> {
        self.0.iter_mut().find(|group| group.id == id)
    }

    fn at(&self, id: u64) -> Option<usize> {
        self.0.iter().position(|group| group.id == id)
    }

    fn next_id(&self) -> u64 {
        self.0.iter().map(|group| group.id).max().unwrap_or(0) + 1
    }

    fn free_name(&self, wanted: impl Fn(usize) -> String) -> String {
        (1..)
            .map(wanted)
            .find(|name| self.0.iter().all(|group| &group.name != name))
            .unwrap_or_default()
    }

    pub fn create(&mut self, name: &str, members: Vec<Member>) -> u64 {
        let id = self.next_id();
        self.0.push(Group {
            id,
            name: name.to_owned(),
            mark: Mark::ALL[self.0.len() % Mark::ALL.len()],
            ..Group::default()
        });
        for member in members {
            self.add(id, member, None);
        }
        id
    }

    pub fn add(&mut self, id: u64, member: Member, at: Option<usize>) -> bool {
        let Some(group) = self.get_mut(id) else {
            return false;
        };
        let known = group.place_of(&member);
        if known.is_some() && at.is_none() {
            return false;
        }
        let at = at.unwrap_or(group.members.len());
        match known {
            Some(from) => shift(&mut group.members, from, at),
            None => {
                group.members.insert(at.min(group.members.len()), member);
                true
            }
        }
    }

    pub fn move_member(&mut self, (from, index): (u64, usize), to: u64, at: Option<usize>) -> bool {
        let Some(member) = self
            .get(from)
            .and_then(|group| group.members.get(index))
            .cloned()
        else {
            return false;
        };
        if from == to {
            let group = self.get_mut(to).expect("the group was just read");
            let last = group.members.len() - 1;
            return shift(&mut group.members, index, at.unwrap_or(last));
        }
        if self.get(to).is_none() {
            return false;
        }
        self.remove_member(from, index);
        self.add(to, member, at);
        true
    }

    pub fn remove_member(&mut self, id: u64, index: usize) {
        if let Some(group) = self.get_mut(id)
            && index < group.members.len()
        {
            group.members.remove(index);
        }
    }

    pub fn move_group(&mut self, id: u64, onto: u64) -> bool {
        match (self.at(id), self.at(onto)) {
            (Some(from), Some(to)) => shift(&mut self.0, from, to),
            _ => false,
        }
    }

    pub fn rename(&mut self, id: u64, name: &str) {
        let name = name.trim();
        if let Some(group) = self.get_mut(id)
            && !name.is_empty()
        {
            group.name = name.to_owned();
        }
    }

    pub fn duplicate(&mut self, id: u64) -> Option<u64> {
        let at = self.at(id)?;
        let mut copy = self.0[at].clone();
        copy.id = self.next_id();
        copy.name = self.free_name(|number| match number {
            1 => format!("{} copy", self.0[at].name),
            number => format!("{} copy {number}", self.0[at].name),
        });
        let id = copy.id;
        self.0.insert(at + 1, copy);
        Some(id)
    }

    pub fn delete(&mut self, id: u64) {
        self.0.retain(|group| group.id != id);
    }

    pub fn forget_session(&mut self, session: &str) {
        for group in &mut self.0 {
            group.members.retain(|member| !member.is_session(session));
        }
    }
}

fn shift<T>(list: &mut Vec<T>, from: usize, to: usize) -> bool {
    let to = to.min(list.len() - 1);
    let item = list.remove(from);
    list.insert(to, item);
    from != to
}

pub fn summary(states: &[Activity]) -> Option<(Activity, String)> {
    let parts = [
        Activity::Working,
        Activity::Waiting,
        Activity::NeedsYou,
        Activity::Failed,
        Activity::Stalled,
        Activity::Finished,
    ]
    .into_iter()
    .filter_map(|wanted| {
        let count = states.iter().filter(|&&state| state == wanted).count();
        let word = match wanted {
            Activity::NeedsYou if count == 1 => "needs you",
            Activity::NeedsYou => "need you",
            Activity::Failed => "failed",
            Activity::Stalled => "not responding",
            Activity::Working => "working",
            Activity::Waiting => "waiting",
            Activity::Finished => "finished",
            Activity::Idle => return None,
        };
        (count > 0).then(|| (wanted, format!("{count} {word}")))
    })
    .collect::<Vec<_>>();
    let strongest = parts.iter().map(|(activity, _)| *activity).min()?;
    let text = parts
        .into_iter()
        .map(|(_, part)| part)
        .collect::<Vec<_>>()
        .join(" · ");
    Some((strongest, text))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{self, State};
    use std::fs;

    fn page(url: &str) -> Member {
        Member::Web {
            url: url.to_owned(),
        }
    }

    fn session(id: &str, name: &str) -> Member {
        Member::Session {
            id: id.to_owned(),
            name: name.to_owned(),
            agent: Some(Agent::Codex),
        }
    }

    fn names(groups: &Groups, id: u64) -> Vec<String> {
        groups
            .get(id)
            .unwrap()
            .members
            .iter()
            .map(Member::name)
            .collect()
    }

    #[test]
    fn a_member_is_added_once_and_dropping_it_again_moves_it() {
        let mut groups = Groups::default();
        let id = groups.create("Login", vec![session("1", "Old title"), page("https://a")]);
        assert!(!groups.add(id, session("1", "New title"), None));
        assert!(groups.add(id, page("https://b"), Some(1)));
        assert_eq!(names(&groups, id), ["Old title", "b", "a"]);
        assert!(groups.add(id, page("https://a"), Some(0)));
        assert_eq!(names(&groups, id), ["a", "Old title", "b"]);
        assert!(!groups.add(99, page("https://c"), None));
    }

    #[test]
    fn members_move_inside_a_group_and_between_groups() {
        let mut groups = Groups::default();
        let first = groups.create(
            "First",
            vec![page("https://a"), page("https://b"), page("https://c")],
        );
        let second = groups.create("Second", vec![page("https://c")]);
        assert!(groups.move_member((first, 0), first, None));
        assert_eq!(names(&groups, first), ["b", "c", "a"]);
        assert!(groups.move_member((first, 0), second, Some(0)));
        assert_eq!(names(&groups, first), ["c", "a"]);
        assert_eq!(names(&groups, second), ["b", "c"]);
        assert!(groups.move_member((first, 0), second, None));
        assert_eq!(names(&groups, second), ["b", "c"]);
        assert_eq!(names(&groups, first), ["a"]);
    }

    #[test]
    fn groups_are_named_reordered_copied_and_deleted() {
        let mut groups = Groups::default();
        let first = groups.create("Group 1", Vec::new());
        let second = groups.create("Group 2", vec![page("https://a")]);
        assert_eq!(groups.get(second).unwrap().name, "Group 2");
        assert_ne!(
            groups.get(first).unwrap().mark,
            groups.get(second).unwrap().mark
        );
        groups.rename(first, "  Release  ");
        groups.rename(first, "   ");
        assert_eq!(groups.get(first).unwrap().name, "Release");
        let copy = groups.duplicate(second).unwrap();
        let again = groups.duplicate(second).unwrap();
        assert_eq!(groups.get(copy).unwrap().name, "Group 2 copy");
        assert_eq!(groups.get(again).unwrap().name, "Group 2 copy 2");
        assert_eq!(names(&groups, copy), ["a"]);
        assert!(groups.move_group(second, first));
        assert_eq!(groups.all()[0].id, second);
        groups.delete(second);
        assert!(groups.get(second).is_none());
        assert_eq!(groups.all().len(), 3);
    }

    #[test]
    fn a_group_knows_what_it_holds_and_a_deleted_session_leaves_every_group() {
        let mut groups = Groups::default();
        let first = groups.create("First", vec![page("https://a"), session("1", "Old title")]);
        let second = groups.create("Second", vec![session("1", "Old title")]);
        let place = |groups: &Groups, id| {
            let group = groups.get(id).unwrap();
            group.place_of(&session("1", "New title"))
        };
        assert_eq!(
            (place(&groups, first), place(&groups, second)),
            (Some(1), Some(0))
        );
        groups.forget_session("1");
        assert_eq!(
            (place(&groups, first), place(&groups, second)),
            (None, None)
        );
        assert_eq!(names(&groups, first), ["a"]);
        assert_eq!(groups.all().len(), 2);
    }

    #[test]
    fn the_summary_leads_with_what_needs_the_user() {
        use Activity::*;
        assert_eq!(summary(&[]), None);
        assert_eq!(summary(&[Idle, Idle]), None);
        assert_eq!(
            summary(&[Working, Idle, NeedsYou, Working]),
            Some((NeedsYou, "2 working · 1 needs you".to_owned()))
        );
        assert_eq!(
            summary(&[Waiting, Working, Waiting, Waiting]),
            Some((Working, "1 working · 3 waiting".to_owned()))
        );
        assert_eq!(
            summary(&[Finished, NeedsYou, NeedsYou, Failed]),
            Some((NeedsYou, "2 need you · 1 failed · 1 finished".to_owned()))
        );
    }

    #[test]
    fn gone_members_are_the_ones_that_cannot_be_found() {
        let missing = HashSet::from([PathBuf::from(r"C:\gone")]);
        let known = |id: &str| id == "here";
        assert!(session("lost", "x").is_gone(&missing, known));
        assert!(!session("here", "x").is_gone(&missing, known));
        assert!(
            Member::Folder {
                path: PathBuf::from(r"C:\gone")
            }
            .is_gone(&missing, known)
        );
        assert!(
            !Member::Terminal {
                folder: PathBuf::from(r"C:\there"),
                command: None
            }
            .is_gone(&missing, known)
        );
        assert!(!page("https://a").is_gone(&missing, known));
    }

    #[test]
    fn groups_survive_a_save_and_older_state_files_have_none() {
        let folder = std::env::temp_dir().join(format!("lattice-groups-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("state.json");
        fs::write(&path, r#"{"tabs":[],"active_tab":0}"#).unwrap();
        let mut state = settings::load::<State>(&path).unwrap();
        assert!(state.groups.all().is_empty());
        state.groups.create(
            "Login",
            vec![
                session("1", "Fix the login"),
                Member::New {
                    agent: Agent::Claude,
                    folder: PathBuf::from(r"C:\work"),
                },
                Member::Terminal {
                    folder: PathBuf::from(r"C:\work"),
                    command: Some("npm run dev".to_owned()),
                },
                Member::File {
                    path: PathBuf::from(r"C:\work\notes.md"),
                },
            ],
        );
        settings::save(&path, &state).unwrap();
        assert_eq!(settings::load::<State>(&path).unwrap(), state);
        fs::remove_dir_all(folder).unwrap();
    }
}
