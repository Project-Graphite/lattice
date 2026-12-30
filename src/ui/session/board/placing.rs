use super::BoardView;
use crate::board::{Bar, Opens, Section, Spot};
use crate::files::hashed;
use crate::theme::ink;
use crate::ui::icon;
use crate::ui::parts::Pressed;
use crate::ui::session::figures::progress;
use gpui_kit::assets::IconName;
use gpui_kit::base::TextSelection;
use gpui_kit::component::{StyledExt, h_flex, v_flex};
use gpui_kit::*;

fn name(opens: &Opens) -> &str {
    let file = opens.file.trim_end_matches(['/', '\\']);
    file.rsplit(['/', '\\']).next().unwrap_or(file)
}

pub(in crate::ui) fn glyph(opens: &Opens) -> IconName {
    match opens.changes {
        true => IconName::FilePen,
        false => IconName::File,
    }
}

pub(in crate::ui) fn label(opens: &Opens) -> String {
    let name = name(opens);
    match opens.line {
        _ if opens.changes => format!("Show changes in {name}"),
        Some(line) => format!("Open {name} at line {line}"),
        None => format!("Open {name}"),
    }
}

pub(in crate::ui) fn told(opens: &Opens) -> String {
    let name = name(opens);
    match opens.line {
        _ if opens.changes => format!("Changes in {name}"),
        Some(line) => format!("{name}:{line}"),
        None => name.to_owned(),
    }
}

impl BoardView {
    pub(super) fn open(&self, opens: &Opens, cx: &mut Context<Self>) {
        self.tab
            .update(cx, |tab, cx| tab.open_place(opens.clone(), cx))
            .ok();
    }

    pub(super) fn opening(
        &self,
        opens: &Opens,
        cx: &Context<Self>,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let opens = opens.clone();
        cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            if !TextSelection::has_selection(window, cx) {
                this.open(&opens, cx);
            }
        })
    }

    pub(super) fn place_line(
        &self,
        spot: &Spot,
        opens: &Opens,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let ink = ink(cx);
        h_flex()
            .id(("opens", hashed(spot)))
            .pressable(label(opens), ink)
            .max_w_full()
            .gap_1()
            .text_size(px(11.5))
            .font_normal()
            .text_color(ink.muted)
            .hover(|style| style.text_color(ink.text).underline())
            .child(icon(glyph(opens), 12.).flex_shrink_0())
            .child(div().min_w_0().truncate().child(told(opens)))
            .on_click(self.opening(opens, cx))
    }

    pub(super) fn progress(
        &self,
        section: &Section,
        bars: &[Bar],
        window: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let bars = section.spots().into_iter().zip(bars);
        v_flex().gap_2p5().children(bars.map(|(spot, bar)| {
            let row = progress(bar, cx);
            let Some(opens) = &bar.opens else {
                return row.into_any_element();
            };
            let row = row.child(h_flex().child(self.place_line(&spot, opens, cx)));
            let asked = spot.clone();
            self.placed(&spot, row, window, cx)
                .cursor_pointer()
                .on_click(self.opening(opens, cx))
                .on_mouse_up(
                    MouseButton::Right,
                    cx.listener(move |this, event: &MouseUpEvent, window, cx| {
                        cx.stop_propagation();
                        this.offer(Some(&asked), event.position, window, cx);
                    }),
                )
                .into_any_element()
        }))
    }
}

#[cfg(test)]
mod tests {
    use crate::board::Spot;
    use crate::direct::Event;
    use crate::ui::session::board::tests::{asks, board_of, place_of};
    use crate::ui::session::link::tests::Wire;
    use crate::ui::session::tests::Told;
    use crate::ui::{HubEvent, Open};
    use gpui_kit::*;
    use serde_json::json;
    use std::cell::RefCell;
    use std::fs;
    use std::prelude::v1::test;
    use std::rc::Rc;

    #[gpui_kit::test]
    fn a_card_and_a_bar_open_their_file_by_mouse_and_keyboard(cx: &mut TestAppContext) {
        let mut told = Told::new("board-places", cx);
        let folder = std::env::temp_dir().join(format!("lattice-placed-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("gate.rs");
        fs::write(&file, "hinge").unwrap();
        let wire = Wire::new(&mut told, None);
        wire.say(&mut told, [Event::Ready]);
        wire.tab
            .update(told.cx, |tab, _| tab.cwd = Some(folder.clone()));
        let note = "The ladder is broken and the shed is locked. ".repeat(12);
        let said = json!({"action": "show", "title": "Gate", "parts": [
            {"columns": [{"name": "Now", "cards": [
                {"text": "Hang", "note": note, "opens": {"file": "gate.rs", "line": 12}},
                {"text": "Paint", "opens": {"file": "paint.rs"}},
            ]}]},
            {"progress": [
                {"text": "Posts", "done": 10},
                {"text": "Doors", "done": 40, "opens": {"file": "gate.rs"}},
            ]},
        ]});
        asks(&wire, &mut told, said);
        let found = Rc::<RefCell<Vec<String>>>::default();
        let heard = found.clone();
        let hearing = told.cx.update(|_, cx| {
            cx.subscribe(&told.hub, move |_, event, _| {
                let line = match event {
                    HubEvent::Open(Open::File(path)) => path.display().to_string(),
                    HubEvent::Open(Open::FileAt { path, line, .. }) => {
                        format!("{}:{line}", path.display())
                    }
                    HubEvent::Said(words, true) => words.to_string(),
                    _ => return,
                };
                heard.borrow_mut().push(line);
            })
        });
        let next = |told: &mut Told| {
            told.until(|_| !found.borrow().is_empty());
            found.borrow_mut().drain(..).collect::<Vec<_>>()
        };
        let whole = file.display().to_string();
        let at_line = format!("{whole}:12");
        let board = board_of(&wire.tab, &mut told);
        let hang = place_of(&board, "Hang", &mut told).origin + point(px(16.), px(14.));
        told.cx.simulate_click(hang, Modifiers::none());
        assert_eq!(next(&mut told), [at_line.as_str()]);
        let opened = |told: &mut Told| board.read_with(told.cx, |board, _| board.kept.opened.len());
        assert_eq!(opened(&mut told), 0);
        let doors = place_of(&board, "Doors", &mut told).center();
        told.cx.simulate_click(doors, Modifiers::none());
        assert_eq!(next(&mut told), [whole.as_str()]);
        let paint = place_of(&board, "Paint", &mut told);
        let line = point(paint.left() + px(20.), paint.bottom() - px(14.));
        told.cx.simulate_click(line, Modifiers::none());
        assert_eq!(next(&mut told), ["paint.rs does not exist"]);

        told.cx.update(|window, cx| {
            wire.tab.update(cx, |tab, cx| tab.go_to_board(window, cx));
        });
        told.cx.simulate_keystrokes("home down space");
        assert_eq!(opened(&mut told), 1);
        assert!(found.borrow().is_empty());
        told.cx.simulate_keystrokes("enter");
        assert_eq!(next(&mut told), [at_line]);
        told.cx.simulate_keystrokes("end");
        let chosen = board.read_with(told.cx, |board, _| board.chosen.as_ref().map(Spot::label));
        assert_eq!(chosen.as_deref(), Some("Doors"));
        told.cx.simulate_keystrokes("enter");
        assert_eq!(next(&mut told), [whole]);
        drop((board, hearing, wire));
        told.end();
        fs::remove_dir_all(folder).unwrap();
    }
}
