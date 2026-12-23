use super::{Terminal, TerminalEvent};
use crate::build_output::{Reported, reported};
use crate::ui::asker::About;
use crate::ui::list::{Kind, List, Picked, Row, Spot};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Point as GridPoint};
use gpui_kit::*;
use std::collections::HashMap;
use std::path::PathBuf;

impl Terminal {
    fn reported(&self, number: Option<u32>) -> (Vec<Reported>, PathBuf) {
        let term = self.term.lock();
        let number = number.or_else(|| self.tags.latest(&term));
        let printed = match number {
            Some(number) => self.tags.output(&term, number).unwrap_or_default(),
            None => term.bounds_to_string(
                GridPoint::new(term.topmost_line(), Column(0)),
                GridPoint::new(term.bottommost_line(), term.last_column()),
            ),
        };
        let folder = number
            .and_then(|number| self.tags.folder_of(&term, number))
            .or_else(|| self.launch.cwd.clone());
        drop(term);
        (reported(&printed), folder.unwrap_or_default())
    }

    pub fn problem_count(&self, number: Option<u32>) -> usize {
        self.reported(number).0.len()
    }

    pub fn show_problems(
        &mut self,
        number: Option<u32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (mut found, folder) = self.reported(number);
        found.sort_by_key(|one| !one.is_error);
        let looked_in = folder.clone();
        let reading = cx.background_spawn(async move {
            let mut paths = HashMap::new();
            found
                .into_iter()
                .map(|one| {
                    let path = paths
                        .entry(one.file.clone())
                        .or_insert_with(|| one.path(&looked_in))
                        .clone();
                    let shown = path.as_deref().map_or(one.file, |path| {
                        path.strip_prefix(&looked_in)
                            .unwrap_or(path)
                            .display()
                            .to_string()
                    });
                    Row::problem(
                        one.is_error,
                        one.message,
                        format!("{shown}:{}", one.line),
                        path.map(|path| Spot {
                            path,
                            line: one.line,
                            column: one.column,
                        }),
                    )
                })
                .collect::<Vec<_>>()
        });
        self._listing = Some(cx.spawn_in(window, async move |this, cx| {
            let rows = reading.await;
            this.update_in(cx, |this, window, cx| {
                let list = cx.new(|cx| List::new(Kind::Problems, rows, window, cx));
                let picking = cx.subscribe_in(&list, window, move |this, _, picked, window, cx| {
                    match picked {
                        Picked::Row(spot) => cx.emit(TerminalEvent::OpenFile(
                            spot.path.clone(),
                            Some((spot.line, spot.column)),
                        )),
                        Picked::Ask(items) => cx.emit(TerminalEvent::Asked(About::problems(
                            items.clone(),
                            Some(folder.clone()),
                        ))),
                        Picked::Closed | Picked::Apply | Picked::Typed(_) => {}
                    }
                    this.problems = None;
                    this.focus.focus(window, cx);
                    cx.notify();
                });
                this.problems = Some((list, picking));
                cx.notify();
            })
            .ok();
        }));
    }

    pub(super) fn problem_list(&self) -> Option<Deferred> {
        let (list, _) = self.problems.as_ref()?;
        Some(deferred(
            div()
                .absolute()
                .top_2()
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .px_4()
                .child(list.clone()),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Settings;
    use gpui_kit::TestAppContext;
    use gpui_kit::component::Root;
    use std::cell::RefCell;
    use std::prelude::v1::test;
    use std::rc::Rc;

    #[gpui_kit::test]
    fn problems_in_the_output_open_their_files(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::init(Default::default(), cx);
        });
        cx.executor().allow_parking();
        let folder = std::env::temp_dir().join(format!("lattice-problems-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("main.c"), "int main;").unwrap();
        let mut made = None;
        let (_, window) = cx.add_window_view(|window, cx| {
            let view = Terminal::replay((80, 20), &Settings::default(), cx);
            made = Some(view.clone());
            Root::new(view, window, cx)
        });
        let terminal = made.unwrap();
        let opened = Rc::new(RefCell::new(None));
        let seen = opened.clone();
        window.update(|_, cx| {
            cx.subscribe(&terminal, move |_, event, _| {
                if let TerminalEvent::OpenFile(path, place) = event {
                    *seen.borrow_mut() = Some((path.clone(), *place));
                }
            })
            .detach();
        });
        terminal.update_in(window, |terminal, window, cx| {
            terminal.launch.cwd = Some(folder.clone());
            terminal.feed(
                b"main.c:3:1: warning: unused\r\ngone.c:1:1: error: no\r\nmain.c:1:5: error: bad\r\n",
                cx,
            );
            assert_eq!(terminal.problem_count(None), 3);
            terminal.show_problems(None, window, cx);
        });
        window.run_until_parked();
        let list = terminal.read_with(window, |terminal, _| {
            terminal.problems.as_ref().unwrap().0.clone()
        });
        list.read_with(window, |list, _| {
            assert_eq!(list.labels(), ["Error: no", "Error: bad", "unused"]);
        });
        window.simulate_keystrokes("down enter");
        window.run_until_parked();
        assert_eq!(opened.take(), Some((folder.join("main.c"), Some((1, 5)))));
        terminal.read_with(window, |terminal, _| assert!(terminal.problems.is_none()));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
