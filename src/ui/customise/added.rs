use super::{CARDS, card, note};
use crate::shared_mods;
use crate::theme::{corner, ink, mono};
use crate::ui::controls::columns;
use crate::ui::parts::{HubExt, button, confirm, quiet, small_button, tinted};
use crate::ui::shared_icons::shared_icon;
use crate::ui::shared_mods::SharedMods;
use crate::ui::{Hub, Open, icon, meter, tool};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable, Sizable, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use graphite_mods::{Fields, Kind, Listed, Offer, Request, State};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

const FINDING: &str = "find on GitHub";

pub struct Card {
    pub icon: IconName,
    pub name: String,
    pub about: String,
    pub on: bool,
    pub tools: Vec<AnyElement>,
    pub inside: Vec<AnyElement>,
}

pub fn mod_card(shown: Card, cx: &App) -> Div {
    let ink = ink(cx);
    card(cx)
        .p_3()
        .gap_1p5()
        .child(
            h_flex()
                .gap_2()
                .text_color(if shown.on { ink.text } else { ink.muted })
                .child(icon(shown.icon, 15.).flex_shrink_0())
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(13.5))
                        .font_medium()
                        .child(shown.name),
                )
                .children(shown.tools),
        )
        .when(!shown.about.is_empty(), |this| {
            this.child(note(shown.about, cx))
        })
        .children(shown.inside)
}

pub fn boxed(cx: &App) -> Div {
    v_flex()
        .p_3()
        .gap_2()
        .rounded(corner(8.))
        .bg(ink(cx).raised)
}

pub fn runs((when, what): (String, String), cx: &App) -> Div {
    v_flex()
        .gap_0p5()
        .child(note(when, cx))
        .child(div().font_family(mono(cx)).text_size(px(12.)).child(what))
}

fn may((when, what): (String, String), cx: &App) -> Div {
    v_flex()
        .gap_0p5()
        .child(div().text_size(px(12.5)).child(when))
        .when(!what.is_empty(), |this| this.child(note(what, cx)))
}

fn said_by(fields: &Fields, name: &str) -> String {
    let said = fields.get(name).and_then(Value::as_str);
    said.unwrap_or_default().to_owned()
}

fn by(author: &str, version: &str) -> String {
    let parts = [author, version]
        .into_iter()
        .filter(|part| !part.is_empty());
    parts.collect::<Vec<_>>().join(", ")
}

enum Field {
    Line(Entity<InputState>),
    Lines(Entity<TextareaState>),
}

fn owner(listed: &Listed) -> String {
    format!("{}/{}", listed.source, listed.id)
}

impl Field {
    fn value(&self, cx: &App) -> String {
        match self {
            Self::Line(input) => input.read(cx).value(),
            Self::Lines(input) => input.read(cx).value(),
        }
        .trim()
        .to_owned()
    }
}

pub struct Added {
    hub: Entity<Hub>,
    shared: Entity<SharedMods>,
    link: Entity<InputState>,
    found: Option<Fields>,
    fields: HashMap<(String, String), (Field, String, String, Subscription)>,
    open: HashSet<String>,
    _subscriptions: [Subscription; 2],
}

impl Added {
    pub fn new(hub: Entity<Hub>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let shared = hub.read(cx).shared.clone();
        let link =
            cx.new(|cx| InputState::new(window, cx).placeholder("owner/name or its address"));
        Self {
            _subscriptions: [
                cx.observe(&shared, |_, _, cx| cx.notify()),
                cx.subscribe_in(&link, window, |this, _, event, _, cx| match event {
                    InputEvent::PressEnter { .. } => this.find(cx),
                    InputEvent::Change => cx.notify(),
                    _ => {}
                }),
            ],
            hub,
            shared,
            link,
            found: None,
            fields: HashMap::new(),
            open: HashSet::new(),
        }
    }

    pub fn unfold(&mut self, id: String, cx: &mut Context<Self>) {
        self.open.insert(id);
        cx.notify();
    }

    fn change(&self, about: &str, request: Request, cx: &mut Context<Self>) {
        self.shared
            .update(cx, |shared, cx| shared.change(about, request, cx));
    }

    fn find(&mut self, cx: &mut Context<Self>) {
        let link = self.link.read(cx).value().trim().to_owned();
        if link.is_empty() {
            return;
        }
        self.found = None;
        let this = cx.weak_entity();
        self.shared.update(cx, |shared, cx| {
            shared.said.remove(FINDING);
            shared.busy.insert(FINDING.to_owned());
            let reading = cx.weak_entity();
            shared.ask(Request::Find { link }, cx, move |answer, cx| {
                let problem = answer.as_ref().err().cloned();
                reading
                    .update(cx, |shared, cx| {
                        shared.busy.remove(FINDING);
                        let said = problem.map(|problem| (FINDING.to_owned(), (problem, true)));
                        shared.said.extend(said);
                        cx.notify();
                    })
                    .ok();
                this.update(cx, |this, cx| {
                    this.found = answer.ok().and_then(|entry| entry.as_object().cloned());
                    cx.notify();
                })
                .ok();
            });
        });
        cx.notify();
    }

    fn remove(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let mods = self.shared.read(cx).mods.clone();
        let Some(listed) = mods.iter().find(|listed| listed.id == id) else {
            return;
        };
        let told = match listed.kind {
            Kind::Personal => format!(
                "Lattice switches it off and forgets its settings. You put its folder there yourself, so it stays: {}",
                listed.folder.display()
            ),
            Kind::Got => {
                "Its files, settings and data are deleted, unless another app has it on.".to_owned()
            }
        };
        let id = id.to_owned();
        confirm(
            &cx.entity(),
            format!("Remove {}?", listed.name),
            told,
            "Remove it",
            move |this, _, cx| {
                let request = Request::Remove {
                    mod_id: id.clone(),
                    data: true,
                };
                this.change(&id, request, cx);
            },
            window,
            cx,
        );
    }

    fn get(&mut self, entry: &Fields, why: &str, window: &mut Window, cx: &mut Context<Self>) {
        let id = said_by(entry, "id");
        let ticket = said_by(entry, "ticket");
        let get = Request::Get {
            mod_id: id.clone(),
            source: said_by(entry, "source"),
            ticket,
            replace: !why.is_empty(),
        };
        if why.is_empty() {
            return self.change(&id, get, cx);
        }
        confirm(
            &cx.entity(),
            format!("Add {}?", said_by(entry, "name")),
            format!("{why}."),
            "Replace it",
            move |this, _, cx| this.change(&id, get.clone(), cx),
            window,
            cx,
        );
    }

    fn settings(listed: &Listed) -> impl Iterator<Item = (String, &Fields)> {
        listed
            .settings
            .iter()
            .map(|setting| (said_by(setting, "key"), setting))
    }

    pub fn prepare(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mods = self.shared.read(cx).mods.clone();
        for listed in mods.iter() {
            for (key, setting) in Self::settings(listed) {
                let place = (owner(listed), key);
                let ask = said_by(setting, "ask");
                if ask == "switch" {
                    self.fields.remove(&place);
                    continue;
                }
                let value = said_by(setting, "value");
                if let Some((field, began, asked, _)) = self.fields.get_mut(&place)
                    && *asked == ask
                    && (*began == value || field.value(cx) == value)
                {
                    *began = value;
                    continue;
                }
                let began = value.clone();
                let hint = match setting.get("set") {
                    Some(set) if *set == true => "Kept. Type a new one to change it".to_owned(),
                    _ => said_by(setting, "hint"),
                };
                let field = if ask == "lines" {
                    let input = cx.new(|cx| {
                        TextareaState::new(window, cx)
                            .auto_grow(2, 6)
                            .placeholder(hint)
                            .default_value(value)
                    });
                    let typing = cx.observe(&input, |_, _, cx| cx.notify());
                    (Field::Lines(input), began, ask, typing)
                } else {
                    let input = cx.new(|cx| {
                        InputState::new(window, cx)
                            .placeholder(hint)
                            .default_value(value)
                            .masked(ask == "secret")
                    });
                    let of = listed.id.clone();
                    let typing =
                        cx.subscribe_in(&input, window, move |this, _, event, _, cx| match event {
                            InputEvent::PressEnter { .. } => this.save(&of, cx),
                            InputEvent::Change => cx.notify(),
                            _ => {}
                        });
                    (Field::Line(input), began, ask, typing)
                };
                self.fields.insert(place, field);
            }
        }
    }

    fn typed(&self, listed: &Listed, cx: &App) -> Fields {
        Self::settings(listed)
            .filter_map(|(key, setting)| {
                let place = (owner(listed), key.clone());
                let value = self.fields.get(&place)?.0.value(cx);
                (value != said_by(setting, "value"))
                    .then(|| (key, Some(value).filter(|value| !value.is_empty()).into()))
            })
            .collect()
    }

    fn save(&mut self, id: &str, cx: &mut Context<Self>) {
        let mods = &self.shared.read(cx).mods;
        let Some(listed) = mods.iter().find(|listed| listed.id == id) else {
            return;
        };
        let values = self.typed(listed, cx);
        let secrets = Self::settings(listed)
            .filter(|(key, setting)| {
                said_by(setting, "ask") == "secret" && values.contains_key(key)
            })
            .map(|(key, _)| (owner(listed), key))
            .collect::<Vec<_>>();
        if values.is_empty() {
            return;
        }
        for secret in secrets {
            self.fields.remove(&secret);
        }
        let mod_id = id.to_owned();
        self.change(id, Request::Settings { mod_id, values }, cx);
    }

    fn set(&self, id: &str, key: &str, value: Value, cx: &mut Context<Self>) {
        let request = Request::Settings {
            mod_id: id.to_owned(),
            values: Fields::from_iter([(key.to_owned(), value)]),
        };
        self.change(id, request, cx);
    }

    fn setting(&self, listed: &Listed, key: &str, setting: &Fields, cx: &mut Context<Self>) -> Div {
        let id = SharedString::from(format!("{} {key}", listed.id));
        let (of, changed) = (listed.id.clone(), key.to_owned());
        let title = said_by(setting, "title");
        let place = (owner(listed), key.to_owned());
        let field = match self.fields.get(&place) {
            None => {
                let is_on = setting.get("value") == Some(&Value::Bool(true));
                return h_flex()
                    .gap_3()
                    .justify_between()
                    .text_size(px(12.5))
                    .child(div().min_w_0().child(title))
                    .child(Switch::new(id).small().checked(is_on).on_click(cx.listener(
                        move |this, &on: &bool, _, cx| {
                            this.set(&of, &changed, on.into(), cx);
                        },
                    )));
            }
            Some((Field::Line(input), ..)) => Input::new(input).small().into_any_element(),
            Some((Field::Lines(input), ..)) => {
                Textarea::new(input).text_size(px(12.5)).into_any_element()
            }
        };
        let is_kept = setting.get("set") == Some(&Value::Bool(true));
        v_flex()
            .gap_1()
            .child(
                h_flex()
                    .justify_between()
                    .text_size(px(12.5))
                    .child(title)
                    .when(is_kept, |this| {
                        this.child(small_button(id, "Forget it").ghost().on_click(cx.listener(
                            move |this, _, _, cx| {
                                this.fields.remove(&place);
                                this.set(&of, &changed, Value::Null, cx);
                            },
                        )))
                    }),
            )
            .child(field)
    }

    fn asked(&self, listed: &Listed, cx: &mut Context<Self>) -> Div {
        let drawn = Self::settings(listed)
            .map(|(key, setting)| self.setting(listed, &key, setting, cx))
            .collect::<Vec<_>>();
        let id = listed.id.clone();
        v_flex()
            .gap_2()
            .when(!listed.help.is_empty(), |this| {
                this.child(note(listed.help.clone(), cx))
            })
            .children(drawn)
            .when(!self.typed(listed, cx).is_empty(), |this| {
                this.child(
                    h_flex().justify_end().child(
                        small_button(SharedString::from(format!("{id} save")), "Save")
                            .primary()
                            .on_click(cx.listener(move |this, _, _, cx| this.save(&id, cx))),
                    ),
                )
            })
    }

    fn tools(&self, listed: &Listed, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let id = |part: &str| SharedString::from(format!("{} {part}", listed.id));
        let (more, removed) = (listed.id.clone(), listed.id.clone());
        let (turned, agreed) = (listed.id.clone(), listed.fingerprint.clone());
        let folder = listed.folder.clone();
        let homepage = listed.homepage.clone();
        let hub = self.hub.clone();
        let is_own = listed.kind == Kind::Personal;
        let can_turn = listed.on || !listed.fingerprint.is_empty() && listed.state != State::Unfit;
        let mut tools = Vec::<Button>::new();
        if listed.on {
            tools.push(
                tool(
                    id("more"),
                    IconName::Info,
                    "What it may do, and its settings",
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !this.open.remove(&more) {
                        this.open.insert(more.clone());
                    }
                    cx.notify();
                })),
            );
        }
        if !homepage.is_empty() {
            tools.push(
                tool(id("page"), IconName::Globe, "Its page on the web")
                    .on_click(move |_, _, cx| hub.open(Open::Web(homepage.clone()), cx)),
            );
        }
        if is_own {
            tools.push(
                tool(id("folder"), IconName::FolderOpen, "Open its folder")
                    .on_click(move |_, _, cx| cx.open_with_system(&folder)),
            );
        }
        tools.push(
            tool(id("remove"), IconName::Trash, "Remove").on_click(
                cx.listener(move |this, _, window, cx| this.remove(&removed, window, cx)),
            ),
        );
        let is_busy = self.shared.read(cx).busy.contains(&listed.id);
        let switch = Switch::new(id("on"))
            .small()
            .checked(listed.on)
            .disabled(!can_turn || is_busy)
            .on_click(cx.listener(move |this, &on: &bool, _, cx| {
                let request = Request::Turn {
                    mod_id: turned.clone(),
                    on,
                    agreed: agreed.clone(),
                };
                this.change(&turned, request, cx);
            }));
        tools
            .into_iter()
            .map(IntoElement::into_any_element)
            .chain([switch.into_any_element()])
            .collect()
    }

    fn progress(&self, id: &str, part: f64, cx: &mut Context<Self>) -> Div {
        let mod_id = id.to_owned();
        h_flex()
            .gap_3()
            .child(
                div()
                    .id(SharedString::from(format!("{id} progress")))
                    .flex_1()
                    .child(meter(part * 100., cx)),
            )
            .child(
                small_button(SharedString::from(format!("{id} cancel")), "Cancel")
                    .ghost()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let mod_id = mod_id.clone();
                        this.shared.update(cx, |shared, cx| {
                            shared.ask(Request::Cancel { mod_id }, cx, |_, _| {});
                        });
                    })),
            )
    }

    fn one(&self, listed: &Listed, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let shared = self.shared.read(cx);
        let said = shared.said.get(&listed.id).cloned();
        let of_this = |offer: &&Offer| said_by(&offer.entry, "id") == listed.id;
        let getting = shared
            .offers
            .iter()
            .filter(of_this)
            .find_map(|offer| offer.getting);
        let is_open = !listed.on || self.open.contains(&listed.id);
        let asks_now = listed.on && (is_open || listed.state == State::Setup);
        let part = shared_mods::for_lattice(listed).map(|part| part.manifest);
        let wrong = part.as_ref().and_then(|part| part.as_ref().err().cloned());
        let color = match listed.state {
            State::Off | State::Ready | State::Starting => ink.muted,
            _ => ink.warning,
        };
        let mut inside = Vec::new();
        if !listed.words.is_empty() {
            inside.push(tinted(12., color, listed.words.clone()).into_any_element());
        }
        inside.extend(wrong.map(|wrong| tinted(12., ink.danger, wrong).into_any_element()));
        inside.extend(said.map(|(said, is_bad)| {
            tinted(12., if is_bad { ink.danger } else { ink.muted }, said).into_any_element()
        }));
        if let Some(part) = getting {
            inside.push(self.progress(&listed.id, part, cx).into_any_element());
        } else if let Some(newer) = &listed.newer {
            let mod_id = listed.id.clone();
            inside.push(
                h_flex()
                    .gap_3()
                    .justify_between()
                    .child(note(format!("Version {newer} is available"), cx))
                    .child(
                        small_button(SharedString::from(format!("{mod_id} update")), "Update")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let request = Request::Update {
                                    mod_id: mod_id.clone(),
                                };
                                this.change(&mod_id, request, cx);
                            })),
                    )
                    .into_any_element(),
            );
        }
        if is_open {
            let code = part.and_then(Result::ok);
            let code = code.map(|part| crate::mods::may_run(&part, &[]));
            inside.push(
                boxed(cx)
                    .children(
                        shared_mods::may_do(listed)
                            .into_iter()
                            .map(|line| may(line, cx)),
                    )
                    .children(code.into_iter().flatten().map(|line| runs(line, cx)))
                    .child(quiet(12., by(&listed.author, &listed.version), cx))
                    .into_any_element(),
            );
        }
        if asks_now && !listed.settings.is_empty() {
            inside.push(self.asked(listed, cx).into_any_element());
        }
        mod_card(
            Card {
                icon: shared_icon(&listed.icon),
                name: listed.name.clone(),
                about: listed.about.clone(),
                on: listed.on,
                tools: self.tools(listed, cx),
                inside,
            },
            cx,
        )
    }

    pub fn cards(&self, cx: &mut Context<Self>) -> Vec<Div> {
        let mods = self.shared.read(cx).mods.clone();
        mods.iter().map(|listed| self.one(listed, cx)).collect()
    }

    fn offer(
        &self,
        entry: &Fields,
        getting: Option<f64>,
        fits: bool,
        why: &str,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = said_by(entry, "id");
        let shared = self.shared.read(cx);
        let said = shared.said.get(&id).cloned();
        let is_busy = shared.busy.contains(&id);
        let (wanted, replaced) = (entry.clone(), why.to_owned());
        let add = small_button(SharedString::from(format!("{id} add")), "Add")
            .disabled(!fits || is_busy)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.get(&wanted, &replaced, window, cx);
            }));
        let source = said_by(entry, "source");
        let source = source.strip_prefix("github.").map(|from| {
            let from = from.replacen('.', "/", 1);
            format!("From github.com/{from}. Add it only when you trust who made it.")
        });
        let about = by(&said_by(entry, "author"), &said_by(entry, "version"));
        let inside = [
            Some(quiet(12., about, cx)),
            source.map(|source| note(source, cx)),
            (!why.is_empty()).then(|| note(why.to_owned(), cx)),
            said.map(|(said, _)| tinted(12., ink(cx).danger, said)),
            getting.map(|part| self.progress(&id, part, cx)),
        ];
        mod_card(
            Card {
                icon: shared_icon(&said_by(entry, "icon")),
                name: said_by(entry, "name"),
                about: said_by(entry, "about"),
                on: false,
                tools: vec![add.into_any_element()],
                inside: inside
                    .into_iter()
                    .flatten()
                    .map(IntoElement::into_any_element)
                    .collect(),
            },
            cx,
        )
    }

    pub fn more(&self, cx: &mut Context<Self>) -> Div {
        let shared = self.shared.read(cx);
        let offers = shared.offers.clone();
        let is_here = |id: &str| shared.mods.iter().any(|listed| listed.id == id);
        let found = self
            .found
            .as_ref()
            .filter(|found| !is_here(&said_by(found, "id")));
        let is_finding = shared.busy.contains(FINDING);
        let problem = shared.said.get(FINDING).cloned();
        let has_link = !self.link.read(cx).value().trim().is_empty();
        let offered = offers
            .iter()
            .filter(|offer| offer.here.is_none())
            .map(|offer| {
                let mut entry = offer.entry.clone();
                entry.insert("source".to_owned(), offer.source.clone().into());
                self.offer(&entry, offer.getting, offer.fits, &offer.why, cx)
            })
            .collect::<Vec<_>>();
        let found = found.map(|found| self.offer(found, None, true, "", cx));
        v_flex()
            .gap_3()
            .when(!offered.is_empty(), |this| {
                this.child(columns("offered-mods", 480., CARDS, offered))
            })
            .child(
                h_flex()
                    .gap_2()
                    .max_w(px(560.))
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(px(13.))
                            .child("Add from GitHub"),
                    )
                    .child(Input::new(&self.link).small().flex_1())
                    .child(
                        button("find-mod", if is_finding { "Looking" } else { "Find" })
                            .disabled(is_finding || !has_link)
                            .on_click(cx.listener(|this, _, _, cx| this.find(cx))),
                    ),
            )
            .children(problem.map(|(problem, _)| tinted(12., ink(cx).danger, problem)))
            .children(found.map(|found| found.max_w(px(560.))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::session::tests::Told;
    use crate::ui::shared_mods::tests::{asked, hears_of};
    use gpui_kit::TestAppContext;
    use serde_json::json;
    use std::prelude::v1::test;

    fn dice(settings: Value) -> Listed {
        Listed {
            id: "dice".to_owned(),
            source: "shop".to_owned(),
            on: true,
            settings: serde_json::from_value(settings).unwrap(),
            ..Listed::default()
        }
    }

    #[gpui_kit::test]
    fn only_what_was_changed_is_saved_and_a_secret_leaves_its_field(cx: &mut TestAppContext) {
        let told = Told::new("shared-settings", cx);
        let hub = told.hub.clone();
        let shared = hub.read_with(told.cx, |hub, _| hub.shared.clone());
        let settings = |sides: &str, set: bool| {
            dice(json!([
                {"key": "sides", "title": "Sides", "value": sides},
                {"key": "name", "title": "Name", "value": "Mine"},
                {"key": "token", "title": "Token", "ask": "secret", "set": set},
                {"key": "loud", "title": "Loud", "ask": "switch", "value": true}
            ]))
        };
        shared.update(told.cx, |shared, cx| {
            hears_of(shared, vec![settings("6", false)], cx);
        });
        let added = told
            .cx
            .update(|window, cx| cx.new(|cx| Added::new(hub, window, cx)));
        let field = |added: &Added, key: &str| {
            let place = ("shop/dice".to_owned(), key.to_owned());
            added.fields.get(&place).map(|(field, ..)| match field {
                Field::Line(input) => input.clone(),
                Field::Lines(_) => panic!("{key} has one line"),
            })
        };
        let value =
            |added: &Added, key: &str, cx: &App| field(added, key).unwrap().read(cx).value();
        added.update_in(told.cx, |added, window, cx| {
            added.prepare(window, cx);
            assert!(field(added, "loud").is_none());
            for (key, typed) in [("sides", "20"), ("token", "made up")] {
                let input = field(added, key).unwrap();
                input.update(cx, |input, cx| input.set_value(typed, window, cx));
            }
            added.save("dice", cx);
            assert!(field(added, "token").is_none());
        });
        let sent = shared.read_with(told.cx, |shared, _| asked(shared).pop().unwrap().1);
        assert_eq!(
            sent["values"],
            json!({"sides": "20", "token": "made up"}),
            "{sent}"
        );
        for (listed, wanted) in [(settings("20", true), "20"), (settings("", false), "")] {
            shared.update(told.cx, |shared, cx| hears_of(shared, vec![listed], cx));
            added.update_in(told.cx, |added, window, cx| {
                added.prepare(window, cx);
                assert_eq!(value(added, "sides", cx), wanted);
                assert_eq!(value(added, "name", cx), "Mine");
                assert_eq!(value(added, "token", cx), "");
                assert!(added.typed(&shared.read(cx).mods[0].clone(), cx).is_empty());
            });
        }
        let other = Listed {
            source: "other".to_owned(),
            ..settings("6", false)
        };
        added.update_in(told.cx, |added, window, cx| {
            let input = field(added, "token").unwrap();
            input.update(cx, |input, cx| input.set_value("made up", window, cx));
        });
        shared.update(told.cx, |shared, cx| hears_of(shared, vec![other], cx));
        added.update_in(told.cx, |added, window, cx| {
            added.prepare(window, cx);
            assert!(added.typed(&shared.read(cx).mods[0].clone(), cx).is_empty());
        });
        let asks = |ask: &str| dice(json!([{"key": "token", "title": "Token", "ask": ask}]));
        for (kind, wanted) in [
            ("secret", Some("made up")),
            ("text", Some("")),
            ("switch", None),
        ] {
            shared.update(told.cx, |shared, cx| hears_of(shared, vec![asks(kind)], cx));
            added.update_in(told.cx, |added, window, cx| {
                added.prepare(window, cx);
                let there = field(added, "token").map(|input| input.read(cx).value());
                assert_eq!(there.as_deref(), wanted, "{kind}");
            });
        }
        drop((added, shared));
        told.end();
    }
}
