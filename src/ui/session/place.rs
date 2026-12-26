use super::SessionTab;
use crate::agents::Agent;
use crate::git::stray::{self, Stray};
use crate::theme::ink;
use crate::ui::parts::{small_button, spawn_then};
use crate::ui::{Hub, HubEvent, icon};
use crate::wsl;
use gpui_kit::assets::IconName;
use gpui_kit::component::h_flex;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::path::PathBuf;
use std::time::Duration;

const LOOK_AGAIN: Duration = Duration::from_secs(3);

#[derive(Default)]
pub(super) struct Place {
    of: Option<(PathBuf, String)>,
    continued: Option<(PathBuf, String)>,
    with_words: bool,
    pub asks: bool,
    stray: Option<Stray>,
    _looking: Option<Task<()>>,
}

impl Place {
    pub fn message_sent(&mut self) {
        if !self.with_words {
            *self = Self::default();
        }
    }

    pub fn turn_began(&mut self) {
        if !std::mem::take(&mut self.asks) {
            self.message_sent();
            self.with_words = false;
        }
    }
}

impl SessionTab {
    fn worked_at(&self, cx: &App) -> Option<(PathBuf, String)> {
        let record = self.record(cx)?;
        let at = record.cwd.clone().zip(record.branch.clone());
        at.filter(|(folder, _)| self.hub.read(cx).on("git") && wsl::split(folder).is_none())
    }

    pub(super) fn goes_on(&mut self, with_words: bool, cx: &App) {
        let is_claude = self.agent == Some(Agent::Claude) && self.job(cx).is_none();
        self.place = Place {
            continued: self.worked_at(cx).filter(|_| is_claude),
            with_words,
            ..Place::default()
        };
    }

    pub(super) fn look_at_place(&mut self, cx: &mut Context<Self>) {
        let is_over = !self.is_open_here() && self.activity(cx).is_none() && self.job(cx).is_none();
        if is_over && self.place.continued.is_some() {
            self.place = Place::default();
        }
        let is_continued = self.place.continued.is_some();
        let of = if is_over {
            self.worked_at(cx)
        } else {
            self.place.continued.clone()
        };
        let of = of.filter(|_| self.shown && !self.is_out_of_sight);
        if self.place.of == of {
            return;
        }
        let find = if is_continued {
            stray::find
        } else {
            stray::missing
        };
        if of.is_none() {
            self.place.stray = None;
        }
        self.place._looking = of.clone().map(|(folder, branch)| {
            cx.spawn(async move |this, cx| {
                loop {
                    let (at, branch) = (folder.clone(), branch.clone());
                    let looking = async move { (stray::head(&at), find(&at, &branch)) };
                    let (head, found) = cx.background_spawn(looking).await;
                    let is_elsewhere = matches!(found, Some(Stray::Branch { .. }));
                    this.update(cx, |this, cx| {
                        if is_continued && !is_elsewhere {
                            this.place = Place::default();
                        } else {
                            this.place.stray = found;
                        }
                        cx.notify();
                    })
                    .ok();
                    if !is_elsewhere {
                        return;
                    }
                    let mut now = head.clone();
                    while now == head {
                        cx.background_executor().timer(LOOK_AGAIN).await;
                        let at = folder.clone();
                        now = cx.background_spawn(async move { stray::head(&at) }).await;
                    }
                }
            })
        });
        self.place.of = of;
    }

    fn put_right(&self, stray: Stray, done: String, cx: &mut Context<Self>) {
        let tab = cx.weak_entity();
        self.hub.update(cx, |_, cx| {
            let doing = async move { stray.put_right() };
            spawn_then(cx, doing, move |hub: &mut Hub, told, cx| {
                match told {
                    Ok(()) => {
                        cx.emit(HubEvent::Staged);
                        hub.say(done, cx);
                    }
                    Err(problem) => hub.fail(problem, cx),
                }
                cx.defer(move |cx| {
                    tab.update(cx, |this, cx| {
                        this.place.of = None;
                        this.look_at_place(cx);
                    })
                    .ok();
                });
            })
            .detach();
        });
    }

    pub(super) fn place_note(&self, cx: &mut Context<Self>) -> Option<Div> {
        let ink = ink(cx);
        let stray = self.place.stray.clone()?;
        let (told, offer, done) = match &stray {
            Stray::Branch { branch, now, .. } => (
                match now {
                    Some(now) => {
                        format!("This session worked on {branch}. Its folder is on {now} now.")
                    }
                    None => {
                        format!("This session worked on {branch}. Its folder is on no branch now.")
                    }
                },
                Some(format!("Switch to {branch}")),
                format!("Switched to {branch}"),
            ),
            Stray::Worktree {
                branch, has_branch, ..
            } => (
                if *has_branch {
                    format!("The worktree of this session, on {branch}, no longer exists.")
                } else {
                    format!(
                        "The worktree of this session no longer exists, and neither does its branch {branch}."
                    )
                },
                has_branch.then(|| "Make it again".to_owned()),
                "Made the worktree again".to_owned(),
            ),
        };
        Some(
            h_flex()
                .px_3()
                .py_1p5()
                .gap_2()
                .border_b_1()
                .border_color(ink.outline)
                .text_size(px(12.))
                .text_color(ink.muted)
                .child(icon(IconName::GitBranch, 13.))
                .child(div().flex_1().min_w_0().child(told))
                .when_some(offer, |this, offer| {
                    this.child(small_button("put-right", offer).on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.put_right(stray.clone(), done.clone(), cx);
                        },
                    )))
                }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::files;
    use crate::git;
    use crate::live::Activity;
    use crate::ui::saying::tests::live;
    use crate::ui::session::sleep::tests::install_an_agent;
    use crate::ui::session::tests::Told;
    use gpui_kit::TestAppContext;
    use std::fs;
    use std::path::Path;
    use std::prelude::v1::test;

    fn shown_on(told: &mut Told, root: &Path, branch: &str) -> Entity<SessionTab> {
        let hub = told.hub.clone();
        hub.update(told.cx, |hub, _| {
            let session = &mut hub.index.sessions[0];
            session.cwd = Some(root.to_owned());
            session.branch = Some(branch.to_owned());
        });
        let tab = told
            .cx
            .update(|window, cx| cx.new(|cx| SessionTab::past(hub, "gate".to_owned(), window, cx)));
        told.show(&tab);
        shows(told, &tab, true);
        tab
    }

    fn shows(told: &mut Told, tab: &Entity<SessionTab>, shown: bool) {
        told.cx
            .update(|window, cx| tab.update(cx, |tab, cx| tab.show(shown, window, cx)));
        told.cx.run_until_parked();
    }

    fn goes_on(told: &mut Told, tab: &Entity<SessionTab>, words: Option<&str>) {
        let words = words.map(|words| ("gate".to_owned(), words.to_owned()));
        told.hub
            .clone()
            .update(told.cx, |hub, _| hub.first_words.extend(words));
        told.cx.update(|window, cx| {
            tab.update(cx, |tab, cx| {
                tab.terminal = None;
                tab.resume(window, cx);
                assert_eq!(tab.problem, None);
            });
        });
        told.until(|cx| tab.read_with(cx, |tab, _| tab.place.stray.is_some()));
    }

    #[gpui_kit::test]
    fn a_continued_session_says_that_its_folder_is_on_another_branch_until_it_is_back(
        cx: &mut TestAppContext,
    ) {
        let mut told = Told::new("another-branch", cx);
        install_an_agent(&mut told);
        let root = git::tests::repository_with("another-branch-of", &[("gate.rs", "one\n")]);
        git::run(&root, &["branch", "feat/gate"]).unwrap();
        let tab = shown_on(&mut told, &root, "feat/gate");
        let is_quiet = |told: &Told| {
            tab.read_with(told.cx, |tab, _| {
                tab.place.stray.is_none() && tab.place._looking.is_none()
            })
        };
        tab.read_with(told.cx, |tab, _| {
            assert!(tab.place.of.is_some() && tab.place.stray.is_none());
        });

        goes_on(&mut told, &tab, None);
        shows(&mut told, &tab, false);
        assert!(is_quiet(&told));
        shows(&mut told, &tab, true);
        assert!(!is_quiet(&told));
        git::switch(&root, "feat/gate").unwrap();
        told.until(|cx| tab.read_with(cx, |tab, _| tab.place.stray.is_none()));
        shows(&mut told, &tab, true);
        assert!(is_quiet(&told));
        git::switch(&root, "main").unwrap();

        let hub = told.hub.clone();
        let turns = |told: &mut Told, activity: Activity| {
            hub.update(told.cx, |hub, cx| {
                hub.live.sessions = vec![live("gate", activity, 1)];
                cx.notify();
            });
            told.cx.run_until_parked();
        };
        turns(&mut told, Activity::Finished);
        goes_on(&mut told, &tab, None);
        turns(&mut told, Activity::Working);
        assert!(is_quiet(&told));

        turns(&mut told, Activity::Finished);
        goes_on(&mut told, &tab, Some("Oil the hinge"));
        for activity in [
            Activity::Working,
            Activity::NeedsYou,
            Activity::Working,
            Activity::Finished,
        ] {
            turns(&mut told, activity);
            assert!(!is_quiet(&told));
        }
        turns(&mut told, Activity::Working);
        assert!(is_quiet(&told));

        turns(&mut told, Activity::Finished);
        told.cx.update(|window, cx| {
            hub.update(cx, |hub, cx| hub.put_to_sleep("gate", cx));
            tab.update(cx, |tab, cx| {
                let terminal = tab.terminal.as_ref().unwrap();
                terminal.update(cx, |terminal, _| {
                    terminal.hold(Agent::Claude, String::new());
                });
                tab.composer
                    .update(cx, |composer, cx| composer.write("Go on", window, cx));
                tab.wake(cx);
            });
        });
        told.until(|cx| tab.read_with(cx, |tab, _| tab.place.stray.is_some()));
        tab.update(told.cx, |tab, _| {
            tab.place.message_sent();
            tab.place.turn_began();
            assert!(tab.place.stray.is_some());
            tab.place.message_sent();
            assert!(tab.place.stray.is_none());
        });
        tab.update(told.cx, |tab, _| tab.terminal = None);
        drop((tab, hub));
        told.until(|_| fs::remove_dir_all(&root).is_ok());
        told.end();
    }

    #[gpui_kit::test]
    fn a_session_whose_worktree_is_gone_says_so_and_looks_only_once(cx: &mut TestAppContext) {
        let mut told = Told::new("gone-worktree", cx);
        let root = files::resolved(&git::tests::repository_with(
            "gone-worktree-of",
            &[("gate.rs", "one\n")],
        ));
        git::run(&root, &["branch", "feat/gate"]).unwrap();
        let folder = root.join(".claude").join("worktrees").join("gate");
        let tab = shown_on(&mut told, &folder, "feat/gate");
        let stray = |told: &Told| tab.read_with(told.cx, |tab, _| tab.place.stray.clone());
        let puts_right = |told: &mut Told, gone: &Stray| {
            tab.update(told.cx, |tab, cx| {
                tab.put_right(gone.clone(), String::new(), cx);
            });
            told.cx.run_until_parked();
        };
        let gone = stray(&told).unwrap();
        assert!(matches!(gone, Stray::Worktree { .. }));
        puts_right(&mut told, &gone);
        assert!(folder.is_dir() && stray(&told).is_none());

        git::manage::remove_worktree(&root, &folder, true).unwrap();
        shows(&mut told, &tab, false);
        shows(&mut told, &tab, true);
        assert_eq!(stray(&told).as_ref(), Some(&gone));
        gone.put_right().unwrap();
        told.cx.executor().advance_clock(2 * LOOK_AGAIN);
        told.cx.run_until_parked();
        assert_eq!(stray(&told).as_ref(), Some(&gone));
        puts_right(&mut told, &gone);
        assert!(stray(&told).is_none());
        drop(tab);
        fs::remove_dir_all(root).unwrap();
        told.end();
    }
}
