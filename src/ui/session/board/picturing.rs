use super::comparing::{MIDDLE, Pair, nudged, paint};
use super::{BoardView, SessionTab};
use crate::agents::Agent;
use crate::board::pictures::{Found, MISSING, NO_PICTURE, Reach, TOO_LARGE, find, size_of_drawing};
use crate::board::{Holds, Picture, Section, Spot};
use crate::files::hashed;
use crate::theme::{corner, ink};
use crate::ui::parts::{Pressed, quiet, spawn_then};
use crate::ui::viewer::media;
use crate::ui::{icon, tool};
use gpui_kit::assets::IconName;
use gpui_kit::base::ElementExt;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::sync::Arc;

const TALLEST: f32 = 420.;
const UNREAD: Pixels = px(120.);
const SOON: Pixels = px(200.);
const WIDEST_DRAWING: f32 = 8_192.;
const HEAVIEST_DRAWN: usize = 128 << 20;
const SMALLEST: usize = 128;

struct Drawn {
    large: Arc<Image>,
    sizes: Vec<Arc<RenderImage>>,
}

#[derive(Default)]
pub(super) struct Hung {
    drawn: Option<Drawn>,
    size: Option<Size<Pixels>>,
    problem: Option<&'static str>,
    found: Option<Found>,
    is_in_sight: bool,
    is_stale: bool,
}

impl Hung {
    fn wants_a_look(&self) -> bool {
        let is_known = self.drawn.is_some() || self.problem.is_some();
        self.is_in_sight && (self.is_stale || !is_known)
    }

    pub(super) fn let_go(&mut self, cx: &mut App) {
        if let Some(drawn) = self.drawn.take() {
            for image in drawn.sizes {
                cx.drop_image(image, None);
            }
        }
        self.problem = None;
    }
}

fn weight_of(drawing: &[u8]) -> Option<f32> {
    let (width, height) = size_of_drawing(drawing)?;
    let side = |side: f32| side * SMOOTH_SVG_SCALE_FACTOR;
    let fits = (WIDEST_DRAWING / side(width.max(height))).min(1.);
    Some(side(width) * fits * side(height) * fits * 4.)
}

fn read(found: &Found) -> Result<Arc<Image>, &'static str> {
    let large = media::picture(found.read()?).ok_or(NO_PICTURE)?;
    let is_drawing = large.format() == ImageFormat::Svg;
    let weight = is_drawing.then(|| weight_of(large.bytes())).flatten();
    match weight.is_some_and(|weight| weight > HEAVIEST_DRAWN as f32) {
        true => Err(TOO_LARGE),
        false => Ok(large),
    }
}

fn bitmap(width: usize, height: usize, pixels: &[u8]) -> Vec<u8> {
    const START: u32 = 14 + 108;
    let mut file = b"BM".to_vec();
    file.extend((START + pixels.len() as u32).to_le_bytes());
    file.extend([0; 4]);
    file.extend(START.to_le_bytes());
    file.extend(108u32.to_le_bytes());
    file.extend((width as i32).to_le_bytes());
    file.extend((-(height as i32)).to_le_bytes());
    file.extend([1, 0, 32, 0, 3, 0, 0, 0]);
    file.extend([0; 20]);
    for mask in [0x00ff_0000u32, 0x0000_ff00, 0x0000_00ff, 0xff00_0000] {
        file.extend(mask.to_le_bytes());
    }
    file.resize(START as usize, 0);
    file.extend(pixels);
    file
}

fn halved(image: &RenderImage, renderer: SvgRenderer) -> Option<Arc<RenderImage>> {
    let whole = image.size(0).map(|side| i32::from(side) as usize);
    let (width, height) = (whole.width / 2, whole.height / 2);
    if width.min(height) < SMALLEST {
        return None;
    }
    let from = image.as_bytes(0)?;
    let mut pixels = Vec::with_capacity(width * height * 4);
    for at in 0..width * height {
        let first = (at / width * 2 * whole.width + at % width * 2) * 4;
        let below = first + whole.width * 4;
        let four = [first, first + 4, below, below + 4].map(|at| &from[at..at + 4]);
        let weight = four.iter().map(|pixel| u32::from(pixel[3])).sum::<u32>();
        for color in 0..3 {
            let parts = four.map(|pixel| u32::from(pixel[color]) * u32::from(pixel[3]));
            pixels.push((parts.iter().sum::<u32>() / weight.max(1)) as u8);
        }
        pixels.push((weight / 4) as u8);
    }
    let file = bitmap(width, height, &pixels);
    let smaller = Image::from_bytes(ImageFormat::Bmp, file);
    smaller.to_image_data(renderer).ok()
}

fn decoded(
    found: &Found,
    renderer: SvgRenderer,
) -> Result<(Arc<Image>, Arc<RenderImage>), &'static str> {
    let large = read(found)?;
    let image = large.to_image_data(renderer).map_err(|_| NO_PICTURE)?;
    let frames = (0..image.frame_count()).filter_map(|frame| image.as_bytes(frame));
    match frames.map(<[u8]>::len).sum::<usize>() {
        0 => Err(NO_PICTURE),
        weight if weight > HEAVIEST_DRAWN => Err(TOO_LARGE),
        _ => Ok((large, image)),
    }
}

fn drawn(found: &Found, renderer: SvgRenderer) -> Result<Drawn, &'static str> {
    let (large, image) = decoded(found, renderer.clone())?;
    let smaller = |image: &Arc<RenderImage>| halved(image, renderer.clone());
    let sizes = std::iter::successors(Some(image), smaller).collect();
    Ok(Drawn { large, sizes })
}

pub(super) fn problem_with(
    file: &str,
    reach: &Reach,
    renderer: SvgRenderer,
) -> Option<&'static str> {
    let found = find(file, reach);
    found.and_then(|found| decoded(&found, renderer)).err()
}

impl SessionTab {
    pub(super) fn reach_of_pictures(&self, cx: &App) -> Reach {
        let given = self.agent.and_then(|agent| {
            let settings = &self.hub.read(cx).settings;
            settings.agent_args.get(agent.key())
        });
        Reach::of(
            self.cwd.as_deref(),
            given.map(Vec::as_slice).unwrap_or_default(),
            self.agent == Some(Agent::Claude),
        )
    }
}

impl BoardView {
    pub(super) fn look_again(&mut self) {
        for hung in self.hung.values_mut() {
            hung.is_stale = true;
        }
    }

    fn see(&mut self, files: &[String], is_in_sight: bool, cx: &mut Context<Self>) {
        for file in files {
            if is_in_sight {
                let hung = self.hung.entry(file.clone()).or_default();
                hung.is_in_sight = true;
            } else if let Some(hung) = self.hung.get_mut(file) {
                hung.is_in_sight = false;
                hung.let_go(cx);
            }
        }
        cx.notify();
    }

    pub(super) fn hang_next(&mut self, cx: &mut Context<Self>) {
        let mut wanted = self.hung.iter().filter(|(_, hung)| hung.wants_a_look());
        let Some((file, hung)) = wanted.next().filter(|_| self.hanging.is_none()) else {
            return;
        };
        let Ok(reach) = self.tab.read_with(cx, |tab, cx| tab.reach_of_pictures(cx)) else {
            return;
        };
        let (file, renderer) = (file.clone(), cx.svg_renderer());
        let known = hung.found.clone().filter(|_| hung.drawn.is_some());
        let wanted = file.clone();
        let looking = async move {
            let found = find(&wanted, &reach)?;
            if known.as_ref() == Some(&found) {
                return Ok(None);
            }
            let drawn = drawn(&found, renderer)?;
            Ok(Some((drawn, found)))
        };
        self.hanging = Some(spawn_then(cx, looking, move |this, looked, cx| {
            this.hanging = None;
            if let Some(hung) = this.hung.get_mut(&file) {
                hung.take(looked, cx);
            }
            cx.notify();
        }));
    }

    pub(super) fn picture(
        &self,
        section: &Section,
        picture: &Picture,
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let ink = ink(cx);
        let key = hashed(&section.spot);
        let framed = || {
            div()
                .overflow_hidden()
                .border_1()
                .border_color(ink.outline)
                .rounded(corner(6.))
                .bg(ink.background)
        };
        let problem_of = |file: &String| self.hung.get(file)?.problem;
        let problems =
            [picture.before.as_ref(), Some(&picture.file)].map(|file| file.and_then(problem_of));
        let spot = section.spots().into_iter().next();
        let body = match (&picture.before, spot, problems) {
            (Some(_), Some(spot), [None, None]) => {
                let compared = self.comparison(key, picture, cx);
                div().child(self.placed(&spot, framed().p_0p5().child(compared), window, cx))
            }
            (Some(before), _, _) => {
                let sides = [("Before", before), ("After", &picture.file)].into_iter();
                let sides = sides.zip(problems).map(|((name, file), problem)| {
                    let words = problem.map(|problem| format!("{name}: {problem}"));
                    match words {
                        Some(words) => unshown(words, cx).into_any_element(),
                        None => self.whole(key, file, picture, cx).into_any_element(),
                    }
                });
                framed().child(v_flex().children(sides))
            }
            (None, _, [_, Some(problem)]) => framed().child(unshown(problem.to_owned(), cx)),
            (None, _, _) => framed().child(self.whole(key, &picture.file, picture, cx)),
        };
        let files = picture.before.iter().chain([&picture.file]);
        let files = files.cloned().collect::<Vec<_>>();
        let has_changed = self.is_earlier
            && files.iter().any(|file| {
                let found = self.hung.get(file).and_then(|hung| hung.found.as_ref());
                found.is_some_and(|found| found.changed_after(self.kept.changed_ms))
            });
        let text = picture.text.as_ref().map(|text| {
            let words = self.written(format!("{key:x}-below"), text);
            quiet(11.5, words.text_color(ink.muted), cx)
        });
        let pair = self.pair_of(picture).filter(|pair| pair.is_drawn());
        let enlarge = pair.map(|pair| {
            let (tab, line) = (self.tab.clone(), self.line_on(&picture.file));
            tool(("enlarge", key), IconName::Maximize, "Open large").on_click(
                move |_, window, cx| {
                    let pair = pair.clone();
                    tab.update(cx, |tab, cx| tab.open_compared(pair, line, window, cx))
                        .ok();
                },
            )
        });
        let below = (text.is_some() || enlarge.is_some()).then(|| {
            h_flex()
                .items_start()
                .gap_1p5()
                .child(div().flex_1().min_w_0().children(text))
                .children(enlarge)
        });
        let scroll = self.scroll.clone();
        let (view, seen) = (cx.weak_entity(), files.clone());
        let was_in_sight = files.iter().all(|file| {
            let hung = self.hung.get(file);
            hung.is_some_and(|hung| hung.is_in_sight)
        });
        let watched = body.on_prepaint(move |place, window, cx| {
            let is_in_sight = place.intersects(&scroll.bounds().dilate(SOON));
            if is_in_sight != was_in_sight {
                window.defer(cx, move |_, cx| {
                    view.update(cx, |this, cx| this.see(&seen, is_in_sight, cx))
                        .ok();
                });
            }
        });
        v_flex()
            .gap_1()
            .child(Hanging {
                key,
                files,
                view: cx.weak_entity(),
                shown: watched.into_any_element(),
            })
            .children(below)
            .children(has_changed.then(|| quiet(11.5, "Changed since then", cx)))
    }

    fn whole(&self, key: u64, file: &str, picture: &Picture, cx: &Context<Self>) -> Div {
        let hung = self.hung.get(file);
        let size = hung.and_then(|hung| hung.size);
        let shown = hung.and_then(|hung| hung.drawn.as_ref());
        let painted = shown.map(|drawn| {
            let sizes = drawn.sizes.clone();
            canvas(
                |_, _, _| (),
                move |place, (), window, _| paint(&sizes, place, place, window),
            )
            .size_full()
        });
        let large = shown.map(|drawn| drawn.large.clone());
        let tab = self.tab.clone();
        let name = match &picture.text {
            Some(text) => format!("Open picture: {text}"),
            None => "Open picture".to_owned(),
        };
        let place = div()
            .id(("picture", key))
            .map(|this| within(this, size))
            .children(painted);
        let place =
            match large {
                Some(large) => place.pressable(name, ink(cx)).cursor_pointer().on_click(
                    move |_, window, cx| {
                        tab.update(cx, |tab, cx| {
                            let picture = Arc::new(large.bytes().to_vec());
                            tab.open_large(vec![picture], 0, large.clone(), window, cx);
                        })
                        .ok();
                    },
                ),
                None => place,
            };
        div().flex().justify_center().child(place)
    }

    fn pair_of(&self, picture: &Picture) -> Option<Pair> {
        let hung = [picture.before.as_ref()?, &picture.file].map(|file| self.hung.get(file));
        let [Some(before), Some(after)] = hung.map(|hung| hung?.size) else {
            return None;
        };
        let sizes = |hung: Option<&Hung>| Some(hung?.drawn.as_ref()?.sizes.clone());
        Some(Pair {
            pictures: hung.map(|hung| sizes(hung).unwrap_or_default()),
            sizes: [before, after],
        })
    }

    fn line_on(&self, file: &str) -> f32 {
        self.lines.get(file).copied().unwrap_or(MIDDLE)
    }

    fn comparison(&self, key: u64, picture: &Picture, cx: &Context<Self>) -> Div {
        let pair = self.pair_of(picture);
        let frame = pair.as_ref().map(Pair::frame);
        let (view, file) = (cx.weak_entity(), picture.file.clone());
        let shown = pair.map(|pair| {
            let line = self.line_on(&picture.file);
            pair.view(("compared", key), line, cx, move |line, _, cx| {
                view.update(cx, |this, cx| this.draw_line(&file, line, cx))
                    .ok();
            })
        });
        div()
            .flex()
            .justify_center()
            .child(within(div(), frame).children(shown))
    }

    fn draw_line(&mut self, file: &str, line: f32, cx: &mut Context<Self>) {
        self.lines.insert(file.to_owned(), line);
        cx.notify();
    }

    fn compared_at(&self, spot: &Spot) -> Option<&Picture> {
        let sections = self.kept.board.sections();
        let mut sections = sections.iter();
        let section = sections.find(|section| section.spot == spot.section())?;
        match section.holds {
            Holds::Picture(picture) => Some(picture),
            _ => None,
        }
    }

    pub(super) fn nudge(&mut self, spot: &Spot, is_right: bool, cx: &mut Context<Self>) {
        if let Some(file) = self.compared_at(spot).map(|picture| picture.file.clone()) {
            let line = nudged(self.line_on(&file), is_right);
            self.draw_line(&file, line, cx);
        }
    }

    pub(super) fn enlarge(&self, spot: &Spot, window: &Window, cx: &mut App) {
        let Some(picture) = self.compared_at(spot) else {
            return;
        };
        let Some(pair) = self.pair_of(picture).filter(Pair::is_drawn) else {
            return;
        };
        let (tab, line) = (self.tab.clone(), self.line_on(&picture.file));
        window.defer(cx, move |window, cx| {
            tab.update(cx, |tab, cx| tab.open_compared(pair, line, window, cx))
                .ok();
        });
    }
}

fn within<T: Styled>(element: T, size: Option<Size<Pixels>>) -> T {
    let element = element.max_w_full();
    match size {
        Some(size) => element
            .w(size.width.min(px(TALLEST) * (size.width / size.height)))
            .aspect_ratio(size.width / size.height),
        None => element.w_full().h(UNREAD),
    }
}

fn unshown(words: String, cx: &App) -> Div {
    h_flex()
        .p_2()
        .gap_2()
        .text_color(ink(cx).muted)
        .child(icon(IconName::TriangleAlert, 14.))
        .child(div().flex_1().min_w_0().child(words))
}

impl Hung {
    fn take(&mut self, looked: Result<Option<(Drawn, Found)>, &'static str>, cx: &mut App) {
        self.is_stale = false;
        let looked = match looked {
            Ok(None) => return,
            looked => looked,
        };
        self.let_go(cx);
        match looked {
            Ok(Some((drawn, found))) => {
                let sharper = match drawn.large.format() {
                    ImageFormat::Svg => SMOOTH_SVG_SCALE_FACTOR,
                    _ => 1.,
                };
                let whole = drawn.sizes[0].size(0);
                self.size = Some(whole.map(|side| px(i32::from(side) as f32 / sharper)));
                self.found = Some(found);
                self.drawn = self.is_in_sight.then_some(drawn);
            }
            looked => self.problem = Some(looked.err().unwrap_or(MISSING)),
        }
    }
}

#[derive(IntoElement)]
struct Hanging {
    key: u64,
    files: Vec<String>,
    view: WeakEntity<BoardView>,
    shown: AnyElement,
}

impl RenderOnce for Hanging {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (view, files) = (self.view, self.files);
        window.use_keyed_state(("hangs", self.key), cx, |_, cx| {
            cx.on_release(move |_: &mut Subscription, cx| {
                view.update(cx, |this, cx| this.see(&files, false, cx)).ok();
            })
        });
        self.shown
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::pictures::OUTSIDE;
    use crate::direct::{Command, Event};
    use crate::mailbox::locked;
    use crate::ui::session::board::tests::{asks, board_of, place_of};
    use crate::ui::session::link::tests::Wire;
    use crate::ui::session::tests::Told;
    use gpui_kit::{TestAppContext, VisualTestContext};
    use serde_json::{Value, json};
    use std::fs;
    use std::path::PathBuf;
    use std::prelude::v1::test;

    fn drawing(width: u32) -> String {
        format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width}\" height=\"40\"><rect width=\"9\" height=\"9\"/></svg>"
        )
    }

    fn with(parts: Value) -> Value {
        json!({"action": "show", "title": "Harvest", "parts": parts})
    }

    fn folder(wire: &Wire, told: &mut Told) -> PathBuf {
        let folder = told
            .hub
            .read_with(told.cx, |hub, _| hub.paths.home.join("shed"));
        fs::create_dir_all(&folder).unwrap();
        wire.tab
            .update(told.cx, |tab, _| tab.cwd = Some(folder.clone()));
        folder
    }

    fn state(board: &Entity<BoardView>, file: &str, cx: &mut VisualTestContext) -> String {
        board.read_with(cx, |board, _| match board.hung.get(file) {
            Some(Hung {
                problem: Some(problem),
                ..
            }) => (*problem).to_owned(),
            Some(Hung {
                drawn: Some(_),
                size: Some(size),
                ..
            }) => format!("{} wide", f32::from(size.width)),
            _ => "away".to_owned(),
        })
    }

    #[gpui_kit::test]
    fn a_large_picture_is_made_smaller_by_blending_its_pixels(cx: &mut TestAppContext) {
        let renderer = cx.update(|cx| cx.svg_renderer());
        let (red, blue, clear) = ([0, 0, 200, 255], [100, 0, 0, 255], [0, 255, 0, 0]);
        let rows = [[red, blue], [red, clear]];
        let pixels = (0..512 * 300).flat_map(|at| rows[at / 512 % 2][at % 2]);
        let file = bitmap(512, 300, &pixels.collect::<Vec<_>>());
        let whole = Image::from_bytes(ImageFormat::Bmp, file);
        let whole = whole.to_image_data(renderer.clone()).unwrap();
        assert_eq!(whole.as_bytes(0).unwrap()[..8], [red, blue].concat());
        let half = halved(&whole, renderer.clone()).unwrap();
        assert_eq!(half.size(0), size(DevicePixels(256), DevicePixels(150)));
        let mut blended = half.as_bytes(0).unwrap().chunks(4);
        assert!(blended.all(|pixel| pixel == [33, 0, 133, 191]));
        assert!(halved(&half, renderer).is_none());
    }

    #[gpui_kit::test]
    fn a_drawing_with_a_huge_canvas_is_refused_before_it_is_drawn(cx: &mut TestAppContext) {
        let renderer = cx.update(|cx| cx.svg_renderer());
        let svg = |with: &str| format!("<svg xmlns=\"http://www.w3.org/2000/svg\" {with}/>");
        for with in [
            "",
            "width='300' height='200'",
            "width='300' height='2in' viewBox='0 0 30 20'",
            "width='300' viewBox='0,0 30,20'",
            "height='1.5e2px' viewBox='0 0 30 20'",
            "viewBox='0 0 300 200'",
            "width='50%' height='100%' viewBox='0 0 300 200'",
            "width='200%' height='5cm'",
            "width='30ex' height='10em'",
            "width='90mm' height='72pt'",
            "width='6pc' height='auto'",
            "style='width:300px;height:200px' viewBox='0 0 30 20'",
        ] {
            let drawing = svg(with);
            let image = Image::from_bytes(ImageFormat::Svg, drawing.clone().into_bytes());
            let image = image.to_image_data(renderer.clone()).unwrap();
            let (width, height) = size_of_drawing(drawing.as_bytes()).unwrap();
            let side = |side: f32| DevicePixels((side * SMOOTH_SVG_SCALE_FACTOR) as i32);
            assert_eq!(image.size(0), size(side(width), side(height)), "{with}");
        }
        let shed = std::env::temp_dir().join(format!("lattice-canvas-{}", std::process::id()));
        fs::create_dir_all(&shed).unwrap();
        let reach = Reach::of(Some(&shed), &[], false);
        for (with, is_shown) in [
            ("width='3840' height='2160'", true),
            ("width='99999' height='10'", true),
            ("width='4096' height='4096'", false),
            ("viewBox='0 0 9e9 9e9'", false),
        ] {
            fs::write(shed.join("plum.svg"), svg(with)).unwrap();
            let seen = read(&find("plum.svg", &reach).unwrap());
            assert_eq!(seen.err(), (!is_shown).then_some(TOO_LARGE), "{with}");
        }
        fs::remove_dir_all(shed).unwrap();
    }

    #[gpui_kit::test]
    fn a_picture_is_held_only_while_it_is_in_sight(cx: &mut TestAppContext) {
        let mut told = Told::new("board-picture", cx);
        let wire = Wire::new(&mut told, None);
        wire.say(&mut told, [Event::Ready]);
        let shed = folder(&wire, &mut told);
        fs::write(shed.join("plum.svg"), drawing(80)).unwrap();
        fs::write(shed.join("fig.svg"), drawing(60)).unwrap();
        let tall = json!({"text": "Two trees are left\n\n".repeat(90)});
        let parts = json!([
            {"picture": {"file": "plum.svg", "text": "The plum"}},
            tall,
            {"picture": {"file": "fig.svg"}},
        ]);
        asks(&wire, &mut told, with(parts.clone()));
        let board = board_of(&wire.tab, &mut told);
        told.until(|cx| state(&board, "plum.svg", cx) == "80 wide");
        assert_eq!(state(&board, "fig.svg", told.cx), "away");

        let scroll = |to: f32, told: &mut Told| {
            board.update(told.cx, |board, cx| {
                board.scroll.set_offset(point(px(0.), px(-to)));
                cx.notify();
            });
        };
        scroll(90_000., &mut told);
        told.until(|cx| state(&board, "fig.svg", cx) == "60 wide");
        assert_eq!(state(&board, "plum.svg", told.cx), "away");
        scroll(0., &mut told);
        told.until(|cx| state(&board, "plum.svg", cx) == "80 wide");

        fs::write(shed.join("plum.svg"), drawing(100)).unwrap();
        asks(&wire, &mut told, with(parts));
        told.until(|cx| state(&board, "plum.svg", cx) == "100 wide");
        let turn = |told: &mut Told| {
            wire.tab.update(told.cx, SessionTab::turn_board);
            told.cx.run_until_parked();
        };
        turn(&mut told);
        told.until(|cx| state(&board, "plum.svg", cx) == "away");
        turn(&mut told);
        told.until(|cx| state(&board, "plum.svg", cx) == "100 wide");
        asks(
            &wire,
            &mut told,
            with(json!([{"text": "Two trees are left"}])),
        );
        assert!(board.read_with(told.cx, |board, _| board.hung.is_empty()));
        drop((board, wire));
        told.end();
    }

    #[gpui_kit::test]
    fn a_picture_that_cannot_be_shown_says_why_to_both(cx: &mut TestAppContext) {
        let mut told = Told::new("board-no-picture", cx);
        let wire = Wire::new(&mut told, None);
        wire.say(&mut told, [Event::Ready]);
        let shed = folder(&wire, &mut told);
        fs::write(shed.with_file_name("other.svg"), drawing(80)).unwrap();
        fs::write(shed.join("page.png"), "<html></html>").unwrap();
        fs::write(shed.join("cut.bmp"), bitmap(4, 3, &[0; 4])).unwrap();
        for (file, problem) in [
            ("missing.png", MISSING),
            ("../other.svg", OUTSIDE),
            ("page.png", NO_PICTURE),
            ("cut.bmp", NO_PICTURE),
        ] {
            locked(&wire.commands).clear();
            let mut said = with(json!([{"picture": {"file": file}}]));
            said["session"] = json!("gate");
            let key = "b".to_owned();
            wire.say(&mut told, [Event::Draws { key, said }]);
            let words =
                format!("The board is up to date. The picture {file} is not shown: {problem}");
            told.until(|_| {
                let commands = locked(&wire.commands);
                commands
                    .iter()
                    .any(|command| matches!(command, Command::Seen { seen, .. } if *seen == words))
            });
            let board = board_of(&wire.tab, &mut told);
            told.until(|cx| state(&board, file, cx) == problem);
        }
        drop(wire);
        told.end();
    }

    fn line(board: &Entity<BoardView>, told: &mut Told) -> f32 {
        told.cx.run_until_parked();
        board.read_with(told.cx, |board, _| {
            (board.line_on("ripe.svg") * 100.).round()
        })
    }

    #[gpui_kit::test]
    fn a_line_is_drawn_across_two_pictures_by_mouse_and_keyboard(cx: &mut TestAppContext) {
        let mut told = Told::new("board-compared", cx);
        let wire = Wire::new(&mut told, None);
        wire.say(&mut told, [Event::Ready]);
        let shed = folder(&wire, &mut told);
        fs::write(shed.join("green.svg"), drawing(100)).unwrap();
        fs::write(shed.join("ripe.svg"), drawing(200)).unwrap();
        let parts = json!([
            {"picture": {"file": "ripe.svg", "before": "green.svg"}},
            {"text": "Two trees are left"},
        ]);
        asks(&wire, &mut told, with(parts.clone()));
        let board = board_of(&wire.tab, &mut told);
        told.until(|cx| {
            let states = ["green.svg", "ripe.svg"].map(|file| state(&board, file, cx));
            states == ["100 wide", "200 wide"]
        });
        told.cx.run_until_parked();
        let frame = board.read_with(told.cx, |board, _| {
            let sections = board.kept.board.sections();
            let picture = board.compared_at(&sections[0].spot).unwrap();
            board.pair_of(picture).unwrap().frame()
        });
        assert_eq!(frame, size(px(200.), px(80.)));

        let place = place_of(&board, "Before and after", &mut told);
        assert!(place.size.width > px(200.) && place.size.height > px(80.));
        let at = |share: f32| {
            point(
                place.center().x + px(200. * (share - 0.5)),
                place.center().y,
            )
        };
        told.cx.simulate_click(at(0.25), Modifiers::none());
        assert_eq!(line(&board, &mut told), 25.);
        told.cx
            .simulate_mouse_down(at(0.25), MouseButton::Left, Modifiers::none());
        told.cx
            .simulate_mouse_move(at(0.3), MouseButton::Left, Modifiers::none());
        for (to, shown) in [(0.4, 40.), (0.75, 75.), (3., 100.), (0.6, 60.)] {
            told.cx
                .simulate_mouse_move(at(to), MouseButton::Left, Modifiers::none());
            assert_eq!(line(&board, &mut told), shown);
        }
        told.cx
            .simulate_mouse_up(at(0.6), MouseButton::Left, Modifiers::none());
        told.cx
            .simulate_mouse_move(at(0.1), None, Modifiers::none());
        assert_eq!(line(&board, &mut told), 60.);

        told.cx.update(|window, cx| {
            wire.tab.update(cx, |tab, cx| tab.go_to_board(window, cx));
        });
        told.cx.simulate_keystrokes("home down left left right");
        assert_eq!(line(&board, &mut told), 55.);
        asks(&wire, &mut told, with(parts));
        assert_eq!(line(&board, &mut told), 55.);
        told.cx.simulate_keystrokes("enter");
        told.cx.run_until_parked();
        assert!(wire.tab.read_with(told.cx, |tab, _| tab.shows_a_picture()));
        told.cx.simulate_keystrokes("right home escape");
        assert!(!wire.tab.read_with(told.cx, |tab, _| tab.shows_a_picture()));
        assert_eq!(line(&board, &mut told), 55.);

        fs::remove_file(shed.join("green.svg")).unwrap();
        let alone =
            json!([{"picture": {"file": "ripe.svg", "before": "green.svg", "text": "Now"}}]);
        asks(&wire, &mut told, with(alone));
        told.until(|cx| state(&board, "green.svg", cx) == MISSING);
        assert_eq!(state(&board, "ripe.svg", told.cx), "200 wide");
        drop((board, wire));
        told.end();
    }

    #[gpui_kit::test]
    fn a_click_opens_the_picture_large(cx: &mut TestAppContext) {
        let mut told = Told::new("board-large-picture", cx);
        let wire = Wire::new(&mut told, None);
        wire.say(&mut told, [Event::Ready]);
        let shed = folder(&wire, &mut told);
        fs::write(shed.join("plum.svg"), drawing(300)).unwrap();
        asks(
            &wire,
            &mut told,
            with(json!([{"picture": {"file": "plum.svg"}}])),
        );
        let board = board_of(&wire.tab, &mut told);
        told.until(|cx| state(&board, "plum.svg", cx) == "300 wide");
        let area = board.read_with(told.cx, |board, _| board.scroll.bounds());
        let at = point(area.center().x, area.top() + px(40.));
        told.cx.simulate_click(at, Modifiers::none());
        told.cx.run_until_parked();
        assert!(wire.tab.read_with(told.cx, |tab, _| tab.shows_a_picture()));
        wire.tab.update(told.cx, |tab, _| tab.gallery = None);
        drop((board, wire));
        told.end();
    }
}
