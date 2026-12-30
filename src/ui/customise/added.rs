use super::note;
use crate::shared_mods;
use crate::theme::{corner, ink, mono};
use crate::ui::buttons::{Button, ButtonVariants};
use crate::ui::controls::{Card, stilled, switch, tracks};
use crate::ui::parts::{
    HubExt, Pressed, button, chevron, chip, confirm, quiet, small_button, tinted,
};
use crate::ui::shared_icons::shared_icon;
use crate::ui::shared_mods::SharedMods;
use crate::ui::{Hub, Open, icon, meter, settings_row};
use crate::unfinished::Place;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::{Disableable, Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use graphite_mods::{Fields, Kind, Listed, Offer, Request, State};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

const FINDING: &str = "find on GitHub";

type Turn = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

pub struct Line {
    pub id: SharedString,
    pub icon: IconName,
    pub name: SharedString,
    pub state: Option<(bool, &'static str)>,
    pub about: SharedString,
    pub on: bool,
    pub is_indented: bool,
    pub fold: Option<(bool, Turn)>,
    pub acts: Vec<AnyElement>,
    pub notes: Vec<AnyElement>,
    pub inside: Vec<AnyElement>,
}

pub fn line(columns: usize, shown: Line, cx: &App) -> Card {
    let ink = ink(cx);
    let is_open = shown.fold.as_ref().map(|(is_open, _)| *is_open);
    let edge = px(if shown.is_indented { 51. } else { 26.5 });
    let name = h_flex()
        .id(shown.id.clone())
        .flex_1()
        .min_w(px(200.))
        .py(px(7.))
        .gap_3()
        .text_color(if shown.on { ink.text } else { ink.muted })
        .when(shown.is_indented, |this| {
            this.child(
                div()
                    .size(px(14.))
                    .flex_shrink_0()
                    .children(is_open.map(|is_open| chevron(shown.id.clone(), is_open, 14.))),
            )
        })
        .child(icon(shown.icon, 16.).flex_shrink_0())
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(
                    h_flex()
                        .gap_2()
                        .child(div().min_w_0().truncate().child(shown.name.clone()))
                        .children(shown.state.map(|state| match state {
                            (true, state) => chip(state, cx).text_color(ink.positive),
                            (false, "Not signed in") => {
                                chip("Not signed in", cx).text_color(ink.warning)
                            }
                            (false, state) => chip(state, cx),
                        })),
                )
                .when(!shown.about.is_empty(), |this| {
                    this.child(quiet(12., shown.about, cx))
                }),
        );
    let name = match shown.fold {
        Some((is_open, turn)) => name
            .pressable(shown.name.clone(), ink)
            .aria_expanded(is_open)
            .on_click(turn),
        None => name,
    };
    let row = v_flex()
        .child(
            settings_row(cx)
                .py_0()
                .child(name)
                .child(h_flex().ml_auto().gap_3().py_1().children(shown.acts)),
        )
        .when(!shown.notes.is_empty(), |this| {
            this.child(v_flex().pl(edge).pb_3().gap_2().children(shown.notes))
        });
    let mut inside = shown.inside.into_iter();
    let opened = (is_open == Some(true)).then(|| match columns {
        2.. if inside.len() > 1 => {
            let first = div().children(inside.next());
            tracks(columns, [first, v_flex().gap_3().children(inside)])
        }
        _ => v_flex().gap_3().children(inside),
    });
    let opened = opened.map(|inside| inside.pt_2());
    Card {
        name: shown.name,
        row,
        opened,
    }
}

pub fn review(id: &str) -> Button {
    small_button(SharedString::from(format!("{id} review")), "Review")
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

fn kept_at((owner, key): &(String, String), was: &str) -> Place {
    Place::ModSetting {
        owner: owner.clone(),
        key: key.clone(),
        was: was.to_owned(),
    }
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
                "Lattice disables the mod and removes its settings. The folder you added manually stays at {}",
                listed.folder.display()
            ),
            Kind::Got => {
                "Deletes the mod's files, settings and data unless enabled in another app."
                    .to_owned()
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
                self.hub.update(cx, |hub, cx| {
                    let is_other = |known: &Place| {
                        matches!(known, Place::ModSetting { owner, key, was }
                            if (owner, key) == (&place.0, &place.1) && *was != value)
                    };
                    hub.forget_unfinished(is_other, cx);
                });
                if let Some((field, began, asked, _)) = self.fields.get_mut(&place)
                    && *asked == ask
                    && (*began == value || field.value(cx) == value)
                {
                    *began = value;
                    continue;
                }
                let began = value.clone();
                let kept = self.hub.read(cx);
                let kept = kept.unfinished(&kept_at(&place, &began));
                let kept = kept.filter(|_| ask != "secret").map(str::to_owned);
                let value = kept.unwrap_or(value);
                let hint = match setting.get("set") {
                    Some(set) if *set == true => "Saved. Type a new value to replace it".to_owned(),
                    _ => said_by(setting, "hint"),
                };
                let field = if ask == "lines" {
                    let input = cx.new(|cx| {
                        TextareaState::new(window, cx)
                            .auto_grow(2, 6)
                            .placeholder(hint)
                            .default_value(value)
                    });
                    let typed = place.clone();
                    let typing = cx.subscribe(&input, move |this, _, event, cx| {
                        if matches!(event, InputEvent::Change) {
                            this.keep(&typed, cx);
                        }
                    });
                    (Field::Lines(input), began, ask, typing)
                } else {
                    let input = cx.new(|cx| {
                        InputState::new(window, cx)
                            .placeholder(hint)
                            .default_value(value)
                            .masked(ask == "secret")
                    });
                    let (of, typed) = (listed.id.clone(), place.clone());
                    let typing =
                        cx.subscribe_in(&input, window, move |this, _, event, _, cx| match event {
                            InputEvent::PressEnter { .. } => this.save(&of, cx),
                            InputEvent::Change => this.keep(&typed, cx),
                            _ => {}
                        });
                    (Field::Line(input), began, ask, typing)
                };
                self.fields.insert(place, field);
            }
        }
    }

    fn keep(&self, place: &(String, String), cx: &mut Context<Self>) {
        cx.notify();
        let field = self.fields.get(place);
        let Some((field, began, _, _)) = field.filter(|(_, _, ask, _)| ask != "secret") else {
            return;
        };
        let typed = field.value(cx);
        let typed = if typed == *began { "" } else { &typed };
        self.hub.update(cx, |hub, cx| {
            hub.keep_unfinished(kept_at(place, began), typed, cx);
        });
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
                    .child(div().min_w_0().child(title.clone()))
                    .child(switch(id, title, is_on, cx).on_click(cx.listener(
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
                        this.child(small_button(id, "Clear").ghost().on_click(cx.listener(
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

    fn tools(&self, listed: &Listed, cx: &mut Context<Self>) -> Div {
        let id = |part: &str| SharedString::from(format!("{} {part}", listed.id));
        let removed = listed.id.clone();
        let folder = listed.folder.clone();
        let homepage = listed.homepage.clone();
        let hub = self.hub.clone();
        h_flex()
            .flex_wrap()
            .gap_2()
            .when(!homepage.is_empty(), |this| {
                this.child(
                    small_button(id("page"), "Website")
                        .on_click(move |_, _, cx| hub.open(Open::Web(homepage.clone()), cx)),
                )
            })
            .when(listed.kind == Kind::Personal, |this| {
                this.child(
                    small_button(id("folder"), "Open folder")
                        .on_click(move |_, _, cx| cx.open_with_system(&folder)),
                )
            })
            .child(small_button(id("remove"), "Remove").on_click(
                cx.listener(move |this, _, window, cx| this.remove(&removed, window, cx)),
            ))
    }

    fn turn(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.open.remove(id) {
            self.open.insert(id.to_owned());
        }
        cx.notify();
    }

    fn switch(&self, listed: &Listed, is_open: bool, cx: &mut Context<Self>) -> AnyElement {
        let turned = listed.id.clone();
        if !listed.on && !is_open {
            return review(&listed.id)
                .on_click(cx.listener(move |this, _, _, cx| this.turn(&turned, cx)))
                .into_any_element();
        }
        let agreed = listed.fingerprint.clone();
        let can_turn = listed.on || !listed.fingerprint.is_empty() && listed.state != State::Unfit;
        let is_still = !can_turn || self.shared.read(cx).busy.contains(&listed.id);
        let turns = switch(
            SharedString::from(format!("{turned} on")),
            listed.name.clone(),
            listed.on,
            cx,
        )
        .disabled(is_still)
        .on_click(cx.listener(move |this, &on: &bool, _, cx| {
            let request = Request::Turn {
                mod_id: turned.clone(),
                on,
                agreed: agreed.clone(),
            };
            this.change(&turned, request, cx);
        }));
        stilled(is_still, turns).into_any_element()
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

    fn one(&self, columns: usize, listed: &Listed, cx: &mut Context<Self>) -> Card {
        let ink = ink(cx);
        let shared = self.shared.read(cx);
        let said = shared.said.get(&listed.id).cloned();
        let of_this = |offer: &&Offer| said_by(&offer.entry, "id") == listed.id;
        let getting = shared
            .offers
            .iter()
            .filter(of_this)
            .find_map(|offer| offer.getting);
        let is_open = self.open.contains(&listed.id) || listed.on && listed.state == State::Setup;
        let part = shared_mods::for_lattice(listed).map(|part| part.manifest);
        let wrong = part.as_ref().and_then(|part| part.as_ref().err().cloned());
        let color = match listed.state {
            State::Off | State::Ready | State::Starting => ink.muted,
            _ => ink.warning,
        };
        let mut notes = Vec::new();
        if !listed.words.is_empty() {
            notes.push(tinted(12., color, listed.words.clone()).into_any_element());
        }
        notes.extend(wrong.map(|wrong| tinted(12., ink.danger, wrong).into_any_element()));
        notes.extend(said.map(|(said, is_bad)| {
            tinted(12., if is_bad { ink.danger } else { ink.muted }, said).into_any_element()
        }));
        if let Some(part) = getting {
            notes.push(self.progress(&listed.id, part, cx).into_any_element());
        } else if let Some(newer) = &listed.newer {
            let mod_id = listed.id.clone();
            notes.push(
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
        let code = part.and_then(Result::ok);
        let code = code.map(|part| crate::mods::may_run(&part, &[]));
        let permissions = boxed(cx)
            .children(
                shared_mods::may_do(listed)
                    .into_iter()
                    .map(|line| may(line, cx)),
            )
            .children(code.into_iter().flatten().map(|line| runs(line, cx)))
            .child(quiet(12., by(&listed.author, &listed.version), cx));
        let mut inside = vec![permissions.into_any_element()];
        if listed.on && !listed.settings.is_empty() {
            inside.push(self.asked(listed, cx).into_any_element());
        }
        inside.push(self.tools(listed, cx).into_any_element());
        let turned = listed.id.clone();
        line(
            columns,
            Line {
                id: listed.id.clone().into(),
                icon: shared_icon(&listed.icon),
                name: listed.name.clone().into(),
                state: None,
                about: listed.about.clone().into(),
                on: listed.on,
                is_indented: true,
                fold: Some((
                    is_open,
                    Box::new(cx.listener(move |this, _, _, cx| this.turn(&turned, cx))),
                )),
                acts: vec![self.switch(listed, is_open, cx)],
                notes,
                inside,
            },
            cx,
        )
    }

    pub fn lines(&self, columns: usize, cx: &mut Context<Self>) -> Vec<Card> {
        let mods = self.shared.read(cx).mods.clone();
        mods.iter()
            .map(|listed| self.one(columns, listed, cx))
            .collect()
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
            format!("From github.com/{from}. Only add if you trust the author.")
        });
        let about = by(&said_by(entry, "author"), &said_by(entry, "version"));
        let notes = [
            Some(quiet(12., about, cx)),
            source.map(|source| note(source, cx)),
            (!why.is_empty()).then(|| note(why.to_owned(), cx)),
            said.map(|(said, _)| tinted(12., ink(cx).danger, said)),
            getting.map(|part| self.progress(&id, part, cx)),
        ];
        line(
            1,
            Line {
                id: id.into(),
                icon: shared_icon(&said_by(entry, "icon")),
                name: said_by(entry, "name").into(),
                state: None,
                about: said_by(entry, "about").into(),
                on: true,
                is_indented: false,
                fold: None,
                acts: vec![add.into_any_element()],
                notes: notes
                    .into_iter()
                    .flatten()
                    .map(IntoElement::into_any_element)
                    .collect(),
                inside: Vec::new(),
            },
            cx,
        )
        .row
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
            .child(v_flex().children(offered))
            .child(
                h_flex()
                    .gap_2()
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
            .children(found)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::session::tests::Told;
    use crate::ui::shared_mods::tests::{asked, hears_of};
    use gpui_kit::{TestAppContext, VisualTestContext};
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

    #[gpui_kit::test]
    fn what_was_typed_for_a_mod_waits_until_it_is_saved(cx: &mut TestAppContext) {
        let told = Told::new("mod-typed", cx);
        let hub = told.hub.clone();
        let shared = hub.read_with(told.cx, |hub, _| hub.shared.clone());
        let settings = |sides: &str| {
            dice(json!([
                {"key": "sides", "title": "Sides", "value": sides},
                {"key": "story", "title": "Story", "ask": "lines", "value": ""},
                {"key": "token", "title": "Token", "ask": "secret", "set": false}
            ]))
        };
        shared.update(told.cx, |shared, cx| {
            hears_of(shared, vec![settings("6")], cx);
        });
        let place = |key: &str| ("shop/dice".to_owned(), key.to_owned());
        let opened = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| {
                let added = cx.new(|cx| Added::new(hub.clone(), window, cx));
                added.update(cx, |added, cx| added.prepare(window, cx));
                added
            })
        };
        let values = |added: &Entity<Added>, cx: &mut VisualTestContext| {
            added.read_with(cx, |added, cx| {
                ["sides", "story", "token"].map(|key| added.fields[&place(key)].0.value(cx))
            })
        };
        let first = opened(told.cx);
        for key in ["sides", "story", "token"] {
            first.update_in(told.cx, |added, window, cx| {
                match &added.fields[&place(key)].0 {
                    Field::Line(input) => {
                        input
                            .clone()
                            .update(cx, |input, cx| input.replace_all("20", window, cx));
                    }
                    Field::Lines(input) => {
                        input
                            .clone()
                            .update(cx, |input, cx| input.replace_all("Once", window, cx));
                    }
                }
            });
        }
        told.cx.run_until_parked();
        assert_eq!(values(&first, told.cx), ["20", "Once", "20"]);
        drop(first);
        hub.read_with(told.cx, |hub, _| {
            let kept = serde_json::to_string(&hub.state).unwrap();
            assert!(!kept.contains("token") && hub.state.unfinished.len() == 2);
        });
        let again = opened(told.cx);
        assert_eq!(values(&again, told.cx), ["20", "Once", ""]);
        drop(again);
        shared.update(told.cx, |shared, cx| {
            hears_of(shared, vec![settings("20")], cx);
        });
        let saved = opened(told.cx);
        assert_eq!(values(&saved, told.cx), ["20", "Once", ""]);
        hub.update(told.cx, |hub, cx| {
            assert_eq!(hub.state.unfinished.len(), 1);
            hub.forget_mod("other", cx);
            assert_eq!(hub.state.unfinished.len(), 1);
            hub.forget_mod("dice", cx);
            assert!(hub.state.unfinished.is_empty());
        });
        drop((saved, shared, hub));
        told.end();
    }
}
