use super::SessionTab;
use super::entries::copies_code;
use crate::diagrams::{Drawn, Look, drawn};
use crate::files;
use crate::theme::{corner, ink};
use crate::ui::parts::{Pressed, spawn_then};
use crate::ui::tool;
use gpui_kit::assets::IconName;
use gpui_kit::base::text::markdown_ast::Node;
use gpui_kit::base::text::{MarkdownExtensions, MarkdownNode};
use gpui_kit::component::h_flex;
use gpui_kit::*;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

pub(super) const MERMAID: &str = "mermaid";
const ROOM: usize = 64 << 20;

#[derive(Default)]
struct Diagram {
    at: usize,
    near: usize,
    refused: Option<(Look, usize)>,
    size: Option<Size<Pixels>>,
    drawn: Option<(Arc<Drawn>, Look)>,
}

impl Diagram {
    fn let_go(&mut self, cx: &mut App) {
        if let Some((drawn, _)) = self.drawn.take() {
            for image in &drawn.images {
                cx.drop_image(image.clone(), None);
            }
        }
    }

    fn drawn_for(&self, look: Look) -> Option<&Arc<Drawn>> {
        let (drawn, seen) = self.drawn.as_ref()?;
        (*seen == look).then_some(drawn)
    }

    fn held(&self) -> usize {
        self.drawn.as_ref().map_or(0, |(drawn, _)| drawn.cost())
    }
}

#[derive(Default)]
pub struct Diagrams {
    known: HashMap<SharedString, Diagram>,
    pictures: Arc<HashSet<SharedString>>,
    changes: u64,
    drawing: Option<Task<()>>,
}

impl Diagrams {
    pub(super) fn let_go(&mut self, cx: &mut App) {
        for diagram in self.known.values_mut() {
            diagram.let_go(cx);
        }
    }

    fn is_turned(&self, code: &str) -> bool {
        let known = self.known.get(code);
        known.is_some_and(|diagram| diagram.size.is_some()) && !self.pictures.contains(code)
    }

    fn turn(&mut self, code: &SharedString, is_picture: bool) {
        let pictures = Arc::make_mut(&mut self.pictures);
        match is_picture {
            true => pictures.insert(code.clone()),
            false => pictures.remove(code),
        };
        self.changes += 1;
    }

    fn room(&self) -> usize {
        ROOM - self.known.values().map(Diagram::held).sum::<usize>()
    }

    fn next(&self, look: Look) -> Option<SharedString> {
        let room = self.room();
        let wanted = self.known.iter().filter(|(code, diagram)| {
            let is_refused = |(seen, cost)| seen == look && cost > room;
            diagram.near > 0
                && !diagram.refused.is_some_and(is_refused)
                && diagram.drawn_for(look).is_none()
                && !self.is_turned(code)
        });
        let (code, _) = wanted.min_by_key(|(_, diagram)| diagram.at)?;
        Some(code.clone())
    }
}

fn is_closed(block: &str) -> bool {
    let marks = ['`', '~'];
    let opening = block.len() - block.trim_start_matches(marks).len();
    let last = block.lines().last().unwrap_or_default();
    let last = last.trim_matches([' ', '\t', '>']);
    last.starts_with(&block[..opening]) && last.trim_start_matches(marks).is_empty()
}

pub(super) fn near(
    this: &WeakEntity<SessionTab>,
    code: &SharedString,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    window.use_keyed_state(("near", files::hashed(code)), cx, |_, cx| {
        let (this, code) = (this.clone(), code.clone());
        this.update(cx, |this, _| {
            let known = &mut this.diagrams.known;
            let at = known.len();
            let first = || Diagram {
                at,
                ..Diagram::default()
            };
            known.entry(code.clone()).or_insert_with(first).near += 1;
        })
        .ok();
        cx.on_release(move |_: &mut Subscription, cx| {
            this.update(cx, |this, cx| {
                if let Some(diagram) = this.diagrams.known.get_mut(&code) {
                    diagram.near -= 1;
                    if diagram.near == 0 {
                        diagram.let_go(cx);
                        cx.notify();
                    }
                }
            })
            .ok();
        })
    });
    this.update(cx, |this, cx| {
        this.draw_next(cx);
        this.diagrams.is_turned(code)
    })
    .unwrap_or_default()
}

impl SessionTab {
    fn diagram_look(&self, cx: &App) -> Look {
        Look {
            ink: ink(cx),
            text: self.look.0,
        }
    }

    fn draw_next(&mut self, cx: &mut Context<Self>) {
        if self.diagrams.drawing.is_some() {
            return;
        }
        let look = self.diagram_look(cx);
        let Some(code) = self.diagrams.next(look) else {
            return;
        };
        let (source, renderer) = (code.to_string(), cx.svg_renderer());
        let drawing = async move { drawn(source, look, renderer) };
        self.diagrams.drawing = Some(spawn_then(cx, drawing, move |this, drawn, cx| {
            this.diagrams.drawing = None;
            this.take_drawn(&code, drawn, look, cx);
            this.draw_next(cx);
        }));
    }

    fn take_drawn(
        &mut self,
        code: &SharedString,
        drawn: Option<Drawn>,
        look: Look,
        cx: &mut Context<Self>,
    ) {
        let room = self.diagrams.room();
        let Some(diagram) = self.diagrams.known.get_mut(code) else {
            return;
        };
        let cost = drawn.as_ref().map_or(usize::MAX, Drawn::cost);
        let drawn = drawn.filter(|_| cost <= room + diagram.held());
        diagram.let_go(cx);
        let size = drawn.as_ref().map(|drawn| drawn.size);
        let was = std::mem::replace(&mut diagram.size, size);
        diagram.refused = drawn.is_none().then_some((look, cost));
        diagram.drawn = drawn
            .filter(|_| diagram.near > 0)
            .map(|drawn| (Arc::new(drawn), look));
        if was.is_some() != size.is_some() {
            self.diagrams.turn(code, size.is_some());
        }
        if was != size {
            self.list.remeasure_items(0..self.list.item_count());
        }
        cx.notify();
    }

    pub(super) fn turn_diagram(
        &mut self,
        code: &SharedString,
        at: usize,
        is_picture: bool,
        cx: &mut Context<Self>,
    ) {
        self.diagrams.turn(code, is_picture);
        self.list.pause_following_tail();
        self.list.remeasure_items(at..at + 1);
        cx.notify();
    }

    fn enlarge_diagram(&mut self, code: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (known, look) = (self.diagrams.known.get(code), self.diagram_look(cx));
        if let Some(drawn) = known.and_then(|diagram| diagram.drawn_for(look)) {
            let large = drawn.large.clone();
            self.open_large(vec![Arc::new(large.bytes().to_vec())], 0, large, window, cx);
        }
    }

    pub(super) fn drawn_blocks(&self, at: usize, cx: &Context<Self>) -> MarkdownExtensions {
        let (this, pictures) = (cx.weak_entity(), self.diagrams.pictures.clone());
        MarkdownExtensions::default()
            .parser_revision(self.diagrams.changes)
            .block_parser(move |node, cx| {
                let Node::Code(block) = node else {
                    return None;
                };
                let source = cx.node_source(node)?;
                let is_picture = block.lang.as_deref() == Some(MERMAID)
                    && pictures.contains(block.value.as_str())
                    && is_closed(source);
                is_picture.then(|| {
                    MarkdownNode::new(MERMAID, ())
                        .text(&block.value)
                        .markdown(source)
                })
            })
            .block_renderer(MERMAID, move |node, window, cx| {
                let code = SharedString::from(node.as_text());
                near(&this, &code, window, cx);
                let diagram = this.update(cx, |this, cx| this.diagram(code, at, cx));
                div()
                    .id((MERMAID, node.source_range().unwrap_or_default().start))
                    .children(diagram.ok().flatten())
            })
    }

    fn diagram(&self, code: SharedString, at: usize, cx: &Context<Self>) -> Option<Div> {
        let diagram = self.diagrams.known.get(&code)?;
        let size = diagram.size?;
        let ink = ink(cx);
        let drawn = diagram.drawn_for(self.diagram_look(cx));
        let copies = copies_code(code.to_string());
        let clicked = code.clone();
        let painted = |drawn: &Arc<Drawn>| {
            let drawn = drawn.clone();
            let paint = move |place: Bounds<Pixels>, _: (), window: &mut Window, _: &mut App| {
                let image = drawn.shown_at(f32::from(place.size.width) * window.scale_factor());
                window
                    .paint_image(place, place, Corners::default(), image, 0, false)
                    .ok();
            };
            canvas(|_, _, _| {}, paint).size_full()
        };
        let picture = div()
            .id("picture")
            .pressable("Open this picture", ink)
            .w(size.width)
            .max_w_full()
            .aspect_ratio(size.width / size.height)
            .cursor_pointer()
            .children(drawn.map(painted))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.enlarge_diagram(&clicked, window, cx);
            }));
        let tools = h_flex()
            .absolute()
            .top_2()
            .right_2()
            .rounded(corner(6.))
            .bg(ink.background)
            .invisible()
            .group_hover("said", |style| style.visible())
            .child(tool("show-code", IconName::Code, "Show the code").on_click(
                cx.listener(move |this, _, _, cx| this.turn_diagram(&code, at, false, cx)),
            ))
            .child(copies);
        Some(div().relative().child(picture).child(tools))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::conversation::Conversation;
    use crate::agents::steps::Ending;
    use crate::agents::transcript::Entry;
    use crate::direct::Event;
    use crate::settings::{Appearance, ThemeName};
    use crate::theme;
    use crate::ui::session::link::tests::Wire;
    use crate::ui::session::tests::Told;
    use gpui_kit::TestAppContext;
    use std::fs;
    use std::prelude::v1::test;

    const STEPS: &str = "flowchart TB\n    Pick --> Sort --> Weigh --> Pack --> Sell";

    fn block(language: &str, code: &str) -> String {
        format!("```{language}\n{code}\n```")
    }

    fn answered<'a>(
        name: &str,
        entries: impl IntoIterator<Item = Entry>,
        cx: &'a mut TestAppContext,
    ) -> (Told<'a>, Entity<SessionTab>) {
        let mut told = Told::new(name, cx);
        let hub = told.hub.clone();
        let tab = told
            .cx
            .update(|window, cx| cx.new(|cx| SessionTab::past(hub, "gate".to_owned(), window, cx)));
        told.show(&tab);
        told.cx
            .update(|window, cx| tab.update(cx, |tab, cx| tab.show(true, window, cx)));
        told.until(|cx| tab.read_with(cx, |tab, _| tab.said().entries.len() == 121));
        tab.update(told.cx, |tab, cx| {
            tab.conversation.entries.extend(entries);
            tab.arrange();
            cx.notify();
        });
        (told, tab)
    }

    fn end(told: Told, tab: Entity<SessionTab>) {
        drop(tab);
        told.end();
    }

    fn last_row(tab: &SessionTab) -> Bounds<Pixels> {
        let last = tab.rows.len() - 1;
        tab.list.bounds_for_item(last).unwrap_or_default()
    }

    fn picture(tab: &SessionTab, code: &str) -> Option<(Size<Pixels>, Look)> {
        let diagram = tab.diagrams.known.get(code)?;
        let (drawn, look) = diagram.drawn.as_ref()?;
        Some((drawn.size, *look))
    }

    fn is_pictured(tab: &SessionTab, code: &str) -> bool {
        picture(tab, code).is_some_and(|(size, _)| last_row(tab).size.height > size.height)
    }

    #[test]
    fn a_block_is_closed_by_a_fence_like_the_one_that_opened_it() {
        for closed in [
            "```mermaid\npie\n```",
            "~~~~mermaid\npie\n~~~~~",
            "```mermaid\n> pie\n  > ```",
        ] {
            assert!(is_closed(closed), "{closed}");
        }
        for open in [
            "```mermaid",
            "```mermaid\npie",
            "```mermaid\npie\n``",
            "````mermaid\npie\n```",
            "```mermaid\npie\n~~~",
            "```mermaid\npie\n``` end",
        ] {
            assert!(!is_closed(open), "{open}");
        }
    }

    #[gpui_kit::test]
    fn a_diagram_opens_large_and_turns_to_its_code_and_back(cx: &mut TestAppContext) {
        let answer = Entry::Reply(block(MERMAID, STEPS));
        let (mut told, tab) = answered("diagram-buttons", [answer], cx);
        told.until(|cx| tab.read_with(cx, |tab, _| is_pictured(tab, STEPS)));

        let press = |left: f32, told: &mut Told| {
            let row = tab.read_with(told.cx, |tab, _| last_row(tab));
            let right = row.right() - px(left);
            let at = point(right, row.top() + px(12. + 8. + 10.));
            told.cx.simulate_mouse_move(at, None, Modifiers::default());
            told.cx.simulate_click(at, Modifiers::default());
        };
        let (copy, turn) = (16. + 8. + 10., 16. + 8. + 30.);
        press(copy, &mut told);
        let copied = told
            .cx
            .read_from_clipboard()
            .and_then(|copied| copied.text());
        assert_eq!(copied.as_deref(), Some(STEPS));
        press(turn, &mut told);
        told.until(|cx| tab.read_with(cx, |tab, _| !is_pictured(tab, STEPS)));
        assert!(tab.read_with(told.cx, |tab, _| tab.diagrams.is_turned(STEPS)));
        press(turn, &mut told);
        told.until(|cx| tab.read_with(cx, |tab, _| is_pictured(tab, STEPS)));

        let wide = tab.read_with(told.cx, |tab, _| {
            last_row(tab).size.width - px(16.) - picture(tab, STEPS).unwrap().0.width / 2.
        });
        press(wide.into(), &mut told);
        let gallery = tab.read_with(told.cx, |tab, _| tab.gallery.as_ref().unwrap().0.clone());
        let saved = told
            .hub
            .read_with(told.cx, |hub, _| hub.paths.data.join("gate.svg"));
        gallery.update(told.cx, |gallery, cx| gallery.save(cx));
        told.cx.simulate_new_path_selection(|_| Some(saved.clone()));
        told.until(|_| {
            fs::read_to_string(&saved).is_ok_and(|drawing| drawing.trim_end().ends_with("</svg>"))
        });
        drop(gallery);
        end(told, tab);
    }

    #[gpui_kit::test]
    fn only_a_closed_diagram_in_an_answer_is_drawn(cx: &mut TestAppContext) {
        let plain = Entry::Reply("A mermaid sat on the gate.".to_owned());
        let (mut told, tab) = answered("diagram-none", [plain], cx);
        let known = |told: &mut Told| {
            told.cx.run_until_parked();
            tab.read_with(told.cx, |tab, _| tab.diagrams.known.len())
        };
        assert_eq!(known(&mut told), 0);
        let mut says = |entry: Entry| {
            tab.update(told.cx, |tab, cx| {
                *tab.conversation.entries.last_mut().unwrap() = entry;
                tab.list.remeasure();
                cx.notify();
            });
            known(&mut told)
        };
        assert_eq!(says(Entry::User(block(MERMAID, STEPS))), 0);
        assert_eq!(says(Entry::Reply(block("rust", "// mermaid"))), 0);
        let broken = "flowchart TB\n    Pick[ --> Sort{\n".repeat(20);
        assert_eq!(says(Entry::Reply(block(MERMAID, &broken))), 1);
        let is_code = |tab: &SessionTab| tab.diagrams.pictures.is_empty();
        told.until(|cx| {
            tab.read_with(cx, |tab, _| {
                is_code(tab)
                    && tab
                        .diagrams
                        .known
                        .values()
                        .all(|diagram| diagram.refused.is_some())
            })
        });
        end(told, tab);
    }

    #[gpui_kit::test]
    fn an_answer_is_drawn_once_it_is_written(cx: &mut TestAppContext) {
        let mut told = Told::new("diagram-written", cx);
        let wire = Wire::new(&mut told, None);
        wire.say(&mut told, [Event::Ready]);
        wire.send(&mut told, "How is it sold?");
        let reply = Event::Text {
            at: "a".to_owned(),
            piece: block(MERMAID, STEPS),
        };
        let taken = Event::Taken("said-1".to_owned());
        wire.say(&mut told, [Event::Began, taken, reply]);
        let known = |tab: &SessionTab, _: &App| tab.diagrams.known.len();
        assert_eq!(wire.tab.read_with(told.cx, known), 0);
        let ended = Event::Over(Ending::Done);
        wire.say(&mut told, [ended]);
        told.until(|cx| {
            wire.tab
                .read_with(cx, |tab, _| picture(tab, STEPS).is_some())
        });
        drop(wire);
        told.end();
    }

    #[gpui_kit::test]
    fn a_diagram_that_is_far_away_is_let_go(cx: &mut TestAppContext) {
        let answer = Entry::Reply(block(MERMAID, STEPS));
        let (mut told, tab) = answered("diagram-far", [answer], cx);
        let is_held = |tab: &SessionTab, _: &App| picture(tab, STEPS).is_some();
        told.until(|cx| tab.read_with(cx, is_held));
        let go_to = |row: usize, told: &mut Told| {
            tab.update(told.cx, |tab, cx| {
                tab.list.pause_following_tail();
                tab.list.scroll_to_reveal_item(row);
                cx.notify();
            });
        };
        go_to(0, &mut told);
        told.until(|cx| !tab.read_with(cx, is_held));
        assert!(tab.read_with(told.cx, |tab, _| tab.diagrams.pictures.contains(STEPS)));
        go_to(121, &mut told);
        told.until(|cx| tab.read_with(cx, is_held));
        let empty = told.cx.update(|_, cx| cx.new(|_| Empty));
        told.show(&empty);
        told.until(|cx| !tab.read_with(cx, is_held));
        end(told, tab);
    }

    #[gpui_kit::test]
    fn a_diagram_follows_the_theme_and_the_size_of_the_text(cx: &mut TestAppContext) {
        let answer = Entry::Reply(block(MERMAID, STEPS));
        let (mut told, tab) = answered("diagram-look", [answer], cx);
        let look = |tab: &SessionTab, _: &App| picture(tab, STEPS).map(|(_, look)| look);
        told.until(|cx| tab.read_with(cx, look).is_some());
        for appearance in [Appearance::Light, Appearance::Dark] {
            let now = told.cx.update(|_, cx| {
                theme::set((ThemeName::Graphite, appearance), cx);
                ink(cx)
            });
            told.until(|cx| {
                tab.read_with(cx, look)
                    .is_some_and(|look| std::ptr::eq(look.ink, now))
            });
        }
        told.hub.update(told.cx, |hub, cx| {
            hub.settings.conversation_text_size += 4.;
            cx.notify();
        });
        let text = told
            .hub
            .read_with(told.cx, |hub, _| hub.settings.conversation_text_size);
        told.until(|cx| {
            tab.read_with(cx, look)
                .is_some_and(|look| look.text == text)
        });
        let opens = |told: &mut Told| {
            told.cx.update(|window, cx| {
                tab.update(cx, |tab, cx| {
                    tab.enlarge_diagram(STEPS, window, cx);
                    tab.gallery.is_some()
                })
            })
        };
        told.cx
            .update(|_, cx| theme::set((ThemeName::Graphite, Appearance::Light), cx));
        assert!(!opens(&mut told));
        let now = told.cx.update(|_, cx| ink(cx));
        told.until(|cx| {
            tab.read_with(cx, look)
                .is_some_and(|look| std::ptr::eq(look.ink, now))
        });
        assert!(opens(&mut told));
        end(told, tab);
    }

    #[gpui_kit::test]
    fn an_answer_holds_no_more_diagrams_than_there_is_room_for(cx: &mut TestAppContext) {
        let codes = [0, 1, 2, 3, 4].map(|tree| {
            let messages =
                vec![format!("    A->>B: Plums of tree {tree} are ready to be picked"); 60];
            SharedString::from(format!("sequenceDiagram\n{}", messages.join("\n")))
        });
        let answer = |codes: &[SharedString]| {
            let blocks = codes.iter().map(|code| block(MERMAID, code));
            Entry::Reply(blocks.collect::<Vec<_>>().join("\n\n"))
        };
        let (mut told, tab) = answered("diagram-room", [answer(&codes)], cx);
        let held = |tab: &SessionTab| codes.each_ref().map(|code| picture(tab, code).is_some());
        let is_settled = |tab: &SessionTab, cx: &App| {
            let diagrams = &tab.diagrams;
            diagrams.known.len() == 5
                && diagrams.drawing.is_none()
                && diagrams.next(tab.diagram_look(cx)).is_none()
        };
        told.until(|cx| tab.read_with(cx, is_settled));
        tab.read_with(told.cx, |tab, _| {
            assert_eq!(held(tab), [true, true, true, false, false]);
            for code in &codes {
                let is_held = picture(tab, code).is_some();
                assert_eq!(tab.diagrams.pictures.contains(code), is_held);
                assert!(!tab.diagrams.is_turned(code));
            }
        });
        tab.update(told.cx, |tab, cx| {
            *tab.conversation.entries.last_mut().unwrap() = answer(&codes[2..]);
            tab.list.remeasure();
            cx.notify();
        });
        told.until(|cx| tab.read_with(cx, |tab, _| held(tab) == [false, false, true, true, true]));
        end(told, tab);
    }

    #[gpui_kit::test]
    fn a_diagram_that_failed_is_drawn_again_in_another_look(cx: &mut TestAppContext) {
        let wide = format!("sequenceDiagram\n    A->>B: {}", vec!["plum"; 60].join(" "));
        let (mut told, tab) = answered("diagram-again", [], cx);
        let write = |larger: f32, told: &mut Told| {
            told.hub.update(told.cx, |hub, cx| {
                hub.settings.conversation_text_size += larger;
                cx.notify();
            });
            told.cx.run_until_parked();
        };
        write(25., &mut told);
        tab.update(told.cx, |tab, cx| {
            let answer = Entry::Reply(block(MERMAID, &wide));
            tab.conversation.entries.push(answer);
            tab.arrange();
            cx.notify();
        });
        told.until(|cx| {
            tab.read_with(cx, |tab, _| {
                let mut known = tab.diagrams.known.values();
                known.any(|diagram| diagram.refused.is_some())
            })
        });
        write(-25., &mut told);
        told.until(|cx| tab.read_with(cx, |tab, _| picture(tab, &wide).is_some()));
        end(told, tab);
    }

    #[gpui_kit::test]
    fn a_helper_draws_in_its_answers_too(cx: &mut TestAppContext) {
        let (mut told, tab) = answered("diagram-helper", [], cx);
        tab.update(told.cx, |tab, cx| {
            let mut part = Conversation::default();
            part.entries.push(Entry::Reply(block(MERMAID, STEPS)));
            tab.part = Some(part);
            tab.arrange();
            cx.notify();
        });
        told.until(|cx| tab.read_with(cx, |tab, _| is_pictured(tab, STEPS)));
        end(told, tab);
    }
}
