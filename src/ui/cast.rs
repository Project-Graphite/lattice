use crate::agents::Agent;
use crate::seats::Mood;
use crate::theme::Ink;
use gpui_kit::*;
use std::f32::consts::{PI, TAU};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Persona {
    Opus,
    Sonnet,
    Haiku,
    Fable,
    Claude,
    Coder,
    Mini,
    Senior,
    Gpt,
    Pro,
    Flash,
    Gemini,
    Visitor,
    Open,
    Stranger,
}

impl Persona {
    pub fn of(agent: Option<Agent>, model: Option<&str>) -> Self {
        let model = model.unwrap_or_default().to_ascii_lowercase();
        let has = |part: &str| model.split(['-', ' ', '.', '_']).any(|piece| piece == part);
        match agent {
            Some(Agent::Claude) if has("opus") => Self::Opus,
            Some(Agent::Claude) if has("sonnet") => Self::Sonnet,
            Some(Agent::Claude) if has("haiku") => Self::Haiku,
            Some(Agent::Claude) if has("fable") => Self::Fable,
            Some(Agent::Claude) => Self::Claude,
            Some(Agent::Codex) if has("mini") || has("nano") || has("spark") => Self::Mini,
            Some(Agent::Codex) if has("codex") => Self::Coder,
            Some(Agent::Codex) if has("astra") || has("sol") || has("pro") || has("max") => {
                Self::Senior
            }
            Some(Agent::Codex) => Self::Gpt,
            Some(Agent::Antigravity) if has("claude") => Self::Visitor,
            Some(Agent::Antigravity) if has("oss") || has("gpt") => Self::Open,
            Some(Agent::Antigravity) if has("flash") => Self::Flash,
            Some(Agent::Antigravity) if has("pro") || has("neon") => Self::Pro,
            Some(Agent::Antigravity) => Self::Gemini,
            None => Self::Stranger,
        }
    }

    fn size(self) -> f32 {
        match self {
            Self::Haiku | Self::Mini => 0.76,
            Self::Flash => 0.9,
            Self::Sonnet | Self::Gpt | Self::Coder => 0.95,
            _ => 1.,
        }
    }

    pub fn floats(self) -> bool {
        matches!(
            self,
            Self::Pro | Self::Flash | Self::Gemini | Self::Visitor | Self::Open
        )
    }

    pub fn tall(self) -> f32 {
        self.size()
            * match self {
                Self::Opus => 0.87,
                Self::Haiku => 0.65,
                Self::Pro | Self::Flash | Self::Gemini | Self::Visitor | Self::Open => 0.76,
                Self::Coder | Self::Mini | Self::Senior | Self::Gpt => 0.83,
                _ => 0.77,
            }
    }

    pub fn chin(self) -> f32 {
        self.size()
            * match self {
                Self::Opus | Self::Coder | Self::Mini | Self::Senior | Self::Gpt => 0.42,
                Self::Haiku => 0.24,
                _ => 0.32,
            }
    }
}

pub fn model_name(model: &str) -> String {
    let mut words = Vec::<String>::new();
    for piece in model
        .split('-')
        .filter(|piece| !piece.is_empty() && *piece != "claude")
    {
        let version = piece.chars().all(|c| c.is_ascii_digit() || c == '.');
        if version && piece.len() >= 8 || ["high", "low", "medium", "preview"].contains(&piece) {
            continue;
        }
        match words.last_mut() {
            Some(last) if version && last.ends_with(|c: char| c.is_ascii_digit()) => {
                last.push('.');
                last.push_str(piece);
            }
            Some(last) if version && last == "GPT" => {
                last.push('-');
                last.push_str(piece);
            }
            _ if piece.eq_ignore_ascii_case("gpt") => words.push("GPT".to_owned()),
            _ => {
                let mut letters = piece.chars();
                words.extend(
                    letters
                        .next()
                        .map(|first| first.to_uppercase().chain(letters).collect()),
                );
            }
        }
    }
    words.join(" ")
}

#[derive(Clone, Copy)]
pub struct Tones {
    pub body: Hsla,
    pub glint: Hsla,
    pub metal: Hsla,
    pub shade: Hsla,
    pub deep: Hsla,
    pub paper: Hsla,
    pub warning: Hsla,
    pub positive: Hsla,
    pub danger: Hsla,
    pub muted: Hsla,
}

impl Tones {
    pub fn of(ink: &Ink, dark: bool) -> Self {
        let grey = |light_mode: u32, dark_mode: u32| -> Hsla {
            rgb(if dark { dark_mode } else { light_mode }).into()
        };
        Self {
            body: grey(0x3A3A43, 0xDADAE0),
            glint: grey(0x54545F, 0xEDEDF2),
            metal: grey(0x55555F, 0xA6A6B1),
            shade: grey(0x86868F, 0x6B6B76),
            deep: grey(0xFFFFFF, 0x16161A),
            paper: grey(0xFFFFFF, 0xF4F4F6),
            warning: ink.warning,
            positive: ink.positive,
            danger: ink.danger,
            muted: ink.muted,
        }
    }

    fn faded(self, share: f32) -> Self {
        Self {
            body: self.body.opacity(share),
            glint: self.glint.opacity(share),
            metal: self.metal.opacity(share),
            shade: self.shade.opacity(share),
            deep: self.deep.opacity(share),
            paper: self.paper.opacity(share),
            warning: self.warning.opacity(share),
            positive: self.positive.opacity(share),
            danger: self.danger.opacity(share),
            muted: self.muted.opacity(share),
        }
    }
}

pub type At = (f32, f32);

const BLINKS: f32 = 4.5;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pose {
    pub turn: f32,
    pub squash: f32,
    pub about: At,
}

impl Pose {
    fn put(self, (x, y): At) -> At {
        let (sin, cos) = self.turn.sin_cos();
        let (x, y) = (
            (x - 50.) * (1. + self.squash) + 50. - self.about.0,
            100. - (100. - y) * (1. - self.squash) - self.about.1,
        );
        (
            self.about.0 + x * cos - y * sin,
            self.about.1 + x * sin + y * cos,
        )
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Face {
    #[default]
    Usual,
    Startled,
    Peeking,
    Happy,
    Yawning,
    Dizzy,
}

#[derive(Clone, Copy)]
pub struct Act {
    pub persona: Persona,
    pub was: Mood,
    pub mood: Mood,
    pub eased: f32,
    pub time: f32,
    pub pose: Pose,
    pub face: Face,
    pub glance: At,
    pub raised: f32,
    pub trail: At,
    pub spin: f32,
    pub gait: Option<f32>,
}

impl Act {
    pub fn of(persona: Persona, mood: Mood, time: f32) -> Self {
        Self {
            persona,
            was: mood,
            mood,
            eased: 1.,
            time,
            pose: Pose::default(),
            face: Face::default(),
            glance: (0., 0.),
            raised: 0.,
            trail: (0., 0.),
            spin: 0.,
            gait: None,
        }
    }

    fn between(self, of: impl Fn(Mood) -> f32) -> f32 {
        mixed((of(self.was), 0.), (of(self.mood), 0.), self.eased).0
    }

    fn changes(self) -> bool {
        self.eased > 0. && self.eased < 0.5
    }

    fn blinks(self) -> bool {
        self.changes() || blinking(self.time)
    }

    fn turns(self) -> f32 {
        let turns = if self.mood.busy() {
            self.time * 0.9
        } else {
            0.
        };
        turns + self.spin * TAU
    }
}

pub struct Pen<'a> {
    pub window: &'a mut Window,
    pub origin: Point<Pixels>,
    pub scale: f32,
    pub pose: Pose,
}

impl<'a> Pen<'a> {
    pub fn new(window: &'a mut Window, origin: Point<Pixels>, scale: f32) -> Self {
        Self {
            window,
            origin,
            scale,
            pose: Pose::default(),
        }
    }

    fn spot(&self, at: At) -> Point<Pixels> {
        let (x, y) = self.pose.put(at);
        self.origin + point(px(x * self.scale), px(y * self.scale))
    }

    fn paint(&mut self, path: PathBuilder, color: Hsla) {
        if let Ok(path) = path.build() {
            self.window.paint_path(path, color);
        }
    }

    pub fn shape(&mut self, start: At, curves: &[[At; 3]], color: Hsla) {
        let mut path = PathBuilder::fill();
        path.move_to(self.spot(start));
        for [first, second, end] in curves {
            path.cubic_bezier_to(self.spot(*end), self.spot(*first), self.spot(*second));
        }
        path.close();
        self.paint(path, color);
    }

    pub fn polygon(&mut self, points: &[At], color: Hsla) {
        let mut path = PathBuilder::fill();
        let points = points.iter().map(|&at| self.spot(at)).collect::<Vec<_>>();
        path.add_polygon(&points, true);
        self.paint(path, color);
    }

    pub fn pierced(&mut self, points: &[At], middle: At, hole: f32, color: Hsla) {
        let mut path = PathBuilder::fill();
        let round = Self::ellipse_points(middle, (hole, hole), 0., TAU, 0.);
        for outline in [points, &round] {
            let outline = outline.iter().map(|&at| self.spot(at)).collect::<Vec<_>>();
            path.add_polygon(&outline, true);
        }
        self.paint(path, color);
    }

    pub fn line(&mut self, points: &[At], width: f32, color: Hsla) {
        self.strokes(&[points], width, color);
    }

    pub fn strokes(&mut self, lines: &[impl AsRef<[At]>], width: f32, color: Hsla) {
        let mut path = PathBuilder::default();
        path.style = PathStyle::Stroke(StrokeOptions {
            line_width: width * self.scale,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            miter_limit: 4.,
        });
        for line in lines {
            for (order, &at) in line.as_ref().iter().enumerate() {
                if order == 0 {
                    path.move_to(self.spot(at));
                } else {
                    path.line_to(self.spot(at));
                }
            }
        }
        self.paint(path, color);
    }

    pub fn bend(&mut self, from: At, over: At, to: At, width: f32, color: Hsla) {
        let points = (0..=16)
            .map(|step| along(from, over, to, step as f32 / 16.))
            .collect::<Vec<_>>();
        self.line(&points, width, color);
    }

    pub fn ellipse_points((x, y): At, (rx, ry): At, turn: f32, from: f32, to: f32) -> Vec<At> {
        let (sin, cos) = turn.sin_cos();
        let steps = match rx {
            100. .. => 120,
            12. .. => 40,
            _ => 20,
        };
        (0..=steps)
            .map(|step| {
                let (up, across) = (from + (to - from) * step as f32 / steps as f32).sin_cos();
                let (dx, dy) = (across * rx, up * ry);
                (x + dx * cos - dy * sin, y + dx * sin + dy * cos)
            })
            .collect()
    }

    pub fn oval(&mut self, middle: At, radii: At, turn: f32, color: Hsla) {
        self.polygon(&Self::ellipse_points(middle, radii, turn, 0., TAU), color);
    }

    pub fn dot(&mut self, middle: At, radius: f32, color: Hsla) {
        if self.pose.squash != 0. {
            return self.oval(middle, (radius, radius), 0., color);
        }
        let reach = px(radius * self.scale);
        let middle = self.spot(middle) - point(reach, reach);
        let bounds = Bounds::new(middle, size(reach * 2., reach * 2.));
        self.window
            .paint_quad(fill(bounds, color).corner_radii(reach));
    }

    pub fn heart(&mut self, (x, y): At, size: f32, color: Hsla) {
        let at = |across: f32, down: f32| (x + across * size, y + down * size);
        self.shape(
            at(0., 0.9),
            &[
                [at(-1.4, 0.), at(-0.9, -1.1), at(0., -0.4)],
                [at(0.9, -1.1), at(1.4, 0.), at(0., 0.9)],
            ],
            color,
        );
    }

    pub fn hearts(&mut self, (x, y): At, passed: f32, color: Hsla) {
        for order in 0..3 {
            let rise = passed * 0.8 - order as f32 * 0.22;
            if (0. ..1.).contains(&rise) {
                let sway = (rise * 7. + order as f32 * 2.).sin() * 4.;
                let at = (x + (order as f32 - 1.) * 13. + sway, y - rise * 30.);
                let color = color.opacity((3. - 3. * rise).min(1.));
                self.heart(at, 3.5 + rise * 3., color);
            }
        }
    }

    pub fn arc(
        &mut self,
        middle: At,
        radii: At,
        turn: f32,
        (from, to): (f32, f32),
        width: f32,
        color: Hsla,
    ) {
        let points = Self::ellipse_points(middle, radii, turn, from, to);
        self.line(&points, width, color);
    }

    pub fn block(&mut self, (x, y): At, (w, h): At, radius: f32, color: Hsla) {
        if self.pose != Pose::default() {
            let round = radius.min(w / 2.).min(h / 2.);
            let (left, right) = (x + round, x + w - round);
            let (top, bottom) = (y + round, y + h - round);
            let corners = [(right, bottom), (left, bottom), (left, top), (right, top)];
            let points = corners.into_iter().enumerate().flat_map(|(at, (x, y))| {
                (0..=4).map(move |step| {
                    let (sin, cos) = ((at as f32 + step as f32 / 4.) * PI / 2.).sin_cos();
                    (x + cos * round, y + sin * round)
                })
            });
            return self.polygon(&points.collect::<Vec<_>>(), color);
        }
        let bounds = Bounds::new(
            self.spot((x, y)),
            size(px(w * self.scale), px(h * self.scale)),
        );
        self.window
            .paint_quad(fill(bounds, color).corner_radii(px(radius * self.scale)));
    }
}

pub fn mixed(from: At, to: At, share: f32) -> At {
    (
        from.0 + (to.0 - from.0) * share,
        from.1 + (to.1 - from.1) * share,
    )
}

pub fn along(from: At, over: At, to: At, share: f32) -> At {
    let rest = 1. - share;
    (
        rest * rest * from.0 + 2. * rest * share * over.0 + share * share * to.0,
        rest * rest * from.1 + 2. * rest * share * over.1 + share * share * to.1,
    )
}

pub fn draw(
    window: &mut Window,
    origin: Point<Pixels>,
    height: f32,
    persona: Persona,
    mood: Mood,
    time: f32,
    tones: Tones,
) {
    perform(window, origin, height, Act::of(persona, mood, time), tones);
}

pub fn perform(window: &mut Window, origin: Point<Pixels>, height: f32, act: Act, tones: Tones) {
    let Act {
        persona,
        mood,
        time,
        ..
    } = act;
    let scale = height / 100. * persona.size();
    let corner = point(px(height / 2. - 50. * scale), px(height - 100. * scale));
    let mut pen = Pen::new(window, origin + corner, scale);
    let tilt = act.between(|mood| match mood {
        Mood::Thinking => (time * 2.6).sin() * 0.03,
        _ => 0.,
    });
    pen.pose = Pose {
        turn: act.pose.turn + tilt,
        ..act.pose
    };
    if act.gait.is_some() && !persona.floats() {
        pen.origin.y -= px(3. * scale);
    }
    let breath = act.between(|mood| match mood {
        Mood::Dozing => (time * 1.96).sin() * 2.4,
        Mood::Typing | Mood::Scribbling => (time * 11.).sin() * 0.7,
        _ => (time * 2.).sin() * 0.6,
    });
    match persona {
        Persona::Coder | Persona::Mini | Persona::Senior | Persona::Gpt => {
            codex(&mut pen, act, breath, tones)
        }
        persona if persona.floats() => antigravity(&mut pen, act, tones),
        _ => claude(&mut pen, act, breath, tones),
    }
    if act.face == Face::Usual || mood != Mood::Dozing {
        signs(&mut pen, mood, time, tones.faded(act.eased));
    }
}

fn lids(time: f32) -> f32 {
    let round = (time / BLINKS).floor();
    let late = (round * 12.9898).sin().abs() * 1.3;
    let since = time - round * BLINKS - late;
    match since {
        0. ..0.045 => 1. - since / 0.045,
        0.045..0.11 => (since - 0.045) / 0.065,
        _ => 1.,
    }
}

pub fn blinking(time: f32) -> bool {
    lids(time) < 0.6
}

fn feet(pen: &mut Pen, act: Act, tones: Tones, color: Hsla) {
    let Some(gait) = act.gait else {
        return;
    };
    for side in [-1., 1.] {
        let (sin, cos) = (gait + side * PI / 2.).sin_cos();
        let steps = f32::from(gait != 0.);
        let at = (
            50. + side * 13. + cos * 5. * steps,
            100. - sin.max(0.) * 5. * steps,
        );
        pen.oval(at, (9.6, 5.8), 0., tones.deep);
        pen.oval(at, (8.2, 4.4), 0., color);
    }
}

fn eye(pen: &mut Pen, at: At, radius: f32, act: Act, color: Hsla) {
    let open = lids(act.time);
    if open < 1. {
        pen.oval(at, (radius, radius * open.max(0.25)), 0., color);
    } else {
        pen.dot(at, radius, color);
    }
}

fn eyes(pen: &mut Pen, at: f32, gap: f32, act: Act, color: Hsla) {
    let (across, down) = act.glance;
    for side in [-1., 1.] {
        let x = 50. + side * gap;
        match act.mood {
            _ if act.face == Face::Startled => pen.dot((x + across, at - 1. + down), 4.8, color),
            _ if act.face == Face::Happy => pen.bend(
                (x - 4.5, at + 2.),
                (x, at - 5.5),
                (x + 4.5, at + 2.),
                2.8,
                color,
            ),
            _ if act.face == Face::Yawning => {
                pen.bend((x - 4., at), (x, at + 2.5), (x + 4., at), 2.4, color)
            }
            _ if act.face == Face::Dizzy => {
                let coil = (0..=24).map(|step| {
                    let share = step as f32 / 24.;
                    let (sin, cos) = (share * 2.2 * TAU + act.time * 7. * side).sin_cos();
                    (x + cos * share * 6., at + sin * share * 6.)
                });
                pen.line(&coil.collect::<Vec<_>>(), 1.6, color);
            }
            _ if act.changes() => pen.line(&[(x - 3., at), (x + 3., at)], 2.4, color),
            Mood::Dozing if act.face == Face::Peeking && side > 0. => {
                pen.dot((x + across, at + down), 3.1, color)
            }
            Mood::Dozing => pen.bend((x - 4., at), (x, at + 3.5), (x + 4., at), 2.4, color),
            Mood::LeaningBack | Mood::Sipping => pen.bend(
                (x - 4., at + 1.5),
                (x, at - 4.5),
                (x + 4., at + 1.5),
                2.6,
                color,
            ),
            Mood::Broken => {
                pen.line(&[(x - 3., at - 3.), (x + 3., at + 3.)], 2.4, color);
                pen.line(&[(x - 3., at + 3.), (x + 3., at - 3.)], 2.4, color);
            }
            Mood::Staring => {
                pen.arc((x, at), (5., 5.), 0., (0., TAU), 1.8, color);
                pen.dot((x, at), 1.7, color);
            }
            Mood::Thinking => eye(pen, (x + 1.2 + across, at - 1.6 + down), 3.2, act, color),
            Mood::Typing | Mood::Scribbling => {
                eye(pen, (x + across, at + 1.4 + down), 3.2, act, color)
            }
            Mood::Calling => eye(pen, (x + across, at + down), 3.7, act, color),
        }
    }
}

fn mouth(pen: &mut Pen, at: f32, act: Act, color: Hsla) {
    match act.mood {
        _ if act.face == Face::Startled => pen.oval((50., at + 1.), (3., 3.8), 0., color),
        _ if act.face == Face::Yawning => pen.oval((50., at + 2.5), (4., 5.4), 0., color),
        _ if act.face == Face::Happy => {
            pen.bend((43., at - 1.), (50., at + 8.), (57., at - 1.), 2.6, color)
        }
        _ if act.face == Face::Dizzy => {
            pen.bend((43., at + 1.), (46.5, at - 4.), (50., at + 1.), 2.2, color);
            pen.bend((50., at + 1.), (53.5, at + 6.), (57., at + 1.), 2.2, color);
        }
        Mood::Calling => pen.oval((50., at + 1.), (3.6, 4.4), 0., color),
        Mood::Staring => pen.line(&[(46., at), (54., at)], 2.2, color),
        Mood::Broken => pen.bend((45., at + 2.), (50., at - 3.), (55., at + 2.), 2.2, color),
        Mood::Dozing => pen.dot((50., at), 2.2, color),
        Mood::LeaningBack | Mood::Sipping => {
            pen.bend((43., at - 1.), (50., at + 7.), (57., at - 1.), 2.4, color)
        }
        _ => pen.bend((46., at), (50., at + 3.5), (54., at), 2.2, color),
    }
}

fn hands(act: Act) -> [At; 2] {
    let (was, now) = (hands_in(act.was, act), hands_in(act.mood, act));
    [0, 1].map(|side| mixed(was[side], now[side], act.eased))
}

fn hands_in(mood: Mood, act: Act) -> [At; 2] {
    let (time, raised) = (act.time, act.raised);
    let tap = |phase: f32| (time * 13. + phase).sin().max(0.) * 3.5;
    let up = |hands: [At; 2]| {
        [
            mixed(hands[0], (12., 30.), raised),
            mixed(hands[1], (88., 30.), raised),
        ]
    };
    match mood {
        mood if act.face == Face::Startled && mood != Mood::Calling => [(13., 62.), (87., 62.)],
        Mood::Typing => up([(26., 95. - tap(0.)), (74., 95. - tap(PI))]),
        Mood::Scribbling => up([(30., 95.), (62. + (time * 9.).sin() * 4., 90.)]),
        Mood::Thinking => up([(32., 95.), (60., 72. + (time * 2.).sin() * 0.8)]),
        Mood::Calling => [(32., 95.), (90. + (time * 7.).sin() * 5., 26.)],
        Mood::LeaningBack => [
            (30. - raised * 18., 34. - raised * 14.),
            (70. + raised * 18., 34. - raised * 14.),
        ],
        Mood::Sipping => [(30., 95.), (68. + raised * 4., 84. - raised * 26.)],
        _ => up([(36., 94.), (64., 94.)]),
    }
}

fn folded(pen: &mut Pen, act: Act, color: Hsla) {
    let share = act.between(|mood| f32::from(mood == Mood::LeaningBack));
    if share > 0. {
        for side in [-1., 1.] {
            let shoulder = (50. + side * 22., 80.);
            let elbow = (50. + side * 47., 49. + act.raised * 8.);
            let hand = (
                50. + side * (18. + act.raised * 27.),
                33. - act.raised * 13.,
            );
            let down = (50. + side * 16., 94.);
            let elbow = mixed((50. + side * 24., 90.), elbow, share);
            pen.line(&[shoulder, elbow, mixed(down, hand, share)], 10., color);
        }
    }
}

fn reaching(pen: &mut Pen, act: Act, color: Hsla, gap: Hsla) {
    if act.mood == Mood::Calling {
        for (width, color) in [(12., gap), (9., color)] {
            pen.bend((74., 84.), (94., 66.), hands(act)[1], width, color);
        }
    }
}

fn floating(act: Act) -> [At; 2] {
    let lift = (act.time * 1.9 + 1.).sin() * 2.5;
    match act.mood {
        Mood::Calling => [(12., 80. + lift), hands(act)[1]],
        _ if act.face == Face::Startled => hands(act),
        Mood::Typing | Mood::Scribbling | Mood::Sipping => hands(act),
        _ => {
            let raised = act.raised * 50.;
            [(12., 80. + lift - raised), (88., 80. - lift - raised)]
        }
    }
}

fn props(pen: &mut Pen, act: Act, tones: Tones, hand: Hsla, held: [At; 2]) {
    let [left, right] = held;
    let origin = pen.origin;
    for (mood, shown) in [(act.was, 1. - act.eased), (act.mood, act.eased)] {
        if shown > 0. {
            pen.origin.y = origin.y + px((1. - shown) * 12. * pen.scale);
            prop(pen, mood, right, tones.faded(shown));
        }
    }
    pen.origin = origin;
    let shown: &[At] = match act.mood {
        Mood::LeaningBack if held == hands(act) => &[],
        Mood::Sipping => &[left],
        _ => &[left, right],
    };
    for &at in shown {
        pen.oval(at, (7.6, 6.4), 0., tones.deep);
        pen.oval(at, (6.2, 5.), 0., hand);
    }
}

fn prop(pen: &mut Pen, mood: Mood, right: At, tones: Tones) {
    match mood {
        Mood::Typing => {
            pen.block((31., 76.), (38., 24.), 4., tones.deep);
            pen.block((33., 78.), (34., 22.), 3., tones.shade);
            pen.dot((50., 89.), 2.6, tones.deep);
            pen.block((27., 99.), (46., 3.), 1.5, tones.metal);
        }
        Mood::Scribbling => {
            pen.polygon(
                &[(34., 91.), (68., 90.), (73., 101.), (30., 102.)],
                tones.paper,
            );
            for line in 0..3 {
                let y = 93.5 + line as f32 * 2.8;
                pen.line(&[(37., y), (52. + line as f32 * 3., y)], 1., tones.shade);
            }
            pen.line(
                &[(right.0 - 3., right.1 + 7.), (right.0 + 9., right.1 - 12.)],
                3.6,
                tones.shade,
            );
            pen.dot((right.0 - 3.5, right.1 + 7.5), 1.6, tones.deep);
        }
        Mood::Sipping => {
            pen.arc(
                (right.0 + 8., right.1),
                (4.5, 5.),
                0.,
                (-PI / 2., PI / 2.),
                2.4,
                tones.paper,
            );
            pen.block((right.0 - 8., right.1 - 9.), (17., 18.), 4., tones.shade);
            pen.block((right.0 - 7., right.1 - 8.), (15., 16.), 3., tones.paper);
            pen.line(
                &[(right.0 - 4., right.1 - 3.), (right.0 + 5., right.1 - 3.)],
                1.6,
                tones.shade,
            );
        }
        _ => {}
    }
}

fn spark(pen: &mut Pen, (x, y): At, reach: f32, time: f32, color: Hsla) {
    for ray in 0..8 {
        let (sin, cos) = (ray as f32 * PI / 4. + time).sin_cos();
        let length = if ray % 2 == 0 { reach } else { reach * 0.62 };
        pen.line(&[(x, y), (x + cos * length, y + sin * length)], 2.6, color);
    }
}

fn cheeks(pen: &mut Pen, sight: f32, tones: Tones) {
    for side in [-1., 1.] {
        let at = (50. + side * 18., sight + 9.);
        pen.oval(at, (4.6, 2.8), 0., tones.danger.opacity(0.4));
    }
}

fn claude(pen: &mut Pen, act: Act, breath: f32, tones: Tones) {
    let persona = act.persona;
    let top = breath
        + match persona {
            Persona::Opus => 12.,
            Persona::Haiku => 34.,
            _ => 22.,
        };
    if persona == Persona::Fable {
        pen.shape(
            (10., 100.),
            &[
                [(8., 46.), (22., top - 12.), (52., top - 12.)],
                [(68., top - 12.), (76., top - 24.), (92., top - 16.)],
                [(82., top - 12.), (80., top), (84., top + 14.)],
                [(94., 54.), (90., 80.), (90., 100.)],
            ],
            tones.shade,
        );
        spark(pen, (91., top - 17.), 7., 0., tones.body);
    }
    folded(pen, act, tones.body);
    let (sway, bounce) = act.trail;
    let (left, right, sight) = match persona {
        Persona::Haiku => (14., 86., top + 25.),
        _ => (17., 83., top + 29.),
    };
    pen.shape(
        (left, 101.),
        &[
            [(left, 56.), (left + 8., top), (50., top)],
            [(right - 8., top), (right, 56.), (right, 101.)],
        ],
        tones.body,
    );
    pen.bend(
        (left + 6.5, top + 32.),
        (left + 8.5, top + 18.),
        (left + 17., top + 10.),
        3.,
        tones.glint,
    );
    if act.face == Face::Happy {
        cheeks(pen, sight, tones);
    }
    match persona {
        Persona::Sonnet => {
            let lean = -0.2 + sway * 0.035;
            let at = (45. + sway * 0.7, top + 4. + bounce * 0.5);
            pen.line(
                &[(at.0 - 2., at.1 - 8.), (at.0 - 5., at.1 - 14.)],
                3.,
                tones.shade,
            );
            pen.oval(at, (25., 9.), lean, tones.shade);
            pen.arc(at, (20., 5.6), lean, (PI * 1.1, PI * 1.5), 2., tones.metal);
            pen.oval(
                (at.0 + 1., at.1 + 5.),
                (20., 3.2),
                lean,
                tones.deep.opacity(0.28),
            );
            pen.line(&[(70., top + 27.), (86., top + 9.)], 4.4, tones.metal);
            pen.dot((70., top + 27.), 1.8, tones.deep);
        }
        Persona::Haiku => {
            pen.bend(
                (50., top + 1.),
                (47., top - 8.),
                (52. + sway, top - 13. + bounce),
                2.6,
                tones.metal,
            );
            let (x, y) = (50. + sway, top - 14. + bounce);
            pen.oval((x - 6.5, y + 2.), (8., 4.2), 0.45 + sway * 0.05, tones.body);
            pen.oval(
                (x + 9., y - 2.),
                (8.5, 4.4),
                -0.55 + sway * 0.05,
                tones.body,
            );
        }
        Persona::Fable | Persona::Stranger => {}
        _ => spark(
            pen,
            (50. + sway * 0.6, top - 7. + bounce * 0.6),
            if persona == Persona::Opus { 8. } else { 9. },
            act.turns(),
            tones.body,
        ),
    }
    eyes(pen, sight, 11., act, tones.deep);
    mouth(pen, sight + 12., act, tones.deep);
    if persona == Persona::Opus {
        for side in [-1., 1.] {
            pen.arc(
                (50. + side * 11., sight),
                (8.6, 8.6),
                0.,
                (0., TAU),
                2.,
                tones.shade,
            );
        }
        pen.bend(
            (47.6, sight - 1.),
            (50., sight - 4.),
            (52.4, sight - 1.),
            2.,
            tones.shade,
        );
        let tie = sight + 29. + bounce * 0.3;
        for side in [-1., 1.] {
            let (x, y) = (50. + side * 11., tie + side * sway * 0.5);
            pen.polygon(&[(50., tie), (x, y - 6.), (x, y + 6.)], tones.deep);
        }
        pen.dot((50., tie), 3., tones.shade);
    }
    feet(pen, act, tones, tones.body);
    reaching(pen, act, tones.body, tones.deep);
    props(pen, act, tones, tones.body, hands(act));
}

fn codex(pen: &mut Pen, act: Act, breath: f32, tones: Tones) {
    let Act {
        persona,
        mood,
        time,
        ..
    } = act;
    let y = 41. + breath;
    let (sway, bounce) = act.trail;
    folded(pen, act, tones.metal);
    pen.block((43., y + 18.), (14., 16.), 2., tones.shade);
    pen.shape(
        (21., 101.),
        &[
            [(21., 80.), (24., 70.), (38., 70.)],
            [(46., 70.), (54., 70.), (62., 70.)],
            [(76., 70.), (79., 80.), (79., 101.)],
        ],
        tones.metal,
    );
    if persona == Persona::Senior {
        pen.polygon(&[(45., 70.), (55., 70.), (50., 77.)], tones.deep);
        pen.polygon(
            &[(50., 76.), (55.5, 90.), (50., 97.), (44.5, 90.)],
            tones.deep,
        );
    }
    pen.polygon(
        &[
            (18., y),
            (33., y - 25.),
            (67., y - 25.),
            (82., y),
            (67., y + 25.),
            (33., y + 25.),
        ],
        tones.metal,
    );
    let glint = tones.glint.opacity(0.5);
    pen.line(
        &[(22.5, y - 1.), (35., y - 21.5), (52., y - 21.5)],
        2.6,
        glint,
    );
    pen.block((27., y - 13.), (46., 26.), 8., tones.deep);
    let glyph = tones.body;
    match mood {
        Mood::Thinking | Mood::Typing | Mood::Scribbling
            if act.face == Face::Usual && !act.blinks() =>
        {
            let (x, y) = (50. + act.glance.0, y + act.glance.1);
            pen.line(
                &[(x - 15., y - 6.), (x - 7., y), (x - 15., y + 6.)],
                3.2,
                glyph,
            );
            if mood == Mood::Thinking || time.rem_euclid(1.) < 0.62 {
                pen.line(&[(x + 2., y + 6.), (x + 14., y + 6.)], 3.2, glyph);
            }
        }
        _ => eyes(pen, y, 12., act, glyph),
    }
    match persona {
        Persona::Coder => {
            pen.bend(
                (17., y - 4.),
                (50., y - 62.),
                (83., y - 4.),
                4.6,
                tones.shade,
            );
            pen.block((10., y - 11.), (13., 22.), 5., tones.body);
            pen.block((77., y - 11.), (13., 22.), 5., tones.body);
        }
        Persona::Mini => {
            pen.shape(
                (35., y - 24.),
                &[[(37., y - 38.), (63., y - 38.), (65., y - 24.)]],
                tones.body,
            );
            pen.line(&[(50., y - 34.), (50., y - 41.)], 2.6, tones.body);
            let turn = if mood.busy() { time * 9. } else { 0.4 } + act.spin * 3. * TAU;
            let reach = 5. + 11. * turn.cos().abs();
            pen.oval(
                (50. - reach / 2. - 1., y - 42.),
                (reach / 2. + 1., 3.),
                0.,
                tones.shade,
            );
            pen.oval(
                (50. + reach / 2. + 1., y - 42.),
                (reach / 2. + 1., 3.),
                0.,
                tones.body,
            );
        }
        Persona::Senior => {
            let origin = pen.origin;
            let hop = bounce.min(0.) * 0.9;
            pen.origin += point(px(sway * 0.5 * pen.scale), px(hop * pen.scale));
            pen.polygon(
                &[
                    (37., y - 26.),
                    (35., y - 40.),
                    (43., y - 33.),
                    (50., y - 43.),
                    (57., y - 33.),
                    (65., y - 40.),
                    (63., y - 26.),
                ],
                tones.body,
            );
            pen.origin = origin;
        }
        _ => {
            let tip = (50. + sway, y - 39. + bounce * 0.4);
            pen.bend((50., y - 25.), (50., y - 33.), tip, 2.8, tones.metal);
            let lit = mood.busy() && time.rem_euclid(1.4) < 0.7;
            pen.dot(tip, 4.4, if lit { tones.paper } else { tones.body });
        }
    }
    feet(pen, act, tones, tones.metal);
    reaching(pen, act, tones.metal, tones.deep);
    props(pen, act, tones, tones.body, hands(act));
}

fn antigravity(pen: &mut Pen, act: Act, tones: Tones) {
    let Act {
        persona,
        mood,
        time,
        ..
    } = act;
    let float = act.between(|mood| match mood {
        Mood::Dozing => 5. + (time * 1.1).sin() * 1.5,
        _ => (time * 1.9).sin() * 3.,
    });
    let y = 54. + float;
    let middle = (50., y + 8.);
    let (sway, bounce) = act.trail;
    let (tilt, ring) = (-0.24 + sway * 0.03, (45., 13.));
    if act.pose.about != (50., 50.) {
        let half = 22. - float * 0.6;
        let shadow = tones.shade.opacity(0.45);
        pen.block((50. - half, 96.), (2. * half, 4.), 2., shadow);
    }
    let moons = |pen: &mut Pen, is_near: bool| {
        let count = match persona {
            Persona::Pro => 2,
            Persona::Flash => 0,
            _ => 1,
        };
        for moon in 0..count {
            let turn = if mood.busy() { time * 1.3 } else { 0.55 };
            let turn = turn + moon as f32 * PI + act.spin * 2. * TAU;
            if (turn.sin() >= 0.) == is_near {
                let at = Pen::ellipse_points(middle, ring, tilt, turn, turn)[0];
                let radius = 4.6 + turn.sin() * 1.2;
                pen.dot(at, radius + 1.6, tones.deep);
                pen.dot(at, radius, if moon == 0 { tones.body } else { tones.metal });
            }
        }
    };
    pen.arc(middle, ring, tilt, (PI, TAU), 3.2, tones.shade);
    moons(pen, false);
    if persona == Persona::Flash {
        pen.polygon(
            &[
                (54., y - 46.),
                (42., y - 27.),
                (50., y - 27.),
                (45., y - 14.),
                (61., y - 33.),
                (52., y - 33.),
                (60., y - 46.),
            ],
            tones.body,
        );
        for line in 0..3 {
            let at = y - 8. + line as f32 * 9.;
            pen.line(&[(2. + line as f32 * 3., at), (14., at)], 2., tones.shade);
        }
    } else if persona == Persona::Visitor {
        spark(
            pen,
            (50. + sway * 0.6, y - 36. + bounce * 0.5),
            9.,
            act.turns(),
            tones.body,
        );
    } else {
        let tip = (50. + sway, y - 37. + bounce * 0.4);
        pen.bend((50., y - 28.), (50., y - 33.), tip, 2.4, tones.shade);
        pen.dot(tip, 3.4, tones.body);
    }
    pen.dot((50., y), 30., tones.body);
    pen.arc(
        (50., y),
        (24., 24.),
        0.,
        (PI * 1.14, PI * 1.36),
        3.,
        tones.glint,
    );
    if persona == Persona::Open {
        pen.block((29., y - 10.), (42., 18.), 9., tones.deep);
        eyes(pen, y - 1., 10., act, tones.body);
    } else {
        if act.face == Face::Happy {
            cheeks(pen, y - 3., tones);
        }
        eyes(pen, y - 3., 11., act, tones.deep);
        mouth(pen, y + 9., act, tones.deep);
    }
    pen.arc(middle, ring, tilt, (0., PI), 6., tones.deep);
    pen.arc(middle, ring, tilt, (0., PI), 3.2, tones.shade);
    moons(pen, true);
    props(pen, act, tones, tones.body, floating(act));
}

pub fn signs(pen: &mut Pen, mood: Mood, time: f32, tones: Tones) {
    match mood {
        Mood::Dozing => {
            for letter in 0..3 {
                let rise = (time * 0.35 + letter as f32 / 3.).rem_euclid(1.);
                let (x, y) = (76. + rise * 20., 40. - rise * 40.);
                let side = 4. + rise * 5.;
                pen.line(
                    &[(x, y), (x + side, y), (x, y + side), (x + side, y + side)],
                    1.8,
                    tones.muted.opacity(1. - rise * 0.7),
                );
            }
        }
        Mood::Thinking => {
            let shown = (time * 2.2).rem_euclid(4.);
            for (order, (at, radius)) in [((79., 28.), 2.4), ((87., 19.), 3.4), ((96., 8.), 4.8)]
                .into_iter()
                .enumerate()
            {
                let lit = if time == 0. {
                    1.
                } else {
                    (shown - order as f32).clamp(0., 1.) * (4. - shown).min(1.)
                };
                pen.dot(at, radius, tones.muted.opacity(0.25 + 0.75 * lit));
            }
        }
        Mood::Calling => {
            let beat = 0.55 + 0.45 * (time * 6.).sin().abs();
            for (from, to) in [
                ((86., 12.), (82., 4.)),
                ((95., 11.), (97., 2.)),
                ((101., 19.), (109., 15.)),
            ] {
                pen.line(&[from, to], 3., tones.warning.opacity(beat));
            }
        }
        Mood::Broken => {
            pen.shape(
                (80., 24.),
                &[
                    [(82., 30.), (88., 34.), (86., 40.)],
                    [(83., 46.), (74., 43.), (75., 37.)],
                    [(76., 33.), (79., 30.), (80., 24.)],
                ],
                tones.danger,
            );
        }
        Mood::Staring => {
            for dot in 0..3 {
                pen.dot((80. + dot as f32 * 8., 24.), 2.2, tones.warning);
            }
        }
        Mood::LeaningBack => {
            pen.line(&[(82., 16.), (87., 21.), (97., 8.)], 3.4, tones.positive);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn every_model_gets_its_own_character() {
        let of = |agent, model| Persona::of(Some(agent), Some(model));
        assert_eq!(of(Agent::Claude, "claude-opus-5-6"), Persona::Opus);
        assert_eq!(
            of(Agent::Claude, "claude-haiku-4-5-20251001"),
            Persona::Haiku
        );
        assert_eq!(of(Agent::Codex, "gpt-6.3-astra"), Persona::Senior);
        assert_eq!(of(Agent::Codex, "gpt-6-codex"), Persona::Coder);
        assert_eq!(of(Agent::Codex, "gpt-6-mini"), Persona::Mini);
        assert_eq!(of(Agent::Antigravity, "gemini-4-neon-high"), Persona::Pro);
        assert_eq!(of(Agent::Antigravity, "Gemini 4 Flash"), Persona::Flash);
        assert_eq!(of(Agent::Antigravity, "claude-opus-5-6"), Persona::Visitor);
        assert_eq!(Persona::of(None, None), Persona::Stranger);
    }

    #[test]
    fn model_names_read_like_names() {
        assert_eq!(model_name("claude-opus-5-6"), "Opus 5.6");
        assert_eq!(model_name("claude-haiku-4-5-20251001"), "Haiku 4.5");
        assert_eq!(model_name("gpt-6.3-astra"), "GPT-6.3 Astra");
        assert_eq!(model_name("gemini-4-neon-high"), "Gemini 4 Neon");
    }
}
