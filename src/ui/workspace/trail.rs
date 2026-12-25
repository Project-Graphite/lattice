use super::{View, Workspace};
use crate::ui::Open;
use crate::wsl;
use gpui_kit::*;
use std::path::PathBuf;

const KEPT: usize = 100;
const NEAR: u32 = 10;

#[derive(Clone, Debug, PartialEq)]
struct Visit {
    space: u64,
    tab: Option<u64>,
    file: Option<PathBuf>,
    at: Option<(u32, u32)>,
}

impl Visit {
    fn within(&self, lines: u32, other: &Self) -> bool {
        let same = match self.tab {
            None => other.tab.is_none() && self.space == other.space,
            tab => tab == other.tab || self.file.is_some() && self.file == other.file,
        };
        same && match (self.at, other.at) {
            (Some((line, _)), Some((other, _))) => line.abs_diff(other) <= lines,
            _ => true,
        }
    }
}

#[derive(Default)]
pub struct Trail {
    visits: Vec<Visit>,
    at: usize,
}

impl Trail {
    fn note(&mut self, visit: Visit, lines: u32) {
        if let Some(here) = self.visits.get_mut(self.at)
            && here.within(lines, &visit)
        {
            *here = visit;
            return;
        }
        self.visits.truncate(self.at + 1);
        self.visits.push(visit);
        if self.visits.len() > KEPT {
            self.visits.remove(0);
        }
        self.at = self.visits.len() - 1;
    }

    fn step(&mut self, onward: bool, open: impl Fn(&Visit) -> bool) -> Option<Visit> {
        let here = self.visits.get(self.at)?;
        let leads = |&at: &usize| !self.visits[at].within(0, here) && open(&self.visits[at]);
        self.at = if onward {
            (self.at + 1..self.visits.len()).find(leads)
        } else {
            (0..self.at).rev().find(leads)
        }?;
        Some(self.visits[self.at].clone())
    }
}

impl Workspace {
    fn visit_to(&self, tab: Option<u64>, cx: &App) -> Visit {
        let (file, at) = match tab.and_then(|tab| self.view(tab)) {
            Some(View::File(view)) => {
                let view = view.read(cx);
                (Some(view.path.clone()), view.at(cx))
            }
            _ => (None, None),
        };
        Visit {
            space: self.spaces[self.shown].id,
            tab,
            file,
            at,
        }
    }

    fn trail(&mut self) -> &mut Trail {
        let lead = self.spaces[self.lead_of(self.shown)].id;
        self.trails.entry(lead).or_default()
    }

    pub(super) fn note_visit(&mut self, cx: &App) {
        if self.switching.is_none() && !self.is_vacant(self.focused) {
            let visit = self.visit_to(self.active(), cx);
            self.trail().note(visit, NEAR);
        }
    }

    pub(super) fn note_jump(&mut self, tab: u64, cx: &App) {
        let visit = self.visit_to(Some(tab), cx);
        self.trail().note(visit, 0);
    }

    pub(super) fn arrived(&self, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        cx.defer(move |cx| {
            this.update(cx, |this, cx| {
                this.note_visit(cx);
                this.see(cx);
            })
            .ok();
        });
    }

    pub(super) fn travel(&mut self, onward: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.end_switching(cx);
        let files = self.hub.read(cx).on("files");
        let lead = self.spaces[self.lead_of(self.shown)].id;
        let next = self.trails.get_mut(&lead).and_then(|trail| {
            trail.step(onward, |visit| match (visit.tab, &visit.file) {
                (None, _) => self.spaces.iter().any(|space| space.id == visit.space),
                (Some(tab), _) if self.tabs.iter().any(|known| known.id == tab) => true,
                (_, Some(file)) => files && (wsl::split(file).is_some() || file.is_file()),
                _ => false,
            })
        });
        let Some(Visit {
            space,
            tab,
            file,
            at,
        }) = next
        else {
            return;
        };
        match (tab.and_then(|tab| self.view(tab)), file, at) {
            (None, Some(path), Some((line, column))) => {
                self.open(Open::FileAt { path, line, column }, window, cx);
                return;
            }
            (None, Some(path), None) => return self.open(Open::File(path), window, cx),
            (Some(View::File(view)), _, Some((line, column)))
                if view.read(cx).at(cx).is_some_and(|(now, _)| now != line) =>
            {
                view.update(cx, |view, cx| view.go_to(line, column, window, cx));
            }
            _ => {}
        }
        if tab.is_none()
            && let Some(at) = self.space_at(space)
        {
            self.show_space(at, window, cx);
        }
        self.activate(tab, window, cx);
    }

    pub(super) fn side_buttons<E: InteractiveElement>(element: E, cx: &mut Context<Self>) -> E {
        let [back, forward] =
            [NavigationDirection::Back, NavigationDirection::Forward].map(MouseButton::Navigate);
        element
            .on_mouse_down(
                back,
                cx.listener(|this, _, window, cx| this.travel(false, window, cx)),
            )
            .on_mouse_down(
                forward,
                cx.listener(|this, _, window, cx| this.travel(true, window, cx)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    fn file(tab: u64, line: u32) -> Visit {
        Visit {
            space: 1,
            tab: Some(tab),
            file: Some(format!("{tab}.rs").into()),
            at: Some((line, 1)),
        }
    }

    fn trail(visits: impl IntoIterator<Item = Visit>) -> Trail {
        let mut trail = Trail::default();
        for visit in visits {
            trail.note(visit, NEAR);
        }
        trail
    }

    #[test]
    fn small_moves_follow_the_place_and_large_ones_leave_it_behind() {
        let mut trail = trail([file(1, 5), file(1, 9), file(1, 200), file(2, 1)]);
        assert_eq!(trail.visits, [file(1, 9), file(1, 200), file(2, 1)]);
        trail.note(file(2, 4), 0);
        assert_eq!(trail.step(false, |_| true), Some(file(2, 1)));
        assert_eq!(trail.step(false, |_| true), Some(file(1, 200)));
        assert_eq!(trail.step(true, |_| true), Some(file(2, 1)));
        trail.note(file(3, 1), NEAR);
        assert_eq!(trail.step(true, |_| true), None);
        assert_eq!(trail.visits.len(), 4);
    }

    #[test]
    fn a_place_that_is_gone_or_is_the_one_in_front_is_passed_over() {
        let mut trail = trail([file(1, 1), file(2, 1), file(3, 1), file(2, 1)]);
        let open = |visit: &Visit| visit.tab != Some(3);
        assert_eq!(trail.step(false, open), Some(file(1, 1)));
        assert_eq!(trail.step(false, open), None);
        assert_eq!(trail.step(true, open), Some(file(2, 1)));
    }

    #[test]
    fn a_file_opened_again_is_the_same_place_and_an_overview_belongs_to_its_workspace() {
        let again = Visit {
            tab: Some(9),
            ..file(1, 3)
        };
        assert_eq!(trail([file(1, 1), again.clone()]).visits, [again]);
        let overview = |space| Visit {
            space,
            tab: None,
            file: None,
            at: None,
        };
        let visits = [overview(1), overview(2), overview(2)];
        assert_eq!(trail(visits).visits, [overview(1), overview(2)]);
    }

    #[test]
    fn only_the_last_places_are_kept() {
        let trail = trail((0..KEPT as u64 + 20).map(|tab| file(tab, 1)));
        assert_eq!(trail.visits.len(), KEPT);
        assert_eq!(trail.at, KEPT - 1);
        assert_eq!(trail.visits[0], file(20, 1));
    }
}
