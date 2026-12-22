use crate::theme::ink;
use gpui_kit::component::button::Button;
use gpui_kit::component::{Sizable, h_flex, v_flex};
use gpui_kit::*;
use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

const CHECK: f32 = 10.;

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
    match super::extension(path).as_str() {
        "jpg" | "jpeg" => ImageFormat::Jpeg,
        "gif" => ImageFormat::Gif,
        "webp" => ImageFormat::Webp,
        "bmp" => ImageFormat::Bmp,
        "ico" => ImageFormat::Ico,
        _ => ImageFormat::Png,
    }
}

pub fn inline_picture(link: &SharedUri) -> ImageSource {
    let bytes = link
        .split_once("base64,")
        .and_then(|(_, data)| from_base64(data))
        .unwrap_or_default();
    let format = if link.starts_with("data:image/svg") {
        ImageFormat::Svg
    } else if link.starts_with("data:image/jpeg") {
        ImageFormat::Jpeg
    } else {
        ImageFormat::Png
    };
    Arc::new(Image::from_bytes(format, bytes)).into()
}

fn from_base64(data: &str) -> Option<Vec<u8>> {
    let mut bytes = Vec::with_capacity(data.len() / 4 * 3);
    let (mut held, mut bits) = (0u32, 0);
    for c in data.bytes().filter(|c| !c.is_ascii_whitespace()) {
        let value = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => return None,
        };
        held = held << 6 | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            bytes.push((held >> bits) as u8);
        }
    }
    Some(bytes)
}

impl Picture {
    fn empty() -> Self {
        Self {
            image: None,
            weight: 0,
            problem: false,
            zoom: None,
            offset: Point::default(),
            held: None,
            area: Rc::default(),
            _reading: None,
        }
    }

    pub fn new(path: PathBuf, cx: &mut Context<Self>) -> Self {
        let kind = format(&path);
        let reading = cx.background_spawn(async move { std::fs::read(path) });
        let task = cx.spawn(async move |this, cx| {
            let read = reading.await;
            this.update(cx, |this, cx| {
                match read {
                    Ok(bytes) => this.take(kind, bytes),
                    Err(_) => this.problem = true,
                }
                cx.notify();
            })
            .ok();
        });
        Self {
            _reading: Some(task),
            ..Self::empty()
        }
    }

    pub fn drawing(source: &str) -> Self {
        let mut picture = Self::empty();
        picture.take(ImageFormat::Svg, source.as_bytes().to_vec());
        picture
    }

    pub fn redraw(&mut self, source: &str, cx: &mut Context<Self>) {
        self.take(ImageFormat::Svg, source.as_bytes().to_vec());
        cx.notify();
    }

    fn take(&mut self, format: ImageFormat, bytes: Vec<u8>) {
        self.weight = bytes.len();
        self.image = Some(Arc::new(Image::from_bytes(format, bytes)));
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
    use super::from_base64;

    #[test]
    fn inline_pictures_are_decoded() {
        assert_eq!(from_base64("aGVs\nbG8=").unwrap(), b"hello");
        assert!(from_base64("*").is_none());
    }
}
