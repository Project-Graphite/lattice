use crate::theme::Ink;
use gpui_kit::{
    Hsla, Image, ImageFormat, Pixels, RenderImage, Rgba, Size, SvgRenderer, SvgTextFont, px, size,
};
use merman::svg::{RenderResourcePolicy, ResourceLimitId, SvgPipeline, TextStyle};
use merman::theme::{ThemeCompiler, ThemeSelection};
use merman::{MermaidConfig, OperationControl, Renderer, SvgEnvironment, SvgRequest};
use regex::{Captures, Regex};
use roxmltree::{Document, Node};
use serde_json::json;
use std::borrow::Cow;
use std::ptr;
use std::sync::{Arc, LazyLock};
use std::thread;
use std::time::Duration;

const LONGEST: usize = 20_000;
const DEEPEST: usize = 24;
const BUSIEST: usize = 2_000;
const THICKEST: f32 = 10.;
const WIDEST: f32 = 4_000.;
const LARGEST: f32 = 3_000_000.;
const SHARPEST: f32 = 1_000_000.;
const SMALLEST: i32 = 400;
const TIME: Duration = Duration::from_secs(1);
const STACK: usize = 16 << 20;
const FONT: &str = "Segoe UI";

#[derive(Clone, Copy)]
pub struct Look {
    pub ink: &'static Ink,
    pub text: f32,
}

impl PartialEq for Look {
    fn eq(&self, other: &Self) -> bool {
        ptr::eq(self.ink, other.ink) && self.text == other.text
    }
}

fn wide(image: &RenderImage) -> i32 {
    image.size(0).width.into()
}

pub struct Drawn {
    pub large: Arc<Image>,
    pub images: Vec<Arc<RenderImage>>,
    pub size: Size<Pixels>,
}

impl Drawn {
    pub fn shown_at(&self, width: f32) -> Arc<RenderImage> {
        let mut smaller = self.images.iter().rev();
        let fitting = smaller.find(|image| wide(image) as f32 > width);
        fitting.unwrap_or(&self.images[0]).clone()
    }

    pub fn cost(&self) -> usize {
        let images = self.images.iter().filter_map(|image| image.as_bytes(0));
        images.map(<[u8]>::len).sum::<usize>() + self.large.bytes().len()
    }
}

fn hex(colour: Hsla) -> String {
    format!("#{:06X}", u32::from(Rgba::from(colour)) >> 8)
}

fn points(length: &str) -> Option<f32> {
    length.trim_end_matches("px").parse().ok()
}

fn is_slow(name: &str, value: &str) -> bool {
    match name {
        "filter" | "isolation" | "mix-blend-mode" | "opacity" | "transform" => true,
        "stroke-width" => points(value).is_none_or(|width| width > THICKEST),
        "stroke-dasharray" if value != "none" => {
            let dashes = value.split([',', ' ']).filter(|dash| !dash.is_empty());
            let dashes = dashes.map(points).collect::<Option<Vec<_>>>();
            dashes.is_none_or(|dashes| {
                let whole = dashes.iter().sum::<f32>();
                whole > 0. && whole < dashes.len() as f32
            })
        }
        _ => false,
    }
}

fn without_slow(style: &str) -> Cow<'_, str> {
    static SLOW: LazyLock<Regex> = LazyLock::new(|| {
        let names =
            "filter|isolation|mix-blend-mode|opacity|stroke-dasharray|stroke-width|transform";
        Regex::new(&format!(r"(^|[;{{\s])(({names})\s*:\s*([^;!}}]+))"))
            .expect("the pattern is right")
    });
    SLOW.replace_all(style, |found: &Captures| {
        let (before, whole, value) = (&found[1], &found[2], found[4].trim());
        match &found[3] {
            "opacity" if points(value) == Some(0.) => format!("{before}display:none"),
            name if is_slow(name, value) => format!("{before}x-{whole}"),
            _ => found[0].to_owned(),
        }
    })
}

struct Paints {
    canvas: String,
    group: String,
    node: String,
    strong: String,
    border: String,
    words: String,
}

impl Paints {
    fn of(ink: &Ink) -> Self {
        Self {
            canvas: hex(ink.background),
            group: hex(ink.surface),
            node: hex(ink.raised),
            strong: hex(ink.overlay),
            border: hex(ink.muted),
            words: hex(ink.text),
        }
    }

    fn theme(&self, size: f32) -> Vec<u8> {
        let Self {
            canvas,
            group,
            node,
            strong,
            border,
            words,
        } = self;
        json!({
            "schema_version": 2,
            "id": "lattice",
            "typography": {
                "sans": [FONT, "sans-serif"],
                "code_family": "sans",
                "base_size_px": size,
                "title_weight": 600,
                "label_weight": 400,
            },
            "form": {
                "density": "balanced",
                "radius": 6,
                "container_radius": 8,
                "stroke_width": 1,
                "connector_width": 1.25,
                "elevation": "flat",
            },
            "appearances": { "dark": {
                "seed": {
                    "canvas": canvas,
                    "surface": node,
                    "ink": words,
                    "accent": words,
                    "callout": strong,
                },
                "roles": {
                    "surface.container": group,
                    "surface.emphasis": strong,
                    "stroke.border": border,
                    "stroke.connector": words,
                    "stroke.guide": border,
                    "text.muted": words,
                    "text.title": words,
                    "text.callout": words,
                    "text.on_emphasis": words,
                },
            } },
        })
        .to_string()
        .into_bytes()
    }

    fn own<'a>(&'a self, what: &str, colour: &str, is_words: bool) -> Option<&'a str> {
        let colour = colour.trim();
        let Self {
            canvas,
            group,
            node,
            strong,
            border,
            words,
        } = self;
        let is_ours = [canvas, group, node, strong, border, words]
            .into_iter()
            .any(|ours| ours.eq_ignore_ascii_case(colour))
            || [
                "none",
                "transparent",
                "currentcolor",
                "inherit",
                "#00000000",
            ]
            .iter()
            .any(|plain| plain.eq_ignore_ascii_case(colour));
        match what {
            _ if is_ours => None,
            "fill" if !is_words => Some(strong),
            _ => Some(words),
        }
    }

    fn style(&self, style: &str, is_words: bool) -> String {
        static COLOUR: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"(?i)(^|[;{\s])(fill|stroke|color)(\s*:\s*)([^;!}]+)")
                .expect("the pattern is right")
        });
        COLOUR
            .replace_all(&without_slow(style), |found: &Captures| {
                match self.own(&found[2].to_ascii_lowercase(), &found[4], is_words) {
                    Some(colour) => format!("{}{}{}{colour}", &found[1], &found[2], &found[3]),
                    None => found[0].to_owned(),
                }
            })
            .into_owned()
    }

    fn sheet(&self, sheet: &str) -> String {
        static RULE: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"([^{}]*)\{([^{}]*)\}").expect("the pattern is right"));
        RULE.replace_all(sheet, |found: &Captures| {
            let is_words = ["text", "span"]
                .iter()
                .any(|words| found[1].trim_end().ends_with(words));
            format!("{}{{{}}}", &found[1], self.style(&found[2], is_words))
        })
        .into_owned()
    }

    fn clean(&self, svg: &str) -> Option<(String, Size<Pixels>)> {
        let document = Document::parse(svg).ok()?;
        let whole = document.root_element().attribute("viewBox")?;
        let sides = whole
            .split_whitespace()
            .filter_map(|side| side.parse::<f32>().ok())
            .collect::<Vec<_>>();
        let &[_, _, wide, high] = sides.as_slice() else {
            return None;
        };
        let parts = document.descendants().filter(Node::is_element).count();
        if wide.max(high) > WIDEST || wide * high > LARGEST || parts > BUSIEST {
            return None;
        }
        let mut changes = Vec::new();
        for node in document.descendants() {
            let name = node.tag_name().name();
            let is_words = matches!(name, "text" | "tspan")
                || node.ancestors().any(|around| around.has_tag_name("marker"));
            changes.extend(node.attributes().filter_map(|attribute| {
                let value = attribute.value();
                let changed = match attribute.name() {
                    "href" => (!value.starts_with('#')).then(String::new),
                    what @ ("fill" | "stroke") => self.own(what, value, is_words).map(String::from),
                    "filter" => Some("none".to_owned()),
                    "style" => Some(self.style(&svg[attribute.range_value()], is_words)),
                    _ => None,
                };
                Some((attribute.range_value(), changed?))
            }));
            if name == "style" {
                let words = node.children().filter(|child| child.is_text());
                changes.extend(words.map(|text| (text.range(), self.sheet(&svg[text.range()]))));
            }
        }
        let mut cleaned = svg.to_owned();
        changes.sort_by_key(|(place, _)| std::cmp::Reverse(place.start));
        for (place, change) in changes {
            cleaned.replace_range(place, &change);
        }
        Some((cleaned, size(px(wide), px(high))))
    }
}

fn draw(source: &str, look: Look, time: Duration, renderer: &SvgRenderer) -> Option<Drawn> {
    let paints = Paints::of(look.ink);
    let theme = ThemeCompiler::new().compile_json(&paints.theme(look.text), None);
    let limits = RenderResourcePolicy::interactive()
        .with_limit(ResourceLimitId::MaxSourceBytes, LONGEST)
        .ok()?
        .with_limit(ResourceLimitId::MaxModelNestingDepth, DEEPEST)
        .ok()?;
    let measuring = renderer.clone();
    let width = move |text: &str, style: &TextStyle| {
        let font = SvgTextFont {
            family: style.font_family.as_deref().unwrap_or(FONT),
            size: style.font_size as f32,
            weight: style.font_weight.as_deref().unwrap_or("400"),
            style: "normal",
        };
        measuring
            .measure_text_width(text, &font)
            .ok()
            .map(f64::from)
    };
    width("a", &TextStyle::default())?;
    let request = SvgRequest::default()
        .with_environment(
            SvgEnvironment::deterministic()
                .with_resource_policy(limits)
                .with_line_width_measurer(width),
        )
        .with_native_theme(ThemeSelection::compiled(theme.ok()?))
        .with_pipeline(SvgPipeline::resvg_safe());
    let settled = json!({ "secure": [
        "altFontFamily", "darkMode", "elk", "flowchart", "fontFamily", "fontSize", "htmlLabels",
        "layout", "look", "sequence", "theme", "themeVariables",
    ] });
    let drawn = Renderer::builder()
        .with_site_config(MermaidConfig::from_value(settled))
        .build()
        .ok()?
        .render_svg_with(source, request, OperationControl::new().with_deadline(time))
        .ok()?;
    let (svg, size) = paints.clean(drawn.svg())?;
    let svg = svg.into_bytes();
    let parsed = renderer.parse_svg(&svg).ok()?;
    let area = f32::from(size.width) * f32::from(size.height);
    let mut scale = (SHARPEST / area).sqrt().min(1.);
    let mut images = vec![renderer.render_parsed(&parsed, scale).ok()?];
    while images.last().is_some_and(|image| wide(image) > SMALLEST) {
        scale /= 2.;
        images.push(renderer.render_parsed(&parsed, scale).ok()?);
    }
    Some(Drawn {
        images,
        large: Arc::new(Image::from_bytes(ImageFormat::Svg, svg)),
        size,
    })
}

fn apart<T: Send + 'static>(work: impl FnOnce() -> Option<T> + Send + 'static) -> Option<T> {
    thread::Builder::new()
        .name("diagram".to_owned())
        .stack_size(STACK)
        .spawn(work)
        .ok()?
        .join()
        .ok()?
}

pub fn drawn(source: String, look: Look, renderer: SvgRenderer) -> Option<Drawn> {
    apart(move || draw(&source, look, TIME, &renderer))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{self, themes};
    use gpui_kit::TestAppContext;
    use std::fs;
    use std::prelude::v1::test;
    use std::time::Instant;

    const LEADS_OUT: &str = r#"flowchart LR
    A["<img src='file://server/share/a.png'/> <script>alert(1)</script>"] --> B@{ img: "//server/share/b.png", label: "Gate", h: 60 }
    B --> C@{ img: "https://orchard.invalid/c.png", label: "Web" }
    C --> D@{ img: "data:image/svg+xml;base64,PHN2Zy8+", label: "Inside" }
    D --> E["fa:fa-leaf Leaf"] --> F@{ icon: "fa:star", label: "Star" }
    click A href "https://orchard.invalid/" _blank
    click B call open()
    click C "file://server/share/d"
    style F fill:url(https://orchard.invalid/e.svg)"#;
    const PAINTED: &str = "flowchart LR
    A[Pick] --> B[Sort]:::warm --> C[Sell]
    classDef warm fill:#f96,stroke:#00f,color:lime
    style A fill:#f9f,stroke:red,stroke-width:4px
    linkStyle 0 stroke:#ff3,stroke-width:4px";
    const BOXED: &str = "sequenceDiagram
    box Purple Orchard
    participant A
    participant B
    end
    rect rgb(20, 255, 20)
    A->>+B: Ask
    B-->>-A: Tell
    end";

    fn pens(cx: &mut TestAppContext) -> ([Look; 2], SvgRenderer) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            theme::init(Default::default(), cx);
            let theme = &themes(cx)[0];
            let looks = [&theme.dark.ink, &theme.light.ink].map(|ink| Look { ink, text: 15. });
            (looks, cx.svg_renderer())
        })
    }

    fn written(drawn: &Drawn) -> &str {
        str::from_utf8(drawn.large.bytes()).unwrap()
    }

    fn most_colourful(image: &RenderImage) -> u8 {
        let (pixels, _) = image.as_bytes(0).unwrap().as_chunks::<4>();
        let spreads = pixels
            .iter()
            .map(|[blue, green, red, _]| red.max(green).max(blue) - red.min(green).min(blue));
        spreads.max().unwrap()
    }

    #[gpui_kit::test]
    fn a_diagram_has_the_colours_of_the_theme_and_no_others(cx: &mut TestAppContext) {
        let (looks, renderer) = pens(cx);
        for look in looks {
            for source in [PAINTED, BOXED, LEADS_OUT] {
                let drawn = drawn(source.to_owned(), look, renderer.clone()).unwrap();
                assert!(most_colourful(&drawn.images[0]) < 20, "{source}");
                assert!(written(&drawn).contains(&hex(look.ink.text)));
            }
        }
    }

    #[gpui_kit::test]
    fn an_arrow_of_its_own_colour_is_as_clear_as_the_others(cx: &mut TestAppContext) {
        let ([look, _], renderer) = pens(cx);
        let drawn = drawn(PAINTED.to_owned(), look, renderer).unwrap();
        let drawing = Document::parse(written(&drawn)).unwrap();
        let heads = drawing
            .descendants()
            .filter(|node| node.ancestors().any(|around| around.has_tag_name("marker")))
            .filter_map(|node| node.attribute("fill").or(node.attribute("style")))
            .collect::<Vec<_>>();
        assert!(!heads.is_empty());
        let shape = Paints::of(look.ink).strong;
        assert!(heads.iter().all(|head| !head.contains(&shape)), "{heads:?}");
    }

    #[gpui_kit::test]
    fn nothing_in_a_diagram_leads_out_of_it(cx: &mut TestAppContext) {
        let ([look, _], renderer) = pens(cx);
        let drawn = drawn(LEADS_OUT.to_owned(), look, renderer).unwrap();
        let drawing = Document::parse(written(&drawn)).unwrap();
        for node in drawing.descendants() {
            let name = node.tag_name().name();
            assert!(!["script", "foreignObject"].contains(&name));
            let sheet = node.text().filter(|_| name == "style").unwrap_or_default();
            assert!(!sheet.contains("@import") && !sheet.contains("url("));
            for attribute in node.attributes() {
                let value = attribute.value();
                if attribute.name() == "href" {
                    assert!(value.is_empty() || value.starts_with('#'), "{value}");
                }
                assert!(value.split("url(").skip(1).all(|to| to.starts_with('#')));
                assert!(!value.contains("server") && !value.contains("orchard.invalid"));
            }
        }
    }

    #[gpui_kit::test]
    fn a_file_named_in_a_drawing_is_not_opened(cx: &mut TestAppContext) {
        let ([look, _], renderer) = pens(cx);
        let folder =
            std::env::temp_dir().join(format!("lattice-diagram-file-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let red = r#"<svg xmlns="http://www.w3.org/2000/svg" width="9" height="9"><rect width="9" height="9" fill="red"/></svg>"#;
        let file = folder.join("gate.svg");
        fs::write(&file, red).unwrap();
        for link in ["href", "xlink:href"] {
            let drawing = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 9 9"><image {link}="{}" width="9" height="9"/></svg>"#,
                file.display()
            );
            let shown = |drawing: &str| {
                let image = renderer.render_single_frame(drawing.as_bytes(), 1.);
                most_colourful(&image.unwrap())
            };
            let (cleaned, _) = Paints::of(look.ink).clean(&drawing).unwrap();
            assert_eq!((shown(&drawing), shown(&cleaned)), (255, 0));
        }
        fs::remove_dir_all(folder).unwrap();
    }

    #[gpui_kit::test]
    fn a_diagram_does_not_choose_how_it_is_drawn(cx: &mut TestAppContext) {
        let ([look, _], renderer) = pens(cx);
        let draws = |source: String| {
            let drawn = drawn(source, look, renderer.clone()).unwrap();
            written(&drawn).to_owned()
        };
        let wishes = json!({
            "theme": "forest",
            "themeVariables": { "primaryColor": "#ff0000", "fontSize": "40px" },
            "themeCSS": ".node rect { fill: red }",
            "fontFamily": "Comic Sans MS",
            "fontSize": 40,
            "darkMode": false,
            "look": "handDrawn",
            "layout": "elk",
            "htmlLabels": true,
            "securityLevel": "loose",
            "secure": [],
            "flowchart": { "nodeSpacing": 400, "htmlLabels": true },
            "sequence": { "actorMargin": 400 },
        });
        for plain in [
            "flowchart LR\nA[Pick] --> B[Sort]",
            "sequenceDiagram\nA->>B: Ask",
        ] {
            let usual = draws(plain.to_owned());
            assert_eq!(draws(format!("%%{{init: {wishes}}}%%\n{plain}")), usual);
            assert_eq!(draws(format!("---\nconfig: {wishes}\n---\n{plain}")), usual);
        }
    }

    #[gpui_kit::test]
    fn what_takes_long_to_paint_is_left_out(cx: &mut TestAppContext) {
        let ([look, _], renderer) = pens(cx);
        let paints = Paints::of(look.ink);
        for (asked, painted) in [
            ("opacity:0.5", "x-opacity:0.5"),
            ("opacity:0 !important", "display:none!important"),
            (
                "fill:none;filter: blur(9px)",
                "fill:none;x-filter: blur(9px)",
            ),
            ("transform:scale(9)", "x-transform:scale(9)"),
            ("isolation:isolate", "x-isolation:isolate"),
            ("mix-blend-mode:hue", "x-mix-blend-mode:hue"),
            ("fill-opacity:0.5", "fill-opacity:0.5"),
            ("stroke-width:4px", "stroke-width:4px"),
            ("stroke-width:11px", "x-stroke-width:11px"),
            ("stroke-width:9em", "x-stroke-width:9em"),
            ("stroke-dasharray:none", "stroke-dasharray:none"),
            ("stroke-dasharray:0", "stroke-dasharray:0"),
            ("stroke-dasharray:5 5", "stroke-dasharray:5 5"),
            (
                "stroke-dasharray:0 0 2 2 2 4",
                "stroke-dasharray:0 0 2 2 2 4",
            ),
            ("stroke-dasharray:0.9", "x-stroke-dasharray:0.9"),
            ("stroke-dasharray:1%", "x-stroke-dasharray:1%"),
        ] {
            assert_eq!(paints.style(asked, false), painted);
        }
        let link = |link: &str, style: &str| {
            let source = format!("flowchart LR\nA {link} B\n{style}");
            drawn(source, look, renderer.clone()).unwrap()
        };
        let pixels = |drawn: &Drawn| drawn.images[0].as_bytes(0).unwrap().to_vec();
        let solid = pixels(&link("-->", ""));
        let slow = "stroke-dasharray:0.001,filter:blur(9px),transform:scale(9),opacity:0.5";
        let slow = link(
            "-->",
            &format!("classDef default {slow}\nlinkStyle 0 {slow}"),
        );
        assert!(pixels(&slow) == solid);
        assert!(pixels(&link("-.->", "")) != solid);
        assert_ne!(
            pixels(&link("-->", "linkStyle 0 stroke-dasharray:5 5")),
            solid
        );
    }

    #[gpui_kit::test]
    fn what_cannot_be_drawn_gives_nothing(cx: &mut TestAppContext) {
        let ([look, _], renderer) = pens(cx);
        let many =
            |count: usize, line: &dyn Fn(usize) -> String| (0..count).map(line).collect::<String>();
        let flow = |rest: String| format!("flowchart LR\n{rest}\n");
        let noted = |most: usize| flow("%% plum\n".repeat(most / 8 - 3) + "A");
        let nested = |deep: usize| {
            let opened = many(deep, &|at| format!("subgraph s{at}\n"));
            flow(opened + "A\n" + &"end\n".repeat(deep))
        };
        let linked = |most: usize| {
            let row = |side: &str| {
                (0..most)
                    .map(|at| format!("{side}{at}"))
                    .collect::<Vec<_>>()
            };
            flow(
                [row("a"), row("b")]
                    .map(|row| row.join(" & "))
                    .join(" --> "),
            )
        };
        for (what, source) in [
            ("long", noted(LONGEST)),
            (
                "wide",
                flow(many(9, &|at| format!("{at} --> {}\n", at + 1))),
            ),
            ("deep", nested(DEEPEST)),
            ("busy", linked(12)),
        ] {
            assert!(drawn(source, look, renderer.clone()).is_some(), "{what}");
        }
        let started = Instant::now();
        for (what, source) in [
            ("empty", String::new()),
            ("no diagram", "Where is the orchard gate?".to_owned()),
            ("another kind", "pie\n\"Plums\": 3".to_owned()),
            ("a mistake", flow("A[Pick --> B{Sort".to_owned())),
            ("too long", noted(LONGEST * 2)),
            (
                "too wide",
                flow(many(99, &|at| format!("{at} --> {}\n", at + 1))),
            ),
            ("too deep", nested(DEEPEST + 1)),
            ("much too deep", nested(900)),
            ("too busy", linked(24)),
            ("too slow", flow(format!("A[{}]", "plum ".repeat(3_900)))),
            (
                "brackets",
                flow(format!("A{}b{}", "[".repeat(9_000), "]".repeat(9_000))),
            ),
            (
                "settings",
                format!(
                    "%%{{init: {}1{}}}%%\n",
                    "{\"a\":".repeat(3_000),
                    "}".repeat(3_000)
                ),
            ),
        ] {
            assert!(drawn(source, look, renderer.clone()).is_none(), "{what}");
        }
        assert!(started.elapsed() < TIME * 5);
        let in_time = |time| draw(PAINTED, look, time, &renderer).is_some();
        assert!(in_time(TIME) && !in_time(Duration::ZERO));
    }

    #[gpui_kit::test]
    fn a_diagram_made_smaller_is_never_shrunk_by_more_than_half(cx: &mut TestAppContext) {
        let ([look, _], renderer) = pens(cx);
        let drawn = drawn(PAINTED.to_owned(), look, renderer).unwrap();
        let whole = f32::from(drawn.size.width);
        for shown in [whole, whole * 0.9, whole * 0.6, whole * 0.45] {
            let image = drawn.shown_at(shown);
            let shrunk = wide(&image) as f32 / shown;
            assert!(shrunk > 1. && shrunk <= 2.01, "{shown}: {shrunk}");
        }
        let largest = drawn.shown_at(whole * 3.);
        assert_eq!(largest.id, drawn.images[0].id);
    }

    #[test]
    fn a_panic_does_not_leave_its_thread() {
        assert_eq!(apart(|| Some(3)), Some(3));
        assert_eq!(apart(|| -> Option<i32> { panic!("made up") }), None);
    }
}
