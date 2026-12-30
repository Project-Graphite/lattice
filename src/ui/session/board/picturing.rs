use super::{BoardView, SessionTab};
use crate::agents::Agent;
use crate::board::Picture;
use crate::board::pictures::{Found, MISSING, NO_PICTURE, Reach, TOO_LARGE, find, size_of_drawing};
use crate::theme::{corner, ink};
use crate::ui::icon;
use crate::ui::parts::{Pressed, quiet, spawn_then};
use crate::ui::viewer::media;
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

    fn see(&mut self, file: &str, is_in_sight: bool, cx: &mut Context<Self>) {
        if is_in_sight {
            let hung = self.hung.entry(file.to_owned()).or_default();
            hung.is_in_sight = true;
        } else if let Some(hung) = self.hung.get_mut(file) {
            hung.is_in_sight = false;
            hung.let_go(cx);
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

    pub(super) fn picture(&self, key: u64, picture: &Picture, cx: &Context<Self>) -> Div {
        let ink = ink(cx);
        let hung = self.hung.get(&picture.file);
        let size = hung.and_then(|hung| hung.size);
        let problem = hung.and_then(|hung| hung.problem);
        let shown = hung.and_then(|hung| hung.drawn.as_ref());
        let framed = |inner: AnyElement| {
            div()
                .overflow_hidden()
                .border_1()
                .border_color(ink.outline)
                .rounded(corner(6.))
                .bg(ink.background)
                .child(inner)
        };
        let body = match problem {
            Some(problem) => framed(
                h_flex()
                    .p_2()
                    .gap_2()
                    .text_color(ink.muted)
                    .child(icon(IconName::TriangleAlert, 14.))
                    .child(div().flex_1().min_w_0().child(problem))
                    .into_any_element(),
            ),
            None => {
                let painted = shown.map(|drawn| {
                    let sizes = drawn.sizes.clone();
                    let paint =
                        move |place: Bounds<Pixels>, (): (), window: &mut Window, _: &mut App| {
                            let wanted = f32::from(place.size.width) * window.scale_factor();
                            let mut smaller = sizes.iter().rev();
                            let is_sharp = |image: &&Arc<RenderImage>| {
                                i32::from(image.size(0).width) as f32 >= wanted
                            };
                            let image = smaller.find(is_sharp).unwrap_or(&sizes[0]).clone();
                            window
                                .paint_image(place, place, Corners::default(), image, 0, false)
                                .ok();
                        };
                    canvas(|_, _, _| (), paint).size_full()
                });
                let large = shown.map(|drawn| drawn.large.clone());
                let tab = self.tab.clone();
                let name = match &picture.text {
                    Some(text) => format!("Open picture: {text}"),
                    None => "Open picture".to_owned(),
                };
                let place = div()
                    .id(("picture", key))
                    .max_w_full()
                    .map(|this| match size {
                        Some(size) => this
                            .w(size.width.min(px(TALLEST) * (size.width / size.height)))
                            .aspect_ratio(size.width / size.height),
                        None => this.w_full().h(UNREAD),
                    })
                    .children(painted);
                let place = match large {
                    Some(large) => place.pressable(name, ink).cursor_pointer().on_click(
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
                framed(
                    div()
                        .flex()
                        .justify_center()
                        .child(place)
                        .into_any_element(),
                )
            }
        };
        let text = picture.text.as_ref().map(|text| {
            let words = self.written(format!("{key:x}-below"), text);
            quiet(11.5, words.text_color(ink.muted), cx)
        });
        let (scroll, view, file) = (self.scroll.clone(), cx.weak_entity(), picture.file.clone());
        let was_in_sight = hung.is_some_and(|hung| hung.is_in_sight);
        let gone = file.clone();
        let watched = body.on_prepaint(move |place, window, cx| {
            let is_in_sight = place.intersects(&scroll.bounds().dilate(SOON));
            if is_in_sight != was_in_sight {
                window.defer(cx, move |_, cx| {
                    view.update(cx, |this, cx| this.see(&file, is_in_sight, cx))
                        .ok();
                });
            }
        });
        v_flex()
            .gap_1()
            .child(Hanging {
                key,
                file: gone,
                view: cx.weak_entity(),
                shown: watched.into_any_element(),
            })
            .children(text)
    }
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
    file: String,
    view: WeakEntity<BoardView>,
    shown: AnyElement,
}

impl RenderOnce for Hanging {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (view, file) = (self.view, self.file);
        window.use_keyed_state(("hangs", self.key), cx, |_, cx| {
            cx.on_release(move |_: &mut Subscription, cx| {
                view.update(cx, |this, cx| this.see(&file, false, cx)).ok();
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
    use crate::ui::session::board::tests::{asks, board_of};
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
