pub mod drawn;
mod furniture;
mod places;
mod shared;
mod work;

use super::cast::{At, Pen, Persona, Tones, model_name};
use super::desk::Desk;
use super::motion::arriving;
use super::parts::{HubExt, Pressed, after, follow_size, one_line, small_button, tip};
use super::play::{FIGURE, Figure, Opens, Picked, Play, Spot, Stage};
use super::preferences::SettingsExt;
use super::remarks::{Remarks, finish};
use super::toss::{Ledge, grabbed};
use super::{Hub, Open, agent_icon, ago, heading, icon, now_ms, row, tokens, tool};
use crate::agents::Agent;
use crate::board::Board;
use crate::files;
use crate::live::Activity;
use crate::mods::Failure;
use crate::seats::{self, Helper, Mood, Party, Scene, Seat};
use crate::settings::{Shared, TablePlace};
use crate::theme::{DISPLAY_FONT, corner, ink, mono};
use crate::ui::scroll::Scrolls;
use drawn::{Above, BUBBLE, Paint, Painting, SURFACE, Stirs, asleep_on_the_table, put, tones};
use furniture::{CLOTH, FLOOR, FRONT, PLATE, Table, armchair};
use gpui_kit::assets::IconName;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme, Selectable, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use places::Room;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};
use work::{Station, Work, pages};

const SLOT: f32 = 176.;
const NARROWEST: f32 = 150.;
const WIDEST: f32 = 240.;
const OVERHANG: f32 = 28.;
const MOST_ABREAST: usize = 4;
const GROUND: f32 = 20.;
const HEADROOM: f32 = 24.;
const CEILING: f32 = 8.;
const TIER: f32 = FLOOR + GROUND + CEILING;
const CROWDED: f32 = 194.;
const NAME: f32 = 38.;
const ROW: f32 = SURFACE + NAME;
const AROUND: f32 = 116.;
const TITLED: f32 = 60.;
const EARLIER: f32 = 38.;
const MOST_ABOVE: f32 = 420.;
const MOST_BELOW: f32 = 60.;
const QUIET_FRAME: Duration = Duration::from_millis(400);
const LOOK_EVERY: Duration = Duration::from_secs(3);

#[derive(Debug, PartialEq)]
struct Places {
    tiers: Vec<Vec<f32>>,
    slot: f32,
    half: f32,
    above: f32,
    below: f32,
}

fn per_row(width: f32) -> usize {
    ((width / SLOT) as usize).max(1)
}

fn outward(x: f32, head: f32) -> f32 {
    if x < head { -1. } else { 1. }
}

impl Places {
    fn around(count: usize, width: f32, most: f32) -> Self {
        let room = width - 2. * OVERHANG;
        let fit = ((room / NARROWEST) as usize).max(1);
        let fit = if most > 0. {
            fit.min(MOST_ABREAST)
        } else {
            fit
        };
        let rows = count.div_ceil(fit).max(1);
        let first = count.div_ceil(rows).max(1) as f32;
        let slot = (room / first).min(WIDEST);
        let tiers = (0..rows).map(|row| {
            let abreast = count / rows + usize::from(row < count % rows);
            let middle = if abreast.is_multiple_of(2) { 0.5 } else { 0. };
            let seats = (0..abreast).map(|at| {
                let step = at.div_ceil(2) as f32;
                let step = if at % 2 == 1 { step } else { -step };
                width / 2. + (step - middle) * slot
            });
            seats.collect()
        });
        let mut places = Self {
            tiers: tiers.collect(),
            slot,
            half: first * slot / 2. + OVERHANG,
            above: 0.,
            below: 0.,
        };
        let spare = (most - places.high()).max(0.);
        places.above = (spare * 0.85).min(MOST_ABOVE);
        places.below = (spare * 0.15).min(MOST_BELOW);
        places
    }

    fn seats(&self) -> impl Iterator<Item = At> {
        let tiers = self.tiers.iter().enumerate();
        tiers.flat_map(|(row, seats)| seats.iter().map(move |&x| (x, row as f32 * TIER + SURFACE)))
    }

    fn cloths(&self, seats: &[f32]) -> Vec<f32> {
        let middle = seats.iter().sum::<f32>() / seats.len() as f32;
        match seats.len() {
            1 => Vec::new(),
            abreast if abreast % 2 == 0 => vec![middle],
            _ => vec![middle - self.slot / 2., middle + self.slot / 2.],
        }
    }

    fn plates(&self) -> impl Iterator<Item = f32> {
        self.tiers.iter().flat_map(move |seats| {
            let cloths = self.cloths(seats);
            seats.iter().map(move |x| {
                let aside = cloths.iter().map(|cloth| (cloth - x).abs());
                let clear = aside.map(|aside| 2. * (aside - self.slot * CLOTH) - 12.);
                clear.fold(self.slot - 8., f32::min)
            })
        })
    }

    fn high(&self) -> f32 {
        let tiers = self.tiers.len() as f32 * TIER - CEILING;
        HEADROOM + self.above + tiers + self.below
    }

    fn rooms(&self, width: f32) -> Vec<Room> {
        let rooms = (0..self.tiers.len()).map(|order| Room {
            order,
            down: order as f32 * TIER,
            width,
            top: if order == 0 {
                -HEADROOM - self.above
            } else {
                -CEILING
            },
            floor: FLOOR,
            bottom: FLOOR
                + GROUND
                + if order + 1 == self.tiers.len() {
                    self.below
                } else {
                    0.
                },
            is_hall: true,
        });
        rooms.collect()
    }
}

fn key_of(seat: &Seat) -> u64 {
    files::hashed(seat.id.as_ref().unwrap_or(&seat.title))
}

fn keys_of(party: &Party) -> Vec<u64> {
    let seats = party.head.iter().chain(&party.guests);
    seats
        .enumerate()
        .map(|(at, seat)| match &seat.id {
            Some(_) => key_of(seat),
            None => files::hashed((&seat.title, at)),
        })
        .collect()
}

fn figure(seat: &Seat) -> Figure {
    Figure {
        persona: Persona::of(seat.agent, seat.model.as_deref()),
        mood: seat.mood,
        phase: (files::hashed((&seat.id, &seat.title)) % 977) as f32 / 100.,
        helpers: seat
            .helpers
            .iter()
            .take(3)
            .map(|helper| Persona::of(Some(helper.agent), helper.model.as_deref()))
            .collect(),
    }
}

fn measured(
    stage: Rc<RefCell<Stage>>,
    rooms: Rc<Vec<Room>>,
    spots: Vec<Spot>,
    ledges: Vec<Ledge>,
) -> impl IntoElement {
    canvas(
        move |bounds, _, _| {
            let mut stage = stage.borrow_mut();
            let (left, top) = stage.on_stage(bounds.origin);
            for room in rooms.iter() {
                let top = top + room.down;
                stage.bottom = stage.bottom.max(top + room.bottom);
                if room.is_hall {
                    stage.places.push((top + room.top, top + room.floor));
                }
            }
            if !rooms[0].is_hall {
                let bottom = stage.bottom;
                stage.places.push((top, bottom));
            }
            stage.spots.extend(spots.into_iter().map(|spot| Spot {
                at: (left + spot.at.0, top + spot.at.1),
                ..spot
            }));
            stage.ledges.extend(ledges.into_iter().map(|ledge| Ledge {
                from: left + ledge.from,
                to: left + ledge.to,
                y: top + ledge.y,
            }));
        },
        |_, _, _, _| {},
    )
    .absolute()
    .size_0()
}

struct Placed {
    key: u64,
    at: (f32, f32),
    mood: Mood,
}

fn figures(placed: &[Placed], tones: Tones) -> impl Iterator<Item = (Stirs, Paint)> {
    placed.iter().map(move |&Placed { key, at, .. }| {
        let paint: Paint = Rc::new(move |pen, play, now| put(pen, key, at, play, now, tones));
        (Stirs::With(key), paint)
    })
}

fn spots(placed: &[Placed]) -> Vec<Spot> {
    placed
        .iter()
        .map(|one| Spot {
            key: one.key,
            at: (one.at.0, one.at.1 + FIGURE * 0.55),
            mood: one.mood,
        })
        .collect()
}

pub struct TableTab {
    hub: Entity<Hub>,
    play: Entity<Play>,
    above: Entity<Above>,
    desk: Entity<Desk>,
    shown: bool,
    time: Duration,
    size: Size<Pixels>,
    helpers: Vec<Helper>,
    sat: Vec<u64>,
    ended: BTreeMap<u64, Instant>,
    began: BTreeMap<u64, u64>,
    from: Option<u64>,
    told: BTreeSet<usize>,
    looking: Option<Task<()>>,
    ticking: Option<Task<()>>,
    remarks: Remarks,
    writes_to: Option<(String, Board)>,
    has_room_beside: Rc<Cell<bool>>,
    _subscriptions: [Subscription; 4],
}

impl TableTab {
    pub fn new(desk: Entity<Desk>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let hub = desk.read(cx).hub.clone();
        let play = cx.new(|_| Play::default());
        let above = cx.new(|_| Above(play.clone()));
        play.update(cx, |play, _| play.above = Some(above.entity_id()));
        Self {
            _subscriptions: [
                cx.observe(&hub, |this, _, cx| {
                    this.follow_writing(cx);
                    cx.notify();
                }),
                cx.subscribe(&play, |this, _, Picked(toy), cx| {
                    this.hub.change_settings(|now| now.table_toy = *toy, cx);
                }),
                cx.subscribe(&play, |this, _, Opens(key), cx| {
                    let scene = this.scene(cx);
                    let mut seats = scene.awake().chain(&scene.bar);
                    let seat = seats.find(|seat| key_of(seat) == *key);
                    if let Some(id) = seat.and_then(|seat| seat.id.clone()) {
                        this.open(id, cx);
                    }
                }),
                cx.observe_window_visibility(window, |this, _, window, cx| this.pace(window, cx)),
            ],
            hub,
            desk,
            play,
            above,
            shown: false,
            time: Duration::ZERO,
            size: Size::default(),
            helpers: Vec::new(),
            sat: Vec::new(),
            ended: BTreeMap::new(),
            began: BTreeMap::new(),
            from: None,
            told: BTreeSet::new(),
            looking: None,
            ticking: None,
            remarks: Remarks::default(),
            writes_to: None,
            has_room_beside: Rc::default(),
        }
    }

    pub fn show(&mut self, shown: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.shown != shown {
            self.shown = shown;
            self.begin_again(cx);
            if shown {
                self.hub.update(cx, |hub, cx| hub.look_at_tables(cx));
            } else {
                finish(self, cx);
            }
            self.look(cx);
            self.pace(window, cx);
        }
    }

    fn begin_again(&mut self, cx: &mut Context<Self>) {
        self.sat.clear();
        self.ended.clear();
        self.began.clear();
        self.play.update(cx, |play, _| play.stop());
    }

    fn pace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ticking = (self.shown && window.is_visible()).then(|| {
            self.look(cx);
            cx.notify();
            cx.spawn_in(window, async move |this, cx| {
                let mut looked = Duration::ZERO;
                while this
                    .update_in(cx, |this, window, cx| {
                        looked += QUIET_FRAME;
                        if looked >= LOOK_EVERY {
                            looked = Duration::ZERO;
                            this.look(cx);
                            cx.notify();
                        }
                        this.time += QUIET_FRAME;
                        this.passes(window, cx);
                    })
                    .is_ok()
                {
                    cx.background_executor().timer(QUIET_FRAME).await;
                }
            })
        });
    }

    fn passes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        if self.ended.values().any(|until| now >= *until) {
            cx.notify();
        }
        if !cx.reduce_motion() {
            self.play.update(cx, |play, cx| {
                if play.idles(now) {
                    play.run(window, cx);
                }
            });
        }
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        if !self.shown || self.looking.is_some() {
            return;
        }
        let hub = self.hub.read(cx);
        let leads = hub
            .live
            .sessions
            .iter()
            .filter(|session| {
                session.agent == Some(Agent::Claude)
                    && (session.activity.goes_on() || session.activity == Activity::NeedsYou)
            })
            .filter_map(|session| {
                Some((
                    session.id.clone(),
                    hub.session(&session.id)?.transcript.clone(),
                ))
            })
            .collect::<Vec<(String, PathBuf)>>();
        let found = cx.background_spawn(async move { seats::helpers(&leads) });
        self.looking = Some(after(found, cx, |this, helpers, cx| {
            this.looking = None;
            if this.helpers != helpers {
                this.helpers = helpers;
                cx.notify();
            }
        }));
    }

    fn scene(&self, cx: &App) -> Scene {
        let hub = self.hub.read(cx);
        hub.scene_at(
            self.desk.read(cx).sight(hub).of(Shared::Table),
            &self.helpers,
        )
    }

    fn farewells(&mut self, scene: &mut Scene, cx: &App) -> Vec<Vec<u64>> {
        let now = cx.background_executor().now();
        let first = |party: &Party| keys_of(party).first().copied();
        let mut leave = Vec::new();
        if !cx.reduce_motion() {
            for (at, key) in std::mem::take(&mut self.sat).into_iter().enumerate() {
                if scene.parties.iter().any(|party| first(party) == Some(key)) {
                    self.ended.remove(&key);
                    continue;
                }
                let until = self.ended.get(&key);
                if let Some(over) = scene
                    .over
                    .iter()
                    .position(|party| first(party) == Some(key))
                    && until.is_none_or(|until| now < *until)
                {
                    let party = scene.over.remove(over);
                    let keys = keys_of(&party);
                    let is_elsewhere = |seat: &Seat| !keys.contains(&key_of(seat));
                    scene.lounge.retain(is_elsewhere);
                    scene.bar.retain(is_elsewhere);
                    if until.is_none() {
                        leave.push(keys);
                    }
                    scene.parties.insert(at.min(scene.parties.len()), party);
                }
            }
        }
        self.sat = scene.parties.iter().filter_map(first).collect();
        self.ended.retain(|key, _| self.sat.contains(key));
        leave
    }
    fn open(&self, id: String, cx: &mut Context<Self>) {
        self.hub.open(Open::Session(id), cx);
    }

    fn bubble(&self, seat: &Seat, width: f32, cx: &App) -> Div {
        let ink = ink(cx);
        let calling = seat.mood == Mood::Calling;
        let second = match seat.mood {
            Mood::Calling => Some("Needs you. Click to answer".to_owned()),
            Mood::Staring => Some("No response. Click to view".to_owned()),
            Mood::Sipping | Mood::Dozing if seat.doing.is_none() && seat.since_ms > 0 => {
                Some(match ago(seat.since_ms).as_str() {
                    "now" => "Just left the desk".to_owned(),
                    ago => format!("Left the desk {ago} ago"),
                })
            }
            _ => seat.doing.clone(),
        };
        v_flex()
            .w(px(width - 12.))
            .h(px(BUBBLE - 8.))
            .justify_center()
            .px_2()
            .rounded(corner(9.))
            .border_1()
            .border_color(if calling {
                ink.warning
            } else {
                ink.outline_strong
            })
            .bg(ink.surface)
            .text_size(px(11.))
            .line_height(px(15.))
            .child(
                div()
                    .truncate()
                    .font_medium()
                    .text_size(px(11.5))
                    .child(seat.title.clone()),
            )
            .children(second.map(|text| {
                div()
                    .truncate()
                    .text_color(if calling { ink.warning } else { ink.muted })
                    .child(text)
            }))
    }

    fn person(
        &self,
        id: SharedString,
        (who, seat): (u64, &Seat),
        ((x, top), width): (At, f32),
        place: Option<(bool, f32)>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> [AnyElement; 2] {
        let ink = ink(cx);
        let name = seat
            .model
            .as_deref()
            .map(model_name)
            .filter(|name| !name.is_empty())
            .or_else(|| seat.agent.map(|agent| agent.name().to_owned()))
            .unwrap_or_else(|| "Agent".to_owned());
        let facts = [
            Some(match seat.agent {
                Some(agent) => format!("{} · {name}", agent.name()),
                None => name.clone(),
            }),
            seat.account
                .as_ref()
                .map(|account| format!("Account: {account}")),
            seat.folder
                .as_deref()
                .map(|folder| self.hub.read(cx).short(folder)),
            (seat.since_ms > 0).then(|| match ago(seat.since_ms).as_str() {
                "now" => "Just now".to_owned(),
                ago => format!("For {ago}"),
            }),
            seat.context_tokens
                .filter(|context| *context > 0)
                .map(|context| format!("{} of context", tokens(context))),
        ]
        .into_iter()
        .flatten()
        .chain(
            seat.helpers
                .iter()
                .map(|helper| format!("Helper: {}", helper.task)),
        )
        .collect::<Vec<_>>();
        let title = seat.title.clone();
        let session = seat.id.clone();
        let bubble = self.bubble(seat, width, cx);
        let now = cx.background_executor().now();
        let bubble = match self.play.read(cx).arrives(who) {
            Some(sits) if sits > now => {
                let arrives = cx.background_executor().timer(sits - now);
                cx.spawn(async move |this, cx| {
                    arrives.await;
                    this.update(cx, |_, cx| cx.notify()).ok();
                })
                .detach();
                bubble.opacity(0.)
            }
            Some(sits) => arriving(bubble, sits, window, cx),
            None => bubble,
        };
        let spot = div()
            .id(id)
            .named(title.clone())
            .absolute()
            .left(px(x - width / 2.))
            .top(px(top - BUBBLE))
            .w(px(width))
            .h(px(SURFACE))
            .flex()
            .justify_center()
            .items_start()
            .child(bubble)
            .tooltip(move |window, cx| {
                let (title, facts) = (title.clone(), facts.clone());
                Tooltip::element(move |_, cx| {
                    v_flex()
                        .max_w(px(360.))
                        .child(div().font_medium().child(title.clone()))
                        .children(facts.iter().map(|fact| {
                            div()
                                .text_color(crate::theme::ink(cx).muted)
                                .child(fact.clone())
                        }))
                })
                .build(window, cx)
            })
            .on_hover(cx.listener(move |this, is_over: &bool, window, cx| {
                if *is_over {
                    this.plays(window, cx, |play, now| play.greet(who, now));
                }
            }))
            .map(|this| {
                let grabs = cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    let at = event.position;
                    this.plays(window, cx, |play, now| play.grab_figure(who, at, now));
                });
                grabbed(this, grabs)
            })
            .when_some(session, |this, id| {
                this.cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.play.read(cx).opens(who) {
                            this.open(id.clone(), cx);
                        }
                    }))
            });
        let leads = place.is_some_and(|(leads, _)| leads);
        let label = h_flex()
            .absolute()
            .left(px(x - width / 2.))
            .w(px(width))
            .justify_center()
            .map(|this| match place {
                Some(_) => this.top(px(top - BUBBLE + PLATE - 20.)).h(px(40.)),
                None => this.top(px(top + FIGURE + 10.)),
            })
            .child(
                h_flex()
                    .max_w(px(place.map_or(width - 8., |(_, most)| most)))
                    .min_h(px(20.))
                    .gap_1()
                    .text_size(px(11.5))
                    .text_color(ink.muted)
                    .when(place.is_some(), |this| {
                        this.px_2()
                            .py(px(2.))
                            .line_height(px(15.))
                            .rounded(corner(5.))
                            .border_1()
                            .border_color(if leads {
                                ink.accent
                            } else {
                                ink.outline_strong
                            })
                            .bg(ink.surface)
                            .text_color(ink.text)
                    })
                    .children(seat.agent.map(|agent| agent_icon(Some(agent), 11.)))
                    .child(div().min_w_0().child(name).map(|name| {
                        if place.is_some() {
                            name.line_clamp(2)
                        } else {
                            name.truncate()
                        }
                    }))
                    .when(!seat.helpers.is_empty(), |this| {
                        this.child(format!("+{}", seat.helpers.len()))
                    })
                    .when(leads && width >= SLOT, |this| {
                        this.child(div().flex_none().text_color(ink.muted).child("leads"))
                    }),
            );
        [spot.into_any_element(), label.into_any_element()]
    }

    fn scenery(
        &self,
        rooms: Vec<Room>,
        placed: &[Placed],
        ledges: Vec<Ledge>,
        paintings: Vec<(Stirs, Paint)>,
        children: Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) -> Div {
        let place = self.hub.read(cx).settings.table_place;
        let (ink, dark) = (ink(cx), cx.theme().is_dark());
        let light = places::light(place, ink, dark);
        let rooms = Rc::new(rooms);
        let (width, above) = (px(rooms[0].width), px(-rooms[0].top));
        let bottom = rooms.iter().map(|room| room.down + room.bottom);
        let bottom = px(bottom.fold(0., f32::max));
        let alive = {
            let rooms = rooms.clone();
            self.painting(
                Stirs::Slowly,
                Rc::new(move |pen, play, _| {
                    let origin = pen.origin;
                    for room in rooms.iter() {
                        pen.origin.y = origin.y + px(room.down);
                        places::alive(pen, place, room, play.time, light);
                    }
                    pen.origin = origin;
                }),
                cx,
            )
        };
        let paintings = paintings.into_iter();
        let paintings = paintings.map(|(stirs, paint)| self.painting(stirs, paint, cx));
        let paintings = paintings.collect::<Vec<_>>();
        let stage = self.play.read(cx).stage.clone();
        let measured = measured(stage, rooms.clone(), spots(placed), ledges);
        div()
            .relative()
            .w(width)
            .h(bottom + above)
            .child(
                div()
                    .absolute()
                    .size_full()
                    .rounded(corner(12.))
                    .overflow_hidden()
                    .child(
                        canvas(
                            |_, _, _| {},
                            move |bounds, _, window, _| {
                                let origin = bounds.origin + point(px(0.), above);
                                for room in rooms.iter() {
                                    let origin = origin + point(px(0.), px(room.down));
                                    let mut pen = Pen::new(window, origin, 1.);
                                    places::backdrop(&mut pen, place, room, ink, dark);
                                }
                            },
                        )
                        .size_full(),
                    ),
            )
            .child(
                div()
                    .absolute()
                    .top(above)
                    .left_0()
                    .w(width)
                    .bottom_0()
                    .child(measured)
                    .child(alive)
                    .children(paintings)
                    .children(children),
            )
    }

    fn painting(&self, stirs: Stirs, paint: Paint, cx: &mut Context<Self>) -> Div {
        let play = self.play.clone();
        let painting = cx.new(|_| Painting { stirs, play, paint });
        self.play
            .update(cx, |play, _| play.paintings.push(painting.clone()));
        div().absolute().size_full().child(painting)
    }

    fn furnished(
        &self,
        places: &Places,
        width: f32,
        cx: &mut Context<Self>,
    ) -> (Table, Vec<Ledge>, Vec<AnyElement>) {
        let table = Table {
            place: self.hub.read(cx).settings.table_place,
            x: width / 2.,
            half: places.half,
            slot: places.slot,
            lamp: None,
            ink: ink(cx),
            dark: cx.theme().is_dark(),
        };
        let last = places.tiers.len() - 1;
        let mut chairs = Vec::new();
        let mut shown = Vec::new();
        for (row, seats) in places.tiers.iter().enumerate() {
            let down = row as f32 * TIER;
            let lamp = seats.first().filter(|_| row == 0 && places.slot >= CROWDED);
            let table = Table {
                lamp: lamp.map(|x| x - places.slot / 2.),
                ..table
            };
            chairs.push((table, down, seats.clone(), places.cloths(seats)));
            shown.push(
                div()
                    .id(("top", row))
                    .named("Knock on the table")
                    .absolute()
                    .left(px(table.x - table.half))
                    .top(px(down + SURFACE))
                    .w(px(2. * table.half))
                    .h(px(FRONT))
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, cx.listener(Self::knocks))
                    .into_any_element(),
            );
        }
        let paint: Paint = Rc::new(move |pen, play, now| {
            let origin = pen.origin;
            for (row, (table, down, seats, cloths)) in chairs.iter().enumerate() {
                pen.origin.y = origin.y + px(*down);
                for (at, x) in seats.iter().enumerate() {
                    table.chair(pen, *x, row + at == 0);
                }
                let top = play.on_stage(pen.origin + point(px(0.), px(SURFACE)));
                table.draw(pen, cloths, play.dip(top.1, now));
            }
            pen.origin = origin;
        });
        let ledges = (0..=last).map(|row| Ledge {
            from: table.x - table.half + 6.,
            to: table.x + table.half - 6.,
            y: row as f32 * TIER + SURFACE,
        });
        let painting = self.painting(Stirs::WhenKnocked, paint, cx);
        shown.insert(0, painting.into_any_element());
        (table, ledges.collect(), shown)
    }

    fn knocks(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let at = event.position;
        self.plays(window, cx, |play, now| play.knock(at, now));
    }

    fn station(&self, (key, seat): (u64, &Seat), at: At, side: f32) -> Station {
        let began = self.began.get(&key).copied();
        let worked = began.map_or(0, |began| now_ms().saturating_sub(began));
        Station {
            key,
            persona: Persona::of(seat.agent, seat.model.as_deref()),
            mood: seat.mood,
            at,
            side,
            pages: pages(Duration::from_millis(worked)),
        }
    }

    fn gathering(
        &self,
        id: usize,
        party: &Party,
        (width, most): (f32, f32),
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let seats = party.head.iter().chain(&party.guests);
        let seats = keys_of(party).into_iter().zip(seats).collect::<Vec<_>>();
        let places = Places::around(seats.len(), width, most);
        let tones = tones(cx);
        let mut placed = Vec::new();
        let mut stations = Vec::new();
        let mut children = Vec::new();
        let first = places.tiers[0].first().copied().unwrap_or_default();
        let spots = places.seats().zip(places.plates()).zip(&seats);
        for (at, (((x, y), plate), &(key, seat))) in spots.enumerate() {
            let sits = (x, y - FIGURE);
            placed.push(Placed {
                key,
                at: sits,
                mood: seat.mood,
            });
            children.extend(self.person(
                format!("table-{id}-{at}").into(),
                (key, seat),
                (sits, places.slot),
                Some((at == 0 && party.head.is_some(), plate)),
                window,
                cx,
            ));
            stations.push(self.station((key, seat), (x, y), outward(x, first)));
        }
        let (table, ledges, mut shown) = self.furnished(&places, width, cx);
        let paintings = figures(&placed, tones);
        let paintings = paintings.map(|(stirs, paint)| self.painting(stirs, paint, cx));
        shown.extend(paintings.map(|painting| painting.into_any_element()));
        let work = Work {
            slot: places.slot,
            shelf: table.shelf(),
            head: party.head.is_some().then(|| stations.remove(0)),
            guests: stations,
            tones,
        };
        let work: Paint = Rc::new(move |pen, play, now| work.draw(pen, play, now));
        let work = self.painting(Stirs::WhenCarried, work, cx);
        shown.push(work.into_any_element());
        shown.extend(children);
        self.scenery(places.rooms(width), &placed, ledges, Vec::new(), shown, cx)
    }

    fn corner(
        &self,
        kind: &'static str,
        seats: &[Seat],
        width: f32,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let per_row = per_row(width).min(seats.len().max(1));
        let cell = (width / ((width / SLOT).floor().max(1.))).min(SLOT + 24.);
        let count = seats.len();
        let rows = count.div_ceil(per_row);
        let place = self.hub.read(cx).settings.table_place;
        let [side_color, back_color] = armchair(place, ink(cx), cx.theme().is_dark());
        let mut placed = Vec::new();
        let mut children = Vec::new();
        for (order, seat) in seats.iter().enumerate() {
            let x = (order % per_row) as f32 * cell + cell / 2.;
            let top = (order / per_row) as f32 * ROW + BUBBLE;
            let key = key_of(seat);
            placed.push(Placed {
                key,
                at: (x, top),
                mood: seat.mood,
            });
            children.extend(self.person(
                format!("{kind}-{order}").into(),
                (key, seat),
                ((x, top), cell),
                None,
                window,
                cx,
            ));
        }
        let has_armchairs = kind == "lounge";
        let ledges = (0..rows).map(|row| {
            let floor = row as f32 * ROW + SURFACE;
            if has_armchairs {
                Ledge {
                    from: 0.,
                    to: width,
                    y: floor + 10.,
                }
            } else {
                let in_row = per_row.min(count - row * per_row) as f32;
                Ledge {
                    from: 8.,
                    to: in_row * cell - 8.,
                    y: floor - 1.,
                }
            }
        });
        let ledges = ledges.collect::<Vec<Ledge>>();
        if !has_armchairs {
            children.extend(ledges.iter().enumerate().map(|(row, ledge)| {
                div()
                    .id(("bar-top", row))
                    .named("Knock on the bar")
                    .absolute()
                    .left(px(ledge.from))
                    .top(px(ledge.y - 2.))
                    .w(px(ledge.to - ledge.from))
                    .h(px(13.))
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, cx.listener(Self::knocks))
                    .into_any_element()
            }));
        }
        let rooms = (0..rows).map(|order| Room {
            order,
            down: order as f32 * ROW,
            width,
            top: 0.,
            floor: SURFACE + 8.,
            bottom: ROW,
            is_hall: false,
        });
        let rooms = rooms.collect::<Vec<_>>();
        let sits = placed.iter().map(|one| one.at).collect::<Vec<_>>();
        let (behind, before): (Paint, Paint) = if has_armchairs {
            let sat = sits.clone();
            let back: Paint = Rc::new(move |pen, _, _| {
                for &(x, top) in &sat {
                    pen.block((x - 54., top + 30.), (108., FIGURE - 22.), 34., side_color);
                    pen.block(
                        (x - 52.5, top + 31.5),
                        (105., FIGURE - 23.),
                        33.,
                        back_color,
                    );
                }
            });
            let front: Paint = Rc::new(move |pen, _, _| {
                for &(x, top) in &sits {
                    let seat = top + FIGURE - 6.;
                    for side in [-1., 1.] {
                        pen.block(
                            (x + side * 52. - 11., seat - 16.),
                            (22., 30.),
                            11.,
                            side_color,
                        );
                    }
                    pen.block((x - 58., seat + 2.), (116., 14.), 7., side_color);
                }
            });
            (back, front)
        } else {
            let shelf: Paint = Rc::new(move |pen, _, _| {
                for row in 0..rows {
                    let floor = row as f32 * ROW + SURFACE;
                    let in_row = per_row.min(count - row * per_row) as f32;
                    pen.block((8., floor - 1.), (in_row * cell - 16., 9.), 4.5, side_color);
                    for post in 0..in_row as usize {
                        let x = post as f32 * cell + cell / 2.;
                        pen.block((x - 2., floor + 8.), (4., 4.), 1., side_color);
                    }
                }
            });
            (Rc::new(|_, _, _| {}), shelf)
        };
        let mut paintings = vec![(Stirs::Never, behind)];
        paintings.extend(figures(&placed, tones(cx)));
        paintings.push((Stirs::Never, before));
        self.scenery(rooms, &placed, ledges, paintings, children, cx)
    }

    fn plays(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
        does: impl FnOnce(&mut Play, Instant),
    ) {
        if !cx.reduce_motion() {
            let now = cx.background_executor().now();
            self.play.update(cx, |play, cx| {
                does(play, now);
                play.run(window, cx);
                cx.notify();
            });
        }
    }

    fn looks_at(&mut self, at: Option<Point<Pixels>>, window: &Window, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        self.play.update(cx, |play, cx| {
            if play.point(at, now) && !cx.reduce_motion() {
                play.run(window, cx);
            }
        });
    }

    fn follow(
        &mut self,
        scene: &Scene,
        leave: Vec<Vec<u64>>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let still = cx.reduce_motion();
        let now = cx.background_executor().now();
        let toy = self.hub.read(cx).settings.table_toy;
        let lounge = scene.lounge.iter().map(|seat| (key_of(seat), seat));
        let awake = scene.parties.iter().flat_map(|party| {
            let seats = party.head.iter().chain(&party.guests);
            keys_of(party).into_iter().zip(seats)
        });
        let awake = awake.chain(lounge).collect::<Vec<_>>();
        let bar = scene.bar.iter().map(|seat| (key_of(seat), figure(seat)));
        let figures = awake.iter().map(|(key, seat)| (*key, figure(seat)));
        let figures = figures.chain(bar).collect::<BTreeMap<_, _>>();
        let heads = scene.parties.iter().filter(|party| party.head.is_some());
        let heads = heads.map(|party| keys_of(party)[0]).collect();
        let at_work = awake.iter().filter(|(_, seat)| seat.mood.busy());
        let at_work = at_work.filter(|(_, seat)| seat.since_ms > 0);
        let began = at_work.map(|(key, seat)| {
            let known = self.began.get(key).copied();
            (
                *key,
                known.map_or(seat.since_ms, |at| at.min(seat.since_ms)),
            )
        });
        self.began = began.collect();
        let ended = &mut self.ended;
        self.play.update(cx, |play, cx| {
            if still {
                play.stop();
            } else {
                play.give(toy);
                play.seat(scene.parties.iter().map(keys_of).collect(), now);
                let moods = awake.iter().map(|(key, seat)| (*key, seat.mood));
                play.heads = heads;
                play.see(moods.collect(), now);
                for keys in leave {
                    ended.insert(keys[0], play.toast(keys, now));
                }
                play.lively = scene.lively();
                play.run(window, cx);
            }
            play.figures = figures;
            play.paintings.clear();
            play.stage.borrow_mut().clear();
        });
    }

    fn vacant(&self, (width, most): (f32, f32), cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let tones = tones(cx);
        let places = Places::around(per_row(width - OVERHANG).min(3), width, most);
        let (_, ledges, mut shown) = self.furnished(&places, width, cx);
        let asleep: Paint = Rc::new(move |pen, play, _| {
            asleep_on_the_table(pen, (width / 2., SURFACE), play.time, tones);
        });
        let asleep = self.painting(Stirs::Slowly, asleep, cx);
        shown.push(asleep.into_any_element());
        let rooms = places.rooms(width);
        v_flex()
            .items_center()
            .gap_2()
            .child(self.scenery(rooms, &[], ledges, Vec::new(), shown, cx))
            .child(
                div()
                    .font_family(DISPLAY_FONT)
                    .font_semibold()
                    .text_size(px(17.))
                    .child("Table is empty"),
            )
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(ink.muted)
                    .child("Start a session to see your agent at the table."),
            )
    }

    fn failure(&self, at: usize, title: &str, failure: &Failure, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let is_told = self.told.contains(&at);
        v_flex()
            .gap_2()
            .text_size(px(12.5))
            .text_color(ink.muted)
            .child(
                h_flex()
                    .gap_2()
                    .child(icon(IconName::TriangleAlert, 13.).text_color(ink.warning))
                    .child(format!("{title} not updated"))
                    .child(
                        small_button(("details", at), if is_told { "Hide" } else { "Details" })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if !this.told.remove(&at) {
                                    this.told.insert(at);
                                }
                                cx.notify();
                            })),
                    ),
            )
            .when(is_told, |this| {
                this.child(
                    div()
                        .id(("said", at))
                        .max_h(px(220.))
                        .scrolls()
                        .p_3()
                        .rounded(corner(8.))
                        .bg(ink.surface)
                        .font_family(mono(cx))
                        .text_size(px(11.5))
                        .child(failure.said.clone()),
                )
            })
    }

    fn earlier(&self, over: &[Party], cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        v_flex()
            .gap_1()
            .child(div().pb_1().child(heading("Earlier", cx)))
            .children(over.iter().enumerate().map(|(at, party)| {
                let first = party.head.as_ref().or(party.guests.first());
                let title = match &party.head {
                    Some(head) => head.title.clone(),
                    None => party.title.clone(),
                };
                row(("earlier", at), false, cx)
                    .named(title.clone())
                    .h(px(34.))
                    .rounded(corner(6.))
                    .text_size(px(13.))
                    .child(agent_icon(first.and_then(|seat| seat.agent), 13.).text_color(ink.muted))
                    .child(one_line(title))
                    .child(icon(IconName::ArrowRight, 12.).text_color(ink.faint))
                    .child(
                        h_flex()
                            .gap_1()
                            .children(party.guests.iter().take(6).enumerate().map(
                                |(guest, seat)| {
                                    div()
                                        .id(("guest", at * 8 + guest))
                                        .named(seat.title.clone())
                                        .size(px(24.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(corner(6.))
                                        .bg(ink.raised)
                                        .hover(|style| style.bg(ink.outline_strong))
                                        .child(agent_icon(seat.agent, 13.))
                                        .tooltip(tip(seat.title.clone()))
                                        .when_some(seat.id.clone(), |this, id| {
                                            this.cursor_pointer().on_click(cx.listener(
                                                move |this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.open(id.clone(), cx);
                                                },
                                            ))
                                        })
                                },
                            )),
                    )
                    .child(
                        div()
                            .w(px(84.))
                            .truncate()
                            .text_size(px(12.))
                            .text_color(ink.muted)
                            .children(
                                first
                                    .and_then(|seat| seat.folder.as_deref())
                                    .map(files::name),
                            ),
                    )
                    .child(
                        div()
                            .w(px(34.))
                            .text_right()
                            .text_size(px(12.))
                            .text_color(ink.muted)
                            .children(
                                first
                                    .filter(|seat| seat.since_ms > 0)
                                    .map(|seat| ago(seat.since_ms)),
                            ),
                    )
                    .when_some(first.and_then(|seat| seat.id.clone()), |this, id| {
                        this.cursor_pointer()
                            .on_click(cx.listener(move |this, _, _, cx| this.open(id.clone(), cx)))
                    })
            }))
    }
}

impl Scene {
    fn leaves(&self, width: f32, high: f32) -> f32 {
        let corners = [&self.lounge, &self.bar].map(|seats| {
            let rows = seats.len().div_ceil(per_row(width)) as f32;
            rows * ROW + TITLED * rows.min(1.)
        });
        let over = self.over.len() as f32;
        let earlier = over * EARLIER + TITLED * over.min(1.);
        let others = corners.iter().sum::<f32>() + earlier;
        (high - AROUND - others) / self.parties.len().max(1) as f32 - TITLED
    }

    fn lively(&self) -> bool {
        self.awake().any(|seat| {
            let works = seat.mood.busy() && seat.mood != Mood::Calling;
            works || !seat.helpers.is_empty()
        })
    }

    fn summary(&self) -> String {
        let calling = self
            .awake()
            .filter(|seat| seat.mood == Mood::Calling)
            .count();
        let working = self.awake().filter(|seat| seat.mood.busy()).count() - calling;
        let waits = |seat: &&Seat| seat.mood == Mood::Sipping && seat.doing.is_some();
        let waiting = self.awake().filter(waits).count();
        let parts = [
            (working > 0).then(|| format!("{working} working")),
            (waiting > 0).then(|| format!("{waiting} waiting")),
            match calling {
                0 => None,
                1 => Some("1 needs you".to_owned()),
                count => Some(format!("{count} need you")),
            },
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>();
        if parts.is_empty() {
            "All quiet".to_owned()
        } else {
            parts.join(" · ")
        }
    }
}

impl Render for TableTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let space = self.desk.read(cx).space;
        if self.from.replace(space) != Some(space) {
            self.begin_again(cx);
        }
        let mut scene = self.scene(cx);
        let leave = self.farewells(&mut scene, cx);
        self.follow(&scene, leave, window, cx);
        let (seen, high) = (f32::from(self.size.width), f32::from(self.size.height));
        let width = if seen > 0. {
            seen
        } else {
            (f32::from(window.viewport_size().width) - 410.).clamp(320., 1_060.)
        };
        let rows = self.rows(&scene, cx);
        let has_board = !rows.is_empty();
        let shows_board = has_board && !self.hub.read(cx).state.hides_table_board;
        let is_beside = self.has_room_beside.get();
        let taken = if shows_board && !is_beside {
            Self::takes(&rows, width)
        } else {
            0.
        };
        let most = if self.hub.read(cx).is_tall(window) {
            scene.leaves(width, high - taken)
        } else {
            0.
        };
        let measured = self.size;
        let view = cx.entity().downgrade();
        let stage = self.play.read(cx).stage.clone();
        let section = |title: String, content: Div, cx: &App| {
            v_flex().gap_3().child(heading(title, cx)).child(content)
        };
        let mut content = v_flex().relative().w_full().gap_8().child(
            canvas(
                move |bounds, window, cx| {
                    let height = window.content_mask().bounds.size.height;
                    let seen = size(bounds.size.width, height);
                    let mut stage = stage.borrow_mut();
                    (stage.origin, stage.width) = (bounds.origin, seen.width.into());
                    if seen != measured {
                        let view = view.clone();
                        cx.defer(move |cx| {
                            view.update(cx, |this, cx| {
                                this.size = seen;
                                cx.notify();
                            })
                            .ok();
                        });
                    }
                },
                |_, _, _, _| {},
            )
            .w_full()
            .h(px(1.))
            .mb(px(-33.)),
        );
        let failures = self.hub.read(cx).gathered.iter().enumerate();
        let failures = failures.filter_map(|(at, one)| {
            let failure = one.failure.clone()?;
            Some((at, one.table.title.clone(), failure))
        });
        for (at, title, failure) in failures.collect::<Vec<_>>() {
            content = content.child(self.failure(at, &title, &failure, cx));
        }
        for (at, party) in scene.parties.iter().enumerate() {
            let table = self.gathering(at, party, (width, most), window, cx);
            content = content.child(section(party.title.clone(), table, cx));
        }
        if scene.parties.is_empty() && scene.lounge.is_empty() {
            content = content.child(self.vacant((width, most), cx));
        }
        let board = shows_board.then(|| self.board(&rows, is_beside, cx));
        let (beside, mut below) = match is_beside {
            true => (board, None),
            false => (None, board),
        };
        for (kind, title, seats) in [
            ("lounge", "In the lounge", &scene.lounge),
            ("bar", "At the bar", &scene.bar),
        ] {
            if !seats.is_empty() {
                let corner = self.corner(kind, seats, width, window, cx);
                content = content.child(section(title.to_owned(), corner, cx));
            }
            content = content.children(below.take());
        }
        if !scene.over.is_empty() {
            content = content.child(self.earlier(&scene.over, cx));
        }
        content = content.child(self.above.clone());
        let places = self
            .hub
            .choice(&TablePlace::CHOICES, |now| &mut now.table_place, cx);
        let turns = has_board.then(|| {
            let words = match shows_board {
                true => "Close the board",
                false => "Show the board",
            };
            tool("turn-table-board", IconName::SquareKanban, words)
                .selected(shows_board)
                .on_click(cx.listener(|this, _, _, cx| this.turn_board(cx)))
        });
        let page = div()
            .id("round-table")
            .flex_1()
            .min_w_0()
            .h_full()
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                this.looks_at(Some(event.position), window, cx);
            }))
            .on_hover(cx.listener(|this, is_over: &bool, window, cx| {
                if !is_over {
                    this.looks_at(None, window, cx);
                }
            }))
            .scrolls()
            .child(
                v_flex()
                    .max_w(px(1_120.))
                    .mx_auto()
                    .p_8()
                    .gap_8()
                    .child(
                        h_flex()
                            .flex_wrap()
                            .justify_between()
                            .gap_3()
                            .child(
                                v_flex()
                                    .child(
                                        div()
                                            .font_family(DISPLAY_FONT)
                                            .font_semibold()
                                            .text_size(px(22.))
                                            .child("Round table"),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .text_color(ink.muted)
                                            .child(scene.summary()),
                                    ),
                            )
                            .child(h_flex().gap_2().children(turns).child(places)),
                    )
                    .child(content),
            );
        let whole = h_flex()
            .size_full()
            .items_stretch()
            .child(page)
            .children(beside);
        follow_size(
            whole,
            |size| size.width >= px(shared::BESIDE),
            &self.has_room_beside,
            cx,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::session::tests::Told;
    use gpui_kit::{TestAppContext, WindowVisibility};
    use std::prelude::v1::test;

    #[gpui_kit::test]
    fn the_table_goes_on_behind_another_window_and_rests_when_it_is_minimized(
        cx: &mut TestAppContext,
    ) {
        let mut told = Told::new("table-behind", cx);
        let hub = told.hub.clone();
        let table = told.cx.update(|window, cx| {
            let desk = cx.new(|_| Desk::new(hub));
            cx.new(|cx| TableTab::new(desk, window, cx))
        });
        told.show(&table);
        told.cx.update(|window, cx| {
            window.activate_window();
            table.update(cx, |table, cx| table.show(true, window, cx));
        });
        told.cx.deactivate_window();
        let moves = |told: &mut Told| {
            let before = table.read_with(told.cx, |table, _| table.time);
            for _ in 0..3 {
                told.cx.executor().advance_clock(QUIET_FRAME);
                told.cx.run_until_parked();
            }
            table.read_with(told.cx, |table, _| table.time) > before
        };
        assert!(moves(&mut told));
        told.cx.simulate_visibility_change(WindowVisibility::Hidden);
        assert!(!moves(&mut told));
        told.cx
            .simulate_visibility_change(WindowVisibility::Visible);
        assert!(moves(&mut told));
        drop(table);
        told.end();
    }

    #[gpui_kit::test]
    fn what_is_held_moves_without_the_rest_of_the_tab(cx: &mut TestAppContext) {
        let mut told = Told::new("table-held", cx);
        let hub = told.hub.clone();
        let table = told.cx.update(|window, cx| {
            let desk = cx.new(|_| Desk::new(hub));
            cx.new(|cx| TableTab::new(desk, window, cx))
        });
        told.show(&table);
        let play = told.cx.update(|window, cx| {
            window.activate_window();
            table.update(cx, |table, cx| table.show(true, window, cx));
            table.read(cx).play.clone()
        });
        told.cx.run_until_parked();
        let built = |told: &mut Told| {
            told.cx.run_until_parked();
            told.cx
                .update(|window, _| window.layout_stats().views_built)
        };
        let frame = |told: &mut Told| {
            told.cx.executor().advance_clock(Duration::from_millis(17));
            told.cx.update(|window, cx| {
                window.reset_layout_stats();
                window.simulate_next_frame(cx);
            });
            built(told)
        };
        for _ in 0..4 {
            frame(&mut told);
        }
        told.cx.update(|window, _| window.reset_layout_stats());
        table.update(told.cx, |_, cx| cx.notify());
        let whole = built(&mut told);
        told.cx.update(|window, cx| {
            play.update(cx, |play, cx| {
                let now = cx.background_executor().now();
                let ball = play.ball().unwrap().at;
                let at = play.stage.borrow().origin + point(px(ball.0), px(ball.1));
                play.grab(at, now);
                play.pull(at + point(px(-60.), px(-40.)), now);
                play.run(window, cx);
            });
        });
        let moved = [0; 12].map(|_| frame(&mut told));
        assert!(moved.iter().all(|moved| *moved > 0), "{moved:?}");
        assert!(
            moved.iter().any(|moved| *moved < whole / 2),
            "{moved:?} of {whole}"
        );
        drop((play, table));
        told.end();
    }

    #[test]
    fn the_head_sits_highest_and_everyone_fits_at_any_width() {
        for width in [340., 520., 760., 1_056.] {
            for count in 1..=14 {
                let places = Places::around(count, width, 0.);
                let seats = places.seats().collect::<Vec<_>>();
                assert_eq!(seats.len(), count);
                assert_eq!((places.above, places.below), (0., 0.));
                for (at, &(x, y)) in seats.iter().enumerate() {
                    assert!(seats[0].1 <= y);
                    assert!(x - places.slot / 2. >= -0.01 && x + places.slot / 2. <= width + 0.01);
                    for &(other, row) in &seats[..at] {
                        let apart = (x - other).abs() >= places.slot - 0.01;
                        assert!(apart || (y - row).abs() >= SURFACE);
                    }
                }
            }
        }
        let three = Places::around(3, 1_056., 0.);
        let [head, right, left] = three.tiers[0][..] else {
            panic!("{three:?}");
        };
        assert_eq!(head, 528.);
        assert!(right > 528. && left < 528.);
    }

    #[test]
    fn a_narrow_pane_seats_one_in_a_row() {
        for width in [60., 170., 250., 340.] {
            let places = Places::around(4, width, 0.);
            assert_eq!(places.tiers, vec![vec![width / 2.]; 4]);
        }
        assert_eq!(Places::around(4, 360., 0.).tiers.len(), 2);
    }

    #[test]
    fn no_name_plate_touches_a_cloth() {
        for width in [340., 520., 760., 1_056.] {
            for count in 1..=14 {
                let places = Places::around(count, width, 0.);
                let mut plates = places.plates();
                for seats in &places.tiers {
                    let cloths = places.cloths(seats);
                    for (x, plate) in seats.iter().zip(&mut plates) {
                        assert!(plate >= 80.);
                        let clear = plate / 2. + places.slot * CLOTH;
                        assert!(cloths.iter().all(|cloth| (cloth - x).abs() > clear));
                    }
                }
            }
        }
    }

    #[test]
    fn a_council_in_a_tall_window_uses_the_height_it_is_left() {
        for width in [340., 660., 968.] {
            for count in 1..=14 {
                let least = Places::around(count, width, 1.).high();
                let mut last = least;
                for most in [400., 700., 1_000., 1_300.] {
                    let places = Places::around(count, width, most);
                    let high = places.high();
                    assert!(high >= last - 0.01 && high <= most.max(least) + 0.01);
                    assert!(places.tiers.iter().all(|row| row.len() <= MOST_ABREAST));
                    assert_eq!(places.seats().count(), count);
                    last = high;
                }
                assert!(last > least || least > 1_300.);
            }
        }
        let seven = Places::around(7, 968., 1_172.);
        assert_eq!(seven.tiers.iter().map(Vec::len).collect::<Vec<_>>(), [4, 3]);
        let left = Scene {
            bar: vec![Seat::default(); 6],
            ..Scene::default()
        };
        assert_eq!(left.leaves(968., 1_808.), 1_172.);
    }

    #[gpui_kit::test]
    fn a_council_says_goodbye_once_before_it_moves_to_earlier(cx: &mut TestAppContext) {
        let told = Told::new("table-farewell", cx);
        let hub = told.hub.clone();
        let table = told.cx.update(|window, cx| {
            let desk = cx.new(|_| Desk::new(hub));
            cx.new(|cx| TableTab::new(desk, window, cx))
        });
        let seat = |id: &str| Seat {
            id: Some(id.to_owned()),
            title: id.to_owned(),
            mood: Mood::LeaningBack,
            ..Seat::default()
        };
        let council = || Party {
            title: "Council".to_owned(),
            head: Some(seat("lead")),
            guests: vec![seat("guest")],
        };
        let sitting = || Scene {
            parties: vec![council()],
            ..Scene::default()
        };
        let over = || Scene {
            over: vec![council()],
            lounge: vec![seat("lead"), seat("other")],
            ..Scene::default()
        };
        let mut shows = |mut scene: Scene| {
            told.cx.update(|window, cx| {
                table.update(cx, |table, cx| {
                    let leave = table.farewells(&mut scene, cx);
                    let says_goodbye = !leave.is_empty();
                    table.follow(&scene, leave, window, cx);
                    let places = [&scene.parties, &scene.over].map(Vec::len);
                    (places, scene.lounge.len(), says_goodbye)
                })
            })
        };
        assert_eq!(shows(over()), ([0, 1], 2, false));
        assert_eq!(shows(sitting()), ([1, 0], 0, false));
        assert_eq!(shows(over()), ([1, 0], 1, true));
        assert_eq!(shows(over()), ([1, 0], 1, false));
        told.cx.executor().advance_clock(Duration::from_secs(6));
        let mut shows = |mut scene: Scene| {
            told.cx.update(|_, cx| {
                table.update(cx, |table, cx| {
                    table.farewells(&mut scene, cx);
                    [&scene.parties, &scene.over].map(Vec::len)
                })
            })
        };
        assert_eq!(shows(over()), [0, 1]);
        assert_eq!(shows(over()), [0, 1]);
        drop(table);
        told.end();
    }

    #[test]
    fn guests_without_a_session_keep_apart() {
        let nameless = Seat {
            title: "Codex".to_owned(),
            ..Seat::default()
        };
        let party = Party {
            title: "Council".to_owned(),
            head: None,
            guests: vec![nameless.clone(), nameless],
        };
        let keys = keys_of(&party);
        assert_ne!(keys[0], keys[1]);
        assert_eq!(keys, keys_of(&party));
    }
}
