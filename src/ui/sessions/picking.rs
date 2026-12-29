use super::{SessionsEvent, SessionsPanel};
use crate::agents::SessionRecord;
use crate::groups::Member;
use crate::live::Activity;
use crate::ui::groups::add_menu;
use crate::ui::naming::Naming;
use crate::ui::parts::{HubExt, entry, plural};
use crate::ui::{Hub, Open, deleting};
use gpui_kit::assets::IconName;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::*;
use std::collections::{BTreeSet, HashMap, HashSet};

const PAGE: isize = 12;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Show {
    NeedsYou,
    Working,
    Waiting,
    Failed,
    Unread,
}

impl Show {
    const ALL: [Self; 5] = [
        Self::NeedsYou,
        Self::Working,
        Self::Waiting,
        Self::Failed,
        Self::Unread,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::NeedsYou => Activity::NeedsYou.label(),
            Self::Working => Activity::Working.label(),
            Self::Waiting => Activity::Waiting.label(),
            Self::Failed => Activity::Failed.label(),
            Self::Unread => "Unread",
        }
    }

    pub fn takes(self, hub: &Hub, id: &str, activity: Option<Activity>) -> bool {
        match self {
            Self::NeedsYou => activity == Some(Activity::NeedsYou),
            Self::Working => matches!(activity, Some(Activity::Working | Activity::Stalled)),
            Self::Waiting => activity == Some(Activity::Waiting),
            Self::Failed => activity == Some(Activity::Failed),
            Self::Unread => hub.is_unread(id, activity),
        }
    }
}

#[derive(Default)]
pub(super) struct Picking {
    picked: BTreeSet<String>,
    cursor: Option<String>,
    anchor: Option<String>,
}

impl Picking {
    pub fn keep<'a>(&mut self, listed: impl Iterator<Item = &'a String>) {
        if !self.picked.is_empty() {
            let listed = listed.collect::<HashSet<_>>();
            self.picked.retain(|id| listed.contains(id));
        }
    }
}

type Row = (usize, String);

fn place_of(rows: &[Row], id: Option<&String>) -> Option<usize> {
    rows.iter().position(|(_, known)| Some(known) == id)
}

pub(super) fn both_ways(
    menu: PopupMenu,
    hub: &Entity<Hub>,
    ids: &[String],
    is_so: impl Fn(&String) -> bool,
    [make, unmake]: [(&'static str, IconName); 2],
    set: fn(&mut Hub, &BTreeSet<String>, bool, &mut Context<Hub>),
) -> PopupMenu {
    let (so, not): (BTreeSet<_>, BTreeSet<_>) = ids.iter().cloned().partition(is_so);
    [(not, make, true), (so, unmake, false)]
        .into_iter()
        .filter(|(ids, ..)| !ids.is_empty())
        .fold(menu, |menu, (ids, (label, glyph), to)| {
            menu.item(entry(hub, label, glyph, move |hub, _, cx| {
                set(hub, &ids, to, cx);
            }))
        })
}

pub(super) const UNREAD: [(&str, IconName); 2] = [
    ("Mark as unread", IconName::Bookmark),
    ("Mark as seen", IconName::Check),
];
pub(super) const ARCHIVED: [(&str, IconName); 2] = [
    ("Archive", IconName::Archive),
    ("Unarchive", IconName::ArchiveRestore),
];

impl SessionsPanel {
    pub fn follow(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        self.selected = id;
        if self.picking.picked.len() < 2 {
            self.picking = Picking::default();
        }
        cx.notify();
    }

    pub(super) fn is_lit(&self, id: &str) -> bool {
        if self.picking.picked.is_empty() {
            self.selected.as_deref() == Some(id)
        } else {
            self.picking.picked.contains(id)
        }
    }

    fn rows(&self, cx: &App) -> Vec<Row> {
        let hub = self.hub.read(cx);
        let mut seen = HashSet::new();
        let lines = self.lines.iter().enumerate();
        let ids = lines.filter_map(|(index, line)| Some((index, Self::id_of(line, hub)?)));
        ids.filter(|(_, id)| seen.insert(*id))
            .map(|(index, id)| (index, id.clone()))
            .collect()
    }

    fn cursor(&self) -> Option<&String> {
        self.picking.cursor.as_ref().or(self.selected.as_ref())
    }

    pub(super) fn targets(&self, cx: &App) -> Vec<String> {
        let ids = self.rows(cx).into_iter().map(|(_, id)| id);
        ids.filter(|id| self.is_lit(id)).collect()
    }

    fn pick(&mut self, id: &str) {
        self.picking = Picking {
            picked: BTreeSet::from([id.to_owned()]),
            cursor: Some(id.to_owned()),
            anchor: Some(id.to_owned()),
        };
    }

    fn extend(&mut self, rows: &[Row], to: usize) {
        let anchor = self.picking.anchor.as_ref().or(self.selected.as_ref());
        let anchor = place_of(rows, anchor).unwrap_or(to);
        let between = &rows[anchor.min(to)..=anchor.max(to)];
        self.picking.picked = between.iter().map(|(_, id)| id.clone()).collect();
        self.picking.anchor = Some(rows[anchor].1.clone());
        self.picking.cursor = Some(rows[to].1.clone());
    }

    fn toggle(&mut self, id: &str) {
        let Picking {
            picked,
            cursor,
            anchor,
        } = &mut self.picking;
        if picked.is_empty() {
            picked.extend(self.selected.clone());
        }
        if !picked.remove(id) {
            picked.insert(id.to_owned());
        }
        *cursor = Some(id.to_owned());
        anchor.clone_from(cursor);
    }

    fn move_to(&mut self, to: isize, extend: bool, cx: &mut Context<Self>) {
        let rows = self.rows(cx);
        let Some(last) = rows.len().checked_sub(1) else {
            return;
        };
        let to = to.clamp(0, last as isize) as usize;
        if extend {
            self.extend(&rows, to);
        } else {
            self.pick(&rows[to].1);
        }
        self.scroll
            .scroll_to_item(rows[to].0, ScrollStrategy::Nearest);
        cx.notify();
    }

    fn step(&mut self, id: &str, at: isize, inward: bool, cx: &mut Context<Self>) {
        let rows = self.rows(cx);
        let kin = &self.kin[rows[at as usize].0];
        if kin.jobs.count > 0 && kin.open != inward {
            return self.turn(id, inward, cx);
        }
        if inward {
            if kin.open {
                self.move_to(at + 1, false, cx);
            }
        } else if let Some(starter) = place_of(&rows, kin.starter.as_ref()) {
            self.move_to(starter as isize, false, cx);
        }
    }

    pub(super) fn press(
        &mut self,
        id: &str,
        event: &ClickEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keys = event.modifiers();
        if !keys.shift && !keys.control {
            self.picking = Picking::default();
            let open = Self::opens(Open::Session(id.to_owned()));
            open(self, event, window, cx);
            return cx.notify();
        }
        window.focus(&self.focus, cx);
        if keys.shift {
            let rows = self.rows(cx);
            if let Some(to) = place_of(&rows, Some(&id.to_owned())) {
                self.extend(&rows, to);
            }
        } else {
            self.toggle(id);
        }
        cx.notify();
    }

    pub(super) fn rename(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.naming = Naming::new(&self.hub, id, Self::named, window, cx);
        cx.notify();
    }

    pub(super) fn named(&mut self, by_key: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.naming = None;
        if by_key {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    fn records<'a>(&self, cx: &'a App) -> HashMap<&'a String, &'a SessionRecord> {
        let sessions = self.hub.read(cx).index.sessions.iter().rev();
        sessions.map(|session| (&session.id, session)).collect()
    }

    pub(super) fn key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.focus.is_focused(window) {
            return;
        }
        let pressed = &event.keystroke;
        let held = pressed.modifiers;
        let current = self.cursor().cloned();
        let at = place_of(&self.rows(cx), current.as_ref()).map_or(-1, |at| at as isize);
        let current = current.filter(|id| at >= 0 && self.is_lit(id));
        match (pressed.key.as_str(), held.control, held.alt, held.shift) {
            ("up", false, false, extend) => self.move_to(at - 1, extend, cx),
            ("down", false, false, extend) => self.move_to(at + 1, extend, cx),
            ("pageup", false, false, extend) => self.move_to(at - PAGE, extend, cx),
            ("pagedown", false, false, extend) => self.move_to(at + PAGE, extend, cx),
            ("home", false, false, extend) => self.move_to(0, extend, cx),
            ("end", false, false, extend) => self.move_to(isize::MAX, extend, cx),
            ("enter", false, false, false) => {
                if let Some(id) = current {
                    let open = Open::Kept(Box::new(Open::Session(id)));
                    self.hub.open(open, cx);
                }
            }
            ("space", false, false, false) => {
                if let Some(id) = current {
                    self.hub.open(Open::Session(id), cx);
                    cx.defer_in(window, |this, window, cx| window.focus(&this.focus, cx));
                }
            }
            ("f2", false, false, false) => {
                if let Some(id) = current {
                    self.rename(id, window, cx);
                }
            }
            ("delete", false, false, false) => {
                let records = self.records(cx);
                let targets = self.targets(cx);
                let chosen = targets.iter().filter_map(|id| records.get(id).copied());
                let chosen = chosen.cloned().collect();
                deleting::confirm(&self.hub, chosen, window, cx);
            }
            (way @ ("left" | "right"), false, false, false) => {
                if let Some(id) = current {
                    self.step(&id, at, way == "right", cx);
                }
            }
            ("escape", false, false, false) => {
                self.picking = Picking::default();
                cx.notify();
            }
            ("a", true, false, false) => {
                self.picking.picked = self.rows(cx).into_iter().map(|(_, id)| id).collect();
                cx.notify();
            }
            ("menu", false, false, false) | ("f10", false, false, true) => {
                if let Some(id) = current {
                    let list = self.scroll.base_handle();
                    let line = self.rows(cx)[at as usize].0;
                    let below = self.tops[line] + self.sizes[line].height + list.offset().y;
                    let place = list.bounds().origin + point(px(24.), below);
                    let menu = self.menu_at(&id, window, cx);
                    cx.emit(SessionsEvent::Menu(place, menu));
                }
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    pub(super) fn menu_at(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<PopupMenu> {
        if !self.is_lit(id) {
            self.picking = Picking::default();
            cx.notify();
        }
        let ids = self.targets(cx);
        if ids.len() < 2 || !self.is_lit(id) {
            return self.menu(id, window, cx);
        }
        let hub = self.hub.clone();
        let known = hub.read(cx);
        let records = self.records(cx);
        let archived = ids.iter().filter(|id| match records.get(id) {
            Some(session) => known.is_archived(session),
            None => known.state.archived.contains(*id),
        });
        let archived = archived.cloned().collect::<BTreeSet<_>>();
        let unread = ids
            .iter()
            .filter(|id| known.is_unread(id, known.activity_of(id)));
        let unread = unread.cloned().collect::<BTreeSet<_>>();
        let members = ids.iter().filter_map(|id| match records.get(id) {
            Some(session) => Some(Member::Session {
                id: id.clone(),
                name: session.title.clone(),
                agent: Some(session.agent),
            }),
            None => known.session_member(id),
        });
        let members = members.collect::<Vec<_>>();
        let chosen = ids.iter().filter_map(|id| records.get(id).copied());
        let chosen = chosen.cloned().collect::<Vec<_>>();
        let this = cx.entity();
        PopupMenu::build(window, cx, move |menu, window, cx| {
            let menu = menu.min_w(px(190.)).label(plural(ids.len(), "session"));
            let menu = add_menu(menu, &hub, members, window, cx).separator();
            let menu = both_ways(
                menu,
                &hub,
                &ids,
                |id| unread.contains(id),
                UNREAD,
                Hub::set_unread,
            );
            let menu = both_ways(
                menu,
                &hub,
                &ids,
                |id| archived.contains(id),
                ARCHIVED,
                Hub::set_archived,
            );
            let delete = entry(
                &this,
                "Delete them…",
                IconName::Trash,
                move |this, window, cx| {
                    deleting::confirm(&this.hub, chosen.clone(), window, cx);
                },
            );
            menu.separator().item(delete.danger())
        })
    }

    pub(super) fn show_menu(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<PopupMenu> {
        let (this, hub, shows) = (cx.entity(), self.hub.clone(), self.shows);
        let hides_jobs = hub.read(cx).state.hides_jobs;
        PopupMenu::build(window, cx, move |menu, _, _| {
            let menu = Show::ALL.into_iter().fold(menu, |menu, show| {
                let is_on = shows == Some(show);
                let this = this.clone();
                let item = PopupMenuItem::new(show.label()).checked(is_on);
                menu.item(item.on_click(move |_, _, cx| {
                    this.update(cx, |this, cx| {
                        this.shows = (!is_on).then_some(show);
                        this.changed(cx);
                    });
                }))
            });
            let item = PopupMenuItem::new("Show delegated jobs").checked(!hides_jobs);
            menu.separator().item(item.on_click(move |_, _, cx| {
                hub.update(cx, |hub, cx| {
                    hub.state.hides_jobs = !hides_jobs;
                    hub.save_state(cx);
                    cx.notify();
                });
            }))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::{Agent, Origin};
    use crate::ui::desk::Desk;
    use crate::ui::saying::tests::live;
    use crate::ui::session::tests::Told;
    use crate::ui::sessions::{HEADER_HEIGHT, Line, SESSION_HEIGHT};
    use crate::ui::{HubEvent, now_ms};
    use gpui_kit::TestAppContext;
    use std::cell::RefCell;
    use std::path::PathBuf;
    use std::prelude::v1::test;
    use std::rc::Rc;

    fn listed(told: &mut Told, ids: &[&str]) -> Entity<SessionsPanel> {
        let hub = told.hub.clone();
        let panel = told.cx.update(|window, cx| {
            let desk = cx.new(|_| Desk::new(hub.clone()));
            cx.new(|cx| SessionsPanel::new(desk, window, cx))
        });
        told.show(&panel);
        let sessions = ids.iter().enumerate().map(|(at, id)| SessionRecord {
            id: (*id).to_owned(),
            agent: Agent::Antigravity,
            title: format!("Row {id}"),
            cwd: None,
            branch: None,
            model: None,
            updated_ms: now_ms() - at as u64 * 1_000,
            origin: Origin::Terminal,
            archived: false,
            transcript: PathBuf::new(),
            tally: Default::default(),
        });
        let sessions = sessions.collect();
        hub.update(told.cx, |hub, cx| {
            hub.index.sessions = sessions;
            cx.notify();
        });
        told.cx.run_until_parked();
        panel
    }

    fn chosen(told: &Told, panel: &Entity<SessionsPanel>) -> Vec<String> {
        panel.read_with(told.cx, |panel, cx| panel.targets(cx))
    }

    #[gpui_kit::test]
    fn several_sessions_are_chosen_with_the_mouse_and_with_the_keys(cx: &mut TestAppContext) {
        let mut told = Told::new("picking", cx);
        let panel = listed(&mut told, &["a", "b", "c", "d"]);
        let hub = told.hub.clone();
        let opened = Rc::new(RefCell::new(Vec::new()));
        let _heard = told.cx.update(|_, cx| {
            let opened = opened.clone();
            cx.subscribe(&hub, move |_, event: &HubEvent, _| match event {
                HubEvent::Open(Open::Session(id)) => opened.borrow_mut().push(id.clone()),
                HubEvent::Open(Open::Kept(open)) => {
                    if let Open::Session(id) = &**open {
                        opened.borrow_mut().push(format!("{id}, kept"));
                    }
                }
                _ => {}
            })
        });
        let click = |told: &mut Told, at: usize, keys: Modifiers| {
            let row = panel.read_with(told.cx, |panel, _| {
                let list = panel.scroll.base_handle().bounds().origin;
                list + point(
                    px(60.),
                    HEADER_HEIGHT + SESSION_HEIGHT * at as f32 + px(20.),
                )
            });
            told.cx.simulate_click(row, keys);
        };

        click(&mut told, 1, Modifiers::default());
        assert_eq!(opened.take(), ["b"]);
        panel.update(told.cx, |panel, cx| panel.follow(Some("b".to_owned()), cx));
        assert_eq!(chosen(&told, &panel), ["b"]);
        click(&mut told, 3, Modifiers::control());
        assert_eq!(chosen(&told, &panel), ["b", "d"]);
        click(&mut told, 2, Modifiers::shift());
        assert_eq!(chosen(&told, &panel), ["c", "d"]);
        assert!(opened.take().is_empty());

        click(&mut told, 2, Modifiers::control());
        told.cx.simulate_keystrokes("f2 enter");
        assert!(panel.read_with(told.cx, |panel, _| panel.naming.is_none()));
        assert_eq!(chosen(&told, &panel), ["d"]);
        assert!(opened.take().is_empty());
        for (keys, wanted) in [
            ("up", &["b"][..]),
            ("shift-down", &["b", "c"]),
            ("shift-end", &["b", "c", "d"]),
            ("home", &["a"]),
            ("ctrl-a", &["a", "b", "c", "d"]),
            ("escape", &["b"]),
        ] {
            told.cx.simulate_keystrokes(keys);
            assert_eq!(chosen(&told, &panel), wanted, "{keys}");
        }
        told.cx.simulate_keystrokes("end space up enter");
        assert_eq!(opened.take(), ["d", "c, kept"]);

        told.cx.simulate_keystrokes("shift-up");
        panel.update(told.cx, |panel, cx| panel.follow(Some("d".to_owned()), cx));
        assert_eq!(chosen(&told, &panel), ["b", "c"]);
        hub.update(told.cx, |hub, cx| {
            hub.index.sessions.retain(|session| session.id != "c");
            cx.notify();
        });
        told.cx.run_until_parked();
        assert_eq!(chosen(&told, &panel), ["b"]);
        drop((panel, hub));
        told.end();
    }

    #[gpui_kit::test]
    fn several_sessions_are_chosen_with_the_keys_when_none_is_open(cx: &mut TestAppContext) {
        let mut told = Told::new("picking-afresh", cx);
        let panel = listed(&mut told, &["a", "b", "c"]);
        told.cx.update(|window, cx| {
            let focus = panel.focus_handle(cx);
            window.focus(&focus, cx);
        });
        for wanted in [&["a"][..], &["a", "b"], &["a", "b", "c"]] {
            told.cx.simulate_keystrokes("shift-down");
            assert_eq!(chosen(&told, &panel), wanted);
        }
        told.cx.simulate_keystrokes("shift-up");
        assert_eq!(chosen(&told, &panel), ["a", "b"]);
        drop(panel);
        told.end();
    }

    #[gpui_kit::test]
    fn a_session_is_renamed_where_it_stands_in_the_list(cx: &mut TestAppContext) {
        let mut told = Told::new("list-name", cx);
        let panel = listed(&mut told, &["a", "b"]);
        let hub = told.hub.clone();
        told.cx.update(|window, cx| {
            let focus = panel.focus_handle(cx);
            window.focus(&focus, cx);
        });
        let title =
            |told: &Told| hub.read_with(told.cx, |hub, _| hub.session("b").unwrap().title.clone());
        told.cx.simulate_keystrokes("end f2");
        told.cx.simulate_input("The far gate");
        told.cx.simulate_keystrokes("escape");
        assert_eq!(title(&told), "Row b");
        told.cx.simulate_keystrokes("f2");
        told.cx.simulate_input("The far");
        let field = panel.read_with(told.cx, |panel, _| {
            let list = panel.scroll.base_handle().bounds().origin;
            list + point(px(40.), HEADER_HEIGHT + SESSION_HEIGHT + px(12.))
        });
        told.cx.simulate_click(field, Modifiers::default());
        assert_eq!(title(&told), "Row b");
        told.cx.simulate_keystrokes("end");
        told.cx.simulate_input(" gate");
        told.cx.simulate_keystrokes("enter");
        assert_eq!(title(&told), "The far gate");
        told.cx.simulate_keystrokes("up f2 backspace enter");
        hub.read_with(told.cx, |hub, _| {
            assert_eq!(hub.session("a").unwrap().title, "Row a");
            assert_eq!(hub.state.names.keys().collect::<Vec<_>>(), ["b"]);
        });
        drop((panel, hub));
        told.end();
    }

    #[gpui_kit::test]
    fn the_list_shows_only_the_sessions_in_the_state_that_is_asked_for(cx: &mut TestAppContext) {
        let mut told = Told::new("states", cx);
        let panel = listed(&mut told, &["a", "b", "c", "d", "e", "f"]);
        let hub = told.hub.clone();
        hub.update(told.cx, |hub, cx| {
            hub.live.sessions = [
                ("a", Activity::NeedsYou),
                ("b", Activity::Working),
                ("c", Activity::Stalled),
                ("d", Activity::Failed),
                ("e", Activity::Finished),
            ]
            .map(|(id, activity)| live(id, activity, 1))
            .into();
            hub.set_unread(&BTreeSet::from(["f".to_owned()]), true, cx);
        });
        let ids = |told: &mut Told, shows: Option<Show>| {
            panel.update(told.cx, |panel, cx| {
                panel.shows = shows;
                panel.changed(cx);
            });
            told.cx.run_until_parked();
            panel.read_with(told.cx, |panel, cx| {
                panel
                    .rows(cx)
                    .into_iter()
                    .map(|(_, id)| id)
                    .collect::<Vec<_>>()
            })
        };
        assert_eq!(ids(&mut told, None).len(), 6);
        assert_eq!(ids(&mut told, Some(Show::NeedsYou)), ["a"]);
        assert_eq!(ids(&mut told, Some(Show::Working)), ["b", "c"]);
        assert_eq!(ids(&mut told, Some(Show::Failed)), ["d"]);
        assert_eq!(ids(&mut told, Some(Show::Unread)), ["e", "f"]);

        hub.update(told.cx, |hub, cx| {
            hub.set_archived(&BTreeSet::from(["f".to_owned()]), true, cx);
            hub.set_unread(&BTreeSet::from(["e".to_owned()]), true, cx);
            hub.live.sessions.clear();
        });
        assert_eq!(ids(&mut told, Some(Show::Unread)), ["e", "f"]);
        assert_eq!(ids(&mut told, None), ["a", "b", "c", "d", "e"]);
        panel.read_with(told.cx, |panel, _| {
            assert!(panel.lines.last() == Some(&Line::Header("Archived", 1)));
        });
        hub.update(told.cx, |hub, cx| {
            hub.set_unread(&BTreeSet::from(["e".to_owned()]), false, cx);
            hub.came_to("f", cx);
            assert!(hub.state.unread.is_empty());
        });
        assert!(ids(&mut told, Some(Show::Unread)).is_empty());
        drop((panel, hub));
        told.end();
    }
}
