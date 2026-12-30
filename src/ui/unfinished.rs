use super::parts::spawn_then;
use super::remarks::{At, Remark};
use super::{Hub, HubEvent};
use crate::unfinished::{self, Note, On, Place, Unfinished};
use crate::{files, local_history};
use beacon_core::now_ms;
use gpui_kit::*;
use std::path::Path;

pub struct KeptNote {
    remark: WeakEntity<Remark>,
    held: Option<Entity<Remark>>,
    at_ms: u64,
    _changed: Subscription,
}

pub fn plan_key(text: &str) -> u64 {
    files::hashed(text)
}

fn written(remark: &Remark, at_ms: u64) -> Option<Note> {
    let on = match &remark.at {
        At::Lines { path, .. } if local_history::secret_name(path) => return None,
        At::Lines { path, lines, of } => On::Lines {
            path: path.clone(),
            lines: *lines,
            of: of.clone(),
        },
        At::Plan => On::Plan { plan: remark.plan? },
        At::Board(..) => return None,
    };
    Some(Note {
        on,
        quote: remark.quote().to_owned(),
        words: remark.words.clone(),
        is_unfinished: remark.is_unfinished,
        at_ms,
    })
}

impl Hub {
    pub fn unfinished(&self, place: &Place) -> Option<&str> {
        let mut kept = self.state.unfinished.iter();
        let kept = kept.find(|kept| kept.place == *place)?;
        Some(&kept.text)
    }

    pub fn keep_unfinished(&mut self, place: Place, text: &str, cx: &mut Context<Self>) {
        if self.unfinished(&place).unwrap_or_default() == text {
            return;
        }
        self.state.unfinished.retain(|kept| kept.place != place);
        if !text.trim().is_empty() {
            self.state.unfinished.push(Unfinished {
                place,
                text: text.to_owned(),
                at_ms: now_ms(),
            });
        }
        self.drafts_changed(cx);
    }

    pub fn used(&mut self, place: &Place, text: &str, cx: &mut Context<Self>) {
        let kept = self.unfinished(place);
        if kept.is_some_and(|kept| kept.trim() == text.trim()) {
            self.keep_unfinished(place.clone(), "", cx);
        }
    }

    pub fn forget_unfinished(&mut self, goes: impl Fn(&Place) -> bool, cx: &mut Context<Self>) {
        let before = self.state.unfinished.len();
        self.state.unfinished.retain(|kept| !goes(&kept.place));
        if self.state.unfinished.len() != before {
            self.drafts_changed(cx);
        }
    }

    pub fn forget_mod(&mut self, id: &str, cx: &mut Context<Self>) {
        let is_its = |place: &Place| {
            matches!(place, Place::ModSetting { owner, .. }
                if owner.rsplit('/').next() == Some(id))
        };
        self.forget_unfinished(is_its, cx);
    }

    pub fn follow_moved_file(&mut self, from: &Path, to: &Path, cx: &mut Context<Self>) {
        for kept in &mut self.state.unfinished {
            if matches!(&kept.place, Place::File { path } if path == from) {
                kept.place = Place::File {
                    path: to.to_owned(),
                };
            }
        }
        for remark in self.notes.iter().filter_map(|note| note.remark.upgrade()) {
            remark.update(cx, |remark, _| {
                if let At::Lines { path, .. } = &mut remark.at
                    && path == from
                {
                    *path = to.to_owned();
                }
            });
        }
        self.notes_changed(cx);
    }

    pub fn follow_plan(&mut self, from: u64, to: u64, cx: &mut Context<Self>) {
        if from == to {
            return;
        }
        for remark in self.notes.iter().filter_map(|note| note.remark.upgrade()) {
            remark.update(cx, |remark, _| {
                remark.plan = remark.plan.map(|plan| if plan == from { to } else { plan });
            });
        }
        self.notes_changed(cx);
    }

    pub(super) fn bring_notes(&mut self, cx: &mut Context<Self>) {
        for note in std::mem::take(&mut self.state.notes) {
            let (at, plan) = match note.on {
                On::Lines { path, lines, of } => (At::Lines { path, lines, of }, None),
                On::Plan { plan } => (At::Plan, Some(plan)),
                On::Unknown => continue,
            };
            let remark = cx.new(|_| Remark {
                quote: note.quote,
                words: note.words,
                plan,
                is_unfinished: note.is_unfinished || plan.is_none(),
                ..Remark::new(at, "")
            });
            self.hold(&remark, note.at_ms, cx);
        }
        self.write_notes(cx);
    }

    fn hold(&mut self, remark: &Entity<Remark>, at_ms: u64, cx: &mut Context<Self>) {
        self.notes.push(KeptNote {
            remark: remark.downgrade(),
            held: Some(remark.clone()),
            at_ms,
            _changed: cx.observe(remark, |this, remark, cx| {
                if remark.read(cx).is_dropped {
                    this.forget_note(&remark, cx);
                } else {
                    this.notes_changed(cx);
                }
            }),
        });
    }

    pub fn keeps_note(&self, remark: &Entity<Remark>) -> bool {
        self.notes.iter().any(|note| note.remark == *remark)
    }

    pub fn notes(&self) -> impl Iterator<Item = &Entity<Remark>> {
        self.notes.iter().filter_map(|note| note.held.as_ref())
    }

    pub fn keep_note(&mut self, remark: &Entity<Remark>, cx: &mut Context<Self>) {
        if remark.read(cx).words.trim().is_empty() {
            return self.forget_note(remark, cx);
        }
        let known = self.notes.iter_mut().find(|note| note.remark == *remark);
        if let Some(note) = known {
            note.at_ms = now_ms();
            self.notes_changed(cx);
        } else {
            self.hold(remark, now_ms(), cx);
            self.notes_changed(cx);
            cx.emit(HubEvent::NotesKept);
        }
    }

    pub fn forget_note(&mut self, remark: &Entity<Remark>, cx: &mut Context<Self>) {
        if self.keeps_note(remark) {
            self.notes.retain(|note| note.remark != *remark);
            self.notes_changed(cx);
            cx.emit(HubEvent::NotesKept);
        }
    }

    #[cfg(test)]
    pub fn forget_all_notes(&mut self, cx: &mut Context<Self>) {
        self.notes.clear();
        self.notes_changed(cx);
    }

    pub fn notes_changed(&mut self, cx: &mut Context<Self>) {
        let mut is_other = false;
        self.notes.retain_mut(|note| {
            let Some(remark) = note.remark.upgrade() else {
                return false;
            };
            let known = remark.read(cx);
            let holds = known.is_unfinished || known.at == At::Plan;
            is_other |= holds != note.held.is_some();
            note.held = holds.then_some(remark);
            true
        });
        if is_other {
            cx.emit(HubEvent::NotesKept);
        }
        if self.write_notes(cx) {
            self.drafts_changed(cx);
        }
    }

    fn write_notes(&mut self, cx: &App) -> bool {
        let notes = self.notes.iter();
        let notes = notes
            .filter_map(|note| written(note.remark.upgrade()?.read(cx), note.at_ms))
            .collect::<Vec<_>>();
        let is_other = notes != self.state.notes;
        self.state.notes = notes;
        is_other
    }

    pub(super) fn clear_gone(&mut self, cx: &mut Context<Self>) {
        let (kept, notes) = (self.state.unfinished.clone(), self.state.notes.clone());
        let roots = self.state.commit_messages.keys().cloned();
        let roots = roots.collect::<Vec<_>>();
        if kept.is_empty() && notes.is_empty() && roots.is_empty() {
            return;
        }
        let looking = async move {
            let now = now_ms();
            let kept = kept.into_iter().filter(|kept| kept.is_gone(now));
            let notes = notes.into_iter().filter(|note| note.is_gone(now));
            let roots = roots.into_iter();
            let roots = roots.filter(|root| unfinished::is_deleted(root));
            (
                kept.collect::<Vec<_>>(),
                notes.collect::<Vec<_>>(),
                roots.collect::<Vec<_>>(),
            )
        };
        spawn_then(cx, looking, |this, (kept, notes, roots), cx| {
            if kept.is_empty() && notes.is_empty() && roots.is_empty() {
                return;
            }
            let state = &mut this.state;
            state.unfinished.retain(|known| !kept.contains(known));
            state
                .commit_messages
                .retain(|root, _| !roots.contains(root));
            this.notes.retain(|note| {
                let remark = note.remark.upgrade();
                let now = remark.and_then(|remark| written(remark.read(cx), note.at_ms));
                now.is_none_or(|now| !notes.contains(&now))
            });
            this.write_notes(cx);
            this.drafts_changed(cx);
            cx.emit(HubEvent::NotesKept);
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::session::tests::Told;
    use std::prelude::v1::test;

    #[gpui_kit::test]
    fn a_note_about_a_file_with_secrets_is_never_written_to_the_disk(cx: &mut TestAppContext) {
        let told = Told::new("secret-notes", cx);
        let hub = told.hub.clone();
        let remarks = told.cx.update(|_, cx| {
            ["gate.md", ".env", "secrets.json", "sub/.ssh/config"].map(|name| {
                let at = At::Lines {
                    path: Path::new("C:/work/orchard").join(name),
                    lines: (1, 1),
                    of: None,
                };
                let remark = cx.new(|_| Remark {
                    words: "Oil it".to_owned(),
                    is_unfinished: true,
                    ..Remark::new(at, "PASSWORD=plum")
                });
                hub.update(cx, |hub, cx| hub.keep_note(&remark, cx));
                remark
            })
        });
        hub.read_with(told.cx, |hub, _| {
            assert_eq!(hub.notes().count(), 4);
            assert_eq!(hub.state.notes.len(), 1);
        });
        drop((remarks, hub));
        told.end();
    }
}
