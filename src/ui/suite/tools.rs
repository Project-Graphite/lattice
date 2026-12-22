use super::{SuitePage, action, chip};
use crate::devsuite::{self, Action, EnvKey, Setting};
use crate::theme::{Ink, MONO_FONT, ink};
use crate::ui::{Open, heading, row};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{Disableable, Sizable, WindowExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::collections::HashMap;

type Built = (bool, Option<String>);

fn outdated(built: &mut HashMap<String, Built>, field: &str, key: &EnvKey) -> bool {
    let now = (key.set, key.value.clone());
    built.insert(field.to_owned(), now.clone()) != Some(now)
}

impl SuitePage {
    pub(super) fn save_key(&mut self, key: String, window: &mut Window, cx: &mut Context<Self>) {
        let field = format!("env:{key}");
        let value = self.typed(&field, cx);
        if value.is_empty() {
            return;
        }
        let secret = self
            .panel
            .read(cx)
            .suite
            .env
            .iter()
            .any(|known| known.key == key && known.secret);
        if secret && let Some((input, _)) = self.fields.get(&field) {
            input.update(cx, |input, cx| input.set_value("", window, cx));
        }
        self.change(move |folder| devsuite::set_env(folder, &key, &value), cx);
        cx.notify();
    }

    fn setting_row(&self, setting: &Setting, ink: &Ink, cx: &mut Context<Self>) -> Div {
        let chosen = setting
            .choices
            .as_ref()
            .and_then(|choices| choices.get(&setting.value))
            .or(setting.about.as_ref())
            .cloned()
            .unwrap_or_default();
        h_flex()
            .gap_4()
            .py_1()
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .font_family(MONO_FONT)
                            .text_size(px(12.5))
                            .child(setting.key.clone()),
                    )
                    .child(div().text_size(px(11.5)).text_color(ink.muted).child(
                        if setting.from_environment {
                            "Set by an environment variable, which wins here".to_owned()
                        } else {
                            chosen
                        },
                    )),
            )
            .child(
                h_flex()
                    .p(px(2.))
                    .gap(px(2.))
                    .rounded(px(8.))
                    .bg(ink.raised)
                    .children(setting.options.iter().map(|option| {
                        let (key, value) = (setting.key.clone(), option.clone());
                        let on = *option == setting.value;
                        Button::new(SharedString::from(format!("{key}-{value}")))
                            .ghost()
                            .xsmall()
                            .label(value.clone())
                            .disabled(setting.from_environment)
                            .when(on, |this| this.bg(ink.outline_strong))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if on {
                                    return;
                                }
                                let (key, value) = (key.clone(), value.clone());
                                this.change(
                                    move |folder| devsuite::set_setting(folder, &key, &value),
                                    cx,
                                );
                            }))
                    })),
            )
    }

    fn env_row(
        &mut self,
        key: &EnvKey,
        ink: &Ink,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let (secret, value, set) = (key.secret, key.value.clone(), key.set);
        let name = format!("env:{}", key.key);
        if outdated(&mut self.built, &name, key) {
            self.fields.remove(&name);
        }
        let field = self.field(&name, window, cx, |window, cx| {
            InputState::new(window, cx)
                .masked(secret)
                .placeholder(match (secret, set) {
                    (true, true) => "Set. Type a new value to replace it",
                    _ => "Not set",
                })
                .default_value(value.unwrap_or_default())
        });
        let (save, remove) = (key.key.clone(), key.key.clone());
        v_flex()
            .gap_1()
            .py_1()
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div()
                            .font_family(MONO_FONT)
                            .text_size(px(12.5))
                            .child(key.key.clone()),
                    )
                    .child(match (&key.required, key.set) {
                        (Some(_), _) => chip("Required", ink.warning, ink),
                        (None, true) => chip("Set", ink.positive, ink),
                        (None, false) => chip("Not set", ink.muted, ink),
                    }),
            )
            .child(
                div().text_size(px(11.5)).text_color(ink.muted).child(
                    key.required
                        .clone()
                        .or_else(|| key.about.clone())
                        .unwrap_or_default(),
                ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .child(Input::new(&field).small().disabled(key.from_environment)),
                    )
                    .child(
                        Button::new(SharedString::from(format!("save-{save}")))
                            .outline()
                            .small()
                            .label("Save")
                            .disabled(key.from_environment)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.save_key(save.clone(), window, cx);
                            })),
                    )
                    .when(key.set && !key.from_environment, |this| {
                        this.child(
                            Button::new(SharedString::from(format!("remove-{remove}")))
                                .ghost()
                                .small()
                                .label("Remove")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    let key = remove.clone();
                                    this.change(
                                        move |folder| devsuite::set_env(folder, &key, ""),
                                        cx,
                                    );
                                })),
                        )
                    }),
            )
    }

    pub(super) fn settings_section(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let suite = self.panel.read(cx).suite.clone();
        if suite.settings.is_empty() {
            return v_flex().text_size(px(12.5)).text_color(ink.muted).child(
                "Start the console to change settings here, or open the settings file under Tools.",
            );
        }
        let mut groups: Vec<(&str, Vec<&Setting>)> = Vec::new();
        for setting in &suite.settings {
            match groups.iter_mut().find(|(name, _)| *name == setting.group) {
                Some((_, members)) => members.push(setting),
                None => groups.push((&setting.group, vec![setting])),
            }
        }
        let groups = groups
            .into_iter()
            .map(|(name, members)| {
                let rows = members
                    .into_iter()
                    .map(|setting| self.setting_row(setting, ink, cx))
                    .collect::<Vec<_>>();
                v_flex()
                    .gap_1()
                    .child(heading(name.to_owned(), cx).pt_2())
                    .children(rows)
            })
            .collect::<Vec<_>>();
        let mut keys = suite.env.iter().collect::<Vec<_>>();
        keys.sort_by_key(|key| key.required.is_none());
        let keys = keys
            .into_iter()
            .map(|key| self.env_row(key, ink, window, cx))
            .collect::<Vec<_>>();
        v_flex()
            .gap_2()
            .child(div().text_size(px(12.)).text_color(ink.muted).child(
                "Saved in the dev suite's own settings. Changing where a dependency runs needs everything stopped first.",
            ))
            .children(groups)
            .when(!keys.is_empty(), |this| {
                this.child(heading("Keys", cx).pt_3()).children(keys)
            })
    }

    fn confirm_run(
        &mut self,
        title: &'static str,
        told: &'static str,
        command: &'static [&'static str],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this = cx.entity();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let this = this.clone();
            dialog
                .title(title)
                .description(told)
                .show_cancel(true)
                .on_ok(move |_, _, cx| {
                    this.update(cx, |this, cx| {
                        let args = command.iter().map(|arg| (*arg).to_owned()).collect();
                        this.run("dev.ps1", args, cx);
                    });
                    true
                })
        });
        cx.notify();
    }

    pub(super) fn tools_section(&mut self, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let panel = self.panel.read(cx);
        let console = panel.suite.console.clone();
        let up = panel
            .suite
            .services
            .iter()
            .any(|service| service.state.is_up());
        let folder = panel.folder.clone();
        let script = |id: &'static str,
                      label: &'static str,
                      glyph,
                      command: &'static [&'static str],
                      cx: &mut Context<Self>| {
            action(id, label, glyph).on_click(cx.listener(move |this, _, _, cx| {
                let args = command.iter().map(|arg| (*arg).to_owned()).collect();
                this.run("dev.ps1", args, cx);
            }))
        };
        let group =
            |title: &'static str, cx: &Context<Self>| v_flex().gap_2().child(heading(title, cx));
        let setup = group("Set up and update", cx).child(
            h_flex()
                .gap_2()
                .flex_wrap()
                .child(
                    action("setup-all", "Set up everything", IconName::Package)
                        .disabled(up)
                        .tooltip("Packages, dependencies, every service and migrations. Stop everything first")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.run("dev.ps1", vec!["setup".to_owned()], cx);
                        })),
                )
                .child(
                    action("models", "Download the models", IconName::ArrowDownToLine).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.everything(Action::DownloadModels, cx);
                        }),
                    ),
                )
                .child(script("versions", "Compare versions", IconName::ListChecks, &["versions"], cx))
                .child(
                    action("versions-apply", "Update versions", IconName::ArrowUpFromLine).on_click(
                        cx.listener(|this, _, window, cx| {
                            this.confirm_run(
                                "Update versions?",
                                "The suite's files are changed to match the versions its services define.",
                                &["versions", "apply"],
                                window,
                                cx,
                            );
                        }),
                    ),
                )
                .child(script("vscode", "Install the VS Code extension", IconName::Code, &["vscode"], cx)),
        );
        let checks = group("Check and clean", cx).child(
            h_flex()
                .gap_2()
                .flex_wrap()
                .child(script("status", "Status", IconName::Info, &["status"], cx))
                .when(self.tests, |this| {
                    this.child(
                        action("tests", "Run its tests", IconName::CircleCheck).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.run(r"tests\run.ps1", Vec::new(), cx);
                            }),
                        ),
                    )
                })
                .child(script("clean", "Clean logs", IconName::Eraser, &["clean"], cx))
                .child(
                    action("clean-venvs", "Remove Python environments", IconName::Trash).on_click(
                        cx.listener(|this, _, window, cx| {
                            this.confirm_run(
                                "Remove every Python environment?",
                                "Each service's .venv folder is deleted. Set up everything builds them again.",
                                &["clean-venvs"],
                                window,
                                cx,
                            );
                        }),
                    ),
                )
                .child(script("menu", "Terminal menu", IconName::SquareTerminal, &["terminal"], cx))
                .child(script("help", "Command reference", IconName::BookOpen, &["help"], cx)),
        );
        let consoles = group("Console", cx).child(h_flex().gap_2().flex_wrap().map(|this| {
            match console {
                Some(url) => this
                    .child(
                        action("open-console", "Open it in a tab", IconName::ExternalLink)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.open(Open::Web(url.clone()), cx);
                            })),
                    )
                    .child(
                        action("stop-console", "Stop it", IconName::CircleStop)
                            .tooltip("The services keep running")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.change(devsuite::stop_console, cx);
                            })),
                    ),
                None => this.child(
                    action("tools-console", "Start it", IconName::Play).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.panel.update(cx, |panel, cx| panel.start_console(cx));
                        },
                    )),
                ),
            }
        }));
        let files =
            group("Files", cx)
                .gap_0()
                .children(
                    self.files
                        .clone()
                        .into_iter()
                        .enumerate()
                        .map(|(at, file)| {
                            let shown = folder
                                .as_deref()
                                .and_then(|folder| file.strip_prefix(folder).ok())
                                .unwrap_or(&file)
                                .display()
                                .to_string();
                            row(("env-file", at), false, cx)
                                .h(px(28.))
                                .rounded(px(6.))
                                .cursor_pointer()
                                .font_family(MONO_FONT)
                                .text_size(px(12.))
                                .child(shown)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.open(Open::File(file.clone()), cx);
                                }))
                        }),
                );
        v_flex()
            .gap_5()
            .child(setup)
            .child(checks)
            .child(consoles)
            .child(files)
            .child(
                h_flex()
                    .gap_3()
                    .text_size(px(12.))
                    .text_color(ink.muted)
                    .child(div().flex_1().min_w_0().truncate().child(
                        folder.map_or_else(String::new, |folder| folder.display().to_string()),
                    ))
                    .child(
                        action("choose-suite", "Use another folder", IconName::FolderOpen)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.panel.update(cx, |panel, cx| panel.choose(cx));
                            })),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn a_key_field_is_rebuilt_only_when_the_suite_says_something_new() {
        let mut built = HashMap::new();
        let mut key = EnvKey::default();
        assert!(outdated(&mut built, "env:PRICE", &key));
        assert!(!outdated(&mut built, "env:PRICE", &key));
        key.set = true;
        key.value = Some("one".to_owned());
        assert!(outdated(&mut built, "env:PRICE", &key));
        assert!(!outdated(&mut built, "env:PRICE", &key));
        key.value = Some("two".to_owned());
        assert!(outdated(&mut built, "env:PRICE", &key));
    }
}
