use super::SessionTab;
use super::board::{Pair, nudged};
use super::entries::image_of;
use crate::agents::steps::Picture;
use crate::agents::transcript::Entry;
use crate::system::WINDOW_BUTTONS;
use crate::theme::{corner, ink};
use crate::ui::composer::ending;
use crate::ui::motion::fade;
use crate::ui::parts::{HubExt, Pressed, after};
use crate::ui::scroll::Scrolls;
use crate::ui::viewer::media;
use crate::ui::workspace::window_controls;
use crate::ui::{Hub, tool};
use gpui_kit::assets::IconName;
use gpui_kit::base::{VirtualListScrollHandle, virtual_list};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::collections::HashMap;
use std::fs;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

const SMALL: Pixels = px(88.);
const SLOT: Pixels = px(96.);
const HEAD: Pixels = px(37.);
const MARGIN: Pixels = px(16.);

pub struct Gallery {
    hub: Entity<Hub>,
    folder: PathBuf,
    pictures: Vec<Picture>,
    images: HashMap<usize, Arc<Image>>,
    at: usize,
    large: Entity<media::Picture>,
    compared: Option<(Pair, f32)>,
    pub(super) focus: FocusHandle,
    scroll: VirtualListScrollHandle,
    _closing: Subscription,
}

impl EventEmitter<DismissEvent> for Gallery {}

fn among_its_kind(entries: &[Entry], picture: &Picture) -> Option<(Vec<Picture>, usize)> {
    let sent = entries.iter().filter_map(|entry| match entry {
        Entry::Picture(picture) => Some(picture),
        _ => None,
    });
    let seen = entries.iter().filter_map(|entry| match entry {
        Entry::Step(step) => Some(&step.outcome.as_ref()?.pictures),
        _ => None,
    });
    let kinds: [Vec<Picture>; 2] = [sent.cloned().collect(), seen.flatten().cloned().collect()];
    kinds.into_iter().find_map(|pictures| {
        let at = pictures.iter().position(|one| Arc::ptr_eq(one, picture))?;
        Some((pictures, at))
    })
}

impl SessionTab {
    pub(super) fn enlarge(
        &mut self,
        picture: &Picture,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((pictures, at)) = among_its_kind(&self.said().entries, picture) else {
            return;
        };
        self.open_large(pictures, at, Arc::new(image_of(picture)), window, cx);
    }

    pub fn shows_a_picture(&self) -> bool {
        self.gallery.is_some()
    }

    pub(in crate::ui) fn open_large(
        &mut self,
        pictures: Vec<Picture>,
        at: usize,
        image: Arc<Image>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (hub, folder) = (self.hub.clone(), self.cwd.clone());
        let folder = folder.unwrap_or_else(|| hub.read(cx).paths.home.clone());
        let known = self.unfolded.known_pictures();
        let scroll = VirtualListScrollHandle::new();
        scroll.scroll_to_item(at, ScrollStrategy::Center);
        let gallery = cx.new(|cx| Gallery {
            _closing: cx.on_release(move |this: &mut Gallery, cx| {
                for (_, image) in this.images.drain() {
                    if !known.contains(&image.id()) {
                        image.remove_asset(cx);
                    }
                }
                if let Some((pair, _)) = &mut this.compared {
                    pair.let_go(cx);
                }
            }),
            hub,
            folder,
            pictures,
            images: HashMap::from([(at, image.clone())]),
            at,
            large: cx.new(|_| media::Picture::of(image)),
            compared: None,
            focus: cx.focus_handle(),
            scroll,
        });
        let closing = cx.subscribe_in(&gallery, window, |this, _, _: &DismissEvent, window, cx| {
            this.gallery = None;
            this.focus(window, cx);
            cx.notify();
        });
        window.focus(&gallery.read(cx).focus.clone(), cx);
        self.gallery = Some((gallery, closing));
        cx.notify();
    }

    pub(super) fn open_compared(
        &mut self,
        pair: Pair,
        line: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_large(Vec::new(), 0, Arc::new(Image::empty()), window, cx);
        if let Some((gallery, _)) = &self.gallery {
            gallery.update(cx, |gallery, _| gallery.compared = Some((pair, line)));
        }
    }
}

impl Gallery {
    fn image(&mut self, at: usize) -> Arc<Image> {
        let picture = &self.pictures[at];
        let image = self.images.entry(at);
        image.or_insert_with(|| Arc::new(image_of(picture))).clone()
    }

    fn show(&mut self, at: usize, cx: &mut Context<Self>) {
        let image = self.image(at);
        self.at = at;
        self.large = cx.new(|_| media::Picture::of(image));
        self.scroll.scroll_to_item(at, ScrollStrategy::Center);
        cx.notify();
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let at = (self.at as isize + by).rem_euclid(self.pictures.len() as isize);
        self.show(at as usize, cx);
    }

    fn draw_line(&mut self, to: f32, cx: &mut Context<Self>) {
        if let Some((_, line)) = &mut self.compared {
            *line = to;
        }
        cx.notify();
    }

    fn compared(
        &self,
        pair: &Pair,
        line: f32,
        room: Size<Pixels>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let frame = pair.frame();
        let scale = (room.width / frame.width).min(room.height / frame.height);
        let frame = frame.map(|side| side * scale.min(1.));
        let gallery = cx.weak_entity();
        let shown = pair
            .clone()
            .view("compared-large", line, cx, move |line, _, cx| {
                gallery.update(cx, |this, cx| this.draw_line(line, cx)).ok();
            });
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(div().w(frame.width).h(frame.height).child(shown))
            .into_any_element()
    }

    fn key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let line = self.compared.as_ref().map(|(_, line)| *line);
        match event.keystroke.key.as_str() {
            key @ ("left" | "right") if let Some(line) = line => {
                self.draw_line(nudged(line, key == "right"), cx);
            }
            "home" if line.is_some() => self.draw_line(0., cx),
            "end" if line.is_some() => self.draw_line(1., cx),
            "up" | "down" if line.is_some() => {}
            "left" | "up" => self.step(-1, cx),
            "right" | "down" => self.step(1, cx),
            "escape" => cx.emit(DismissEvent),
            _ => return,
        }
        cx.stop_propagation();
    }

    pub(super) fn save(&mut self, cx: &mut Context<Self>) {
        let (picture, image) = (self.pictures[self.at].clone(), self.image(self.at));
        let name = format!("picture-{}.{}", self.at + 1, ending(image.format));
        let chosen = cx.prompt_for_new_path(&self.folder, Some(&name));
        let writing = cx.background_spawn(async move {
            match chosen.await {
                Ok(Ok(Some(path))) => fs::write(path, picture.as_slice()),
                _ => Ok(()),
            }
        });
        after(writing, cx, |this, written, cx| {
            if let Err(problem) = written {
                this.hub
                    .fail(format!("Couldn't save picture: {problem}"), cx);
            }
        })
        .detach();
    }

    fn others(&self, is_tall: bool, cx: &Context<Self>) -> Div {
        let ink = ink(cx);
        let along = if is_tall {
            Axis::Horizontal
        } else {
            Axis::Vertical
        };
        div()
            .map(|this| match is_tall {
                true => this.h(SMALL + px(16.)).w_full().border_t_1(),
                false => this.w(SMALL + px(16.)).h_full().border_l_1(),
            })
            .flex_shrink_0()
            .border_color(ink.outline)
            .child(
                virtual_list(
                    cx.entity(),
                    "pictures",
                    along,
                    Rc::new(vec![size(SLOT, SLOT); self.pictures.len()]),
                    move |this, range: Range<usize>, _, cx| {
                        range
                            .map(|at| {
                                let image = this.image(at);
                                div().p_1().child(
                                    div()
                                        .id(("small", at))
                                        .pressable(format!("Picture {}", at + 1), ink)
                                        .size(SMALL)
                                        .p_0p5()
                                        .rounded(corner(8.))
                                        .border_1()
                                        .border_color(match at == this.at {
                                            true => ink.text,
                                            false => transparent_black(),
                                        })
                                        .cursor_pointer()
                                        .hover(|style| style.bg(ink.raised))
                                        .child(
                                            img(image)
                                                .size(SMALL - px(6.))
                                                .aspect_square()
                                                .object_fit(ObjectFit::Cover)
                                                .rounded(corner(6.)),
                                        )
                                        .on_click(
                                            cx.listener(move |this, _, _, cx| this.show(at, cx)),
                                        ),
                                )
                            })
                            .collect()
                    },
                )
                .size_full()
                .scrolls_by(&self.scroll)
                .along(along)
                .slim(),
            )
    }
}

impl Render for Gallery {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let is_tall = self.hub.read(cx).is_tall(window);
        let count = self.pictures.len();
        let whole = window.viewport_size();
        let room = whole - size(MARGIN * 2., HEAD + MARGIN * 2.);
        let compared = self.compared.as_ref();
        let shown = match compared {
            Some((pair, line)) => self.compared(pair, *line, room, cx),
            None => self.large.clone().into_any_element(),
        };
        let told = match compared {
            Some(_) => Some("Before and after".to_owned()),
            None => (count > 1).then(|| format!("{} of {count}", self.at + 1)),
        };
        let content = v_flex()
            .id("gallery")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .occlude()
            .w(whole.width)
            .h(whole.height)
            .bg(ink.background)
            .child(
                h_flex()
                    .relative()
                    .h(HEAD)
                    .flex_shrink_0()
                    .pl_4()
                    .pr(px(WINDOW_BUTTONS + 8.))
                    .gap_2()
                    .border_b_1()
                    .border_color(ink.outline)
                    .text_size(px(13.))
                    .text_color(ink.muted)
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .w_full()
                            .child(window_controls()),
                    )
                    .child(div().flex_1().children(told))
                    .child(
                        h_flex()
                            .occlude()
                            .gap_2()
                            .children(compared.is_none().then(|| {
                                tool("save-picture", IconName::Save, "Save picture")
                                    .on_click(cx.listener(|this, _, _, cx| this.save(cx)))
                            }))
                            .child(
                                tool("close-picture", IconName::Close, "Close it. Esc")
                                    .on_click(cx.listener(|_, _, _, cx| cx.emit(DismissEvent))),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .when(is_tall, Styled::flex_col)
                    .flex_1()
                    .min_h_0()
                    .child(div().flex_1().min_w_0().min_h_0().child(shown))
                    .when(count > 1, |this| this.child(self.others(is_tall, cx))),
            );
        deferred(
            anchored()
                .position(Point::default())
                .child(fade("gallery-in", content)),
        )
        .with_priority(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::steps::{Outcome, Step};
    use crate::ui::session::glance::Glance;
    use crate::ui::session::link::tests::Wire;
    use crate::ui::session::tests::Told;
    use gpui_kit::TestAppContext;
    use std::prelude::v1::test;

    #[gpui_kit::test]
    fn a_picture_opens_large_and_the_keys_go_to_the_others(cx: &mut TestAppContext) {
        let mut told = Told::new("gallery", cx);
        let hub = told.hub.clone();
        let tab = told.cx.update(|window, cx| {
            cx.new(|cx| SessionTab::past(hub.clone(), "gate".to_owned(), window, cx))
        });
        told.show(&tab);
        told.cx
            .update(|window, cx| tab.update(cx, |tab, cx| tab.show(true, window, cx)));
        told.until(|cx| tab.read_with(cx, |tab, _| tab.said().entries.len() == 121));
        let pictures = [1, 2, 3].map(|end| Picture::new(vec![0x89, b'P', b'N', b'G', end]));
        tab.update(told.cx, |tab, cx| {
            let drawn = pictures.clone().map(Entry::Picture);
            tab.conversation.entries.extend(drawn);
            tab.arrange();
            cx.notify();
        });
        told.cx.update(|window, cx| {
            tab.update(cx, |tab, cx| tab.enlarge(&pictures[2], window, cx));
        });
        let mut press = |keys: &str| {
            told.cx
                .update(|window, cx| tab.update(cx, |tab, cx| tab.focus(window, cx)));
            told.cx.simulate_keystrokes(keys);
            tab.read_with(told.cx, |tab, cx| Some(tab.gallery.as_ref()?.0.read(cx).at))
        };
        assert_eq!(press("left"), Some(1));
        assert_eq!(press("right a right"), Some(0));
        assert_eq!(press("up"), Some(2));
        assert_eq!(press("escape"), None);
        let written = |tab: &SessionTab, cx: &App| tab.composer.read(cx).text(cx);
        assert_eq!(tab.read_with(told.cx, written), "");
        drop((tab, hub));
        told.end();
    }

    #[gpui_kit::test]
    fn a_picture_opens_among_its_own_kind(cx: &mut TestAppContext) {
        let mut told = Told::new("gallery-kinds", cx);
        let wire = Wire::new(&mut told, None);
        let [yours, first, second, yours_too, third] =
            [1, 2, 3, 4, 5].map(|end| Picture::new(vec![0x89, b'P', b'N', b'G', end]));
        let looked = |pictures: &[&Picture]| {
            Entry::Step(Box::new(Step {
                outcome: Some(Outcome {
                    pictures: pictures.iter().copied().cloned().collect(),
                    ..Outcome::default()
                }),
                ..Step::default()
            }))
        };
        wire.tab.update(told.cx, |tab, _| {
            tab.conversation.entries.extend([
                Entry::Picture(yours.clone()),
                looked(&[&first, &second]),
                Entry::Picture(yours_too.clone()),
                looked(&[&third]),
            ]);
        });
        for (opened, at, kind) in [
            (&yours_too, 1, vec![&yours, &yours_too]),
            (&second, 1, vec![&first, &second, &third]),
        ] {
            told.cx.update(|window, cx| {
                wire.tab
                    .update(cx, |tab, cx| tab.enlarge(opened, window, cx));
            });
            let mut shown = |keys: &str| {
                told.cx.simulate_keystrokes(keys);
                wire.tab.read_with(told.cx, |tab, cx| {
                    let gallery = tab.gallery.as_ref().unwrap().0.read(cx);
                    assert_eq!(gallery.pictures.iter().collect::<Vec<_>>(), kind);
                    gallery.at
                })
            };
            assert_eq!(shown(""), at);
            assert_eq!(shown("right"), (at + 1) % kind.len());
            assert_eq!(shown("left left"), at - 1);
        }
        drop(wire);
        told.end();
    }

    #[gpui_kit::test]
    fn escape_closes_the_picture_before_what_is_behind_it(cx: &mut TestAppContext) {
        let mut told = Told::new("gallery-first", cx);
        let wire = Wire::new(&mut told, None);
        let picture = Picture::new(vec![0x89, b'P', b'N', b'G', 1]);
        told.cx.update(|window, cx| {
            wire.tab.update(cx, |tab, cx| {
                let drawn = Entry::Picture(picture.clone());
                tab.conversation.entries.push(drawn);
                tab.glance_at(Glance::Usage, cx);
                tab.enlarge(&picture, window, cx);
            });
        });
        let mut open_after = |keys: &str| {
            told.cx.simulate_keystrokes(keys);
            wire.tab.read_with(told.cx, |tab, _| {
                (tab.gallery.is_some(), tab.direct.glance.is_some())
            })
        };
        assert_eq!(open_after("right"), (true, true));
        assert_eq!(open_after("escape"), (false, true));
        assert_eq!(open_after("escape"), (false, false));
        drop(wire);
        told.end();
    }
}
