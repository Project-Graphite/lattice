use super::manage::entry;
use super::{EVERY, ROW, SourceEvent, SourcePanel};
use crate::git::{self, Status};
use crate::system::REVEAL;
use crate::theme::ink;
use crate::ui::parts::{HubExt, Pressed, quiet, tip};
use crate::ui::scroll::Scrolls;
use crate::ui::{Open, heading, icon, row};
use gpui_kit::assets::IconName;
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::component::{WindowExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::path::PathBuf;
use std::time::Instant;

const RESTS: u32 = 30;
const ALL_SHOWN: usize = 6;
const ROWS: f32 = 8.5;

#[derive(Default)]
pub struct Nearby {
    known: Vec<(PathBuf, Option<Status>)>,
    pub(super) held_back: Option<PathBuf>,
    looked: bool,
    all: bool,
    due: Option<Instant>,
    reading: Option<Task<()>>,
}

fn changes(status: &Status) -> usize {
    status.staged.len() + status.unstaged.len()
}

fn is_quiet(status: &Status) -> bool {
    changes(status) == 0 && status.ahead == 0 && status.behind == 0
}

impl SourcePanel {
    pub fn own(&self) -> Option<&Status> {
        self.status_of(self.own.as_ref()?)
    }

    fn status_of(&self, root: &PathBuf) -> Option<&Status> {
        if self.root.as_ref() == Some(root)
            && let Some(repository) = &self.repository
        {
            return Some(&repository.status);
        }
        self.nearby
            .known
            .iter()
            .find(|(known, _)| known == root)
            .and_then(|(_, status)| status.as_ref())
    }

    pub(super) fn has_looked(&self) -> bool {
        self.nearby.looked
    }

    pub(super) fn read_again(&mut self, root: &PathBuf, cx: &mut Context<Self>) {
        if self.root.as_ref() != Some(root) {
            self.look_again(cx);
        }
        self.refresh(cx);
    }

    pub(super) fn look_again(&mut self, cx: &mut Context<Self>) {
        self.nearby.due = None;
        self.nearby.reading = None;
        self.look_around(cx);
    }

    pub(super) fn look_around(&mut self, cx: &mut Context<Self>) -> bool {
        let waits = self.nearby.due.is_some_and(|due| Instant::now() < due);
        let Some(folder) = self.folder.clone() else {
            return false;
        };
        if waits || self.nearby.reading.is_some() {
            return false;
        }
        let mut folders = self.desk.read(cx).here();
        if !folders.contains(&folder) {
            folders.push(folder.clone());
        }
        let shown = self.root.clone();
        let looking = cx.background_spawn(async move {
            let began = Instant::now();
            let (own, held_back) = (git::root(&folder), git::held_back(&folder));
            let must_go = shown.as_deref().is_some_and(git::guard::is_held_back);
            let known = git::repositories(&folders)
                .into_iter()
                .map(|root| {
                    let status = if shown.as_ref() == Some(&root) {
                        None
                    } else {
                        git::status(&root).ok()
                    };
                    (root, status)
                })
                .collect::<Vec<_>>();
            (own, held_back, must_go, known, began.elapsed())
        });
        let window = self.window;
        self.nearby.reading = Some(cx.spawn(async move |this, cx| {
            let (own, held_back, must_go, known, took) = looking.await;
            window
                .update(cx, |_, window, cx| {
                    this.update(cx, |this, cx| {
                        this.nearby.reading = None;
                        this.nearby.due = Some(Instant::now() + (EVERY * 3).max(took * RESTS));
                        if this.own != own
                            || this.nearby.held_back != held_back
                            || this.nearby.known != known
                            || !this.nearby.looked
                        {
                            this.own = own;
                            this.nearby.held_back = held_back;
                            this.nearby.known = known;
                            this.nearby.looked = true;
                            cx.notify();
                        }
                        let known = &this.nearby.known;
                        let left = known.iter().all(|(at, _)| Some(at) != this.root.as_ref());
                        let changed = known
                            .iter()
                            .find(|(_, status)| status.as_ref().is_some_and(|at| !is_quiet(at)));
                        let first = changed.or(known.first()).map(|(root, _)| root);
                        let first = first.filter(|_| this.nearby.held_back.is_none());
                        let next = this.own.as_ref().or(first).cloned();
                        if must_go || left && next.is_some() && !window.has_active_dialog(cx) {
                            this.show(next, window, cx);
                        }
                    })
                })
                .ok();
        }));
        true
    }

    fn pick_repository(&mut self, root: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if self.root.as_ref() == Some(&root) {
            return;
        }
        if let (Some(left), Some(repository)) = (&self.root, &self.repository)
            && let Some((_, status)) = self.nearby.known.iter_mut().find(|(at, _)| at == left)
        {
            *status = Some(repository.status.clone());
        }
        self.show(Some(root), window, cx);
        cx.notify();
    }

    fn repository_menu(
        &self,
        root: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<PopupMenu> {
        let this = cx.entity();
        let status = self.status_of(&root).cloned().unwrap_or_default();
        let hub = self.hub.clone();
        PopupMenu::build(window, cx, move |menu, _, _| {
            let sync = |label, doing, done, job: fn(&PathBuf, &Status) -> Result<(), String>| {
                let (root, status) = (root.clone(), status.clone());
                entry(&this, label, move |this, _, cx| {
                    let status = status.clone();
                    this.work_at(
                        root.clone(),
                        doing,
                        done,
                        move |root| job(&root, &status),
                        cx,
                    );
                })
            };
            let open = |label, open: Open| {
                let hub = hub.clone();
                entry(&this, label, move |_, _, cx| hub.open(open.clone(), cx))
            };
            let revealed = root.clone();
            menu.min_w(px(200.))
                .item(sync("Fetch", "Fetching", "Fetched", |root, _| {
                    git::fetch(root)
                }))
                .when(status.upstream.is_some(), |menu| {
                    menu.item(sync("Pull", "Pulling", "Pulled", |root, _| git::pull(root)))
                })
                .when(status.ahead > 0, |menu| {
                    menu.item(sync("Push", "Pushing", "Pushed", |root, status| {
                        git::push(root, status)
                    }))
                })
                .separator()
                .item(open("Open as a workspace", Open::Workspace(root.clone())))
                .item(open("Terminal here", Open::Shell(Some(root.clone()))))
                .item(entry(&this, REVEAL, move |_, _, cx| {
                    cx.reveal_path(&revealed)
                }))
        })
    }

    pub(super) fn repositories(&self, cx: &mut Context<Self>) -> Option<Div> {
        let known = &self.nearby.known;
        if known
            .iter()
            .all(|(root, _)| Some(root) == self.own.as_ref())
        {
            return None;
        }
        let ink = ink(cx);
        let mut hidden = 0;
        let shown = known
            .iter()
            .enumerate()
            .filter(|(_, (root, _))| {
                let hides = known.len() > ALL_SHOWN
                    && Some(root) != self.own.as_ref()
                    && Some(root) != self.root.as_ref()
                    && self.status_of(root).is_some_and(is_quiet);
                hidden += usize::from(hides);
                !hides || self.nearby.all
            })
            .map(|(at, (root, _))| self.repository_row(at, root.clone(), cx))
            .collect::<Vec<_>>();
        let count = known.len();
        Some(
            v_flex()
                .flex_shrink_0()
                .pb_2()
                .child(
                    h_flex()
                        .h(ROW)
                        .px_3()
                        .gap_1p5()
                        .child(heading("Repositories", cx))
                        .child(quiet(11.5, count.to_string(), cx)),
                )
                .child(
                    v_flex()
                        .id("repositories")
                        .max_h(ROW * ROWS)
                        .scrolls()
                        .children(shown)
                        .when(hidden > 0, |this| {
                            this.child(
                                row("quiet-repositories", false, cx)
                                    .pressable("Repositories without changes", ink)
                                    .aria_expanded(self.nearby.all)
                                    .h(ROW)
                                    .flex_shrink_0()
                                    .cursor_pointer()
                                    .text_size(px(11.5))
                                    .text_color(ink.muted)
                                    .child(if self.nearby.all {
                                        "Show only changed".to_owned()
                                    } else {
                                        format!("{hidden} more without changes")
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.nearby.all = !this.nearby.all;
                                        cx.notify();
                                    })),
                            )
                        }),
                ),
        )
    }

    fn repository_row(&self, at: usize, root: PathBuf, cx: &mut Context<Self>) -> AnyElement {
        let ink = ink(cx);
        let status = self.status_of(&root);
        let aside = |text: String| quiet(11.5, text, cx);
        let counts = status.map(|status| {
            [("↑", status.ahead as usize), ("↓", status.behind as usize)]
                .into_iter()
                .filter(|(_, count)| *count > 0)
                .map(|(arrow, count)| aside(format!("{arrow}{count}")).flex_shrink_0())
                .collect::<Vec<_>>()
        });
        let changed = status.map(changes).filter(|count| *count > 0);
        let shown = self.root.as_ref() == Some(&root);
        let branch = match status {
            Some(status) => status.branch.as_str(),
            None if shown => "",
            None => "unreadable",
        };
        let (picked, asked) = (root.clone(), root.clone());
        row(("repository", at), shown, cx)
            .pressable(crate::files::name(&root), ink)
            .aria_selected(shown)
            .h(ROW)
            .flex_shrink_0()
            .cursor_pointer()
            .text_size(px(12.5))
            .child(icon(IconName::FolderGit2, 13.).text_color(ink.muted))
            .child(
                div()
                    .flex_shrink_0()
                    .max_w(px(160.))
                    .truncate()
                    .child(crate::files::name(&root)),
            )
            .child(aside(branch.to_owned()).flex_1().min_w_0().truncate())
            .children(counts.into_iter().flatten())
            .children(changed.map(|count| {
                div()
                    .flex_shrink_0()
                    .px_1p5()
                    .rounded_full()
                    .bg(ink.overlay)
                    .text_size(px(11.))
                    .child(count.to_string())
            }))
            .tooltip(tip(root.display().to_string()))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    let menu = this.repository_menu(asked.clone(), window, cx);
                    cx.emit(SourceEvent::Menu(event.position, menu));
                }),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.pick_repository(picked.clone(), window, cx);
            }))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{Settings, State};
    use crate::ui::asker::About;
    use crate::ui::desk::Desk;
    use crate::ui::source::has_moved;
    use crate::ui::{Hub, HubEvent, Open, Paths};
    use crate::unfinished::Place;
    use crate::watch;
    use gpui_kit::component::{Root, WindowExt};
    use gpui_kit::{TestAppContext, VisualTestContext};
    use std::cell::{Cell, RefCell};
    use std::fs;
    use std::path::Path;
    use std::prelude::v1::test;
    use std::rc::Rc;

    #[test]
    fn a_folder_tells_once_that_something_changed_and_always_when_it_cannot_be_watched() {
        let folder = std::env::temp_dir().join(format!("lattice-told-once-{}", std::process::id()));
        fs::create_dir_all(folder.join("inside")).unwrap();
        let watch = watch::folder(&folder);
        std::thread::sleep(EVERY / 25);
        assert!(!watch.has_changed());
        fs::write(folder.join("inside").join("new.md"), "# New").unwrap();
        let started = Instant::now();
        while !watch.has_changed() {
            assert!(started.elapsed() < EVERY);
            std::thread::sleep(EVERY / 100);
        }
        drop(watch);
        fs::remove_dir_all(&folder).unwrap();
        let watch = watch::folder(&folder);
        while !watch.has_changed() {
            assert!(started.elapsed() < EVERY * 2);
        }
        assert!(watch.has_changed());
    }

    #[test]
    fn a_repository_whose_git_folder_is_elsewhere_is_always_looked_at() {
        let folder = std::env::temp_dir().join(format!("lattice-outside-{}", std::process::id()));
        let [inside, outside] = ["inside", "outside"].map(|name| folder.join(name));
        fs::create_dir_all(inside.join(".git")).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join(".git"), "gitdir: ../.git/modules/outside").unwrap();
        for (root, always) in [(inside, false), (outside, true)] {
            let mut watches = Vec::new();
            let folders = [root.clone()];
            assert!(has_moved(Some(&root), &folders, &mut watches));
            assert_eq!(has_moved(Some(&root), &folders, &mut watches), always);
        }
        remove(&folder);
    }

    #[test]
    fn a_linked_worktree_is_looked_at_only_after_a_change() {
        let main = git::tests::repository_with("linked", &[("gate.md", "shut")]);
        let root = main.with_extension("beside");
        let at = root.to_string_lossy();
        git::run(&main, &["worktree", "add", "-q", "-b", "beside", &at]).unwrap();
        let (mut watches, folders) = (Vec::new(), [root.clone()]);
        assert!(has_moved(Some(&root), &folders, &mut watches));
        std::thread::sleep(EVERY / 25);
        assert!(!has_moved(Some(&root), &folders, &mut watches));
        git::run(&main, &["branch", "later"]).unwrap();
        let started = Instant::now();
        while !has_moved(Some(&root), &folders, &mut watches) {
            assert!(started.elapsed() < EVERY);
            std::thread::sleep(EVERY / 100);
        }
        drop(watches);
        for folder in [root, main] {
            remove(&folder);
        }
    }

    fn begin(root: &Path) {
        fs::create_dir_all(root).unwrap();
        let made = git::command(root)
            .args(["init", "-q", "-b", "main"])
            .status();
        assert!(made.unwrap().success());
    }

    fn remove(folder: &Path) {
        let started = Instant::now();
        while fs::remove_dir_all(folder).is_err() {
            assert!(started.elapsed() < EVERY);
            std::thread::sleep(EVERY / 100);
        }
    }

    fn open<'a>(
        folder: &Path,
        cx: &'a mut TestAppContext,
    ) -> (Entity<Desk>, Entity<SourcePanel>, &'a mut VisualTestContext) {
        cx.executor().allow_parking();
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(Default::default(), cx);
        });
        let paths = Paths {
            home: folder.to_owned(),
            beacon: folder.join("beacon"),
            data: folder.to_owned(),
            settings: folder.join("settings.json"),
            state: folder.join("state.json"),
        };
        let settings = Settings {
            strata_url: "none".to_owned(),
            ..Settings::default()
        };
        let mut made = None;
        let (_, window) = cx.add_window_view(|window, cx| {
            let hub = cx.new(|cx| Hub::new(paths, settings, State::default(), false, false, cx));
            let desk = cx.new(|_| Desk::new(hub));
            let panel = cx.new(|cx| SourcePanel::new(desk.clone(), window, cx));
            made = Some((desk, panel.clone()));
            Root::new(panel, window, cx)
        });
        let (desk, panel) = made.unwrap();
        panel.update(window, |panel, cx| panel.set_watching(true, cx));
        desk.update(window, |desk, cx| desk.set_folder(folder.to_owned(), cx));
        window.run_until_parked();
        (desk, panel, window)
    }

    #[gpui_kit::test]
    fn a_repository_that_waits_for_trust_is_let_go_and_asked_about(cx: &mut TestAppContext) {
        let folder = std::env::temp_dir().join(format!("lattice-waits-{}", std::process::id()));
        let inside = folder.join("inside");
        begin(&folder);
        begin(&inside);
        let (desk, panel, window) = open(&folder, cx);
        let shown = |window: &mut VisualTestContext| {
            panel.read_with(window, |panel, _| {
                (panel.root.clone(), panel.nearby.held_back.clone())
            })
        };
        assert_eq!(shown(window), (Some(folder.clone()), None));
        git::run(&folder, &["config", "filter.a.clean", "echo"]).unwrap();
        panel.update(window, |panel, cx| panel.look_again(cx));
        window.run_until_parked();
        assert_eq!(shown(window), (None, Some(folder.clone())));
        window.update(|window, cx| {
            panel.update(cx, |panel, cx| {
                assert!(panel.repositories(cx).is_some());
                panel.pick_repository(inside.clone(), window, cx);
            });
        });
        window.run_until_parked();
        assert_eq!(shown(window).0, Some(inside));
        drop((desk, panel));
        window.update(|window, _| window.remove_window());
        window.run_until_parked();
        remove(&folder);
    }

    #[gpui_kit::test]
    fn a_commit_message_being_written_comes_back_until_it_is_used(cx: &mut TestAppContext) {
        let folder = std::env::temp_dir().join(format!("lattice-typed-{}", std::process::id()));
        begin(&folder);
        let (desk, panel, window) = open(&folder, cx);
        panel.update_in(window, |panel, window, cx| {
            panel
                .message
                .update(cx, |message, cx| message.focus(window, cx));
        });
        window.simulate_input("Oil the hinge");
        window.executor().advance_clock(EVERY);
        window.run_until_parked();
        let kept = fs::read(folder.join("state.json")).unwrap();
        let kept: State = serde_json::from_slice(&kept).unwrap();
        assert_eq!(kept.commit_messages[&folder], "Oil the hinge");
        let again =
            window.update(|window, cx| cx.new(|cx| SourcePanel::new(desk.clone(), window, cx)));
        again.read_with(window, |panel, cx| {
            assert_eq!(panel.message.read(cx).value(), "Oil the hinge");
        });
        panel.update_in(window, |panel, window, cx| {
            let done = ("Committing", "Committed");
            let message = "Oil the hinge".to_owned();
            panel.record(folder.clone(), message, done, |_, _| Ok(()), window, cx);
        });
        window.run_until_parked();
        desk.read_with(window, |desk, cx| {
            assert!(desk.hub.read(cx).state.commit_messages.is_empty());
        });
        drop((desk, panel, again));
        window.update(|window, _| window.remove_window());
        window.run_until_parked();
        remove(&folder);
    }

    #[gpui_kit::test]
    fn what_was_written_for_a_pull_request_waits_for_its_branch(cx: &mut TestAppContext) {
        let folder = git::tests::repository_with("pull-kept", &[("gate.rs", "hinge\n")]);
        let (desk, panel, window) = open(&folder, cx);
        let hub = desk.read_with(window, |desk, _| desk.hub.clone());
        let branch = |name: &str, window: &mut VisualTestContext| {
            let started = Instant::now();
            while !panel.read_with(window, |panel, _| {
                let repository = panel.repository.as_ref();
                repository.is_some_and(|repository| repository.status.branch == name)
            }) {
                panel.update(window, |panel, cx| panel.look_again(cx));
                window.executor().advance_clock(EVERY);
                window.run_until_parked();
                assert!(started.elapsed() < std::time::Duration::from_secs(20));
            }
        };
        let kept = |name: &str, window: &mut VisualTestContext| {
            let (root, branch) = (folder.clone(), name.to_owned());
            hub.read_with(window, |hub, _| {
                let title = Place::PullTitle {
                    root: root.clone(),
                    branch: branch.clone(),
                };
                let body = Place::PullBody { root, branch };
                [title, body].map(|place| hub.unfinished(&place).map(str::to_owned))
            })
        };
        let begins = |window: &mut VisualTestContext| {
            panel.update_in(window, |panel, window, cx| panel.new_pull(window, cx));
            window.run_until_parked();
        };
        branch("main", window);
        begins(window);
        assert_eq!(kept("main", window), [None, None]);
        window.simulate_input("Mend");
        window.simulate_keystrokes("tab");
        window.simulate_input("Oil the hinge");
        window.run_until_parked();
        let written = kept("main", window);
        assert!(written[0].as_ref().unwrap().contains("Mend"));
        assert_eq!(written[1].as_deref(), Some("Oil the hinge"));
        window.update(|window, cx| window.close_dialog(cx));
        window.run_until_parked();
        assert_eq!(kept("main", window), written);

        let failed = Rc::new(Cell::new(0));
        let heard = failed.clone();
        let hearing = window.update(|_, cx| {
            cx.subscribe(&hub, move |_, event, _| {
                if let HubEvent::Said(_, true) = event {
                    heard.set(heard.get() + 1);
                }
            })
        });
        begins(window);
        window.simulate_keystrokes("enter");
        let started = Instant::now();
        while failed.get() == 0 {
            window.run_until_parked();
            assert!(started.elapsed() < std::time::Duration::from_secs(20));
        }
        assert_eq!(kept("main", window), written);

        git::run(&folder, &["switch", "-q", "-c", "fence"]).unwrap();
        branch("fence", window);
        begins(window);
        window.simulate_input("Fence");
        window.run_until_parked();
        let [title, body] = kept("fence", window);
        assert!(!title.unwrap().contains("Mend") && body.is_none());
        assert_eq!(kept("main", window), written);
        drop((desk, panel, hub, hearing));
        window.update(|window, _| window.remove_window());
        window.run_until_parked();
        remove(&folder);
    }

    #[gpui_kit::test]
    fn a_used_commit_message_never_comes_back_from_another_panel(cx: &mut TestAppContext) {
        let folder = std::env::temp_dir().join(format!("lattice-follows-{}", std::process::id()));
        let [first, second] = ["first", "second"].map(|name| folder.join(name));
        for root in [&first, &second] {
            begin(root);
        }
        let (desk, panel, window) = open(&folder, cx);
        let again =
            window.update(|window, cx| cx.new(|cx| SourcePanel::new(desk.clone(), window, cx)));
        window.update(|window, cx| {
            window.activate_window();
            for panel in [&panel, &again] {
                panel.update(cx, |panel, cx| {
                    panel.pick_repository(first.clone(), window, cx)
                });
            }
        });
        window.run_until_parked();
        let types = |text: &str, window: &mut VisualTestContext| {
            panel.update_in(window, |panel, window, cx| {
                let message = panel.message.clone();
                message.update(cx, |message, cx| message.focus(window, cx));
            });
            window.simulate_input(text);
            window.run_until_parked();
        };
        let shown = |panel: &Entity<SourcePanel>, window: &mut VisualTestContext| {
            panel.read_with(window, |panel, cx| {
                panel.message.read(cx).value().to_string()
            })
        };
        types("Oil", window);
        assert_eq!(shown(&again, window), "Oil");
        again.update_in(window, |again, window, cx| {
            let message = again.message.clone();
            message.update(cx, |message, cx| message.focus(window, cx));
        });
        window.run_until_parked();
        for (committed, kept) in [(false, Some("Oil the hinge")), (true, None)] {
            panel.update_in(window, |panel, window, cx| {
                if committed {
                    let done = ("Committing", "Committed");
                    let message = "Oil the hinge".to_owned();
                    panel.record(first.clone(), message, done, |_, _| Ok(()), window, cx);
                } else {
                    let message = panel.message.clone();
                    message.update(cx, |message, cx| {
                        message.set_value("Oil the hinge", window, cx);
                    });
                    panel.keep_message(cx);
                }
            });
            window.run_until_parked();
            assert_eq!(shown(&again, window), "Oil");
            desk.read_with(window, |desk, cx| {
                let messages = &desk.hub.read(cx).state.commit_messages;
                assert_eq!(messages.get(&first).map(String::as_str), kept);
            });
        }
        again.update_in(window, |again, window, cx| {
            again.pick_repository(second.clone(), window, cx);
        });
        window.run_until_parked();
        desk.read_with(window, |desk, cx| {
            assert!(desk.hub.read(cx).state.commit_messages.is_empty());
        });
        drop((desk, panel, again));
        window.update(|window, _| window.remove_window());
        window.run_until_parked();
        remove(&folder);
    }

    #[gpui_kit::test]
    fn a_commit_message_is_used_up_when_the_window_closes_during_the_commit(
        cx: &mut TestAppContext,
    ) {
        let folder = std::env::temp_dir().join(format!("lattice-closes-{}", std::process::id()));
        begin(&folder);
        let (desk, panel, window) = open(&folder, cx);
        panel.update_in(window, |panel, window, cx| {
            let message = panel.message.clone();
            message.update(cx, |message, cx| {
                message.set_value("Oil the hinge", window, cx)
            });
            panel.keep_message(cx);
            let done = ("Committing", "Committed");
            let message = "Oil the hinge".to_owned();
            panel.record(folder.clone(), message, done, |_, _| Ok(()), window, cx);
            assert!(!desk.read(cx).hub.read(cx).state.commit_messages.is_empty());
            window.remove_window();
        });
        drop(panel);
        window.run_until_parked();
        desk.read_with(window, |desk, cx| {
            assert!(desk.hub.read(cx).state.commit_messages.is_empty());
        });
        drop(desk);
        window.cx.update(|_| {});
        window.run_until_parked();
        remove(&folder);
    }

    #[gpui_kit::test]
    fn a_commit_takes_only_its_own_message_and_a_git_problem_is_told(cx: &mut TestAppContext) {
        let folder = std::env::temp_dir().join(format!("lattice-newer-{}", std::process::id()));
        let [first, second] = ["first", "second"].map(|name| folder.join(name));
        for root in [&first, &second] {
            begin(root);
        }
        fs::write(first.join("plums.md"), "ripe").unwrap();
        let (desk, panel, window) = open(&folder, cx);
        for (typed, left) in [("plums", ""), ("plums and pears", "plums and pears")] {
            panel.update_in(window, |panel, window, cx| {
                let committed = ("Committing", "Committed");
                let root = first.clone();
                panel.record(
                    root,
                    "plums".to_owned(),
                    committed,
                    |_, _| Ok(()),
                    window,
                    cx,
                );
                let message = panel.message.clone();
                message.update(cx, |message, cx| message.set_value(typed, window, cx));
                panel.pick_repository(second.clone(), window, cx);
            });
            window.run_until_parked();
            panel.update_in(window, |panel, window, cx| {
                panel.pick_repository(first.clone(), window, cx);
                assert_eq!(panel.message.read(cx).value(), left);
            });
            window.run_until_parked();
        }
        let head = first.join(".git").join("HEAD");
        let held = fs::read(&head).unwrap();
        for breaks in [true, false] {
            if breaks {
                fs::remove_file(&head).unwrap();
            } else {
                fs::write(&head, &held).unwrap();
            }
            panel.update(window, |panel, cx| panel.refresh(cx));
            window.run_until_parked();
            panel.read_with(window, |panel, _| {
                assert!(panel.repository.is_some());
                assert_eq!(panel.problem.is_some(), breaks);
            });
        }
        drop((desk, panel));
        window.update(|window, _| window.remove_window());
        window.run_until_parked();
        remove(&folder);
    }

    #[gpui_kit::test]
    fn a_review_says_what_to_compare(cx: &mut TestAppContext) {
        let folder = git::tests::repository_with("reviews", &[("gate.md", "shut")]);
        git::run(&folder, &["switch", "-q", "-c", "paint"]).unwrap();
        let (desk, panel, window) = open(&folder, cx);
        let asked = Rc::<RefCell<Vec<About>>>::default();
        let hub = desk.read_with(window, |desk, _| desk.hub.clone());
        let heard = window.update(|_, cx| {
            let asked = asked.clone();
            cx.subscribe(&hub, move |_, event, _| {
                if let HubEvent::Open(Open::About(about)) = event {
                    asked.borrow_mut().push(about.clone());
                }
            })
        });
        panel.update_in(window, |panel, window, cx| {
            let commit = panel.repository.as_ref().unwrap().commits[0].clone();
            panel.review_changes(cx);
            panel.review_commit(&commit, cx);
            panel.review_branch(window, cx);
        });
        window.run_until_parked();
        window.simulate_keystrokes("enter");
        window.run_until_parked();
        git::run(&folder, &["switch", "-q", "--detach"]).unwrap();
        panel.update(window, |panel, cx| panel.refresh(cx));
        window.run_until_parked();
        panel.update_in(window, |panel, window, cx| panel.review_branch(window, cx));
        window.run_until_parked();
        window.simulate_keystrokes("enter");
        window.run_until_parked();
        let hash = git::run(&folder, &["rev-parse", "--short", "HEAD"]).unwrap();
        let hash = hash.trim();
        let asked = asked.take();
        assert_eq!(asked.len(), 4);
        for (about, (label, compared)) in asked.iter().zip([
            (
                "Uncommitted changes".to_owned(),
                "`git diff HEAD`".to_owned(),
            ),
            (
                format!("Commit {hash}"),
                format!("`git show --first-parent {hash}`"),
            ),
            (
                "paint against main".to_owned(),
                "`git diff main...paint`".to_owned(),
            ),
            (
                "HEAD against main".to_owned(),
                "`git diff main...HEAD`".to_owned(),
            ),
        ]) {
            assert_eq!(about.label, label);
            assert!(about.text.contains(&compared), "{}", about.text);
            assert!(about.request.starts_with("Review this."));
            assert_eq!(about.folder.as_ref(), Some(&folder));
        }
        drop((desk, panel, hub, heard));
        window.update(|window, _| window.remove_window());
        window.run_until_parked();
        remove(&folder);
    }

    #[gpui_kit::test]
    fn a_hidden_panel_counts_the_changes_and_reads_the_rest_when_shown(cx: &mut TestAppContext) {
        let folder = git::tests::repository_with("hidden", &[("gate.md", "shut")]);
        fs::write(folder.join(".git/info/exclude"), "*\n!new.md").unwrap();
        let (desk, panel, window) = open(&folder, cx);
        panel.update(window, |panel, cx| panel.set_watching(false, cx));
        let look = |is_hidden: bool, window: &mut VisualTestContext| {
            panel.update(window, |panel, cx| {
                panel.hide(is_hidden, cx);
                if is_hidden {
                    panel.refresh(cx);
                }
            });
            window.run_until_parked();
            panel.read_with(window, |panel, _| {
                (
                    panel.own().map(changes),
                    panel.repository.as_ref().map(|known| known.commits.len()),
                )
            })
        };
        assert_eq!(look(false, window), (Some(0), Some(1)));
        git::run(&folder, &["commit", "-q", "--allow-empty", "-m", "second"]).unwrap();
        fs::write(folder.join("new.md"), "# New").unwrap();
        assert_eq!(look(true, window), (Some(1), Some(1)));
        assert_eq!(look(false, window), (Some(1), Some(2)));
        drop((desk, panel));
        window.update(|window, _| window.remove_window());
        window.run_until_parked();
        remove(&folder);
    }

    #[gpui_kit::test]
    fn each_repository_in_a_folder_keeps_its_own_changes_and_message(cx: &mut TestAppContext) {
        let folder = std::env::temp_dir().join(format!("lattice-nearby-{}", std::process::id()));
        let [first, second] = ["first", "second"].map(|name| folder.join(name));
        for root in [&first, &second] {
            begin(root);
        }
        fs::write(second.join("new.md"), "# New").unwrap();
        let (desk, panel, window) = open(&folder, cx);

        window.update(|window, cx| {
            panel.update(cx, |panel, cx| {
                assert_eq!(panel.root.as_ref(), Some(&second));
                assert!(panel.own().is_none());
                assert_eq!(panel.status_of(&first).map(changes), Some(0));
                assert_eq!(panel.status_of(&second).map(changes), Some(1));
                assert!(panel.repositories(cx).is_some());
                let message = panel.message.clone();
                message.update(cx, |message, cx| message.set_value("half", window, cx));
                panel.pick_repository(first.clone(), window, cx);
                assert_eq!(message.read(cx).value(), "");
            });
        });
        window.run_until_parked();
        window.update(|window, cx| {
            panel.update(cx, |panel, cx| {
                assert!(panel.repository.is_some());
                assert_eq!(panel.status_of(&first).map(changes), Some(0));
                assert_eq!(panel.status_of(&second).map(changes), Some(1));
                panel.pick_repository(second.clone(), window, cx);
                assert_eq!(panel.message.read(cx).value(), "half");
            });
        });

        remove(&second);
        panel.update(window, |panel, cx| panel.look_again(cx));
        window.run_until_parked();
        panel.update(window, |panel, _| {
            assert_eq!(panel.root.as_ref(), Some(&first));
        });
        desk.update(window, |desk, cx| desk.set_folder(first.clone(), cx));
        window.run_until_parked();
        panel.update(window, |panel, cx| {
            assert_eq!(panel.own().map(changes), Some(0));
            assert!(panel.repositories(cx).is_none());
            panel.set_watching(false, cx);
        });
        drop((desk, panel));
        window.update(|window, _| window.remove_window());
        window.run_until_parked();
        remove(&folder);
    }
}
