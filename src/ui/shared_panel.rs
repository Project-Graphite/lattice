use super::parts::{HubExt, Pressed, after, chevron, chip, confirm, quiet, small_button, tinted};
use super::shared_icons::shared_icon;
use super::shared_mods::{SharedEvent, SharedMods, Showing};
use super::{Hub, Open, ago, empty, heading, icon, motion, panel_header, row, tool};
use crate::browsers::is_web;
use crate::shared_mods::{
    AGO, Answer, Bar, Button, Choose, Content, Does, Filter, HOLD, Here, KeptText, Line, Look,
    Part, Row, Side, Standing, Tone, View, Write,
};
use crate::theme::{Ink, corner, ink, mono};
use crate::ui::scroll::Scrolls;
use gpui_kit::assets::IconName;
use gpui_kit::base::text::TextView as YourText;
use gpui_kit::component::button::ButtonVariants;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::text::{TextView, TextViewStyle};
use gpui_kit::component::{StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use graphite_mods::{Listed, State};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::Arc;

const OVERDRAW: f32 = 600.;
const TALLEST: usize = 8;

#[derive(Clone, PartialEq)]
enum Shown {
    Earlier,
    Row {
        key: String,
        row: Row,
        is_inside: bool,
        is_unfolded: bool,
    },
    Buttons {
        key: String,
        buttons: Vec<Arc<Button>>,
        is_inside: bool,
    },
    Text(KeptText),
}

struct Unfolded {
    line: String,
    here: Here,
    with: Value,
    view: Option<View>,
}

struct Sheet {
    number: usize,
    with: Option<Value>,
    view: Option<View>,
    problem: String,
    above: Vec<Row>,
    anchor: String,
    before: Option<Option<Value>>,
    unfolded: Vec<Unfolded>,
    filters: Vec<usize>,
    chosen: HashMap<String, Vec<String>>,
    own: HashMap<String, Entity<InputState>>,
    writes: HashMap<String, (Entity<TextareaState>, Subscription)>,
    shown: Vec<Shown>,
    list: ListState,
}

impl Sheet {
    fn new(number: usize, with: Option<Value>) -> Self {
        Self {
            number,
            with,
            view: None,
            problem: String::new(),
            above: Vec::new(),
            anchor: String::new(),
            before: None,
            unfolded: Vec::new(),
            filters: Vec::new(),
            chosen: HashMap::new(),
            own: HashMap::new(),
            writes: HashMap::new(),
            shown: Vec::new(),
            list: ListState::new(0, ListAlignment::Top, px(OVERDRAW)),
        }
    }

    fn views(&self) -> impl Iterator<Item = &View> {
        let unfolded = self.unfolded.iter();
        self.view
            .iter()
            .chain(unfolded.filter_map(|unfolded| unfolded.view.as_ref()))
    }

    fn earlier(&self) -> Option<&Value> {
        match &self.before {
            Some(before) => before.as_ref(),
            None => self.view.as_ref()?.earlier.as_ref(),
        }
    }

    fn take(&mut self, view: View) {
        self.problem.clear();
        if !view.rows.iter().any(|row| row.id == self.anchor) {
            self.above.clear();
            self.before = None;
        }
        let is_talk = view.is_talk();
        if self.view.as_ref().map(View::is_talk) != Some(is_talk) {
            self.list.set_follow_mode(if is_talk {
                FollowMode::Tail
            } else {
                FollowMode::Normal
            });
        }
        self.view = Some(view);
    }

    fn put_above(&mut self, view: View) {
        if let Some(first) = self
            .above
            .first()
            .or_else(|| self.view.as_ref()?.rows.first())
            && self.above.is_empty()
        {
            self.anchor.clone_from(&first.id);
        }
        self.before = Some(view.earlier);
        self.above.splice(0..0, view.rows);
    }

    fn foot(&self) -> usize {
        let Some(view) = &self.view else {
            return 0;
        };
        let write = |row: &Row| matches!(row.content, Content::Write(_));
        view.rows
            .iter()
            .rposition(write)
            .filter(|_| view.is_talk())
            .unwrap_or(view.rows.len())
    }

    fn rows(&self) -> impl Iterator<Item = (String, &Row)> {
        let rows = self.view.iter().flat_map(|view| &view.rows);
        let rows = self.above.iter().chain(rows.take(self.foot()));
        rows.enumerate().map(|(at, row)| (key_of(row, at), row))
    }

    fn arrange(&mut self, filters: &[Filter], texts: &[KeptText]) {
        if !self.unfolded.is_empty() {
            let is_there = |unfolded: &Unfolded| {
                self.rows().any(|(key, row)| {
                    let opens = match &row.content {
                        Content::Line(line) => line.open.as_ref(),
                        _ => None,
                    };
                    key == unfolded.line && (!row.id.is_empty() || opens == Some(&unfolded.with))
                })
            };
            let mut stay = self
                .unfolded
                .iter()
                .map(is_there)
                .collect::<Vec<_>>()
                .into_iter();
            self.unfolded.retain(|_| stay.next() == Some(true));
        }
        let mut shown = Vec::new();
        shown.extend(self.earlier().map(|_| Shown::Earlier));
        for (key, row) in self.rows() {
            let fits = filters.iter().zip(&self.filters).all(|(filter, picked)| {
                let choice = picked.checked_sub(1).and_then(|at| filter.choices.get(at));
                choice.is_none_or(|(value, _)| row.fits(&filter.key, value))
            });
            if !fits {
                continue;
            }
            let below = |unfolded: &&Unfolded| match &unfolded.here {
                Here::Below => unfolded.line == key,
                Here::Instead(id) => !id.is_empty() && *id == row.id,
            };
            let unfolded = self.unfolded.iter().find(below);
            let unfolds = |other: &Unfolded| other.line == key;
            if !unfolded.is_some_and(|unfolded| unfolded.here != Here::Below) {
                shown.push(Shown::Row {
                    row: row.clone(),
                    is_inside: false,
                    is_unfolded: self.unfolded.iter().any(unfolds),
                    key: key.clone(),
                });
            }
            let Some((here, view)) =
                unfolded.and_then(|unfolded| Some((&unfolded.here, unfolded.view.as_ref()?)))
            else {
                continue;
            };
            let is_inside = *here == Here::Below;
            let inside = view.rows_inside();
            shown.extend(inside.into_iter().enumerate().map(|(at, row)| Shown::Row {
                key: format!("{key}/{}", key_of(&row, at)),
                row,
                is_inside,
                is_unfolded: false,
            }));
            if !view.buttons.is_empty() {
                shown.push(Shown::Buttons {
                    key: format!("{key}/buttons"),
                    buttons: view.buttons.clone(),
                    is_inside,
                });
            }
        }
        let is_about = |kept: &&KeptText| self.views().any(|view| view.is_about(&kept.about));
        shown.extend(texts.iter().filter(is_about).cloned().map(Shown::Text));
        let same = |(a, b): &(&Shown, &Shown)| a == b;
        let start = self.shown.iter().zip(&shown).take_while(same).count();
        let (old, new) = (self.shown.len() - start, shown.len() - start);
        let end = self.shown[start..]
            .iter()
            .rev()
            .zip(shown[start..].iter().rev());
        let end = end.take_while(same).count();
        if old == new {
            self.list.remeasure_items(start..start + old - end);
        } else {
            self.list.splice(start..start + old - end, new - end);
        }
        self.shown = shown;
    }
}

fn key_of(row: &Row, at: usize) -> String {
    if row.id.is_empty() {
        format!("#{at}")
    } else {
        row.id.clone()
    }
}

fn tinge(tone: Tone, ink: &Ink) -> Hsla {
    match tone {
        Tone::Plain => ink.text,
        Tone::Good => ink.positive,
        Tone::Accent => ink.mark,
        Tone::Danger => ink.danger,
        Tone::Muted => ink.muted,
    }
}

fn named(key: &str, part: &str) -> SharedString {
    format!("{key} {part}").into()
}

fn stripe(id: SharedString, share: f32, mark: Option<f32>, color: Hsla, cx: &App) -> Stateful<Div> {
    let ink = ink(cx);
    div()
        .id(id)
        .relative()
        .h(px(4.))
        .rounded_full()
        .bg(ink.outline_strong)
        .child(motion::filling(
            div().h_full().rounded_full().bg(color),
            share,
        ))
        .children(mark.map(|mark| {
            div()
                .absolute()
                .top(px(-2.))
                .left(relative(mark))
                .w(px(2.))
                .h(px(8.))
                .bg(ink.muted)
        }))
}

fn numbers(numbers: &[(String, String)], cx: &App) -> Div {
    h_flex()
        .flex_wrap()
        .items_start()
        .gap_x_5()
        .gap_y_2()
        .children(numbers.iter().map(|(name, value)| {
            v_flex()
                .child(
                    div()
                        .text_size(px(16.))
                        .font_semibold()
                        .child(value.clone()),
                )
                .child(quiet(12., name.clone(), cx))
        }))
}

fn code(key: &str, text: &Arc<str>, cx: &App) -> Div {
    let size = StyleRefinement::default().text_size(px(12.));
    div().font_family(mono(cx)).child(
        TextView::markdown(named(key, "code"), text)
            .style(TextViewStyle::default().code_block(size))
            .selectable(true),
    )
}

fn diff(text: &str, cx: &App) -> Div {
    let ink = ink(cx);
    v_flex()
        .py_1()
        .rounded(corner(8.))
        .bg(ink.raised)
        .overflow_hidden()
        .font_family(mono(cx))
        .text_size(px(12.))
        .text_color(ink.text)
        .children(text.lines().map(|line| {
            let color = match line.chars().next() {
                Some('+') => Some(ink.positive),
                Some('-') => Some(ink.danger),
                _ => None,
            };
            div()
                .px_2()
                .when_some(color, |this, color| this.bg(color.opacity(0.12)))
                .child(line.to_owned())
        }))
}

#[derive(Default)]
pub enum Spot {
    #[default]
    Side,
    List(Option<Value>),
    Beside,
}

pub enum Turn {
    Opened(Value),
    Left,
}

impl EventEmitter<Turn> for SharedPanel {}

pub struct SharedPanel {
    pub spot: Spot,
    hub: Entity<Hub>,
    shared: Entity<SharedMods>,
    mod_id: String,
    widget: String,
    sheets: Vec<Sheet>,
    opened: usize,
    is_watching: bool,
    asking: usize,
    filters: Vec<Filter>,
    needs_ctrl: bool,
    holding: Option<(SharedString, Task<()>)>,
    _again: Option<Task<()>>,
    _ago: Option<Task<()>>,
    _subscriptions: [Subscription; 3],
}

impl SharedPanel {
    pub fn new(hub: Entity<Hub>, key: &str, cx: &mut Context<Self>) -> Self {
        let (mod_id, _, widget) = Part::read(key).unwrap_or(("", Part::Widget, ""));
        let shared = hub.read(cx).shared.clone();
        let panel = cx.entity_id();
        let mut this = Self {
            _subscriptions: [
                cx.observe(&shared, |this, _, cx| this.look(cx)),
                cx.subscribe(&shared, |this, _, event, cx| this.heard(event, cx)),
                cx.on_release(move |this, cx| {
                    this.shared
                        .update(cx, |shared, cx| shared.show(panel, None, cx));
                }),
            ],
            spot: Spot::default(),
            shared,
            hub,
            mod_id: mod_id.to_owned(),
            widget: widget.to_owned(),
            sheets: vec![Sheet::new(0, None)],
            opened: 0,
            is_watching: false,
            asking: 0,
            filters: Vec::new(),
            needs_ctrl: false,
            holding: None,
            _again: None,
            _ago: None,
        };
        this.look(cx);
        this
    }

    fn top(&self) -> &Sheet {
        &self.sheets[self.sheets.len() - 1]
    }

    fn top_mut(&mut self) -> &mut Sheet {
        let at = self.sheets.len() - 1;
        &mut self.sheets[at]
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        let shared = self.shared.read(cx);
        let view = shared.view(&self.mod_id, &self.widget);
        if view != self.sheets[0].view.as_ref()
            && let Some(view) = view.cloned()
        {
            self.sheets[0].take(view);
        }
        self.arrange(cx);
    }

    fn arrange(&mut self, cx: &mut Context<Self>) {
        let hub = self.hub.read(cx);
        let filters = hub
            .shared_widget(&self.mod_id, &self.widget)
            .filter(|_| self.sheets.len() == 1)
            .map(|widget| widget.filters.clone())
            .unwrap_or_default();
        let texts = self.shared.read(cx).texts.iter();
        let texts = texts.filter(|kept| kept.mod_id == self.mod_id);
        let texts = texts.cloned().collect::<Vec<_>>();
        let top = self.top_mut();
        top.filters.resize(filters.len(), 0);
        top.arrange(&filters, &texts);
        self.filters = filters;
        self.count_on(cx);
        self.tell_shown(cx);
        cx.notify();
    }

    fn count_on(&mut self, cx: &mut Context<Self>) {
        let dated = |shown: &Shown| match shown {
            Shown::Row { row, .. } => {
                matches!(&row.content, Content::Line(line) if line.at.is_some())
            }
            _ => false,
        };
        if !self.is_watching || !self.top().shown.iter().any(dated) {
            self._ago = None;
        } else if self._ago.is_none() {
            let passed = cx.background_executor().timer(AGO);
            self._ago = Some(after(passed, cx, |this, (), cx| {
                this._ago = None;
                this.count_on(cx);
                cx.notify();
            }));
        }
    }

    fn tell_shown(&mut self, cx: &mut Context<Self>) {
        let top = self.top();
        let unfolded = top.unfolded.iter().map(|unfolded| &unfolded.with);
        let showing = self.is_watching.then(|| Showing {
            mod_id: self.mod_id.clone(),
            widget: top.with.is_none().then(|| self.widget.clone()),
            open: top.with.iter().chain(unfolded).cloned().collect(),
            about: top
                .view
                .as_ref()
                .map(|view| view.about.clone())
                .unwrap_or_default(),
        });
        let panel = cx.entity_id();
        let shared = self.shared.clone();
        cx.defer(move |cx| {
            shared.update(cx, |shared, cx| shared.show(panel, showing, cx));
        });
    }

    pub fn set_watching(&mut self, is_watching: bool, cx: &mut Context<Self>) {
        if is_watching == self.is_watching {
            return;
        }
        self.is_watching = is_watching;
        self._again = None;
        self.count_on(cx);
        self.tell_shown(cx);
        if is_watching && let Some(with) = self.top().with.clone() {
            self.ask(with, cx);
        }
    }

    fn heard(&mut self, event: &SharedEvent, cx: &mut Context<Self>) {
        match event {
            SharedEvent::Shown { mod_id, with, view } if *mod_id == self.mod_id => {
                self.opened(with, Ok(view.clone()), cx);
            }
            SharedEvent::Answered {
                mod_id,
                about,
                answer,
            } if *mod_id == self.mod_id && self.top().views().any(|view| view.is_about(about)) => {
                let (number, of) = (self.top().number, self.top().with.clone());
                self.follow(number, &of, answer.clone(), cx);
            }
            _ => {}
        }
    }

    fn ask(&mut self, with: Value, cx: &mut Context<Self>) {
        self.asking += 1;
        let (this, asked, mod_id) = (cx.weak_entity(), with.clone(), self.mod_id.clone());
        self.shared.update(cx, |shared, cx| {
            shared.open(&mod_id, with, cx, move |answer, cx| {
                this.update(cx, |this, cx| {
                    this.asking -= 1;
                    this.opened(&asked, answer, cx);
                })
                .ok();
            });
        });
        cx.notify();
    }

    fn opened(&mut self, with: &Value, answer: Result<View, String>, cx: &mut Context<Self>) {
        for sheet in &mut self.sheets {
            if sheet.with.as_ref() == Some(with) {
                match answer.clone() {
                    Ok(view) => sheet.take(view),
                    Err(problem) => sheet.problem = problem,
                }
            }
            for unfolded in &mut sheet.unfolded {
                if unfolded.with == *with {
                    unfolded.view = Some(answer.clone().unwrap_or_else(View::problem));
                }
            }
        }
        let top = self.top();
        let again = top.view.as_ref().and_then(|view| view.again);
        if let Some(again) = again.filter(|_| self.is_watching && top.with.as_ref() == Some(with)) {
            let with = with.clone();
            let waited = cx.background_executor().timer(again);
            self._again = Some(after(waited, cx, move |this, (), cx| this.ask(with, cx)));
        }
        self.arrange(cx);
    }

    pub fn open(&mut self, with: Value, cx: &mut Context<Self>) {
        if let Spot::List(marked) = &mut self.spot {
            *marked = Some(with.clone());
            cx.emit(Turn::Opened(with));
            return cx.notify();
        }
        self._again = None;
        self.opened += 1;
        self.sheets
            .push(Sheet::new(self.opened, Some(with.clone())));
        self.arrange(cx);
        self.ask(with, cx);
    }

    pub(super) fn back(&mut self, cx: &mut Context<Self>) {
        if matches!(self.spot, Spot::Beside) && self.sheets.len() == 2 {
            return cx.emit(Turn::Left);
        }
        self._again = None;
        if self.sheets.len() > 1 {
            self.sheets.pop();
        }
        self.look(cx);
        if let Some(with) = self.top().with.clone() {
            self.ask(with, cx);
        }
    }

    fn follow(
        &mut self,
        number: usize,
        of: &Option<Value>,
        answer: Answer,
        cx: &mut Context<Self>,
    ) {
        if !answer.say.is_empty() {
            self.hub.say(answer.say, cx);
        }
        let sheet = self.sheets.iter_mut().rev().find(|sheet| sheet.with == *of);
        if let (Some(sheet), Some(view)) = (sheet, answer.view) {
            sheet.take(view);
            self.arrange(cx);
        }
        if answer.close && self.top().number == number {
            self.back(cx);
        }
    }

    fn chosen(&self, cx: &App) -> Value {
        let top = self.top();
        let choices = top.views().flat_map(View::choices);
        let chosen = choices
            .map(|choose| {
                let own = top.own.get(&choose.id).map(|own| own.read(cx).value());
                let own = own.map(|own| own.trim().to_owned());
                let picked = picked(top, choose).to_vec().into_iter();
                let all = picked.chain(own.filter(|own| !own.is_empty()));
                (choose.id.clone(), all.collect::<Vec<_>>().into())
            })
            .collect::<Map<_, _>>();
        if chosen.is_empty() {
            Value::Null
        } else {
            Value::Object(chosen)
        }
    }

    fn press(
        &mut self,
        with: &Value,
        text: Option<String>,
        cx: &mut Context<Self>,
        failed: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
    ) {
        let mut more = json!({});
        let chosen = self.chosen(cx);
        if !chosen.is_null() {
            more["chosen"] = chosen;
        }
        if let Some(text) = text {
            more["text"] = text.into();
        }
        self.asking += 1;
        let (number, of) = (self.top().number, self.top().with.clone());
        let (this, mod_id) = (cx.weak_entity(), self.mod_id.clone());
        self.shared.update(cx, |shared, cx| {
            shared.press(&mod_id, with, more, cx, move |answer, cx| {
                this.update(cx, |this, cx| {
                    this.asking -= 1;
                    match answer {
                        Ok(answer) => this.follow(number, &of, answer, cx),
                        Err(problem) => {
                            this.hub.fail(problem, cx);
                            failed(this, cx);
                        }
                    }
                    cx.notify();
                })
                .ok();
            });
        });
        cx.notify();
    }

    fn does(&mut self, does: &Does, cx: &mut Context<Self>) {
        match does {
            Does::Press(with) => self.press(with, None, cx, |_, _| {}),
            Does::Open(with) => self.open(with.clone(), cx),
        }
    }

    fn chooses(&mut self, button: &Button, window: &mut Window, cx: &mut Context<Self>) {
        if button.confirm.is_empty() {
            return self.does(&button.does, cx);
        }
        let does = button.does.clone();
        confirm(
            &cx.entity(),
            button.title.clone(),
            button.confirm.clone(),
            button.title.clone(),
            move |this, _, cx| this.does(&does, cx),
            window,
            cx,
        );
    }

    fn hold(&mut self, key: SharedString, button: Arc<Button>, cx: &mut Context<Self>) {
        let held = cx.background_executor().timer(HOLD);
        let holding = after(held, cx, move |this, (), cx| {
            this.holding = None;
            this.does(&button.does, cx);
            cx.notify();
        });
        self.holding = Some((key, holding));
        cx.notify();
    }

    fn let_go(&mut self, cx: &mut Context<Self>) {
        if self.holding.take().is_some() {
            cx.notify();
        }
    }

    fn unfold(&mut self, key: &str, line: &Line, here: &Here, cx: &mut Context<Self>) {
        let top = self.top_mut();
        let before = top.unfolded.len();
        top.unfolded.retain(|unfolded| unfolded.line != key);
        let is_new = top.unfolded.len() == before;
        top.list.pause_following_tail();
        if let Some(with) = line.open.clone().filter(|_| is_new) {
            top.unfolded.push(Unfolded {
                line: key.to_owned(),
                here: here.clone(),
                with: with.clone(),
                view: None,
            });
            self.ask(with, cx);
        }
        self.arrange(cx);
    }

    fn ask_earlier(&mut self, cx: &mut Context<Self>) {
        let Some(with) = self.top().earlier().cloned() else {
            return;
        };
        self.asking += 1;
        let (of, asked) = (self.top().number, with.clone());
        let (this, mod_id) = (cx.weak_entity(), self.mod_id.clone());
        self.shared.update(cx, |shared, cx| {
            shared.open(&mod_id, with, cx, move |answer, cx| {
                this.update(cx, |this, cx| {
                    this.asking -= 1;
                    let top = this.top();
                    let is_wanted = top.number == of && top.earlier() == Some(&asked);
                    match answer {
                        Ok(view) if is_wanted => {
                            let count = view.rows.len();
                            let top = this.top_mut();
                            top.put_above(view);
                            let list = top.list.clone();
                            this.arrange(cx);
                            list.scroll_to(ListOffset {
                                item_ix: count + usize::from(this.top().earlier().is_some()),
                                offset_in_item: px(0.),
                            });
                        }
                        Ok(_) => {}
                        Err(problem) => this.hub.fail(problem, cx),
                    }
                    cx.notify();
                })
                .ok();
            });
        });
        cx.notify();
    }

    fn send(&mut self, write: &Write, window: &mut Window, cx: &mut Context<Self>) {
        let Some((input, _)) = self.top().writes.get(&write.about) else {
            return;
        };
        let input = input.clone();
        let text = input.read(cx).value().trim().to_owned();
        if text.is_empty() {
            return;
        }
        input.update(cx, |input, cx| input.set_value("", window, cx));
        if write.keep {
            let kept = KeptText {
                once: String::new(),
                mod_id: self.mod_id.clone(),
                about: write.about.clone(),
                press: write.press.clone(),
                chosen: self.chosen(cx),
                text,
                standing: Standing::Sending,
            };
            self.top().list.scroll_to_end();
            self.shared
                .update(cx, |shared, cx| shared.keep_text(kept, cx));
            return;
        }
        let (window, typed) = (window.window_handle(), text.clone());
        self.press(&write.press, Some(text), cx, move |_, cx| {
            cx.defer(move |cx| {
                window
                    .update(cx, |_, window, cx| {
                        input.update(cx, |input, cx| {
                            if input.value().is_empty() {
                                input.set_value(typed, window, cx);
                            }
                        });
                    })
                    .ok();
            });
        });
    }

    fn prepare(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let needs_ctrl = self.hub.read(cx).settings.ctrl_enter_sends;
        if std::mem::replace(&mut self.needs_ctrl, needs_ctrl) != needs_ctrl {
            for (input, _) in self.sheets.iter().flat_map(|sheet| sheet.writes.values()) {
                input.update(cx, |input, cx| input.set_submit_on_enter(!needs_ctrl, cx));
            }
        }
        let top = self.top();
        let writes = top.views().flat_map(View::writes);
        let writes = writes.filter(|write| !top.writes.contains_key(&write.about));
        let choices = top.views().flat_map(View::choices);
        let choices = choices.filter(|choose| choose.own && !top.own.contains_key(&choose.id));
        let (writes, choices) = (
            writes.cloned().collect::<Vec<_>>(),
            choices.cloned().collect::<Vec<_>>(),
        );
        for write in writes {
            let input = cx.new(|cx| {
                TextareaState::new(window, cx)
                    .placeholder(write.typed.hint.clone())
                    .auto_grow(write.lines, write.lines.max(TALLEST))
                    .submit_on_enter(!needs_ctrl)
            });
            let about = write.about.clone();
            let typing = cx.subscribe_in(&input, window, move |this, input, event, window, cx| {
                this.typed(&about, input, event, window, cx);
            });
            self.top_mut()
                .writes
                .insert(write.about.clone(), (input, typing));
        }
        for choose in choices {
            let own = cx.new(|cx| InputState::new(window, cx).placeholder("Something else"));
            self.top_mut().own.insert(choose.id.clone(), own);
        }
    }

    fn typed(
        &mut self,
        about: &str,
        input: &Entity<TextareaState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let write = {
            let mut writes = self.top().views().flat_map(View::writes);
            writes.find(|write| write.about == about).cloned()
        };
        let Some(write) = write else {
            return;
        };
        match event {
            InputEvent::PressEnter {
                secondary,
                shift: false,
            } if *secondary || !self.needs_ctrl => self.send(&write, window, cx),
            InputEvent::Change => {
                let text = input.read(cx).value();
                let over = write.most.and_then(|most| text.char_indices().nth(most));
                if let Some((end, _)) = over {
                    let cut = text[..end].to_owned();
                    input.update(cx, |input, cx| input.set_value(cut, window, cx));
                }
            }
            _ => {}
        }
    }

    fn button(&self, key: SharedString, button: &Arc<Button>, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let is_held = self.holding.as_ref().is_some_and(|(held, _)| *held == key);
        let drawn = small_button(key.clone(), button.title.clone())
            .when(!button.icon.is_empty(), |this| {
                this.icon(icon(shared_icon(&button.icon), 12.))
            })
            .when(button.strong && !button.danger, ButtonVariants::primary)
            .when(button.danger && button.strong, ButtonVariants::danger)
            .when(button.danger && !button.strong, |this| {
                this.text_color(ink.danger)
            });
        let pressed = button.clone();
        if !button.hold {
            return div().child(drawn.on_click(cx.listener(move |this, _, window, cx| {
                this.chooses(&pressed, window, cx);
            })));
        }
        let held = (key.clone(), button.clone());
        div()
            .relative()
            .rounded(corner(6.))
            .overflow_hidden()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    let (key, button) = held.clone();
                    this.hold(key, button, cx);
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.let_go(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.let_go(cx)),
            )
            .child(drawn.tooltip("Hold it").on_click(cx.listener(
                move |this, event: &ClickEvent, window, cx| {
                    if event.is_keyboard() {
                        let question = format!("{}?", pressed.title);
                        let asked = Button {
                            confirm: Some(pressed.confirm.clone())
                                .filter(|asked| !asked.is_empty())
                                .unwrap_or(question),
                            ..Button::clone(&pressed)
                        };
                        this.chooses(&asked, window, cx);
                    }
                },
            )))
            .when(is_held, |this| {
                this.child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left_0()
                        .bg(ink.text.opacity(0.25))
                        .with_animation(named(&key, "held"), Animation::new(HOLD), |this, held| {
                            this.w(relative(held))
                        }),
                )
            })
    }

    fn buttons(&self, key: &str, buttons: &[Arc<Button>], cx: &mut Context<Self>) -> Option<Div> {
        let drawn = buttons
            .iter()
            .enumerate()
            .map(|(at, button)| self.button(named(key, &format!("button {at}")), button, cx))
            .collect::<Vec<_>>();
        (!drawn.is_empty()).then(|| h_flex().flex_wrap().gap_1p5().children(drawn))
    }

    fn line(
        &self,
        key: &str,
        line: &Arc<Line>,
        is_unfolded: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ink = ink(cx);
        let color = tinge(line.tone, ink);
        let is_quiet = line.tone == Tone::Muted;
        let head = h_flex()
            .w_full()
            .gap_2()
            .items_start()
            .children((!line.icon.is_empty()).then(|| {
                icon(shared_icon(&line.icon), 14.)
                    .mt(px(2.))
                    .text_color(color)
            }))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .line_clamp(2)
                            .text_color(if is_quiet { ink.muted } else { ink.text })
                            .child(line.title.clone()),
                    )
                    .when(!line.sub.is_empty(), |this| {
                        this.child(quiet(12., line.sub.clone(), cx).line_clamp(2))
                    }),
            )
            .children(line.at.map(|at| quiet(12., ago(at), cx).flex_shrink_0()))
            .when(!line.note.is_empty(), |this| {
                this.child(quiet(12., line.note.clone(), cx).flex_shrink_0())
            })
            .when(!line.value.is_empty(), |this| {
                this.child(
                    div()
                        .max_w(relative(0.6))
                        .text_right()
                        .text_color(color)
                        .child(line.value.clone()),
                )
            })
            .children((line.open.is_some() && line.here.is_some()).then(|| {
                div()
                    .mt(px(3.))
                    .child(chevron(named(key, "unfolds"), is_unfolded, 12.).text_color(ink.muted))
            }))
            .children((line.open.is_some() && line.here.is_none()).then(|| {
                icon(IconName::ChevronRight, 12.)
                    .mt(px(3.))
                    .text_color(ink.muted)
            }));
        let inside = v_flex()
            .w_full()
            .gap_1p5()
            .text_size(px(13.))
            .child(head)
            .children(
                line.bar
                    .map(|share| stripe(named(key, "bar"), share, line.mark, color, cx)),
            )
            .children(self.buttons(key, &line.buttons, cx));
        if line.open.is_none() && line.press.is_none() {
            return inside.px_3().py_1p5().into_any_element();
        }
        let (key, pressed) = (key.to_owned(), line.clone());
        let is_marked = line.open.is_some()
            && line.here.is_none()
            && matches!(&self.spot, Spot::List(marked) if *marked == line.open);
        row(named(&key, "row"), is_marked, cx)
            .pressable(line.title.clone(), ink)
            .py_1p5()
            .cursor_pointer()
            .child(inside)
            .on_click(cx.listener(move |this, _, _, cx| {
                match (&pressed.press, &pressed.open, &pressed.here) {
                    (Some(with), ..) => this.press(with, None, cx, |_, _| {}),
                    (_, Some(_), Some(here)) => this.unfold(&key, &pressed, here, cx),
                    (_, Some(with), None) => this.open(with.clone(), cx),
                    _ => {}
                }
            }))
            .into_any_element()
    }

    fn text(&self, key: &str, text: &Arc<str>, look: Look, side: Option<Side>, cx: &App) -> Div {
        let ink = ink(cx);
        let is_yours = matches!(side, Some(Side::Person));
        let muted = if is_yours { ink.yours_quiet } else { ink.muted };
        let drawn = match look {
            Look::Plain => div().child(SharedString::from(text)),
            Look::Quiet => tinted(12., muted, SharedString::from(text)),
            Look::Code => code(key, text, cx),
            Look::Diff => diff(text, cx),
            Look::Markdown => {
                let hub = self.hub.clone();
                let size = StyleRefinement::default().text_size(px(12.));
                let no_image =
                    |_: &SharedUri| ImageSource::from(|_: &mut Window, _: &mut App| None);
                let follow = move |link: &SharedString,
                                   event: &ClickEvent,
                                   window: &mut Window,
                                   cx: &mut App| {
                    if !is_web(link) {
                        return;
                    }
                    if event.is_right_click() {
                        hub.update(cx, |hub, cx| {
                            hub.offer_link(link, None, event.position(), window, cx);
                        });
                    } else {
                        hub.open(Open::Web(link.to_string()), cx);
                    }
                };
                let id = named(key, "text");
                if is_yours {
                    div().child(
                        YourText::markdown(id, text)
                            .image_source(no_image)
                            .style(ink.on_yours(&size))
                            .selectable(true)
                            .on_link_click(follow),
                    )
                } else {
                    div().child(
                        TextView::markdown(id, text)
                            .image_source(no_image)
                            .style(TextViewStyle::default().code_block(size))
                            .selectable(true)
                            .on_link_click(follow),
                    )
                }
            }
        };
        div()
            .px_3()
            .py_1p5()
            .child(if is_yours { said(drawn, ink) } else { drawn })
            .text_size(px(if look == Look::Quiet { 12. } else { 13. }))
    }

    fn bars(&self, key: &str, bars: &[Bar], cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let most = bars.iter().map(|bar| bar.value).fold(0., f64::max);
        v_flex().children(bars.iter().enumerate().map(|(at, bar)| {
            let share = if most > 0. { bar.value / most } else { 0. };
            let inside = v_flex()
                .w_full()
                .gap_1()
                .child(
                    h_flex()
                        .justify_between()
                        .gap_2()
                        .text_size(px(12.5))
                        .child(bar.name.clone())
                        .child(quiet(12., bar.said.clone(), cx)),
                )
                .child(stripe(
                    named(key, &format!("stripe {at}")),
                    share as f32,
                    None,
                    ink.text,
                    cx,
                ));
            match bar.open.clone() {
                None => inside.px_3().py_1().into_any_element(),
                Some(with) => row(named(key, &format!("bar {at}")), false, cx)
                    .pressable(bar.name.clone(), ink)
                    .py_1()
                    .cursor_pointer()
                    .child(inside)
                    .on_click(cx.listener(move |this, _, _, cx| this.open(with.clone(), cx)))
                    .into_any_element(),
            }
        }))
    }

    fn write(&self, key: &str, write: &Arc<Write>, cx: &mut Context<Self>) -> Div {
        let Some((input, _)) = self.top().writes.get(&write.about) else {
            return div();
        };
        let text = input.read(cx).value();
        let left = write.most.map(|most| most - text.chars().count().min(most));
        let near = write.most.is_some_and(|most| left < Some(most / 10));
        let sent = write.clone();
        v_flex()
            .px_3()
            .py_1p5()
            .gap_1p5()
            .child(Textarea::new(input).text_size(px(13.)))
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .children(
                        left.filter(|_| near)
                            .map(|left| quiet(12., format!("{left} left"), cx)),
                    )
                    .child(
                        small_button(named(key, "send"), write.typed.send.clone())
                            .when(!text.trim().is_empty(), ButtonVariants::primary)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.send(&sent, window, cx);
                            })),
                    ),
            )
    }

    fn pick(&mut self, choose: &Choose, id: &str, cx: &mut Context<Self>) {
        let top = self.top_mut();
        let mut now = picked(top, choose).to_vec();
        let known = now.iter().position(|picked| picked == id);
        match known {
            Some(at) if choose.many => {
                now.remove(at);
            }
            Some(_) => {}
            None => {
                if !choose.many {
                    now.clear();
                }
                now.push(id.to_owned());
            }
        }
        top.chosen.insert(choose.id.clone(), now);
        cx.notify();
    }

    fn choose(&self, key: &str, choose: &Arc<Choose>, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let now = picked(self.top(), choose);
        let is_long = choose.from.iter().any(|(_, _, sub)| !sub.is_empty());
        let drawn = choose.from.iter().map(|(id, title, sub)| {
            let is_on = now.contains(id);
            let (picks, picked) = (choose.clone(), id.clone());
            let pick = cx.listener(move |this, _, _, cx| this.pick(&picks, &picked, cx));
            let name = named(key, id);
            if !is_long {
                return chosen_chip(name, title.clone(), is_on, cx).on_click(pick);
            }
            row(name, false, cx)
                .pressable(title.clone(), ink)
                .role(Role::RadioButton)
                .aria_selected(is_on)
                .py_1()
                .cursor_pointer()
                .child(
                    div()
                        .w(px(14.))
                        .flex_shrink_0()
                        .children(is_on.then(|| icon(IconName::Check, 13.).text_color(ink.text))),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(13.))
                        .child(div().truncate().child(title.clone()))
                        .child(quiet(12., sub.clone(), cx).truncate()),
                )
                .on_click(pick)
        });
        let drawn = drawn.collect::<Vec<_>>();
        v_flex()
            .py_1()
            .gap_1p5()
            .child(if is_long {
                v_flex().children(drawn)
            } else {
                h_flex().px_3().flex_wrap().gap_1p5().children(drawn)
            })
            .children(
                self.top()
                    .own
                    .get(&choose.id)
                    .map(|own| div().px_3().child(Input::new(own))),
            )
    }

    fn row(&self, key: &str, row: &Row, is_unfolded: bool, cx: &mut Context<Self>) -> AnyElement {
        match &row.content {
            Content::Heading { head, note } => h_flex()
                .px_3()
                .pt_3()
                .pb_1()
                .gap_2()
                .justify_between()
                .child(heading(head.clone(), cx).flex_shrink_0())
                .child(quiet(11.5, note.clone(), cx).min_w_0().truncate())
                .into_any_element(),
            Content::Line(line) => self.line(key, line, is_unfolded, cx),
            Content::Text { text, look, side } => {
                self.text(key, text, *look, *side, cx).into_any_element()
            }
            Content::Numbers(all) => numbers(all, cx).px_3().py_1p5().into_any_element(),
            Content::Bars(bars) => self.bars(key, bars, cx).into_any_element(),
            Content::Write(write) => self.write(key, write, cx).into_any_element(),
            Content::Choose(choose) => self.choose(key, choose, cx).into_any_element(),
        }
    }

    fn take_back(&self, once: &str, about: &str, window: &mut Window, cx: &mut Context<Self>) {
        let mut writes = self.top().views().flat_map(View::writes);
        let most = writes
            .find(|write| write.about == about)
            .and_then(|write| write.most);
        let input = self.top().writes.get(about).map(|(input, _)| input.clone());
        let typed = input.as_ref().map(|input| input.read(cx).value());
        let typed = typed.filter(|typed| !typed.trim().is_empty());
        let both = |text: &str| match &typed {
            Some(typed) => format!("{text}\n{typed}"),
            None => text.to_owned(),
        };
        let texts = &self.shared.read(cx).texts;
        let kept = texts.iter().find(|kept| kept.once == once);
        let is_too_long = typed.is_some()
            && kept
                .zip(most)
                .is_some_and(|(kept, most)| both(&kept.text).chars().count() > most);
        if is_too_long {
            let why = "Combined text too long. Send or clear draft first";
            return self.hub.fail(why.to_owned(), cx);
        }
        let taken =
            |shared: &mut SharedMods, cx: &mut Context<SharedMods>| shared.take_back(once, cx);
        let text = self.shared.update(cx, taken);
        if let (Some(text), Some(input)) = (text, input) {
            input.update(cx, |input, cx| input.set_value(both(&text), window, cx));
        }
    }

    fn kept(&self, kept: &KeptText, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let words = match &kept.standing {
            Standing::Sending => "Sending".to_owned(),
            Standing::Waiting(why) => format!("Waiting. {why}"),
            Standing::Unsure => "Delivery unconfirmed. Resending may send a duplicate".to_owned(),
            Standing::Failed(why) => format!("Not sent. {why}"),
            Standing::Sent => String::new(),
        };
        let is_bad = matches!(kept.standing, Standing::Unsure | Standing::Failed(_));
        let (again, back) = (kept.once.clone(), kept.once.clone());
        let send_again = is_bad.then(|| {
            small_button(named(&kept.once, "again"), "Send again").on_click(cx.listener(
                move |this, _, _, cx| {
                    this.shared
                        .update(cx, |shared, cx| shared.send_again(&again, cx));
                },
            ))
        });
        let about = kept.about.clone();
        let is_open = is_bad || matches!(kept.standing, Standing::Waiting(_));
        let mut writes = self.top().views().flat_map(View::writes);
        let words_back = if writes.any(|write| write.about == about) {
            "Take back"
        } else {
            "Discard"
        };
        let take_back = is_open.then(|| {
            small_button(named(&kept.once, "back"), words_back)
                .ghost()
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.take_back(&back, &about, window, cx);
                }))
        });
        v_flex()
            .px_3()
            .py_1p5()
            .gap_1()
            .text_size(px(13.))
            .child(said(div().child(kept.text.clone()), ink))
            .when(!words.is_empty(), |this| {
                let color = if is_bad { ink.danger } else { ink.muted };
                this.child(tinted(12., color, words))
            })
            .when(is_open, |this| {
                this.child(h_flex().gap_1p5().children(send_again).children(take_back))
            })
    }

    fn inside(drawn: AnyElement, is_inside: bool, cx: &App) -> AnyElement {
        if !is_inside {
            return drawn;
        }
        div()
            .ml_4()
            .border_l_1()
            .border_color(ink(cx).outline_strong)
            .child(drawn)
            .into_any_element()
    }

    fn shown(&mut self, at: usize, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let drawn = match self.top().shown.get(at) {
            Some(Shown::Earlier) => h_flex()
                .py_1()
                .justify_center()
                .child(
                    small_button("earlier", "Show earlier")
                        .ghost()
                        .on_click(cx.listener(|this, _, _, cx| this.ask_earlier(cx))),
                )
                .into_any_element(),
            Some(Shown::Row {
                key,
                row,
                is_inside,
                is_unfolded,
            }) => {
                let drawn = self.row(key, row, *is_unfolded, cx);
                Self::inside(drawn, *is_inside, cx)
            }
            Some(Shown::Buttons {
                key,
                buttons,
                is_inside,
            }) => {
                let buttons = self.buttons(key, buttons, cx);
                let drawn = div().px_3().py_1p5().children(buttons);
                Self::inside(drawn.into_any_element(), *is_inside, cx)
            }
            Some(Shown::Text(kept)) => self.kept(kept, cx).into_any_element(),
            None => div().into_any_element(),
        };
        div().w_full().child(drawn).into_any_element()
    }

    fn chips(&self, cx: &mut Context<Self>) -> Vec<Div> {
        let picked = &self.top().filters;
        self.filters
            .iter()
            .zip(picked)
            .enumerate()
            .map(|(which, (filter, &picked))| {
                let all = std::iter::once(&filter.all);
                let names = all.chain(filter.choices.iter().map(|(_, name)| name));
                h_flex()
                    .px_3()
                    .pb_2()
                    .flex_wrap()
                    .gap_1p5()
                    .children(names.enumerate().map(|(at, name)| {
                        let id = named(&filter.key, &format!("filter {at}"));
                        chosen_chip(id, name.clone(), at == picked, cx).on_click(cx.listener(
                            move |this, _, _, cx| {
                                this.top_mut().filters[which] = at;
                                this.arrange(cx);
                            },
                        ))
                    }))
            })
            .collect()
    }

    fn body(&self, listed: Option<&Listed>, cx: &mut Context<Self>) -> AnyElement {
        let top = self.top();
        let alone = |name: IconName, text: String, cx: &mut Context<Self>| {
            v_flex()
                .flex_1()
                .p_6()
                .gap_2()
                .items_center()
                .justify_center()
                .text_center()
                .child(icon(name, 20.).text_color(ink(cx).muted))
                .child(quiet(12.5, text, cx).max_w(px(320.)))
        };
        let view = match &top.view {
            _ if !top.problem.is_empty() => {
                return alone(IconName::CircleAlert, top.problem.clone(), cx).into_any_element();
            }
            Some(view) if !view.problem.is_empty() => {
                return alone(IconName::CircleAlert, view.problem.clone(), cx).into_any_element();
            }
            view => view.as_ref(),
        };
        let has_rows = view.is_some_and(|view| !view.rows.is_empty() || !top.above.is_empty());
        if has_rows || !top.shown.is_empty() {
            return list(top.list.clone(), cx.processor(Self::shown))
                .flex_1()
                .min_h_0()
                .scrolls_by(&top.list)
                .into_any_element();
        }
        let Some(listed) = listed else {
            return div().flex_1().into_any_element();
        };
        let glyph = shared_icon(&listed.icon);
        match view {
            Some(view) if !view.empty.is_empty() => {
                alone(glyph, view.empty.clone(), cx).into_any_element()
            }
            _ if listed.state != State::Ready => self.standing(glyph, listed, cx),
            _ if self.asking > 0 => div().flex_1().into_any_element(),
            _ => alone(glyph, "Nothing to show yet".to_owned(), cx)
                .children(self.keys(cx))
                .into_any_element(),
        }
    }

    fn standing(&self, glyph: IconName, listed: &Listed, cx: &mut Context<Self>) -> AnyElement {
        let id = self.mod_id.clone();
        let settle = is_stuck(listed.state).then(|| {
            small_button("settle", "Open its settings")
                .on_click(cx.listener(move |this, _, _, cx| this.settle(&id, cx)))
                .into_any_element()
        });
        empty(glyph, listed.name.clone(), listed.words.clone(), settle, cx)
            .flex_1()
            .into_any_element()
    }

    fn settle(&self, mod_id: &str, cx: &mut Context<Self>) {
        self.shared
            .update(cx, |shared, _| shared.wanted = Some(mod_id.to_owned()));
        self.hub.open(Open::Customise, cx);
    }

    fn keys(&self, cx: &mut Context<Self>) -> Option<Div> {
        let hub = self.hub.read(cx);
        let keys = hub.shared_keys(&self.mod_id).to_vec();
        (!keys.is_empty()).then(|| {
            h_flex()
                .flex_wrap()
                .justify_center()
                .gap_1p5()
                .children(keys.into_iter().map(|key| {
                    let id = key.id.clone();
                    small_button(named(&key.id, "key"), key.title).on_click(cx.listener(
                        move |this, _, _, cx| {
                            let mod_id = this.mod_id.clone();
                            this.shared
                                .update(cx, |shared, cx| shared.press_key(&mod_id, &id, cx));
                        },
                    ))
                }))
        })
    }

    fn below(&self, cx: &mut Context<Self>) -> Option<Div> {
        let top = self.top();
        let view = top.view.as_ref().filter(|view| view.problem.is_empty())?;
        let from = top.foot();
        let rows = view.rows[from..].iter().enumerate();
        let rows = rows
            .map(|(at, row)| self.row(&named("foot", &key_of(row, from + at)), row, false, cx))
            .collect::<Vec<_>>();
        let buttons = self.buttons("view", &view.buttons, cx);
        (buttons.is_some() || !rows.is_empty()).then(|| {
            v_flex()
                .flex_shrink_0()
                .py_1()
                .border_t_1()
                .border_color(ink(cx).outline)
                .children(rows)
                .children(buttons.map(|buttons| buttons.px_3().py_1p5()))
        })
    }
}

fn is_stuck(state: State) -> bool {
    matches!(state, State::Setup | State::Absent | State::Trouble)
}

fn picked<'a>(sheet: &'a Sheet, choose: &'a Choose) -> &'a [String] {
    sheet.chosen.get(&choose.id).unwrap_or(&choose.chosen)
}

fn said(text: Div, ink: &Ink) -> Div {
    div()
        .px_3()
        .py_2()
        .rounded(corner(10.))
        .border_1()
        .border_color(ink.yours_edge)
        .bg(ink.yours)
        .text_color(ink.yours_text)
        .child(text)
}

fn chosen_chip(id: SharedString, name: String, is_on: bool, cx: &App) -> Stateful<Div> {
    let ink = ink(cx);
    chip(name.clone(), cx)
        .id(id)
        .pressable(name, ink)
        .role(Role::RadioButton)
        .aria_selected(is_on)
        .h(px(24.))
        .px_2()
        .flex()
        .items_center()
        .rounded(corner(6.))
        .cursor_pointer()
        .text_size(px(12.))
        .bg(if is_on {
            ink.outline_strong
        } else {
            ink.raised
        })
        .text_color(if is_on { ink.text } else { ink.muted })
}

impl Render for SharedPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.prepare(window, cx);
        let ink = ink(cx);
        let mods = self.shared.read(cx).mods.clone();
        let listed = mods.iter().find(|listed| listed.id == self.mod_id);
        let hub = self.hub.read(cx);
        let widget = hub.shared_widget(&self.mod_id, &self.widget);
        let name = widget.map(|widget| widget.name.clone()).unwrap_or_default();
        let is_page = widget.is_some_and(|widget| widget.page);
        let to_a_tab = (is_page && matches!(self.spot, Spot::Side)).then(|| {
            tool("tab", IconName::Maximize, "Open in a tab").on_click(cx.listener(
                |this, _, _, cx| {
                    let key = Part::Widget.key(&this.mod_id, &this.widget);
                    this.hub.open(Open::SharedPage(key.into()), cx);
                },
            ))
        });
        let top = self.top();
        let view = top.view.as_ref();
        let title = view
            .map(|view| view.title.clone())
            .filter(|title| !title.is_empty())
            .unwrap_or(name);
        let note = view.map(|view| view.note.clone()).unwrap_or_default();
        let is_busy = self.asking > 0 || view.is_some_and(|view| view.now);
        let trouble = listed
            .filter(|listed| view.is_some() && is_stuck(listed.state))
            .map(|listed| listed.words.clone());
        v_flex()
            .size_full()
            .child(
                h_flex()
                    .flex_shrink_0()
                    .when(self.sheets.len() > 1, |this| {
                        this.child(
                            div().pl_2().child(
                                tool("back", IconName::ChevronLeft, "Back")
                                    .on_click(cx.listener(|this, _, _, cx| this.back(cx))),
                            ),
                        )
                    })
                    .child(
                        panel_header(
                            title,
                            h_flex()
                                .gap_1()
                                .when(is_busy, |this| this.child(motion::working(ink.muted)))
                                .children(to_a_tab),
                            cx,
                        )
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden(),
                    ),
            )
            .when(!note.is_empty(), |this| {
                this.child(quiet(12., note, cx).px_3().pb_2())
            })
            .children(trouble.map(|words| tinted(12., ink.warning, words).px_3().pb_2()))
            .children(self.chips(cx))
            .child(self.body(listed, cx))
            .children(self.below(cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared_mods::TRY_AGAIN;
    use crate::ui::session::tests::Told;
    use crate::ui::shared_mods::tests::{answers, asked, dice, hears_of, shows};
    use gpui_kit::{TestAppContext, VisualTestContext};
    use graphite_mods::Place;
    use std::prelude::v1::test;
    use std::time::Duration;

    struct Desk<'a> {
        told: Told<'a>,
        shared: Entity<SharedMods>,
        panel: Entity<SharedPanel>,
    }

    impl<'a> Desk<'a> {
        fn new(name: &str, widget: &str, cx: &'a mut TestAppContext) -> Self {
            let mut told = Told::new(name, cx);
            let hub = told.hub.clone();
            let shared = hub.read_with(told.cx, |hub, _| hub.shared.clone());
            shared.update(told.cx, |shared, cx| {
                hears_of(shared, vec![dice()], cx);
            });
            let key = Part::Widget.key("dice", widget);
            let panel = told
                .cx
                .update(|_, cx| cx.new(|cx| SharedPanel::new(hub, &key, cx)));
            told.show(&panel);
            let mut desk = Self {
                told,
                shared,
                panel,
            };
            desk.does(|panel, _, cx| panel.set_watching(true, cx));
            desk
        }

        fn does(
            &mut self,
            work: impl FnOnce(&mut SharedPanel, &mut Window, &mut Context<SharedPanel>),
        ) {
            self.panel.update_in(self.told.cx, work);
            self.told.cx.run_until_parked();
        }

        fn shows(&mut self, place: Place, view: &Value) {
            self.shared
                .update(self.told.cx, |shared, cx| shows(shared, place, view, cx));
            self.told.cx.run_until_parked();
        }

        fn asked(&mut self) -> Vec<(u64, Value)> {
            self.shared
                .read_with(self.told.cx, |shared, _| asked(shared))
        }

        fn answers(&mut self, answer: Result<Value, String>) -> Value {
            let (id, asked) = self.asked().remove(0);
            self.shared
                .update(self.told.cx, |shared, cx| answers(shared, id, answer, cx));
            self.told.cx.run_until_parked();
            asked
        }

        fn keys(&mut self) -> Vec<String> {
            self.panel.read_with(self.told.cx, |panel, _| {
                let shown = panel.top().shown.iter();
                shown
                    .map(|shown| match shown {
                        Shown::Earlier => "earlier".to_owned(),
                        Shown::Row { key, .. } | Shown::Buttons { key, .. } => key.clone(),
                        Shown::Text(kept) => format!("{:?} {}", kept.standing, kept.text),
                    })
                    .collect()
            })
        }

        fn end(self) {
            let Self {
                told,
                shared,
                panel,
            } = self;
            drop((shared, panel));
            told.end();
        }
    }

    fn last() -> Place {
        Place::Widget("last".to_owned())
    }

    #[gpui_kit::test]
    fn a_panel_shows_what_the_mod_says_and_unfolds_it_in_place(cx: &mut TestAppContext) {
        let mut desk = Desk::new("shared-panel", "last", cx);
        assert!(desk.keys().is_empty());
        desk.shows(
            last(),
            &json!({"rows": [
                {"head": "Today"},
                {"hologram": 3},
                {"id": "a", "title": "Four", "open": {"n": 1}, "here": true},
                {"id": "b", "title": "Two", "open": {"n": 2}, "here": "tail"},
                {"id": "tail", "text": "In between"}
            ]}),
        );
        assert_eq!(desk.keys(), ["#0", "a", "b", "tail"]);
        let unfold = |panel: &mut SharedPanel, key: &str, cx: &mut Context<SharedPanel>| {
            let mut rows = panel.top().view.iter().flat_map(|view| &view.rows);
            let row = rows.find(|row| row.id == key).unwrap().clone();
            let Content::Line(line) = &row.content else {
                panic!("{key} is no line");
            };
            panel.unfold(&key_of(&row, 0), line, line.here.as_ref().unwrap(), cx);
        };
        desk.does(|panel, _, cx| unfold(panel, "a", cx));
        let inside = json!({"rows": [{"id": "x", "text": "It fell twice"}]});
        let sent = desk.answers(Ok(inside.clone()));
        assert_eq!(sent["with"], json!({"n": 1}));
        assert_eq!(desk.keys(), ["#0", "a", "a/x", "b", "tail"]);
        desk.does(|panel, _, cx| unfold(panel, "b", cx));
        desk.answers(Ok(inside));
        assert_eq!(desk.keys(), ["#0", "a", "a/x", "b", "tail/x"]);
        desk.shows(
            Place::With(json!({"n": 1})),
            &json!({"rows": [{"id": "y", "text": "News"}]}),
        );
        assert_eq!(desk.keys(), ["#0", "a", "a/y", "b", "tail/x"]);
        desk.does(|panel, _, cx| unfold(panel, "a", cx));
        assert_eq!(desk.keys(), ["#0", "a", "b", "tail/x"]);
        desk.shows(last(), &json!({"rows": [{"id": "tail", "text": "Alone"}]}));
        assert_eq!(desk.keys(), ["tail"]);
        desk.does(|panel, _, _| assert!(panel.top().unfolded.is_empty()));
        let nameless =
            |number: u64| json!({"rows": [{"title": "Dice", "open": number, "here": true}]});
        desk.shows(last(), &nameless(5));
        desk.does(|panel, _, cx| unfold(panel, "", cx));
        desk.does(|panel, _, _| assert_eq!(panel.top().unfolded.len(), 1));
        desk.shows(last(), &nameless(6));
        desk.does(|panel, _, _| assert!(panel.top().unfolded.is_empty()));
        desk.end();
    }

    #[gpui_kit::test]
    fn what_unfolds_can_be_written_in_chosen_from_and_pressed(cx: &mut TestAppContext) {
        let mut desk = Desk::new("shared-inside", "last", cx);
        desk.shows(
            last(),
            &json!({"rows": [{"id": "a", "title": "Four", "open": 1, "here": true}]}),
        );
        let unfold = |panel: &mut SharedPanel, cx: &mut Context<SharedPanel>| {
            let line = Line {
                open: Some(json!(1)),
                ..Line::default()
            };
            panel.unfold("a", &line, &Here::Below, cx);
        };
        desk.does(|panel, _, cx| unfold(panel, cx));
        desk.answers(Ok(json!({
            "rows": [
                {"id": "c", "choose": {"id": "side", "own": true, "from": [{"id": "red", "title": "Red"}]}, "chosen": ["red"]},
                {"id": "w", "write": {"press": "say"}, "about": "talk/1", "keep": true},
                {"id": "l", "title": "Deeper", "open": 2, "here": true}
            ],
            "buttons": [{"title": "Paint", "press": "paint"}]
        })));
        assert_eq!(desk.keys(), ["a", "a/c", "a/w", "a/l", "a/buttons"]);
        desk.does(|panel, window, cx| {
            let Shown::Row { row, .. } = &panel.top().shown[3] else {
                panic!("no row");
            };
            assert!(matches!(&row.content, Content::Line(line) if line.here.is_none()));
            assert!(panel.top().own.contains_key("side"));
            let input = panel.top().writes["talk/1"].0.clone();
            input.update(cx, |input, cx| input.focus(window, cx));
        });
        desk.told.cx.simulate_keystrokes("o i l enter");
        let sent = desk.answers(Ok(json!({"later": "Away"})));
        assert_eq!(
            (&sent["with"], &sent["text"], &sent["chosen"]),
            (&json!("say"), &json!("oil"), &json!({"side": ["red"]}))
        );
        assert_eq!(desk.keys().last().unwrap(), "Waiting(\"Away\") oil");
        desk.does(|panel, _, cx| {
            unfold(panel, cx);
            unfold(panel, cx);
        });
        desk.answers(Err("It fell off the table".to_owned()));
        assert_eq!(desk.keys(), ["a", "a/#0"]);
        desk.end();
    }

    #[gpui_kit::test]
    fn a_sheet_opens_over_the_widget_and_goes_with_its_answer(cx: &mut TestAppContext) {
        let mut desk = Desk::new("shared-sheet", "last", cx);
        desk.shows(last(), &json!({"rows": [{"id": "a", "title": "Four"}]}));
        desk.does(|panel, _, cx| panel.open(json!("throw"), cx));
        let sheet = json!({
            "rows": [
                {"id": "m", "text": "Hello", "from": "person"},
                {"id": "c", "choose": {"id": "side", "many": true, "own": true, "from": [
                    {"id": "red", "title": "Red"}, {"id": "blue", "title": "Blue"}
                ]}, "chosen": ["red"]}
            ],
            "earlier": {"before": "m"},
            "again": 5000
        });
        desk.answers(Ok(sheet.clone()));
        assert_eq!(desk.keys(), ["earlier", "m", "c"]);
        desk.does(|panel, _, cx| {
            panel.ask_earlier(cx);
            panel.ask_earlier(cx);
        });
        let before = json!({"rows": [{"id": "k", "text": "Hi", "from": "other"}]});
        for _ in 0..2 {
            let sent = desk.answers(Ok(before.clone()));
            assert_eq!(sent["with"], json!({"before": "m"}));
            assert_eq!(desk.keys(), ["k", "m", "c"]);
        }
        desk.told
            .cx
            .executor()
            .advance_clock(Duration::from_secs(5));
        desk.told.cx.run_until_parked();
        assert_eq!(desk.answers(Ok(sheet))["with"], "throw");
        assert_eq!(desk.keys(), ["k", "m", "c"]);

        desk.does(|panel, window, cx| {
            let rows = panel.top().view.iter().flat_map(|view| &view.rows);
            let choose = rows.last().unwrap().content.clone();
            let Content::Choose(choose) = choose else {
                panic!("{choose:?}");
            };
            panel.pick(&choose, "blue", cx);
            let own = panel.top().own["side"].clone();
            own.update(cx, |own, cx| own.set_value(" green ", window, cx));
            panel.does(&Does::Press(json!("paint")), cx);
        });
        let sent = desk.answers(Ok(json!({"close": true})));
        assert_eq!(
            sent["chosen"],
            json!({"side": ["red", "blue", "green"]}),
            "{sent}"
        );
        assert_eq!(desk.keys(), ["a"]);
        desk.end();
    }

    #[gpui_kit::test]
    fn an_answer_goes_to_the_sheet_it_was_asked_on(cx: &mut TestAppContext) {
        let mut desk = Desk::new("shared-late", "last", cx);
        desk.shows(last(), &json!({"rows": [{"id": "a", "title": "Four"}]}));
        let row = |id: &str| json!({"rows": [{"id": id, "text": "Hi"}]});
        desk.does(|panel, _, cx| panel.open(json!("one"), cx));
        desk.answers(Ok(row("one")));
        desk.does(|panel, _, cx| {
            panel.does(&Does::Press(json!("throw")), cx);
            panel.open(json!("two"), cx);
        });
        desk.answers(Ok(json!({"view": row("late"), "close": true})));
        desk.answers(Ok(row("two")));
        assert_eq!(desk.keys(), ["two"]);
        desk.does(|panel, _, cx| panel.back(cx));
        assert_eq!(desk.keys(), ["late"]);
        desk.answers(Ok(row("one")));
        desk.does(|panel, _, cx| {
            panel.does(&Does::Press(json!("throw")), cx);
            panel.back(cx);
        });
        desk.answers(Ok(json!({"view": row("late"), "close": true})));
        assert_eq!(desk.keys(), ["a"]);
        desk.does(|panel, _, cx| panel.open(json!("one"), cx));
        desk.answers(Ok(row("one")));
        desk.does(|panel, _, cx| {
            panel.does(&Does::Press(json!("throw")), cx);
            panel.back(cx);
            panel.open(json!("one"), cx);
        });
        desk.answers(Ok(json!({"close": true})));
        desk.answers(Ok(row("one")));
        assert_eq!(desk.keys(), ["one"]);
        desk.end();
    }

    #[gpui_kit::test]
    fn a_text_taken_back_is_never_lost(cx: &mut TestAppContext) {
        let mut desk = Desk::new("shared-back", "last", cx);
        desk.shows(
            last(),
            &json!({"rows": [{"write": {"press": "say"}, "most": 8, "keep": true, "about": "talk/1"}]}),
        );
        let input = |panel: &SharedPanel| panel.top().writes["talk/1"].0.clone();
        desk.does(|panel, window, cx| {
            input(panel).update(cx, |input, cx| input.focus(window, cx));
        });
        desk.told.cx.simulate_keystrokes("o i l enter");
        let once = desk
            .shared
            .read_with(desk.told.cx, |shared, _| shared.texts[0].once.clone());
        let back = |desk: &mut Desk, typed: &'static str| {
            desk.does(|panel, window, cx| {
                input(panel).update(cx, |input, cx| input.set_value(typed, window, cx));
                panel.take_back(&once, "talk/1", window, cx);
            });
            desk.panel.read_with(desk.told.cx, |panel, cx| {
                input(panel).read(cx).value().to_string()
            })
        };
        assert_eq!(back(&mut desk, "more"), "more");
        assert_eq!(desk.keys(), ["#0", "Sending oil"]);
        desk.answers(Ok(json!({"later": "Away"})));
        assert_eq!(back(&mut desk, "more!"), "more!");
        assert_eq!(desk.keys(), ["#0", "Waiting(\"Away\") oil"]);
        assert_eq!(back(&mut desk, "more"), "oil\nmore");
        assert_eq!(desk.keys(), ["#0"]);
        desk.end();
    }

    #[gpui_kit::test]
    fn a_text_stays_in_the_conversation_until_the_mod_shows_it(cx: &mut TestAppContext) {
        let mut desk = Desk::new("shared-talk", "last", cx);
        let talk = |rows: Value| {
            let mut rows = rows.as_array().unwrap().clone();
            rows.push(json!({
                "write": {"hint": "Say something", "press": {"say": 1}}, "most": 5, "keep": true, "about": "talk/1"
            }));
            json!({ "rows": rows })
        };
        let first = json!([{"id": "m", "text": "Hi", "from": "other"}]);
        desk.shows(last(), &talk(first.clone()));
        assert_eq!(desk.keys(), ["m"]);
        let input = |panel: &SharedPanel| panel.top().writes["talk/1"].0.clone();
        let write = |panel: &mut SharedPanel,
                     text: &str,
                     window: &mut Window,
                     cx: &mut Context<SharedPanel>| {
            let rows = panel.top().view.iter().flat_map(|view| &view.rows);
            let Content::Write(write) = rows.last().unwrap().content.clone() else {
                panic!("nothing to write in");
            };
            input(panel).update(cx, |input, cx| input.set_value(text, window, cx));
            panel.send(&write, window, cx);
        };
        desk.does(|panel, window, cx| write(panel, "Hello", window, cx));
        assert_eq!(desk.keys(), ["m", "Sending Hello"]);
        assert_eq!(
            desk.answers(Ok(json!({"later": "Away"})))["with"],
            json!({"say": 1})
        );
        assert_eq!(desk.keys(), ["m", "Waiting(\"Away\") Hello"]);
        desk.told.cx.executor().advance_clock(TRY_AGAIN);
        desk.shows(last(), &talk(first));
        desk.answers(Ok(Value::Null));
        assert_eq!(desk.keys(), ["m", "Sent Hello"]);
        desk.shows(
            last(),
            &talk(json!([
                {"id": "m", "text": "Hi", "from": "other"},
                {"id": "n", "text": "Hello", "from": "person"}
            ])),
        );
        assert_eq!(desk.keys(), ["m", "n"]);
        desk.does(|panel, window, cx| {
            input(panel).update(cx, |input, cx| input.set_value("Too long", window, cx));
        });
        let text = |panel: &SharedPanel, cx: &App| input(panel).read(cx).value().to_string();
        let typed = desk
            .panel
            .read_with(desk.told.cx, |panel, cx| text(panel, cx));
        assert!(["Too l", "Too long"].contains(&typed.as_str()));
        desk.end();
    }

    #[gpui_kit::test]
    fn the_key_from_the_settings_sends_and_what_the_mod_said_last_counts(cx: &mut TestAppContext) {
        let mut desk = Desk::new("shared-key", "last", cx);
        let field =
            |say: u8| json!({"rows": [{"write": {"press": {"say": say}}, "about": "talk/1"}]});
        desk.shows(last(), &field(1));
        desk.does(|panel, window, cx| {
            let input = panel.top().writes["talk/1"].0.clone();
            input.update(cx, |input, cx| input.focus(window, cx));
        });
        desk.told.cx.simulate_keystrokes("o i l enter");
        let sent = desk.answers(Ok(Value::Null));
        assert_eq!(
            (&sent["with"], &sent["text"]),
            (&json!({"say": 1}), &json!("oil"))
        );

        desk.told.hub.update(desk.told.cx, |hub, cx| {
            hub.settings.ctrl_enter_sends = true;
            cx.notify();
        });
        desk.shows(last(), &field(2));
        desk.told.cx.simulate_keystrokes("o i l enter i t");
        assert!(desk.asked().is_empty());
        desk.told.cx.simulate_keystrokes("ctrl-enter");
        let sent = desk.answers(Ok(Value::Null));
        assert_eq!(
            (&sent["with"], &sent["text"]),
            (&json!({"say": 2}), &json!("oil\nit"))
        );
        desk.end();
    }

    #[gpui_kit::test]
    fn a_filter_leaves_the_rows_it_fits_and_a_held_button_needs_its_time(cx: &mut TestAppContext) {
        let mut desk = Desk::new("shared-filter", "all", cx);
        desk.shows(
            Place::Widget("all".to_owned()),
            &json!({"rows": [
                {"id": "a", "title": "Four", "of": {"kind": "d6"}},
                {"id": "b", "title": "Twelve", "of": {"kind": "d20"}},
                {"id": "c", "title": "Always"}
            ], "buttons": [{"title": "Forget all", "press": "forget", "hold": true}]}),
        );
        desk.does(|panel, _, cx| {
            panel.top_mut().filters[0] = 1;
            panel.arrange(cx);
        });
        assert_eq!(desk.keys(), ["a", "c"]);
        let hold = |panel: &mut SharedPanel, cx: &mut Context<SharedPanel>| {
            let button = panel.top().view.as_ref().unwrap().buttons[0].clone();
            panel.hold("held".into(), button, cx);
        };
        let pass = |cx: &mut VisualTestContext, time: Duration| {
            cx.executor().advance_clock(time);
            cx.run_until_parked();
        };
        desk.does(|panel, _, cx| hold(panel, cx));
        pass(desk.told.cx, HOLD / 2);
        desk.does(|panel, _, cx| panel.let_go(cx));
        pass(desk.told.cx, HOLD);
        assert!(desk.asked().is_empty());
        desk.does(|panel, _, cx| hold(panel, cx));
        pass(desk.told.cx, HOLD);
        assert_eq!(desk.answers(Ok(Value::Null))["with"], "forget");
        desk.end();
    }
}
