use crate::ui::changes::What;
use crate::ui::plan;
use gpui_kit::{SharedString, WeakEntity};
use std::path::PathBuf;

#[derive(Clone, PartialEq)]
pub enum Subject {
    Session(String),
    File(PathBuf),
    Page(String),
    Strata,
    Usage,
    Table,
    SharedPage(SharedString),
    Settings,
    Customise,
    Diff(PathBuf, What),
    Plan(WeakEntity<plan::Plan>),
    History(PathBuf, Option<(usize, usize)>),
    Shell(Option<PathBuf>),
    Own,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Sort {
    Terminal,
    Conversation,
    File,
    Diff,
    Web,
    Strata,
    Usage,
    Table,
    SharedPage,
    Settings,
}

#[derive(Clone, Copy, PartialEq)]
enum Kin {
    Running,
    Documents,
    Pages,
}

impl Sort {
    fn kin(self) -> Option<Kin> {
        match self {
            Self::Terminal | Self::Conversation => Some(Kin::Running),
            Self::File | Self::Diff => Some(Kin::Documents),
            Self::Web | Self::Strata => Some(Kin::Pages),
            Self::Usage | Self::Table | Self::SharedPage | Self::Settings => None,
        }
    }

    pub fn is_akin(self, other: Self) -> bool {
        self.kin().is_some() && self.kin() == other.kin()
    }

    pub fn is_looked_at(self) -> bool {
        matches!(self.kin(), Some(Kin::Documents | Kin::Pages))
    }

    fn glanced(self) -> bool {
        matches!(
            self,
            Self::Conversation | Self::File | Self::Diff | Self::Web
        )
    }
}

pub struct Seen {
    pub id: u64,
    pub pane: u64,
    pub subject: Subject,
    pub sort: Sort,
    pub preview: bool,
}

pub struct Spot {
    pub pane: u64,
    pub active: Option<u64>,
}

pub struct Wanted {
    pub subject: Subject,
    pub sort: Sort,
    pub keep: bool,
}

#[derive(Debug, PartialEq)]
pub enum Plan {
    Focus(u64),
    Add {
        pane: u64,
        replace: Option<u64>,
        preview: bool,
    },
}

pub fn plan(wanted: &Wanted, tabs: &[Seen], spots: &[Spot], reuse: bool) -> Plan {
    let here = spots[0].active;
    let known = tabs.iter().find(|tab| {
        wanted.subject != Subject::Own
            && same(&tab.subject, &wanted.subject)
            && !(matches!(wanted.subject, Subject::Shell(_)) && Some(tab.id) == here)
    });
    if let Some(tab) = known {
        return Plan::Focus(tab.id);
    }
    let pane = home(wanted.sort, tabs, spots);
    let preview = reuse && !wanted.keep && wanted.sort.glanced();
    Plan::Add {
        pane,
        replace: tabs
            .iter()
            .find(|tab| preview && tab.preview && tab.pane == pane && tab.sort == wanted.sort)
            .map(|tab| tab.id),
        preview,
    }
}

fn home(sort: Sort, tabs: &[Seen], spots: &[Spot]) -> u64 {
    let focused = &spots[0];
    let holds = |pane: u64| {
        tabs.iter()
            .any(|tab| tab.pane == pane && tab.sort.kin() == sort.kin())
    };
    let shows = |spot: &&Spot| {
        tabs.iter()
            .any(|tab| Some(tab.id) == spot.active && tab.sort.kin() == sort.kin())
    };
    if sort.kin().is_none() || focused.active.is_none() || holds(focused.pane) {
        return focused.pane;
    }
    spots
        .iter()
        .find(shows)
        .or_else(|| spots.iter().find(|spot| holds(spot.pane)))
        .map_or(focused.pane, |spot| spot.pane)
}

fn same(open: &Subject, wanted: &Subject) -> bool {
    match (open, wanted) {
        (Subject::Page(open), Subject::Page(wanted)) => {
            open.trim_end_matches('/') == wanted.trim_end_matches('/')
        }
        _ => open == wanted,
    }
}

pub fn by_last_use(
    used: &[Option<u64>],
    active: Option<u64>,
    tabs: &[u64],
    overview: Option<Option<u64>>,
) -> Vec<Option<u64>> {
    let there = tabs
        .iter()
        .copied()
        .map(Some)
        .chain(overview)
        .collect::<Vec<_>>();
    let mut order = Vec::with_capacity(there.len());
    for tab in std::iter::once(&active)
        .chain(used.iter().rev())
        .chain(&there)
    {
        if there.contains(tab) && !order.contains(tab) {
            order.push(*tab);
        }
    }
    order
}

pub fn after_closing(used: &[Option<u64>], tabs: &[u64], closing: u64) -> Option<u64> {
    let at = tabs.iter().position(|&tab| tab == closing);
    used.iter()
        .rev()
        .find(|used| used.is_none_or(|used| used != closing && tabs.contains(&used)))
        .copied()
        .unwrap_or_else(|| {
            let at = at?;
            tabs.get(at + 1)
                .or_else(|| tabs.get(at.checked_sub(1)?))
                .copied()
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(id: u64, pane: u64, subject: Subject, sort: Sort) -> Seen {
        Seen {
            id,
            pane,
            subject,
            sort,
            preview: false,
        }
    }

    fn preview(seen: Seen) -> Seen {
        Seen {
            preview: true,
            ..seen
        }
    }

    fn file(id: u64, pane: u64, name: &str) -> Seen {
        tab(id, pane, Subject::File(name.into()), Sort::File)
    }

    fn shell(id: u64, pane: u64, folder: &str) -> Seen {
        let folder = Subject::Shell(Some(folder.into()));
        tab(id, pane, folder, Sort::Terminal)
    }

    fn spot(pane: u64, active: impl Into<Option<u64>>) -> Spot {
        Spot {
            pane,
            active: active.into(),
        }
    }

    fn wanted(subject: Subject, sort: Sort) -> Wanted {
        Wanted {
            subject,
            sort,
            keep: false,
        }
    }

    fn a_file(name: &str) -> Wanted {
        wanted(Subject::File(name.into()), Sort::File)
    }

    fn added(pane: u64, replace: impl Into<Option<u64>>, preview: bool) -> Plan {
        Plan::Add {
            pane,
            replace: replace.into(),
            preview,
        }
    }

    #[test]
    fn anything_already_open_is_focused_wherever_it_is() {
        let tabs = [
            file(1, 10, "a"),
            tab(2, 20, Subject::Session("s".into()), Sort::Conversation),
            tab(3, 20, Subject::Page("https://a.test/".into()), Sort::Web),
            tab(5, 10, Subject::Usage, Sort::Usage),
        ];
        let spots = [spot(10, 1), spot(20, 2)];
        for (subject, sort, id) in [
            (Subject::File("a".into()), Sort::File, 1),
            (Subject::Session("s".into()), Sort::Conversation, 2),
            (Subject::Page("https://a.test".into()), Sort::Web, 3),
            (Subject::Usage, Sort::Usage, 5),
        ] {
            assert_eq!(
                plan(&wanted(subject, sort), &tabs, &spots, true),
                Plan::Focus(id)
            );
        }
    }

    #[test]
    fn a_new_agent_is_never_taken_for_an_open_one() {
        let tabs = [tab(1, 10, Subject::Own, Sort::Terminal)];
        let new = wanted(Subject::Own, Sort::Terminal);
        assert_eq!(
            plan(&new, &tabs, &[spot(10, 1)], true),
            added(10, None, false)
        );
    }

    #[test]
    fn things_looked_at_share_one_preview_tab_per_kind_and_pane() {
        let tabs = [
            preview(file(1, 10, "a")),
            preview(tab(2, 10, Subject::Page("x".into()), Sort::Web)),
            preview(file(3, 20, "b")),
        ];
        let spots = [spot(10, 1), spot(20, 3)];
        assert_eq!(plan(&a_file("c"), &tabs, &spots, true), added(10, 1, true));
        let link = wanted(Subject::Page("y".into()), Sort::Web);
        assert_eq!(plan(&link, &tabs, &spots, true), added(10, 2, true));
        let diff = wanted(
            Subject::Diff(
                "r".into(),
                What::Commit {
                    hash: "h".into(),
                    subject: "s".into(),
                },
            ),
            Sort::Diff,
        );
        assert_eq!(plan(&diff, &tabs, &spots, true), added(10, None, true));
    }

    #[test]
    fn a_kept_tab_is_not_replaced_and_keeping_or_switching_off_makes_no_preview() {
        let tabs = [file(1, 10, "a")];
        let spots = [spot(10, 1)];
        assert_eq!(
            plan(&a_file("b"), &tabs, &spots, true),
            added(10, None, true)
        );
        let tabs = [preview(file(1, 10, "a"))];
        let kept = Wanted {
            keep: true,
            ..a_file("b")
        };
        assert_eq!(plan(&kept, &tabs, &spots, true), added(10, None, false));
        assert_eq!(
            plan(&a_file("b"), &tabs, &spots, false),
            added(10, None, false)
        );
    }

    #[test]
    fn an_untouched_shell_is_reused_unless_it_is_the_one_in_front() {
        let tabs = [shell(1, 10, "work"), file(2, 10, "a")];
        let here = wanted(Subject::Shell(Some("work".into())), Sort::Terminal);
        assert_eq!(plan(&here, &tabs, &[spot(10, 2)], true), Plan::Focus(1));
        assert_eq!(
            plan(&here, &tabs, &[spot(10, 1)], true),
            added(10, None, false)
        );
        let elsewhere = wanted(Subject::Shell(Some("other".into())), Sort::Terminal);
        assert_eq!(
            plan(&elsewhere, &tabs, &[spot(10, 2)], true),
            added(10, None, false)
        );
    }

    #[test]
    fn new_things_go_to_the_side_that_already_holds_their_kind() {
        let tabs = [shell(1, 10, "work"), file(2, 20, "a")];
        let from_terminal = [spot(10, 1), spot(20, 2)];
        assert_eq!(
            plan(&a_file("b"), &tabs, &from_terminal, true),
            added(20, None, true)
        );
        let from_file = [spot(20, 2), spot(10, 1)];
        let new = wanted(Subject::Own, Sort::Terminal);
        assert_eq!(plan(&new, &tabs, &from_file, true), added(10, None, false));
        let link = wanted(Subject::Page("x".into()), Sort::Web);
        assert_eq!(
            plan(&link, &tabs, &from_terminal, true),
            added(10, None, true)
        );
        let on_overview = [spot(10, None), spot(20, 2)];
        assert_eq!(
            plan(&a_file("b"), &tabs, &on_overview, true),
            added(10, None, true)
        );
    }

    #[test]
    fn closing_goes_back_to_the_tab_used_before() {
        let tabs = [1, 2, 3];
        assert_eq!(
            after_closing(&[Some(1), Some(3), Some(2)], &tabs, 2),
            Some(3)
        );
        assert_eq!(after_closing(&[Some(1), None, Some(2)], &tabs, 2), None);
        assert_eq!(after_closing(&[Some(9), Some(2)], &tabs, 2), Some(3));
        assert_eq!(after_closing(&[], &tabs, 3), Some(2));
        assert_eq!(after_closing(&[], &[1], 1), None);
    }
}
