use super::motion::fade;
use super::parts::{HubExt, Pressed, button, chevron, chip, quiet, small_button, spawn_then};
use super::preferences::wanted;
use super::usage::date;
use super::viewer::media::linked;
use super::{Hub, Open, setting, settings_row, settings_section};
use crate::settings;
use crate::theme::ink;
use crate::updates::{self, Changelog, Notes, RUNNING};
use crate::worktime::day_of;
use gpui_kit::component::text::{TextView, TextViewStyle};
use gpui_kit::component::{Disableable, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq)]
enum Step {
    Rests,
    Loads,
    Failed { older: bool },
}

pub struct ChangelogView {
    hub: Entity<Hub>,
    known: Changelog,
    step: Step,
    turned: HashMap<String, bool>,
    sought: Option<String>,
    pub scroll: ScrollHandle,
    anchor: ScrollAnchor,
}

fn day(published: &str) -> Option<String> {
    let mut parts = published.get(..10)?.split('-').map(str::parse);
    let mut part = || parts.next()?.ok();
    Some(date(day_of(part()?, part()?, part()?)))
}

impl ChangelogView {
    pub fn new(hub: Entity<Hub>) -> Self {
        let scroll = ScrollHandle::new();
        Self {
            hub,
            known: Changelog::default(),
            step: Step::Rests,
            turned: HashMap::new(),
            sought: None,
            anchor: ScrollAnchor::for_handle(scroll.clone()),
            scroll,
        }
    }

    fn file(&self, cx: &App) -> PathBuf {
        self.hub.read(cx).paths.data.join("changelog.json")
    }

    pub fn look(&mut self, cx: &mut Context<Self>) {
        if self.known.versions.is_empty() {
            self.known = settings::load(&self.file(cx)).unwrap_or_default();
        }
        self.load(false, cx);
    }

    pub fn show(&mut self, version: String, cx: &mut Context<Self>) {
        self.turned.insert(version.clone(), true);
        self.sought = Some(version);
        cx.notify();
    }

    fn load(&mut self, older: bool, cx: &mut Context<Self>) {
        cx.notify();
        if cfg!(test) || self.step == Step::Loads {
            return;
        }
        self.step = Step::Loads;
        let known = self.known.clone();
        let loading = async move { updates::changelog(known, older) };
        spawn_then(cx, loading, move |this, found, cx| {
            this.heard(found, older, cx);
        })
        .detach();
    }

    fn heard(&mut self, found: Result<Changelog, String>, older: bool, cx: &mut Context<Self>) {
        self.step = match found {
            Ok(found) => {
                if found != self.known {
                    if let Err(error) = settings::save(&self.file(cx), &found) {
                        self.hub
                            .fail(format!("Couldn't save changelog: {error}"), cx);
                    }
                    self.known = found;
                }
                Step::Rests
            }
            Err(_) => Step::Failed { older },
        };
        cx.notify();
    }

    fn is_open(&self, at: usize) -> bool {
        let version = &self.known.versions[at].version;
        self.turned
            .get(version)
            .copied()
            .unwrap_or(version == RUNNING || at == 0 && updates::is_newer(version))
    }

    fn problem(&self, older: bool, cx: &mut Context<Self>) -> Option<Div> {
        (self.step == Step::Failed { older }).then(|| {
            settings_row(cx)
                .child(quiet(13., "GitHub unavailable", cx))
                .child(
                    small_button("load-again", "Try again")
                        .on_click(cx.listener(move |this, _, _, cx| this.load(older, cx))),
                )
        })
    }

    fn version(&self, at: usize, notes: &Notes, cx: &mut Context<Self>) -> Stateful<Div> {
        let ink = ink(cx);
        let is_open = self.is_open(at);
        let (hub, version) = (self.hub.clone(), notes.version.clone());
        let mark = if version == RUNNING {
            Some("Installed")
        } else {
            updates::is_newer(&version).then_some("New")
        };
        v_flex()
            .id(SharedString::from(&version))
            .border_t_1()
            .border_color(ink.outline)
            .text_size(px(13.))
            .child(
                h_flex()
                    .id("version")
                    .pressable(format!("Lattice {version}"), ink)
                    .aria_expanded(is_open)
                    .h(px(40.))
                    .gap_2()
                    .cursor_pointer()
                    .child(chevron("opened", is_open, 13.).text_color(ink.muted))
                    .child(div().font_semibold().child(SharedString::from(&version)))
                    .children(mark.map(|mark| chip(mark, cx)))
                    .child(div().flex_1())
                    .children(day(&notes.published).map(|day| quiet(12., day, cx)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.turned.insert(version.clone(), !is_open);
                        cx.notify();
                    })),
            )
            .when(is_open, |this| {
                this.child(fade(
                    "notes",
                    div().pl(px(21.)).pb_5().child(
                        TextView::markdown("text", notes.text.clone())
                            .image_source(|link| linked(link, None))
                            .style(
                                TextViewStyle::default()
                                    .heading_font_size(|_, _| px(13.))
                                    .code_block(StyleRefinement::default().text_size(px(12.))),
                            )
                            .selectable(true)
                            .on_link_click(move |link, _, _, cx| {
                                hub.update(cx, |hub, cx| hub.follow_link(link, None, cx));
                            }),
                    ),
                ))
            })
    }
}

impl Render for ChangelogView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let section = settings_section("Changelog", cx).id("changelog");
        if wanted::searching(cx) {
            return section.child(setting("Release notes").child(
                button("open-changelog", "Open").on_click(cx.listener(|this, _, _, cx| {
                    this.hub.open(Open::Changelog(RUNNING.to_owned()), cx);
                })),
            ));
        }
        let known = self.known.versions.clone();
        let reached = known
            .iter()
            .position(|notes| self.sought.as_ref() == Some(&notes.version));
        if reached.is_some() {
            self.sought = None;
            self.anchor.scroll_to(window, cx);
        }
        let is_loading = self.step == Step::Loads;
        let has_older = !known.is_empty() && !self.known.is_whole;
        section
            .when(reached == Some(0), |this| {
                this.anchor_scroll(Some(self.anchor.clone()))
            })
            .children(self.problem(false, cx))
            .when(known.is_empty() && is_loading, |this| {
                this.child(settings_row(cx).child(quiet(13., "Loading release notes…", cx)))
            })
            .children(known.iter().enumerate().map(|(at, notes)| {
                self.version(at, notes, cx)
                    .when(at > 0 && reached == Some(at), |this| {
                        this.anchor_scroll(Some(self.anchor.clone()))
                    })
            }))
            .children(self.problem(true, cx))
            .when(
                has_older && self.step != (Step::Failed { older: true }),
                |this| {
                    this.child(
                        settings_row(cx).child(
                            button("older-versions", "Older versions")
                                .disabled(is_loading)
                                .on_click(cx.listener(|this, _, _, cx| this.load(true, cx))),
                        ),
                    )
                },
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::preferences::wanted::tests::search;
    use crate::ui::session::tests::Told;
    use gpui_kit::TestAppContext;
    use std::prelude::v1::test;

    fn known(versions: &[&str]) -> Changelog {
        Changelog {
            versions: versions
                .iter()
                .map(|version| Notes {
                    version: (*version).to_owned(),
                    published: "2026-12-28T03:39:19Z".to_owned(),
                    text: format!("## New\n\n- Gate {version}"),
                })
                .collect(),
            is_whole: false,
        }
    }

    #[test]
    fn a_version_has_the_day_it_came_out() {
        assert_eq!(day("2026-12-08T03:39:19Z").unwrap(), "8 Dec 2026");
        assert_eq!(day("soon"), None);
    }

    #[gpui_kit::test]
    fn the_changelog_opens_your_version_and_the_newest_and_stays_without_github(
        cx: &mut TestAppContext,
    ) {
        let mut told = Told::new("changelog", cx);
        let hub = told.hub.clone();
        let view = told
            .cx
            .update(|_, cx| cx.new(|_| ChangelogView::new(hub.clone())));
        told.show(&view);
        let open = |view: &ChangelogView| {
            (0..view.known.versions.len())
                .filter(|&at| view.is_open(at))
                .collect::<Vec<_>>()
        };
        view.update(told.cx, |view, cx| {
            view.look(cx);
            assert!(view.known.versions.is_empty());
            view.heard(Err("offline".to_owned()), false, cx);
            assert!(view.problem(false, cx).is_some() && view.problem(true, cx).is_none());
            view.heard(Ok(known(&[RUNNING, "0.2.0", "0.1.0"])), false, cx);
            assert!(view.problem(false, cx).is_none());
            assert_eq!(open(view), [0]);
            view.heard(
                Ok(known(&["999.1.0", "999.0.0", RUNNING, "0.2.0", "0.1.0"])),
                false,
                cx,
            );
            assert_eq!(open(view), [0, 2]);
            view.show("999.0.0".to_owned(), cx);
            assert_eq!(open(view), [0, 1, 2]);
        });
        told.cx.run_until_parked();
        view.update(told.cx, |view, cx| {
            assert!(view.sought.is_none());
            view.show("999.2.0".to_owned(), cx);
        });
        told.cx.run_until_parked();
        view.read_with(told.cx, |view, _| assert!(view.sought.is_some()));
        told.cx.update(|_, cx| search("release notes", cx));
        view.update(told.cx, |_, cx| cx.notify());
        told.cx.run_until_parked();
        let later = told
            .cx
            .update(|_, cx| cx.new(|_| ChangelogView::new(hub.clone())));
        later.update(told.cx, |later, cx| {
            later.look(cx);
            later.heard(Err("offline".to_owned()), false, cx);
            assert_eq!(later.known.versions.len(), 5);
            assert_eq!(open(later), [0, 2]);
        });
        drop((view, later, hub));
        told.end();
    }
}
