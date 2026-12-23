use super::preferences::wanted;
use super::{Hub, HubEvent, Open, icon, setting, settings_section};
use crate::theme::ink;
use crate::updates::{self, RUNNING, Release};
use crate::versions::{self, Install, is_installed};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, Sizable, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

const FIRST_LOOK: Duration = Duration::from_secs(30);
const EVERY: Duration = Duration::from_secs(12 * 60 * 60);
const DRAW_EVERY: Duration = Duration::from_millis(250);
const MB: f64 = 1024. * 1024.;
const DOCUMENTS: [(&str, &str, &str); 3] = [
    ("licence", "Licence", "LICENSE"),
    ("notices", "Third-party notices", "THIRD-PARTY-NOTICES.txt"),
    ("privacy", "Privacy", "PRIVACY.md"),
];

#[derive(Clone, Debug, Default, PartialEq)]
pub enum Step {
    #[default]
    Unknown,
    Looking,
    Current,
    Found,
    Updating,
    Installed,
    Failed(String),
}

#[derive(Default)]
pub struct Update {
    step: Step,
    release: Option<Release>,
    received: Arc<AtomicU64>,
    shown: bool,
    custom: bool,
    _watching: Option<Task<()>>,
}

impl Update {
    fn received(&self) -> u64 {
        self.received.load(Ordering::Relaxed)
    }

    pub fn is_installing(&self) -> bool {
        self.step == Step::Updating
            && self
                .release
                .as_ref()
                .is_some_and(|release| self.received() == release.size)
    }

    fn found(
        &mut self,
        found: Result<Option<Release>, String>,
        asked: bool,
        put_off: Option<String>,
    ) {
        self.step = match found {
            Ok(Some(release)) => {
                self.shown |= asked || put_off.as_ref() != Some(&release.version);
                self.release = Some(release);
                Step::Found
            }
            Ok(None) => Step::Current,
            Err(_) if !asked && self.release.is_some() => Step::Found,
            Err(problem) => Step::Failed(problem),
        };
    }

    pub fn waits(&self) -> Option<&'static str> {
        match self.step {
            _ if self.shown => None,
            Step::Found => Some("Update"),
            Step::Updating => Some("Updating"),
            Step::Installed => Some("Restart to update"),
            _ => None,
        }
    }

    fn says(&self) -> String {
        let version = self
            .release
            .as_ref()
            .map(|release| release.version.as_str())
            .unwrap_or_default();
        match &self.step {
            Step::Unknown => String::new(),
            Step::Looking => "Looking for a newer version".to_owned(),
            Step::Current => "This is the newest version".to_owned(),
            Step::Found if self.custom => {
                format!("Lattice {version} is out. It replaces the version you built.")
            }
            Step::Found => format!("Lattice {version} is out"),
            Step::Updating if self.is_installing() => format!("Putting Lattice {version} in place"),
            Step::Updating => format!("Getting Lattice {version}"),
            Step::Installed => {
                format!("Lattice {version} is in place and starts the next time you open Lattice")
            }
            Step::Failed(problem) => problem.clone(),
        }
    }
}

impl Hub {
    pub(super) fn watch_releases(&mut self, cx: &mut Context<Self>) {
        if !is_installed() {
            return;
        }
        self.update._watching = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(FIRST_LOOK).await;
            while this
                .update(cx, |this, cx| {
                    if this.settings.check_updates {
                        this.look_for_update(false, cx);
                    }
                })
                .is_ok()
            {
                cx.background_executor().timer(EVERY).await;
            }
        }));
    }

    fn look_for_update(&mut self, asked: bool, cx: &mut Context<Self>) {
        if matches!(
            self.update.step,
            Step::Looking | Step::Updating | Step::Installed
        ) {
            return;
        }
        self.update.step = Step::Looking;
        cx.notify();
        let looking = cx.background_spawn(async {
            (
                updates::newer(),
                versions::program().is_ok_and(|exe| Install { exe }.is_custom()),
            )
        });
        cx.spawn(async move |this, cx| {
            let (found, custom) = looking.await;
            this.update(cx, |this, cx| {
                let put_off = this.state.update_put_off.clone();
                this.update.found(found, asked, put_off);
                this.update.custom = custom;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn take_update(&mut self, cx: &mut Context<Self>) {
        let Some(release) = self.update.release.clone() else {
            return self.look_for_update(true, cx);
        };
        self.update.step = Step::Updating;
        self.update.shown = true;
        self.update.received.store(0, Ordering::Relaxed);
        cx.notify();
        let data = self.paths.data.clone();
        let saved = [self.paths.settings.clone(), self.paths.state.clone()];
        let received = self.update.received.clone();
        let updating = cx
            .background_spawn(async move { updates::install(&release, &data, &saved, &received) });
        let drawing = cx.spawn(async move |this, cx| {
            while this.update(cx, |_, cx| cx.notify()).is_ok() {
                cx.background_executor().timer(DRAW_EVERY).await;
            }
        });
        cx.spawn(async move |this, cx| {
            let updated = updating.await;
            drop(drawing);
            this.update(cx, |this, cx| {
                this.update.step = match updated {
                    Ok(()) => Step::Installed,
                    Err(problem) => Step::Failed(problem),
                };
                this.update.shown = true;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn put_off_update(&mut self, cx: &mut Context<Self>) {
        self.update.shown = false;
        self.state.update_put_off = self
            .update
            .release
            .as_ref()
            .map(|release| release.version.clone());
        self.save_state(cx);
        cx.notify();
    }

    pub fn show_update(&mut self, cx: &mut Context<Self>) {
        self.update.shown = true;
        cx.notify();
    }

    fn restart(&mut self, cx: &mut Context<Self>) {
        cx.emit(HubEvent::Restart);
    }
}

fn act(
    hub: &Entity<Hub>,
    what: impl Fn(&mut Hub, &mut Context<Hub>) + 'static,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let hub = hub.clone();
    move |_, _, cx| hub.update(cx, |hub, cx| what(hub, cx))
}

fn next_step(hub: &Entity<Hub>, cx: &App) -> Option<Button> {
    match &hub.read(cx).update.step {
        Step::Found => Some(
            Button::new("take-update")
                .label("Update")
                .on_click(act(hub, Hub::take_update)),
        ),
        Step::Installed => Some(
            Button::new("restart")
                .label("Restart now")
                .on_click(act(hub, Hub::restart)),
        ),
        Step::Failed(_) => Some(
            Button::new("again")
                .label("Try again")
                .on_click(act(hub, Hub::take_update)),
        ),
        _ => None,
    }
}

pub fn bar(hub: &Entity<Hub>, cx: &App) -> Option<Div> {
    let ink = ink(cx);
    let update = &hub.read(cx).update;
    if !update.shown {
        return None;
    }
    let release = update.release.as_ref()?;
    let page = release.page.clone();
    let failed = matches!(update.step, Step::Failed(_));
    Some(
        h_flex()
            .h(px(38.))
            .flex_shrink_0()
            .px_3()
            .gap_3()
            .bg(ink.raised)
            .border_t_1()
            .border_color(ink.outline_strong)
            .text_size(px(12.5))
            .child(
                icon(
                    if failed {
                        IconName::TriangleAlert
                    } else {
                        IconName::ArrowDownToLine
                    },
                    14.,
                )
                .text_color(if failed { ink.danger } else { ink.text }),
            )
            .child(div().min_w_0().truncate().child(update.says()))
            .when(
                update.step == Step::Updating && !update.is_installing(),
                |this| {
                    this.child(
                        div()
                            .w(px(140.))
                            .h(px(4.))
                            .flex_shrink_0()
                            .rounded_full()
                            .bg(ink.outline_strong)
                            .child(
                                div()
                                    .h_full()
                                    .rounded_full()
                                    .bg(ink.text)
                                    .w(relative(update.received() as f32 / release.size as f32)),
                            ),
                    )
                    .child(div().flex_shrink_0().text_color(ink.muted).child(format!(
                        "{:.0} of {:.0} MB",
                        update.received() as f64 / MB,
                        release.size as f64 / MB
                    )))
                },
            )
            .child(div().flex_1())
            .when(update.step == Step::Found, |this| {
                this.child(
                    Button::new("whats-new")
                        .small()
                        .ghost()
                        .label("What's new")
                        .on_click(act(hub, move |hub, cx| {
                            hub.open(Open::Web(page.clone()), cx);
                        })),
                )
            })
            .children(next_step(hub, cx).map(|button| button.small().primary()))
            .child(
                Button::new("later")
                    .small()
                    .ghost()
                    .label(if update.step == Step::Updating {
                        "Hide"
                    } else {
                        "Later"
                    })
                    .on_click(act(hub, Hub::put_off_update)),
            ),
    )
}

pub fn about(hub: &Entity<Hub>, cx: &App) -> Div {
    let ink = ink(cx);
    let Hub {
        update, settings, ..
    } = hub.read(cx);
    let note = |text: String| {
        div()
            .flex_1()
            .min_w_0()
            .text_size(px(12.))
            .text_color(ink.muted)
            .child(text)
    };
    settings_section("About", cx)
        .child(
            setting("Version")
                .child(RUNNING)
                .child(next_step(hub, cx).map_or_else(
                    || {
                        Button::new("look")
                            .small()
                            .label("Look for updates")
                            .disabled(
                                !is_installed()
                                    || matches!(update.step, Step::Looking | Step::Updating),
                            )
                            .on_click(act(hub, |hub, cx| hub.look_for_update(true, cx)))
                    },
                    Sizable::small,
                ))
                .child(note(if is_installed() {
                    update.says()
                } else {
                    "Only an installed Lattice can update itself".to_owned()
                })),
        )
        .child(
            setting("Look by itself")
                .child(
                    Switch::new("check-updates")
                        .small()
                        .checked(settings.check_updates)
                        .on_click({
                            let hub = hub.clone();
                            move |on: &bool, _, cx| {
                                hub.update(cx, |hub, cx| {
                                    hub.change_settings(|now| now.check_updates = *on, cx);
                                });
                            }
                        }),
                )
                .child(note(
                    "Asks GitHub for the newest version twice a day and never installs on its own."
                        .to_owned(),
                )),
        )
        .when(wanted::setting("Licence", cx), |section| {
            section
                .child(
                    h_flex()
                        .gap_2()
                        .children(DOCUMENTS.map(|(id, label, file)| {
                            Button::new(id)
                                .small()
                                .label(label)
                                .on_click(act(hub, move |hub, cx| {
                                    match versions::program() {
                                        Ok(exe) => hub.open(Open::File(exe.with_file_name(file)), cx),
                                        Err(error) => hub.fail(error.to_string(), cx),
                                    }
                                }))
                        }))
                        .child(
                            Button::new("source-code")
                                .small()
                                .label("Source code")
                                .on_click(act(hub, |hub, cx| {
                                    hub.open(Open::Web(crate::ask::REPOSITORY.to_owned()), cx);
                                })),
                        ),
                )
                .child(note(
                    "Lattice is free, open-source software from Project Graphite, under the MIT licence and without a warranty. It is independent: Anthropic, OpenAI, Google and Microsoft did not make it and do not endorse it. Their product names belong to them."
                        .to_owned(),
                ))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn a_new_version_shows_once_until_it_is_put_off_and_stays_reachable() {
        let out = |version: &str| {
            Ok(Some(Release {
                version: version.to_owned(),
                size: 10,
                ..Release::default()
            }))
        };
        let offline = || Err("offline".to_owned());
        let put_off = || Some("2.0.0".to_owned());
        let mut update = Update::default();
        update.found(offline(), false, None);
        assert_eq!(update.step, Step::Failed("offline".to_owned()));
        assert!(!update.shown && update.waits().is_none());
        update.found(out("2.0.0"), false, None);
        assert!(update.shown && update.waits().is_none());
        update.shown = false;
        update.found(out("2.0.0"), false, put_off());
        assert!(!update.shown);
        assert_eq!(update.waits(), Some("Update"));
        update.found(offline(), false, put_off());
        assert_eq!(update.waits(), Some("Update"));
        update.found(out("2.1.0"), false, put_off());
        assert!(update.shown);
        update.shown = false;
        update.found(out("2.0.0"), true, put_off());
        assert!(update.shown);
        update.step = Step::Updating;
        update.received.store(9, Ordering::Relaxed);
        assert!(!update.is_installing());
        update.received.store(10, Ordering::Relaxed);
        assert!(update.is_installing());
    }
}
