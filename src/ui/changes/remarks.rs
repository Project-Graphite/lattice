use super::{ChangesTab, What};
use crate::ui::Open;
use crate::ui::parts::HubExt;
use crate::ui::remarks::{At, Remark, Remarking, Remarks, card, write};
use gpui_kit::component::diff::{
    Diff, DiffAnnotation, DiffFile, DiffLinePosition, DiffLineRange, DiffSide,
};
use gpui_kit::*;
use std::path::PathBuf;
use std::rc::Rc;

pub(super) type Draw = Rc<dyn Fn(&DiffAnnotation, &mut Window, &mut App) -> AnyElement>;

impl Remarking for ChangesTab {
    fn remarks(&mut self) -> &mut Remarks {
        &mut self.remarks
    }

    fn collect(&mut self, remark: Entity<Remark>, cx: &mut Context<Self>) {
        let session = match &self.what {
            What::Session(id) => Some(id.clone()),
            _ => None,
        };
        self.hub.open(Open::Remark { remark, session }, cx);
    }

    fn typed(&mut self, remark: &Entity<Remark>, cx: &mut Context<Self>) {
        self.hub.update(cx, |hub, cx| hub.keep_note(remark, cx));
    }
}

fn lines_of(files: &[DiffFile], place: &DiffLinePosition, quote: &str) -> Vec<usize> {
    let file = files.iter().find(|file| file.path() == place.path());
    let lines = file.into_iter().flat_map(DiffFile::source_lines);
    let lines = lines.filter(|(at, _)| at.side() == place.side());
    let lines = lines
        .map(|(at, text)| (at.line(), text.trim_end()))
        .collect::<Vec<_>>();
    let quote = quote.split('\n').map(str::trim_end).collect::<Vec<_>>();
    lines
        .windows(quote.len())
        .filter(|held| held.iter().map(|(_, text)| text).eq(&quote))
        .map(|held| held[held.len() - 1].0)
        .collect()
}

fn only_line_of(files: &[DiffFile], place: &DiffLinePosition, quote: &str) -> Option<usize> {
    match lines_of(files, place, quote)[..] {
        [line] => Some(line),
        _ => None,
    }
}

impl ChangesTab {
    pub(super) fn follow_remarks(&mut self, files: &[DiffFile], cx: &mut Context<Self>) {
        let Some(shown) = &self.shown else {
            return;
        };
        for (remark, place) in &mut self.remarked {
            let Some(remark) = remark.upgrade() else {
                continue;
            };
            let quote = remark.read(cx).quote();
            let before = only_line_of(shown.read(cx).files(), place, quote);
            let now = only_line_of(files, place, quote);
            let Some(line) = now.filter(|_| before == Some(place.line())) else {
                continue;
            };
            let from = std::mem::replace(
                place,
                DiffLinePosition::new(place.path().clone(), place.side(), line),
            );
            remark.update(cx, |remark, _| {
                if let At::Lines { lines, .. } = &mut remark.at {
                    let moved = |at: usize| (at + line).saturating_sub(from.line());
                    *lines = (moved(lines.0), moved(lines.1));
                }
            });
        }
    }

    pub(super) fn bring_remarks(&mut self, files: &[DiffFile], cx: &App) {
        for remark in self.hub.read(cx).notes() {
            let kept = remark.read(cx);
            let At::Lines { path, lines, of } = &kept.at else {
                continue;
            };
            if !kept.is_unfinished || self.remarked.iter().any(|(known, _)| known == remark) {
                continue;
            }
            let mut sides = files
                .iter()
                .flat_map(|file| [DiffSide::Modified, DiffSide::Original].map(|side| (file, side)));
            let place = sides.find_map(|(file, side)| {
                let (at, when) = self.place_of(file.path(), side)?;
                let is_here = at == *path && when == *of;
                let place = |line| DiffLinePosition::new(file.path().clone(), side, line);
                let found = lines_of(files, &place(lines.1), &kept.quote).into_iter();
                let line = found.min_by_key(|line| line.abs_diff(lines.1))?;
                is_here.then(|| place(line))
            });
            self.remarked
                .extend(place.map(|place| (remark.downgrade(), place)));
        }
    }

    pub(super) fn box_without_line(&self, cx: &App) -> Option<Div> {
        let made = self.remarks.writing()?;
        let mut remarked = self.remarked.iter();
        let is_drawn = self.problem.is_none()
            && remarked.any(|(remark, place)| {
                let is_it = remark
                    .upgrade()
                    .is_some_and(|remark| made.read(cx).is_about(&remark));
                let mut shown = self.shown.iter();
                is_it && shown.any(|shown| shown.read(cx).has_line(place))
            });
        (!is_drawn).then(|| div().p_3().child(div().max_w(px(640.)).child(made.clone())))
    }

    fn place_of(&self, name: &str, side: DiffSide) -> Option<(PathBuf, Option<String>)> {
        let is_old = side == DiffSide::Original;
        let before = || is_old.then(|| "before the change".to_owned());
        let named = |of: &str| {
            let when = if is_old { "before" } else { "in" };
            Some(format!("{when} {of}"))
        };
        Some(match &self.what {
            What::File { file, .. } => (file.on_disk(&self.root), before()),
            What::Commit { hash, .. } => (self.root.join(name), named(&format!("commit {hash}"))),
            What::Stash { .. } => (self.root.join(name), named("the stashed changes")),
            What::Compare { left, right } => match left {
                Some(left) if is_old => (left.clone(), None),
                None if is_old => (right.clone(), Some("in the last commit".to_owned())),
                _ => (right.clone(), None),
            },
            What::Session(_) => (self.session.as_ref()?.path_of(name)?, before()),
            What::Proposal(_) => return None,
        })
    }

    fn remark_on(&mut self, range: &DiffLineRange, window: &mut Window, cx: &mut Context<Self>) {
        let (name, side) = (range.path().clone(), range.end_side());
        let (Some(shown), Some((path, of))) = (&self.shown, self.place_of(&name, side)) else {
            return;
        };
        let quote = shown.update(cx, |shown, cx| {
            let chosen = shown.selected_lines();
            shown.set_selected_lines(Some(range.clone()), cx);
            let quote = shown.selected_text(cx);
            shown.set_selected_lines(chosen, cx);
            quote
        });
        let lines = if range.side() == side {
            (
                range.start().min(range.end()),
                range.start().max(range.end()),
            )
        } else {
            (range.end(), range.end())
        };
        let place = DiffLinePosition::new(name, side, range.end());
        let remark = cx.new(|_| Remark::new(At::Lines { path, lines, of }, &quote));
        self.remarked
            .retain(|(remark, _)| remark.upgrade().is_some());
        self.remarked.push((remark.downgrade(), place));
        write(self, remark, window, cx);
    }

    pub(super) fn annotated(&self, diff: Diff, cx: &mut Context<Self>) -> Diff {
        let own = self.session_notes(cx).or_else(|| self.proposal_notes(cx));
        let (notes, draw) = own.unzip();
        let mut notes = notes.unwrap_or_default();
        let remarks = self.remarked.iter().enumerate();
        let remarks = remarks
            .filter_map(|(at, (remark, place))| {
                remark.upgrade()?;
                let id = ElementId::from(("remark", at));
                notes.push(DiffAnnotation::line(id.clone(), place.clone()));
                Some((id, remark.clone()))
            })
            .collect::<Vec<_>>();
        let (writing, view) = (self.remarks.writing().cloned(), cx.weak_entity());
        let diff = diff
            .annotations(notes)
            .render_annotation(move |note, window, cx| {
                let remark = remarks.iter().find(|(id, _)| id == note.id());
                let remark = remark.and_then(|(_, remark)| remark.upgrade());
                match (remark, &writing, &draw) {
                    (Some(remark), Some(made), _) if made.read(cx).is_about(&remark) => {
                        div().max_w(px(640.)).child(made.clone()).into_any_element()
                    }
                    (Some(remark), ..) => {
                        card(&remark, &view, cx).max_w(px(640.)).into_any_element()
                    }
                    (None, _, Some(draw)) => draw(note, window, cx),
                    (None, _, None) => div().into_any_element(),
                }
            });
        if matches!(self.what, What::Proposal(_)) {
            return diff;
        }
        let view = cx.weak_entity();
        diff.on_add_annotation(move |range, window, cx| {
            view.update(cx, |this, cx| this.remark_on(range, window, cx))
                .ok();
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn a_note_in_a_diff_follows_the_lines_it_quotes() {
        let patch = "diff --git a/gate.rs b/gate.rs\n--- a/gate.rs\n+++ b/gate.rs\n@@ -7,4 +8,5 @@\n post\n-hinge\n+oiled hinge\n+post\n \n latch\n";
        let files = DiffFile::parse(patch).unwrap();
        let at = |line, quote| {
            let place = DiffLinePosition::new("gate.rs", DiffSide::Modified, line);
            only_line_of(&files, &place, quote)
        };
        assert_eq!(at(5, "oiled hinge"), Some(9));
        assert_eq!(at(3, "oiled hinge  \npost"), Some(10));
        assert_eq!((at(8, "post"), at(8, "hinge")), (None, None));
        assert_eq!(at(8, ""), Some(11));
    }
}
