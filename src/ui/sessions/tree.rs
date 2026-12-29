use super::{Line, SessionsPanel};
use crate::agents::{Origin, SessionRecord};
use crate::live::Activity;
use crate::standing::Mark;
use crate::theme::{corner, ink};
use crate::ui::Hub;
use crate::ui::parts::{Pressed, chevron, plural, tip};
use crate::ui::standing::drawn_mark;
use gpui_kit::component::h_flex;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::collections::{HashMap, HashSet};
use std::path::Path;

const HANDFUL: usize = 5;
const DEEPEST: usize = 16;
const DEEPEST_SHOWN: usize = 3;
const STEP: f32 = 14.;
const EDGE: f32 = 12.;

pub(super) type Records<'a> = HashMap<&'a str, &'a SessionRecord>;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Jobs {
    pub count: usize,
    pub working: usize,
    pub need_you: usize,
}

impl Jobs {
    pub fn add(&mut self, activity: Option<Activity>) {
        self.count += 1;
        self.working += usize::from(activity.is_some_and(works));
        self.need_you += usize::from(activity == Some(Activity::NeedsYou));
    }

    fn join(&mut self, other: Self) {
        self.count += other.count;
        self.working += other.working;
        self.need_you += other.need_you;
    }

    pub fn told(self) -> String {
        let mut told = plural(self.count, "job");
        if self.working > 0 {
            told += &format!(", {} working", self.working);
        }
        match self.need_you {
            0 => {}
            1 => told += ", 1 needs you",
            many => told += &format!(", {many} need you"),
        }
        told
    }
}

fn works(activity: Activity) -> bool {
    activity.goes_on() || activity == Activity::Stalled
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Kin {
    pub depth: usize,
    pub starter: Option<String>,
    pub jobs: Jobs,
    pub open: bool,
}

pub(super) struct Node<'a> {
    pub line: Line,
    pub id: &'a str,
    pub cwd: Option<&'a Path>,
    pub activity: Option<Activity>,
    pub is_job: bool,
    pub starter: Option<&'a str>,
    pub is_hit: bool,
    pub group: usize,
}

#[derive(Default)]
pub(super) struct Folds {
    opened: HashSet<String>,
    closed: HashSet<String>,
    whole: HashSet<String>,
}

pub(super) struct Tree<'a> {
    pub nodes: Vec<Node<'a>>,
    starters: Vec<Option<usize>>,
    jobs: Vec<Vec<usize>>,
    below: Vec<Jobs>,
    leads_to_hit: Vec<bool>,
    looks: bool,
}

impl<'a> Tree<'a> {
    pub fn grow(nodes: Vec<Node<'a>>, looks: bool) -> Self {
        let mut places = HashMap::new();
        for (at, node) in nodes.iter().enumerate() {
            places.entry(node.id).or_insert(at);
        }
        let starter = |node: &Node| {
            let starter = node.starter.filter(|id| *id != node.id)?;
            places.get(starter).copied()
        };
        let mut starters = nodes.iter().map(starter).collect::<Vec<_>>();
        for at in 0..starters.len() {
            let above = std::iter::successors(starters[at], |above| starters[*above]);
            if above.take(starters.len()).any(|above| above == at) {
                starters[at] = None;
            }
        }
        let mut tree = Self {
            jobs: vec![Vec::new(); nodes.len()],
            below: vec![Jobs::default(); nodes.len()],
            leads_to_hit: nodes.iter().map(|node| node.is_hit).collect(),
            nodes,
            starters,
            looks,
        };
        for at in 0..tree.nodes.len() {
            if let Some(starter) = tree.starters[at] {
                tree.jobs[starter].push(at);
            }
            let (activity, is_hit) = (tree.nodes[at].activity, tree.nodes[at].is_hit);
            let mut above = tree.starters[at];
            while let Some(starter) = above {
                tree.below[starter].add(activity);
                tree.leads_to_hit[starter] |= is_hit;
                above = tree.starters[starter];
            }
        }
        tree
    }

    pub fn tops(&self) -> impl Iterator<Item = usize> {
        let tops = 0..self.nodes.len();
        tops.filter(|at| self.starters[*at].is_none() && self.leads_to_hit[*at])
    }

    pub fn gathered(&self, tops: &[usize]) -> Jobs {
        tops.iter().fold(Jobs::default(), |mut all, top| {
            all.add(self.nodes[*top].activity);
            all.join(self.below[*top]);
            all
        })
    }

    pub fn list(
        &self,
        at: usize,
        depth: usize,
        folds: &Folds,
        lines: &mut Vec<Line>,
        kin: &mut Vec<Kin>,
    ) {
        let (id, jobs) = (self.nodes[at].id, &self.jobs[at]);
        let starter = self.starters[at].map(|starter| self.nodes[starter].id.to_owned());
        let finds = (self.looks || !self.nodes[at].is_hit)
            && jobs.iter().any(|job| self.leads_to_hit[*job]);
        let open = !jobs.is_empty()
            && if finds {
                !folds.closed.contains(id)
            } else {
                folds.opened.contains(id)
            };
        lines.push(self.nodes[at].line.clone());
        kin.push(Kin {
            depth,
            starter,
            jobs: self.below[at],
            open,
        });
        if !open {
            return;
        }
        let shown = if folds.whole.contains(id) {
            jobs.clone()
        } else if finds {
            let found = jobs.iter().filter(|job| self.leads_to_hit[**job]);
            found.copied().collect()
        } else {
            let is_busy = |job: usize| {
                let activity = self.nodes[job].activity;
                activity.is_some_and(|now| works(now) || now == Activity::NeedsYou)
            };
            let busy = jobs.iter().filter(|job| is_busy(**job)).count();
            let most = HANDFUL.max(busy);
            let mut others = most - busy + usize::from(jobs.len() == most + 1);
            let fits = |job: &usize| {
                is_busy(*job)
                    || others.checked_sub(1).is_some_and(|left| {
                        others = left;
                        true
                    })
            };
            jobs.iter().copied().filter(fits).collect::<Vec<_>>()
        };
        for job in &shown {
            self.list(*job, depth + 1, folds, lines, kin);
        }
        if shown.len() < jobs.len() {
            lines.push(Line::More(jobs.len()));
            kin.push(Kin {
                depth: depth + 1,
                starter: Some(id.to_owned()),
                ..Kin::default()
            });
        }
    }
}

impl Hub {
    pub(super) fn records(&self) -> Records<'_> {
        let sessions = self.index.sessions.iter().rev();
        sessions.map(|known| (known.id.as_str(), known)).collect()
    }

    pub(super) fn starter_of<'a>(&self, session: &'a SessionRecord) -> Option<&'a str> {
        let starter = session.tally.started_by.as_deref()?;
        let follows = session.origin == Origin::Headless
            && !self.is_archived(session)
            && !self.state.pinned.contains(&session.id);
        follows.then_some(starter)
    }

    pub(super) fn lead_of<'a>(
        &self,
        session: &'a SessionRecord,
        records: &Records<'a>,
    ) -> &'a SessionRecord {
        let above = std::iter::successors(Some(session), |known| {
            records.get(self.starter_of(known)?).copied()
        });
        above.take(DEEPEST).last().unwrap_or(session)
    }

    pub(in crate::ui) fn jobs_under(&self, sessions: &[SessionRecord]) -> Vec<SessionRecord> {
        let mut known = sessions
            .iter()
            .map(|session| session.id.as_str())
            .collect::<HashSet<_>>();
        let mut under = Vec::new();
        loop {
            let before = under.len();
            for session in &self.index.sessions {
                let starter = self.starter_of(session);
                if starter.is_some_and(|starter| known.contains(starter))
                    && known.insert(&session.id)
                {
                    under.push(session.clone());
                }
            }
            if under.len() == before {
                return under;
            }
        }
    }
}

pub(super) fn indent(depth: usize) -> Pixels {
    px(EDGE + STEP * depth.min(DEEPEST_SHOWN) as f32)
}

pub(super) fn branches(depth: usize, cx: &App) -> impl Iterator<Item = Div> + use<> {
    let colour = ink(cx).outline_strong;
    (0..depth.min(DEEPEST_SHOWN)).map(move |step| {
        div()
            .absolute()
            .top_0()
            .bottom_0()
            .left(px(EDGE + STEP * step as f32 + 5.5))
            .w(px(1.))
            .bg(colour)
    })
}

pub(super) fn marks(jobs: Jobs, cx: &App) -> Div {
    h_flex()
        .flex_shrink_0()
        .gap_1p5()
        .when(jobs.need_you > 0, |this| {
            this.child(drawn_mark(Mark::NeedsYou, false, cx))
        })
        .when(jobs.working > 0, |this| {
            this.child(
                h_flex()
                    .gap(px(3.))
                    .child(drawn_mark(Mark::Busy, false, cx))
                    .child(jobs.working.to_string()),
            )
        })
}

impl SessionsPanel {
    pub(super) fn forget_found_folds(&mut self) {
        self.folds.closed.clear();
    }

    pub(super) fn turn(&mut self, id: &str, open: bool, cx: &mut Context<Self>) {
        let Folds {
            opened,
            closed,
            whole,
        } = &mut self.folds;
        if open {
            opened.insert(id.to_owned());
            closed.remove(id);
        } else {
            opened.remove(id);
            whole.remove(id);
            closed.insert(id.to_owned());
        }
        self.changed(cx);
    }

    pub(super) fn fold(&self, index: usize, id: &str, cx: &mut Context<Self>) -> Stateful<Div> {
        let ink = ink(cx);
        let Kin { jobs, open, .. } = self.kin[index];
        let (id, told) = (id.to_owned(), jobs.told());
        h_flex()
            .id("jobs")
            .pressable(told.clone(), ink)
            .aria_expanded(open)
            .flex_shrink_0()
            .h(px(20.))
            .ml_auto()
            .mr(px(-4.))
            .px_1()
            .gap_1p5()
            .rounded(corner(6.))
            .cursor_pointer()
            .text_size(px(11.5))
            .text_color(ink.muted)
            .hover(|style| style.bg(ink.overlay).text_color(ink.text))
            .tooltip(tip(told))
            .when(!open, |this| this.child(marks(jobs, cx)))
            .child(
                h_flex()
                    .gap(px(2.))
                    .child(chevron("jobs-open", open, 12.))
                    .child(jobs.count.to_string()),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.turn(&id, !open, cx);
            }))
    }

    pub(super) fn more(&self, index: usize, count: usize, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        let Kin { depth, starter, .. } = &self.kin[index];
        let starter = starter.clone().unwrap_or_default();
        let label = format!("Show all {count} jobs");
        h_flex()
            .id(SharedString::from(format!("more-{starter}")))
            .pressable(label.clone(), ink)
            .relative()
            .size_full()
            .pl(indent(*depth))
            .cursor_pointer()
            .text_size(px(11.5))
            .text_color(ink.muted)
            .hover(|style| style.text_color(ink.text))
            .children(branches(*depth, cx))
            .child(label)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.folds.whole.insert(starter.clone());
                this.changed(cx);
            }))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::{Agent, Tally};
    use crate::scopes::Scope;
    use crate::settings;
    use crate::ui::desk::Desk;
    use crate::ui::now_ms;
    use crate::ui::saying::tests::live;
    use crate::ui::session::tests::Told;
    use crate::ui::sessions::OTHER_JOBS;
    use crate::ui::sessions::picking::Show;
    use gpui_kit::TestAppContext;
    use std::collections::BTreeSet;
    use std::path::PathBuf;
    use std::prelude::v1::test;

    fn node<'a>(at: usize, id: &'a str, starter: Option<&'a str>) -> Node<'a> {
        Node {
            line: Line::Past(at),
            id,
            cwd: None,
            activity: None,
            is_job: starter.is_some(),
            starter,
            is_hit: true,
            group: 0,
        }
    }

    fn drawn(tree: &Tree, folds: &Folds) -> Vec<String> {
        let (mut lines, mut kin) = (Vec::new(), Vec::new());
        for top in tree.tops() {
            tree.list(top, 0, folds, &mut lines, &mut kin);
        }
        let rows = lines.iter().zip(&kin).map(|(line, kin)| {
            let name = match line {
                Line::Past(at) => tree.nodes[*at].id.to_owned(),
                Line::More(count) => format!("all {count}"),
                _ => unreachable!(),
            };
            "  ".repeat(kin.depth) + &name
        });
        rows.collect()
    }

    fn folds(opened: &[&str], whole: &[&str]) -> Folds {
        let set = |ids: &[&str]| ids.iter().map(|id| (*id).to_owned()).collect();
        Folds {
            opened: set(opened),
            closed: HashSet::new(),
            whole: set(whole),
        }
    }

    #[test]
    fn a_job_stands_under_the_session_that_started_it_and_loops_are_cut() {
        let nodes = vec![
            node(0, "lead", None),
            node(1, "job", Some("lead")),
            node(2, "helper", Some("job")),
            node(3, "lost", Some("gone")),
            node(4, "itself", Some("itself")),
            node(5, "round", Some("about")),
            node(6, "about", Some("round")),
        ];
        let tree = Tree::grow(nodes, false);
        assert_eq!(tree.below[0].count, 2);
        assert_eq!(
            drawn(&tree, &Folds::default()),
            ["lead", "lost", "itself", "round"]
        );
        assert_eq!(
            drawn(&tree, &folds(&["lead", "job", "round"], &[])),
            [
                "lead",
                "  job",
                "    helper",
                "lost",
                "itself",
                "round",
                "  about"
            ]
        );
    }

    #[test]
    fn a_job_that_fits_the_agent_brings_its_session_along() {
        let mut nodes = vec![
            node(0, "lead", None),
            node(1, "fits", Some("lead")),
            node(2, "not", Some("lead")),
            node(3, "other", None),
        ];
        for at in [0, 2, 3] {
            nodes[at].is_hit = false;
        }
        let tree = Tree::grow(nodes, false);
        assert_eq!(
            drawn(&tree, &Folds::default()),
            ["lead", "  fits", "  all 2"]
        );
    }

    #[test]
    fn many_jobs_show_the_newest_and_those_at_work_until_all_are_asked_for() {
        let ids = (0..120).map(|at| format!("job {at}")).collect::<Vec<_>>();
        let nodes = |count: usize| {
            let jobs = ids[..count].iter().enumerate();
            let jobs = jobs.map(|(at, id)| node(at + 1, id, Some("lead")));
            [node(0, "lead", None)]
                .into_iter()
                .chain(jobs)
                .collect::<Vec<_>>()
        };
        let shown = |nodes: Vec<Node>, whole: &[&str]| {
            drawn(&Tree::grow(nodes, false), &folds(&["lead"], whole))
        };
        let few = shown(nodes(120), &[]);
        assert_eq!(few.len(), 7);
        assert_eq!(
            [&few[1], &few[5], &few[6]],
            ["  job 0", "  job 4", "  all 120"]
        );
        assert_eq!(shown(nodes(120), &["lead"]).len(), 121);
        assert_eq!(shown(nodes(6), &[]).len(), 7);
        let mut busy = nodes(120);
        for node in &mut busy[1..=8] {
            node.activity = Some(Activity::Working);
        }
        busy[1].activity = Some(Activity::NeedsYou);
        let tree = Tree::grow(busy, false);
        assert_eq!(tree.below[0].told(), "120 jobs, 7 working, 1 needs you");
        assert_eq!(drawn(&tree, &folds(&["lead"], &[])).len(), 10);
        let mut last = nodes(120);
        for node in &mut last[1..=5] {
            node.activity = Some(Activity::Failed);
        }
        last[6].activity = Some(Activity::Working);
        assert_eq!(
            shown(last, &[]),
            [
                "lead",
                "  job 0",
                "  job 1",
                "  job 2",
                "  job 3",
                "  job 5",
                "  all 120"
            ]
        );
    }

    fn record(id: &str, starter: Option<&str>, minutes_ago: u64) -> SessionRecord {
        SessionRecord {
            id: id.to_owned(),
            agent: Agent::Antigravity,
            title: format!("Row {id}"),
            cwd: Some(PathBuf::from("/orchard")),
            branch: None,
            model: None,
            updated_ms: now_ms() - minutes_ago * 60_000,
            origin: match starter {
                Some(_) => Origin::Headless,
                None => Origin::Terminal,
            },
            archived: false,
            transcript: PathBuf::new(),
            tally: Tally {
                started_by: starter.map(str::to_owned),
                ..Tally::default()
            },
        }
    }

    fn listed(told: &mut Told) -> (Entity<SessionsPanel>, Entity<Desk>) {
        let hub = told.hub.clone();
        let (panel, desk) = told.cx.update(|window, cx| {
            let desk = cx.new(|_| Desk::new(hub.clone()));
            let panel = cx.new(|cx| SessionsPanel::new(desk.clone(), window, cx));
            (panel, desk)
        });
        told.show(&panel);
        hub.update(told.cx, |hub, cx| {
            hub.index.sessions = vec![
                record("lead", None, 1),
                record("job", Some("lead"), 2),
                record("helper", Some("job"), 3),
                record("other", None, 4),
                record("lost", Some("gone"), 5),
            ];
            cx.notify();
        });
        told.cx.run_until_parked();
        told.cx.update(|window, cx| {
            let focus = panel.focus_handle(cx);
            window.focus(&focus, cx);
        });
        (panel, desk)
    }

    fn rows(told: &mut Told, panel: &Entity<SessionsPanel>) -> Vec<String> {
        told.cx.run_until_parked();
        panel.read_with(told.cx, |panel, cx| {
            let hub = panel.hub.read(cx);
            let lines = panel.lines.iter().zip(&panel.kin);
            lines
                .map(|(line, kin)| match line {
                    Line::Header(name, count) => format!("{name} {count}"),
                    Line::More(count) => format!("all {count}"),
                    line => {
                        let id = SessionsPanel::id_of(line, hub).unwrap();
                        "  ".repeat(kin.depth) + id
                    }
                })
                .collect()
        })
    }

    #[gpui_kit::test]
    fn the_keys_unfold_a_session_and_go_back_to_it(cx: &mut TestAppContext) {
        let mut told = Told::new("tree-keys", cx);
        let (panel, _) = listed(&mut told);
        let folded = ["Last 24 hours 2", "lead", "other", "Other jobs 1"];
        assert_eq!(rows(&mut told, &panel), folded);
        told.cx.simulate_keystrokes("home right");
        let unfolded = ["Last 24 hours 2", "lead", "  job", "other", "Other jobs 1"];
        assert_eq!(rows(&mut told, &panel), unfolded);
        told.cx.simulate_keystrokes("right right");
        assert_eq!(rows(&mut told, &panel)[3], "    helper");
        let chosen = |told: &Told| panel.read_with(told.cx, |panel, cx| panel.targets(cx));
        told.cx.simulate_keystrokes("right");
        assert_eq!(chosen(&told), ["helper"]);
        told.cx.simulate_keystrokes("shift-up");
        assert_eq!(chosen(&told), ["job", "helper"]);
        told.cx.simulate_keystrokes("down left");
        assert_eq!(chosen(&told), ["job"]);
        told.cx.simulate_keystrokes("left");
        assert_eq!(rows(&mut told, &panel), unfolded);
        told.cx.simulate_keystrokes("left");
        assert_eq!(chosen(&told), ["lead"]);
        told.cx.simulate_keystrokes("left");
        assert_eq!(rows(&mut told, &panel), folded);
        drop(panel);
        told.end();
    }

    #[gpui_kit::test]
    fn jobs_follow_their_session_unless_they_are_put_somewhere(cx: &mut TestAppContext) {
        let mut told = Told::new("tree-places", cx);
        let (panel, _) = listed(&mut told);
        let hub = told.hub.clone();
        panel.update(told.cx, |panel, cx| {
            panel.unfolded.extend(["Archived", OTHER_JOBS]);
            panel.turn("lead", true, cx);
        });
        let set = |id: &str| BTreeSet::from([id.to_owned()]);
        hub.update(told.cx, |hub, cx| {
            hub.set_archived(&set("lead"), true, cx);
            assert_eq!(hub.state.archived, set("lead"));
        });
        assert_eq!(
            rows(&mut told, &panel),
            [
                "Last 24 hours 1",
                "other",
                "Archived 1",
                "lead",
                "  job",
                "Other jobs 1",
                "lost"
            ]
        );
        hub.update(told.cx, |hub, cx| {
            hub.set_archived(&set("lead"), false, cx);
            hub.set_archived(&set("lost"), true, cx);
            hub.toggle_pinned("job", cx);
            hub.state.own_order = true;
            hub.arrange_session("job", "other", cx);
            hub.arrange_session("other", "lead", cx);
        });
        assert_eq!(
            rows(&mut told, &panel),
            [
                "Pinned 1",
                "job",
                "My order 2",
                "other",
                "lead",
                "Archived 1",
                "lost"
            ]
        );
        drop((panel, hub));
        told.end();
    }

    #[gpui_kit::test]
    fn what_is_looked_for_shows_a_job_with_its_session(cx: &mut TestAppContext) {
        let mut told = Told::new("tree-search", cx);
        let (panel, desk) = listed(&mut told);
        let hub = told.hub.clone();
        let search = panel.read_with(told.cx, |panel, _| panel.search.clone());
        let look_for = |told: &mut Told, query: &str| {
            told.cx.update(|window, cx| {
                search.update(cx, |search, cx| {
                    search.set_value(query.to_owned(), window, cx);
                });
                panel.update(cx, |panel, cx| panel.changed(cx));
            });
            rows(told, &panel)
        };
        let found = ["Last 24 hours 1", "lead", "  job", "    helper"];
        assert_eq!(look_for(&mut told, "Row helper"), found);
        panel.update(told.cx, |panel, cx| panel.turn("lead", false, cx));
        assert_eq!(rows(&mut told, &panel), found[..2]);
        look_for(&mut told, "");
        assert_eq!(look_for(&mut told, "Row helper"), found);
        assert_eq!(look_for(&mut told, "Row lost"), ["Other jobs 1", "lost"]);
        assert_eq!(look_for(&mut told, "Row lead"), found[..2]);
        look_for(&mut told, "");

        hub.update(told.cx, |hub, cx| {
            let mut running = live("job", Activity::NeedsYou, 1);
            running.headless = true;
            hub.live.sessions = vec![running];
            hub.set_archived(&BTreeSet::from(["job".to_owned()]), true, cx);
            cx.notify();
        });
        assert_eq!(rows(&mut told, &panel)[..2], ["Now 1", "job"]);
        hub.update(told.cx, |hub, cx| {
            hub.set_archived(&BTreeSet::from(["job".to_owned()]), false, cx);
        });
        panel.update(told.cx, |panel, cx| {
            panel.shows = Some(Show::NeedsYou);
            panel.changed(cx);
        });
        assert_eq!(rows(&mut told, &panel), found[..3]);
        panel.update(told.cx, |panel, cx| {
            panel.shows = None;
            panel.changed(cx);
        });
        rows(&mut told, &panel);
        panel.read_with(told.cx, |panel, _| {
            assert_eq!(panel.kin[1].jobs.told(), "2 jobs, 1 needs you");
        });

        hub.update(told.cx, |hub, cx| {
            hub.index.sessions[0].cwd = Some(PathBuf::from("/pond"));
            hub.scopes = vec![Scope {
                space: 1,
                name: "Pond".to_owned(),
                folders: vec![PathBuf::from("/pond")],
                everything: Some(false),
                ..Scope::default()
            }];
            cx.notify();
        });
        desk.update(told.cx, |desk, cx| {
            desk.space = 1;
            cx.notify();
        });
        panel.update(told.cx, |panel, cx| panel.turn("lead", true, cx));
        assert_eq!(
            rows(&mut told, &panel),
            ["Last 24 hours 1", "lead", "  job"]
        );
        drop((panel, desk, search, hub));
        told.end();
    }

    #[gpui_kit::test]
    fn delegated_jobs_can_be_hidden_for_good(cx: &mut TestAppContext) {
        let mut told = Told::new("tree-hidden", cx);
        let (panel, _) = listed(&mut told);
        let hub = told.hub.clone();
        hub.update(told.cx, |hub, cx| {
            hub.state.hides_jobs = true;
            hub.save_state(cx);
            cx.notify();
        });
        assert_eq!(
            rows(&mut told, &panel),
            ["Last 24 hours 2", "lead", "other"]
        );
        hub.read_with(told.cx, |hub, _| {
            let saved = settings::load::<settings::State>(&hub.paths.state).unwrap();
            assert!(saved.hides_jobs);
            let lead = hub.session("lead").unwrap().clone();
            let under = hub.jobs_under(&[lead]);
            let under = under.iter().map(|job| job.id.as_str());
            assert_eq!(under.collect::<Vec<_>>(), ["job", "helper"]);
        });
        drop((panel, hub));
        told.end();
    }
}
