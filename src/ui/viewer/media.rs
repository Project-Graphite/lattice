use crate::base64;
use crate::files;
use crate::lsp::text::decoded;
use crate::office::ending;
use crate::theme::ink;
use crate::ui::parts::after;
use gpui_kit::component::button::Button;
use gpui_kit::component::{Sizable, h_flex, v_flex};
use gpui_kit::*;
use roxmltree::{Document, ParsingOptions};
use std::cell::Cell;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::{fs, io};

const CHECK: f32 = 10.;

#[derive(Default)]
pub struct Picture {
    image: Option<Arc<Image>>,
    weight: usize,
    problem: bool,
    zoom: Option<f32>,
    offset: Point<Pixels>,
    held: Option<Point<Pixels>>,
    area: Rc<Cell<Bounds<Pixels>>>,
    _reading: Option<Task<()>>,
}

fn format(path: &Path) -> ImageFormat {
    match ending(path).as_str() {
        "jpg" | "jpeg" => ImageFormat::Jpeg,
        "gif" => ImageFormat::Gif,
        "webp" => ImageFormat::Webp,
        "bmp" => ImageFormat::Bmp,
        "ico" => ImageFormat::Ico,
        _ => ImageFormat::Png,
    }
}

fn draw(source: &str) -> Option<Arc<Image>> {
    let options = ParsingOptions {
        allow_dtd: true,
        ..ParsingOptions::default()
    };
    let document = Document::parse_with_options(source, options).ok()?;
    if document.root_element().tag_name().name() != "svg" {
        return None;
    }
    let outside = document
        .descendants()
        .filter(|node| matches!(node.tag_name().name(), "image" | "feImage"))
        .flat_map(|node| node.attributes())
        .filter(|link| link.name() == "href" && !link.value().starts_with("data:"))
        .map(|link| (link.range_value().start, link.range_value().end))
        .collect::<BTreeSet<_>>();
    let mut drawn = source.to_owned();
    for (start, end) in outside.into_iter().rev() {
        drawn.replace_range(start..end, "");
    }
    let image = Image::from_bytes(ImageFormat::Svg, drawn.into_bytes());
    Some(Arc::new(image))
}

pub fn picture(bytes: Vec<u8>) -> Option<Arc<Image>> {
    let format = match bytes.as_slice() {
        [0x89, b'P', b'N', b'G', ..] => ImageFormat::Png,
        [0, 0, 1, 0, ..] => ImageFormat::Ico,
        [0xff, 0xd8, ..] => ImageFormat::Jpeg,
        [b'G', b'I', b'F', ..] => ImageFormat::Gif,
        [b'B', b'M', ..] => ImageFormat::Bmp,
        [b'R', b'I', b'F', b'F', rest @ ..] if rest.get(4..8) == Some(b"WEBP".as_slice()) => {
            ImageFormat::Webp
        }
        _ => return draw(std::str::from_utf8(&bytes).ok()?),
    };
    Some(Arc::new(Image::from_bytes(format, bytes)))
}

#[derive(Clone, Hash)]
enum Place {
    File(PathBuf),
    Link(SharedUri),
}

enum Loading {}

impl Asset for Loading {
    type Source = Place;
    type Output = Result<Arc<RenderImage>, ImageCacheError>;

    fn load(place: Place, cx: &mut App) -> impl Future<Output = Self::Output> + Send + 'static {
        let renderer = cx.svg_renderer();
        async move {
            let bytes = match place {
                Place::File(path) if fs::metadata(&path)?.is_file() => Some(fs::read(path)?),
                Place::File(_) => None,
                Place::Link(link) => link.split_once(',').and_then(|(kind, data)| {
                    if kind.ends_with(";base64") {
                        base64::decode(data)
                    } else {
                        decoded(data).map(String::into_bytes)
                    }
                }),
            };
            let unread = || io::Error::other("This is not a picture");
            let picture = bytes.and_then(picture).ok_or_else(unread)?;
            Ok(picture.to_image_data(renderer)?)
        }
    }
}

fn within(root: &Path, folder: &Path, link: &str) -> Option<PathBuf> {
    let path = files::resolved(&folder.join(link));
    path.starts_with(root).then_some(path)
}

pub fn linked(link: &SharedUri, near: Option<(&Path, &Path)>) -> ImageSource {
    let place = if link.starts_with("data:") {
        Some(Place::Link(link.clone()))
    } else {
        near.filter(|_| !link.contains("://"))
            .and_then(|(root, folder)| within(root, folder, link))
            .map(Place::File)
    };
    match place {
        Some(place) => ImageSource::from(move |window: &mut Window, cx: &mut App| {
            window.use_asset::<Loading>(&place, cx)
        }),
        None => link.clone().into(),
    }
}

impl Picture {
    pub fn new(path: PathBuf, cx: &mut Context<Self>) -> Self {
        let kind = format(&path);
        let reading = cx.background_spawn(async move { fs::read(path) });
        let task = after(reading, cx, move |this: &mut Self, read, cx| {
            match read {
                Ok(bytes) => {
                    this.weight = bytes.len();
                    this.image = Some(Arc::new(Image::from_bytes(kind, bytes)));
                }
                Err(_) => this.problem = true,
            }
            cx.notify();
        });
        Self {
            _reading: Some(task),
            ..Self::default()
        }
    }

    pub fn of(image: Arc<Image>) -> Self {
        Self {
            weight: image.bytes().len(),
            image: Some(image),
            ..Self::default()
        }
    }

    pub fn drawing(source: &str) -> Self {
        let mut picture = Self::default();
        picture.take(source);
        picture
    }

    pub fn redraw(&mut self, source: &str, cx: &mut Context<Self>) {
        self.take(source);
        cx.notify();
    }

    fn take(&mut self, source: &str) {
        self.weight = source.len();
        self.image = draw(source);
    }

    fn zoom_by(&mut self, factor: f32, around: Point<Pixels>, shown: f32) {
        let next = (shown * factor).clamp(0.05, 32.);
        let factor = next / shown;
        self.offset = around - (around - self.offset) * factor;
        self.zoom = Some(next);
    }
}

fn checkerboard(bounds: Bounds<Pixels>, clip: Bounds<Pixels>, window: &mut Window, color: Hsla) {
    let seen = bounds.intersect(&clip);
    if seen.size.width <= px(0.) || seen.size.height <= px(0.) {
        return;
    }
    let step = px(CHECK);
    let first = |from: Pixels, origin: Pixels| ((from - origin) / step) as usize;
    let count = |length: Pixels| (length / step).ceil() as usize + 1;
    let (column, row) = (
        first(seen.origin.x, bounds.origin.x),
        first(seen.origin.y, bounds.origin.y),
    );
    for y in row..row + count(seen.size.height) {
        for x in column..column + count(seen.size.width) {
            if (x + y) % 2 == 0 {
                continue;
            }
            let square = Bounds::new(
                bounds.origin + point(step * x as f32, step * y as f32),
                size(step, step),
            )
            .intersect(&seen);
            if square.size.width > px(0.) && square.size.height > px(0.) {
                window.paint_quad(fill(square, color));
            }
        }
    }
}

impl Render for Picture {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let size_of = self.image.clone().and_then(|image| {
            let sharper = if image.format == ImageFormat::Svg {
                SMOOTH_SVG_SCALE_FACTOR
            } else {
                1.
            };
            let size = image.use_render_image(window, cx)?.size(0);
            Some((
                i32::from(size.width) as f32 / sharper,
                i32::from(size.height) as f32 / sharper,
            ))
        });
        let area = self.area.clone();
        let measured = area.get().size;
        let (width, height) = size_of.unwrap_or_default();
        let fitted = if width > 0. && measured.width > px(0.) {
            (f32::from(measured.width - px(32.)) / width)
                .min(f32::from(measured.height - px(32.)) / height)
                .clamp(0.01, 1.)
        } else {
            1.
        };
        let shown = self.zoom.unwrap_or(fitted);
        let drawn = size(px(width * shown), px(height * shown));
        let centre = point(
            (measured.width - drawn.width) / 2.,
            (measured.height - drawn.height) / 2.,
        );
        if self.zoom.is_none() {
            self.offset = centre;
        }
        let origin = self.offset;
        let color = ink.raised;
        let this = cx.weak_entity();
        let board = canvas(
            move |bounds, window, _| {
                if area.replace(bounds) != bounds {
                    window.request_animation_frame();
                }
            },
            move |bounds, _, window, _| {
                let image = Bounds::new(bounds.origin + origin, drawn);
                checkerboard(image, bounds, window, color);
                window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                    if phase != DispatchPhase::Bubble || !bounds.contains(&window.mouse_position())
                    {
                        return;
                    }
                    let turned = event.delta.pixel_delta(px(20.)).y;
                    if turned == px(0.) {
                        return;
                    }
                    let factor = if turned > px(0.) { 1.2 } else { 1. / 1.2 };
                    let around = event.position - bounds.origin;
                    this.update(cx, |this, cx| {
                        this.zoom_by(factor, around, shown);
                        cx.notify();
                    })
                    .ok();
                    cx.stop_propagation();
                });
            },
        )
        .absolute()
        .size_full();
        let middle = point(measured.width / 2., measured.height / 2.);
        let button = |id: &'static str, label: &'static str| Button::new(id).xsmall().label(label);
        let facts = size_of.map(|_| {
            format!(
                "{width:.0} x {height:.0}, {}, {:.0}%",
                weight(self.weight),
                shown * 100.
            )
        });
        v_flex()
            .size_full()
            .child(
                div()
                    .id("picture")
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .cursor_grab()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, _, _| {
                            this.zoom = Some(shown);
                            this.held = Some(event.position);
                        }),
                    )
                    .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                        if let Some(held) = this.held
                            && event.dragging()
                        {
                            this.offset += event.position - held;
                            this.held = Some(event.position);
                            cx.notify();
                        }
                    }))
                    .child(board)
                    .children(
                        self.image
                            .clone()
                            .filter(|_| size_of.is_some())
                            .map(|image| {
                                img(image)
                                    .absolute()
                                    .left(origin.x)
                                    .top(origin.y)
                                    .w(drawn.width)
                                    .h(drawn.height)
                            }),
                    )
                    .children(self.problem.then(|| {
                        div()
                            .p_4()
                            .text_color(ink.muted)
                            .child("This picture could not be read")
                    })),
            )
            .child(
                h_flex()
                    .h(px(28.))
                    .flex_shrink_0()
                    .px_3()
                    .gap_1()
                    .border_t_1()
                    .border_color(ink.outline)
                    .text_size(px(11.5))
                    .text_color(ink.muted)
                    .child(div().flex_1().children(facts))
                    .child(button("fit", "Fit").on_click(cx.listener(|this, _, _, cx| {
                        this.zoom = None;
                        cx.notify();
                    })))
                    .child(button("actual", "Actual size").on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.zoom = Some(1.);
                            this.offset =
                                point(middle.x - px(width / 2.), middle.y - px(height / 2.));
                            cx.notify();
                        },
                    )))
                    .child(
                        button("smaller", "-").on_click(cx.listener(move |this, _, _, cx| {
                            this.zoom_by(1. / 1.25, middle, shown);
                            cx.notify();
                        })),
                    )
                    .child(
                        button("bigger", "+").on_click(cx.listener(move |this, _, _, cx| {
                            this.zoom_by(1.25, middle, shown);
                            cx.notify();
                        })),
                    ),
            )
    }
}

fn weight(bytes: usize) -> String {
    match bytes {
        0..1024 => format!("{bytes} bytes"),
        1024..1_048_576 => format!("{} KB", bytes / 1024),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::base64::decode;
    use std::prelude::v1::test;

    #[test]
    fn a_drawing_shows_only_the_pictures_it_holds() {
        let inside = r#"<image href="data:image/png;base64,AAAA"/>"#;
        let drawn = |body: &str| {
            let image = draw(&format!(
                r#"<!DOCTYPE svg [<!ENTITY far "//gate.test/a.png">]><svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink">{body}</svg>"#
            ));
            String::from_utf8(image.unwrap().bytes().to_vec()).unwrap()
        };
        assert!(drawn(inside).contains(inside));
        for (outside, left) in [
            (
                r#"<image href="//gate.test/a.png"/>"#,
                r#"<image href=""/>"#,
            ),
            (
                r#"<image xlink:href='C:\a.png'/>"#,
                "<image xlink:href=''/>",
            ),
            (r#"<feImage href = "&far;"/>"#, r#"<feImage href = ""/>"#),
        ] {
            let both = drawn(&format!("{outside}{inside}{outside}"));
            assert!(both.contains(&format!("{left}{inside}{left}")), "{both}");
        }
        assert!(picture(b"<html><body>Not found</body></html>".to_vec()).is_none());
    }

    #[test]
    fn a_page_shows_only_pictures_from_the_folder_it_is_in() {
        let root = std::env::temp_dir().join("garden");
        let near = |link: &str| within(&root, &root.join("docs"), link);
        assert_eq!(near("a.png"), Some(root.join("docs").join("a.png")));
        assert_eq!(near("../b/a.png"), Some(root.join("b").join("a.png")));
        for link in ["../../a.png", "../../garden2/a.png", "//gate.test/b/a.png"] {
            assert_eq!(near(link), None, "{link}");
        }
    }

    #[test]
    fn inline_pictures_are_decoded() {
        assert_eq!(decode("aGVs\nbG8=").unwrap(), b"hello");
        assert!(decode("*").is_none());
    }
}
