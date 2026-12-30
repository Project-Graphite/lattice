use super::spaces::tests::{Rig, shut};
use super::*;
use crate::bookmarks::Bookmarks;
use crate::bookmarks::sources::{Source, read};
use crate::settings::{BookmarkBar, State};
use crate::ui::bring_in::{BringIn, show};
use crate::ui::web_state::{Browsing, browsing, read_marks};
use gpui_kit::base::test_support::snapshots;
use gpui_kit::{Role, TestAppContext, VisualTestContext};
use serde_json::json;
use std::prelude::v1::test;
use std::time::{Duration, Instant};

const BAR: &str = "bookmark-bar";

struct Bench {
    rig: Rig,
    workspace: Entity<Workspace>,
    browsing: Entity<Browsing>,
    window: VisualTestContext,
}

fn wait(window: &mut VisualTestContext, mut is_done: impl FnMut(&mut VisualTestContext) -> bool) {
    let started = Instant::now();
    loop {
        window.run_until_parked();
        if is_done(window) {
            return;
        }
        assert!(started.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn address(at: &str) -> Option<String> {
    Some(format!("https://{at}.test/"))
}

fn seeded(all: &mut Bookmarks) {
    all.add(None, "Docs", address("docs"));
    let work = all.add(None, "Work", None);
    all.add(Some(work), "Mail", address("mail"));
    let inner = all.add(Some(work), "Inner", None);
    all.add(Some(inner), "Wiki", address("wiki"));
    all.add(None, "Last", address("last"));
}

impl Bench {
    fn new(name: &str, private: bool, cx: &mut TestAppContext) -> Self {
        let rig = Rig::new(name, cx);
        let (workspace, mut window) = rig.open(State::default(), cx);
        let browsing = workspace.update_in(&mut window, |this, window, cx| {
            let open = Open::Tab {
                url: web::START.to_owned(),
                private,
            };
            this.open(open, window, cx);
            browsing(&this.hub, cx)
        });
        let loaded = browsing.clone();
        wait(&mut window, |window| {
            loaded.read_with(window, |browsing, _| browsing.marks.is_loaded)
        });
        Self {
            rig,
            workspace,
            browsing,
            window,
        }
    }

    fn seed(&mut self, change: impl FnOnce(&mut Bookmarks)) {
        self.browsing.update(&mut self.window, |browsing, cx| {
            browsing.change_marks(change, cx);
        });
        self.window.run_until_parked();
    }

    fn shows_bar(&mut self) -> bool {
        self.window.run_until_parked();
        self.window.update(|window, cx| window.draw(cx).clear(cx));
        self.window.debug_bounds(BAR).is_some()
    }

    fn spots(&mut self) -> Vec<(Role, String, Bounds<Pixels>)> {
        self.window.run_until_parked();
        self.window.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.draw(cx).clear(cx);
            snapshots(window)
                .iter()
                .filter_map(|spot| Some((spot.role()?, spot.label()?.to_owned(), spot.bounds())))
                .collect()
        })
    }

    #[track_caller]
    fn spot(&mut self, label: &str) -> Bounds<Pixels> {
        let spots = self.spots();
        let found = spots.iter().rfind(|(_, name, _)| name == label);
        let found = found.map(|(.., bounds)| *bounds);
        let called = label.to_owned().leak();
        let Some(bounds) = found.or_else(|| self.window.debug_bounds(called)) else {
            let names = spots.iter().map(|(_, name, _)| name).collect::<Vec<_>>();
            panic!("{label} is not in {names:?}");
        };
        bounds
    }

    fn rows(&mut self) -> Vec<String> {
        let mut rows = self.spots();
        rows.retain(|(role, ..)| *role == Role::MenuItem);
        rows.sort_by_key(|(.., bounds)| bounds.top());
        rows.into_iter().map(|(_, name, _)| name).collect()
    }

    #[track_caller]
    fn press(&mut self, label: &str, button: MouseButton, modifiers: Modifiers) {
        let at = self.spot(label).center();
        self.window.simulate_mouse_move(at, None, modifiers);
        self.window.run_until_parked();
        self.window.simulate_mouse_down(at, button, modifiers);
        self.window.simulate_mouse_up(at, button, modifiers);
        self.window.run_until_parked();
    }

    #[track_caller]
    fn click(&mut self, label: &str) {
        self.press(label, MouseButton::Left, Modifiers::none());
    }

    #[track_caller]
    fn answer(&mut self, label: &str) {
        let spots = self.spots();
        let mut buttons = spots.iter().filter(|(role, ..)| *role == Role::Button);
        let button = buttons.find(|(_, name, _)| name == label).unwrap();
        self.window
            .simulate_click(button.2.center(), Modifiers::none());
        self.window.run_until_parked();
    }

    fn pages(&mut self) -> Vec<(String, bool)> {
        self.workspace.read_with(&self.window, |this, cx| {
            let tabs = this.tabs.iter();
            tabs.filter_map(|tab| match &tab.view {
                View::Web(view) => Some((view.read(cx).url.clone(), view.read(cx).private)),
                _ => None,
            })
            .collect()
        })
    }

    fn bar_names(&mut self) -> Vec<String> {
        self.browsing.read_with(&self.window, |browsing, _| {
            let row = browsing.marks.all.children(None);
            row.map(|entry| entry.name.clone()).collect()
        })
    }

    fn done(mut self) {
        wait(&mut self.window, |window| {
            self.browsing
                .read_with(window, |browsing, _| !browsing.marks.is_busy())
        });
        drop((self.workspace, self.browsing));
        shut(&mut self.window);
        self.rig.remove();
    }
}

#[gpui_kit::test]
fn the_bar_shows_once_there_are_bookmarks_and_by_choice(cx: &mut TestAppContext) {
    let mut bench = Bench::new("marks-bar", false, cx);
    assert!(!bench.shows_bar());
    bench.window.simulate_keystrokes("ctrl-alt-d");
    assert!(bench.shows_bar());
    bench.spot("Bring in bookmarks…");
    bench.window.simulate_keystrokes("ctrl-alt-d");
    assert!(!bench.shows_bar());
    let hub = bench
        .workspace
        .read_with(&bench.window, |this, _| this.hub.clone());
    hub.update(&mut bench.window, |hub, cx| {
        hub.change_settings(|settings| settings.bookmark_bar = None, cx);
    });
    bench.seed(seeded);
    assert!(bench.shows_bar());
    hub.update(&mut bench.window, |hub, cx| {
        let only = Some(BookmarkBar::StartPage);
        hub.change_settings(|settings| settings.bookmark_bar = only, cx);
    });
    drop(hub);
    assert!(bench.shows_bar());
    bench.click("Docs");
    assert_eq!(bench.pages(), [("https://docs.test/".to_owned(), false)]);
    assert!(!bench.shows_bar());
    bench.done();
}

#[gpui_kit::test]
fn a_bookmark_opens_here_or_behind_and_folders_open_as_menus(cx: &mut TestAppContext) {
    let mut bench = Bench::new("marks-open", false, cx);
    bench.seed(seeded);
    let control = Modifiers::control();
    bench.press("Docs", MouseButton::Middle, Modifiers::none());
    bench.press("Last", MouseButton::Left, control);
    let mut wanted = vec![
        (web::START.to_owned(), false),
        ("https://docs.test/".to_owned(), false),
        ("https://last.test/".to_owned(), false),
    ];
    let mut pages = bench.pages();
    pages.sort();
    assert_eq!(pages, wanted);
    bench.click("Work");
    assert_eq!(
        bench.rows(),
        ["Mail", "Inner", "Open all (1)", "Edit folder…"]
    );
    bench.click("Work");
    assert!(bench.rows().is_empty());
    bench.click("Work");
    bench.press("Mail", MouseButton::Middle, Modifiers::none());
    wanted.push(("https://mail.test/".to_owned(), false));
    let mut pages = bench.pages();
    pages.sort();
    assert_eq!(pages, wanted);
    bench.click("Inner");
    bench.click("Wiki");
    assert!(bench.rows().is_empty());
    assert!(
        bench
            .pages()
            .contains(&("https://wiki.test/".to_owned(), false))
    );
    assert_eq!(bench.pages().len(), 4);
    bench.done();
}

#[gpui_kit::test]
fn the_keyboard_opens_moves_and_offers(cx: &mut TestAppContext) {
    let mut bench = Bench::new("marks-keys", false, cx);
    bench.seed(seeded);
    bench.spot("Docs");
    bench
        .workspace
        .update_in(&mut bench.window, |this, window, cx| {
            if let Some(View::Web(view)) = this.active_view() {
                view.update(cx, |view, cx| view.release(cx));
            }
            window.blur(cx);
        });
    for _ in 0..200 {
        bench.window.update(|window, cx| {
            window.focus_next(cx);
            window.draw(cx).clear(cx);
        });
        bench.window.simulate_keystrokes("ctrl-shift-right");
        if bench.bar_names()[0] != "Docs" {
            break;
        }
    }
    assert_eq!(bench.bar_names(), ["Work", "Docs", "Last"]);
    bench.window.simulate_keystrokes("shift-f10");
    let rows = bench.rows();
    assert!(rows.contains(&"Rename…".to_owned()), "{rows:?}");
    bench.done();
}

#[gpui_kit::test]
fn shortcuts_work_after_every_menu_of_the_bar(cx: &mut TestAppContext) {
    let mut bench = Bench::new("marks-focus", false, cx);
    bench.seed(|all| {
        seeded(all);
        for at in 0..60 {
            all.add(None, &format!("Page {at}"), address(&at.to_string()));
        }
    });
    for menu in ["Work", "More bookmarks"] {
        for closes in ["escape", "ctrl-alt-d"] {
            bench.click(menu);
            assert!(!bench.rows().is_empty());
            bench.window.simulate_keystrokes(closes);
            assert!(bench.rows().is_empty());
            let was_shown = bench.shows_bar();
            assert_eq!(was_shown, closes == "escape");
            bench.window.simulate_keystrokes("ctrl-alt-d");
            assert_ne!(bench.shows_bar(), was_shown, "{menu} {closes}");
            if was_shown {
                bench.window.simulate_keystrokes("ctrl-alt-d");
            }
        }
    }
    bench.done();
}

#[gpui_kit::test]
fn the_right_button_offers_what_a_link_offers_and_the_changes(cx: &mut TestAppContext) {
    let mut bench = Bench::new("marks-menu", false, cx);
    bench.seed(seeded);
    bench.press("Docs", MouseButton::Right, Modifiers::none());
    let rows = bench.rows();
    for wanted in [
        "Open in a new tab",
        "Open in the background",
        "Open in a new window",
        "Open in a private tab",
        "Open in another browser",
        "Copy link",
        "Rename…",
        "Edit…",
        "Remove",
    ] {
        assert!(rows.contains(&wanted.to_owned()), "{wanted}: {rows:?}");
    }
    bench.click("Remove");
    assert_eq!(bench.bar_names(), ["Work", "Last"]);
    bench.press("Work", MouseButton::Right, Modifiers::none());
    assert_eq!(
        bench.rows(),
        [
            "Open all (1)",
            "Rename…",
            "Edit…",
            "New folder inside…",
            "Remove"
        ]
    );
    bench.click("Remove");
    assert_eq!(bench.bar_names(), ["Work", "Last"]);
    bench.answer("Remove");
    assert_eq!(bench.bar_names(), ["Last"]);
    bench.done();
}

#[gpui_kit::test]
fn a_private_tab_uses_the_bar_and_keeps_nothing(cx: &mut TestAppContext) {
    let mut bench = Bench::new("marks-private", true, cx);
    bench.seed(seeded);
    let before = bench
        .browsing
        .read_with(&bench.window, |browsing, _| browsing.marks.all.clone());
    bench.press("Docs", MouseButton::Right, Modifiers::none());
    let rows = bench.rows();
    assert!(!rows.contains(&"Open in another browser".to_owned()));
    assert!(!rows.contains(&"Open in a private tab".to_owned()));
    bench.window.simulate_keystrokes("escape");
    bench.press("Last", MouseButton::Middle, Modifiers::none());
    bench.click("Docs");
    let mut pages = bench.pages();
    pages.sort();
    assert_eq!(
        pages,
        [
            ("https://docs.test/".to_owned(), true),
            ("https://last.test/".to_owned(), true)
        ]
    );
    bench.workspace.read_with(&bench.window, |this, cx| {
        let mut tabs = this.tabs.iter();
        assert!(tabs.all(|tab| tab.view.saved(cx).is_none()));
    });
    bench.browsing.read_with(&bench.window, |browsing, _| {
        assert!(browsing.visits.is_empty());
        assert_eq!(browsing.marks.all, before);
    });
    bench.done();
}

#[gpui_kit::test]
fn a_folder_opens_all_its_pages_and_asks_when_there_are_many(cx: &mut TestAppContext) {
    let mut bench = Bench::new("marks-all", false, cx);
    bench.seed(|all| {
        for (name, count) in [("Few", 3), ("Many", 24)] {
            let folder = all.add(None, name, None);
            for at in 0..count {
                all.add(
                    Some(folder),
                    &format!("{name} {at}"),
                    address(&format!("{name}{at}")),
                );
            }
        }
    });
    bench.click("Few");
    bench.click("Open all (3)");
    let pages = bench.pages();
    let opened = pages[1..].iter().map(|(url, _)| url.as_str());
    assert_eq!(
        opened.collect::<Vec<_>>(),
        [
            "https://Few0.test/",
            "https://Few1.test/",
            "https://Few2.test/"
        ]
    );
    bench.click("Many");
    bench.click("Open all (24)");
    assert_eq!(bench.pages().len(), 4);
    bench.window.simulate_keystrokes("escape");
    assert_eq!(bench.pages().len(), 4);
    bench.press("Many", MouseButton::Middle, Modifiers::none());
    bench.answer("Open");
    assert_eq!(bench.pages().len(), 28);
    bench.done();
}

#[gpui_kit::test]
fn thousands_of_bookmarks_and_deep_folders_fit_in_menus(cx: &mut TestAppContext) {
    let mut bench = Bench::new("marks-deep", false, cx);
    bench.seed(|all| {
        let mut parent = None;
        for depth in 0..40 {
            parent = Some(all.add(parent, &format!("Level {depth}"), None));
        }
        let wide = all.add(None, "Wide", None);
        for at in 0..3_000 {
            all.add(Some(wide), &format!("Page {at}"), address(&at.to_string()));
        }
        for at in 0..2_000 {
            all.add(
                None,
                &format!("{at} {}", "very long name ".repeat(40)),
                address("long"),
            );
        }
    });
    bench.click("Wide");
    let rows = bench.rows();
    assert_eq!((rows.len(), rows[0].as_str()), (32, "1 to 100"));
    bench.click("1 to 100");
    bench.spot("Page 0");
    bench.window.simulate_keystrokes("escape escape");
    bench.click("Level 0");
    for depth in 1..5 {
        bench.click(&format!("Level {depth}"));
    }
    bench.click("Level 5…");
    bench.spot("Level 6");
    bench.window.simulate_keystrokes("escape");
    bench.click("More bookmarks");
    assert!(bench.rows()[0].starts_with("1 to "));
    bench.done();
}

#[gpui_kit::test]
fn the_star_saves_the_page_and_changes_it(cx: &mut TestAppContext) {
    let mut bench = Bench::new("marks-star", false, cx);
    bench.window.simulate_keystrokes("ctrl-d");
    assert!(bench.bar_names().is_empty());
    bench.seed(|all| {
        all.add(None, "Work", None);
    });
    bench
        .workspace
        .update_in(&mut bench.window, |this, window, cx| {
            let Some(View::Web(view)) = this.active_view() else {
                panic!("no web tab is open");
            };
            view.update(cx, |view, cx| {
                view.go("https://new.test/".to_owned(), window, cx);
            });
        });
    bench.click("Bookmark the page");
    assert_eq!(bench.bar_names(), ["Work"]);
    bench.window.simulate_keystrokes("ctrl-a N e w s enter");
    assert_eq!(bench.bar_names(), ["Work", "News"]);
    bench.click("Edit bookmark");
    bench.click("Remove");
    assert_eq!(bench.bar_names(), ["Work"]);
    bench.window.simulate_keystrokes("ctrl-d escape");
    assert_eq!(bench.bar_names(), ["Work"]);
    bench.done();
}

#[gpui_kit::test]
fn a_bookmark_is_dragged_along_the_bar_and_into_a_folder(cx: &mut TestAppContext) {
    let mut bench = Bench::new("marks-drag", false, cx);
    bench.seed(seeded);
    let drag = |bench: &mut Bench, from: &str, to: Point<Pixels>| {
        let left = MouseButton::Left;
        let from = bench.spot(from).center();
        let window = &mut bench.window;
        window.simulate_mouse_down(from, left, Modifiers::none());
        for at in [from + point(px(6.), px(0.)), to - point(px(1.), px(0.)), to] {
            window.simulate_mouse_move(at, left, Modifiers::none());
            window.run_until_parked();
        }
        window.simulate_mouse_up(to, left, Modifiers::none());
        window.run_until_parked();
    };
    let last = bench.spot("Last");
    drag(&mut bench, "Docs", last.center() + point(px(8.), px(0.)));
    assert_eq!(bench.bar_names(), ["Work", "Last", "Docs"]);
    let work = bench.spot("Work").center();
    drag(&mut bench, "Last", work);
    assert_eq!(bench.bar_names(), ["Work", "Docs"]);
    bench.click("Work");
    assert_eq!(bench.rows()[..3], ["Mail", "Inner", "Last"]);
    bench.window.simulate_keystrokes("escape");
    let docs = bench.spot("Docs");
    drag(&mut bench, "Work", docs.center() + point(px(8.), px(0.)));
    assert_eq!(bench.bar_names(), ["Docs", "Work"]);
    assert!(bench.rows().is_empty());
    bench.done();
}

#[gpui_kit::test]
fn a_browser_is_chosen_counted_brought_in_and_undone(cx: &mut TestAppContext) {
    let mut bench = Bench::new("marks-import", false, cx);
    let folder = bench.rig.at("profile");
    std::fs::create_dir_all(&folder).unwrap();
    let marks = json!({"roots": {"bookmark_bar": {"children": [
        {"type": "url", "guid": "a", "name": "Docs", "url": "https://docs.test/"},
        {"type": "folder", "guid": "b", "name": "Work", "children": [
            {"type": "url", "guid": "c", "name": "Mail", "url": "https://mail.test/"},
            {"type": "url", "guid": "d", "name": "Script", "url": "javascript:alert(1)"}]}]}}});
    std::fs::write(folder.join("Bookmarks"), marks.to_string()).unwrap();
    let source = Source {
        browser: "Kite".to_owned(),
        profile: "Work".to_owned(),
        program: folder.join("kite.exe"),
        folder: folder.clone(),
    };
    let browsing = bench.browsing.clone();
    bench.window.update(|window, cx| {
        let found = source.clone();
        let view = cx.new(|cx| BringIn::new(browsing, move || vec![found], window, cx));
        show(view, window, cx);
    });
    wait(&mut bench.window, |window| {
        window.update(|window, cx| window.draw(cx).clear(cx));
        window.debug_bounds("Kite, Work").is_some()
    });
    bench.window.simulate_keystrokes("enter");
    bench.window.simulate_event(KeyUpEvent {
        keystroke: Keystroke::parse("enter").unwrap(),
    });
    assert!(bench.bar_names().is_empty());
    let reading = read(&folder, &bench.rig.paths.data).unwrap();
    assert_eq!((reading.pages(), reading.left_out), (2, 1));
    let started = Instant::now();
    while bench.bar_names().is_empty() {
        assert!(started.elapsed() < Duration::from_secs(20));
        std::thread::sleep(Duration::from_millis(20));
        bench.window.run_until_parked();
        bench.click("Bring in");
    }
    assert_eq!(bench.bar_names(), ["Docs", "Work"]);
    let browsing = bench.browsing.clone();
    assert!(browsing.read_with(&bench.window, |browsing, _| {
        let found = browsing.suggest("mail");
        found.len() == 1 && found[0].bookmark
    }));
    bench.click("Undo");
    assert!(bench.bar_names().is_empty());
    assert!(!browsing.read_with(&bench.window, |browsing, _| browsing.marks.can_take_back()));
    drop(browsing);
    bench.done();
}

#[gpui_kit::test]
fn a_damaged_file_is_put_aside_and_what_is_saved_comes_back(cx: &mut TestAppContext) {
    let mut bench = Bench::new("marks-saved", false, cx);
    bench.seed(seeded);
    let data = bench.rig.paths.data.clone();
    let file = data.join("bookmarks.json");
    wait(&mut bench.window, |window| {
        bench
            .browsing
            .read_with(window, |browsing, _| !browsing.marks.is_busy())
    });
    let saved = crate::bookmarks::load(&file).unwrap();
    bench.browsing.read_with(&bench.window, |browsing, _| {
        assert_eq!(saved, browsing.marks.all);
    });
    std::fs::write(&file, "{ broken").unwrap();
    let kept = read_marks(&data);
    assert!(
        kept.problem()
            .is_some_and(|said| said.contains("bookmarks.json.bad"))
    );
    assert_eq!(
        std::fs::read_to_string(data.join("bookmarks.json.bad")).unwrap(),
        "{ broken"
    );
    assert!(!file.exists());
    bench.done();
}

#[gpui_kit::test]
fn bookmarks_that_could_not_be_read_are_never_written_over(cx: &mut TestAppContext) {
    let rig = Rig::new("marks-unread", cx);
    let data = rig.paths.data.clone();
    let file = data.join("bookmarks.json");
    std::fs::create_dir_all(&file).unwrap();
    std::fs::write(data.join("bookmark-icons.json"), r#"{"docs.test": "R0lG"}"#).unwrap();
    let (workspace, mut window) = rig.open(State::default(), cx);
    let browsing = workspace.update(&mut window, |this, cx| browsing(&this.hub, cx));
    let known = browsing.clone();
    wait(&mut window, |window| {
        known.read_with(window, |browsing, _| {
            browsing.icon("https://docs.test/").is_some()
        })
    });
    std::fs::remove_dir(&file).unwrap();
    std::fs::write(&file, "kept").unwrap();
    drop((workspace, known));
    shut(&mut window);
    window.cx.update(|cx| {
        browsing.update(cx, |browsing, cx| {
            assert!(!browsing.marks.is_loaded);
            browsing.change_marks(|_| (), cx);
        });
    });
    window.run_until_parked();
    window.quit();
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "kept");
    drop(browsing);
    window.cx.update(|_| ());
    rig.remove();
}

#[gpui_kit::test]
fn closing_saves_what_is_still_on_its_way_or_failed_before(cx: &mut TestAppContext) {
    let mut bench = Bench::new("marks-closing", false, cx);
    let file = bench.rig.paths.data.join("bookmarks.json");
    std::fs::create_dir_all(&file).unwrap();
    bench.seed(seeded);
    wait(&mut bench.window, |window| {
        bench
            .browsing
            .read_with(window, |browsing, _| browsing.marks.is_unsaved())
    });
    drop(bench.workspace);
    shut(&mut bench.window);
    std::fs::remove_dir(&file).unwrap();
    let wanted = bench.window.cx.update(|cx| {
        bench.browsing.update(cx, |browsing, cx| {
            for at in 0..3 {
                browsing.change_marks(|all| all.add(None, &format!("Late {at}"), None), cx);
            }
            browsing.marks.all.clone()
        })
    });
    bench.window.quit();
    assert_eq!(crate::bookmarks::load(&file).unwrap(), wanted);
    drop(bench.browsing);
    bench.window.cx.update(|_| ());
    bench.rig.remove();
}
