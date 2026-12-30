use crate::board::{Board, Card, Comment, Holds, Opens, Section, Spot, Standing};
use crate::ui::session::figures::{so_far, told};

fn state(state: Standing) -> &'static str {
    match state {
        Standing::Done => "done",
        Standing::Doing => "in progress",
        Standing::Waiting => "waiting",
        Standing::Stuck => "stuck",
    }
}

fn see(opens: Option<&Opens>) -> Option<String> {
    Some(format!(", see {}", opens?.place()))
}

pub(in crate::ui) fn card(card: &Card) -> String {
    let when = card.when.as_ref().map(|when| format!("{when}: "));
    let state = card.state.map(|known| format!(" ({})", state(known)));
    let line = [
        when,
        Some(card.text.clone()),
        state,
        see(card.opens.as_ref()),
    ];
    let line = line.into_iter().flatten().collect::<String>();
    let note = card.note.iter().flat_map(|note| note.lines());
    [line.as_str()]
        .into_iter()
        .chain(note)
        .collect::<Vec<_>>()
        .join("\n")
}

pub(super) fn section(section: &Section, answer: Option<&Comment>) -> String {
    let lines = match section.holds {
        Holds::Text(text) => return text.trim().to_owned(),
        Holds::Diagram(source) => return format!("```mermaid\n{}\n```", source.trim()),
        Holds::Picture(picture) => {
            let text = picture.text.as_deref().unwrap_or("Picture");
            let before = picture.before.as_ref();
            let before = before.map(|before| format!("![Before](<{before}>)\n"));
            let before = before.unwrap_or_default();
            return format!("{before}![{text}](<{}>)", picture.file);
        }
        Holds::Question(question) => {
            let choices = question.choices.iter().map(|choice| {
                let is_it = answer.is_some_and(|answer| answer.words == choice.text);
                let mark = if is_it { "x" } else { " " };
                let recommended = match choice.recommended {
                    true => " (recommended)",
                    false => "",
                };
                let why = choice.why.as_ref().map(|why| format!(": {why}"));
                let why = why.unwrap_or_default();
                format!("- [{mark}] {}{recommended}{why}", choice.text)
            });
            [format!("{}\n", question.text)]
                .into_iter()
                .chain(choices)
                .collect()
        }
        Holds::Progress(bars) => bars
            .iter()
            .map(|bar| {
                let see = see(bar.opens.as_ref()).unwrap_or_default();
                format!("- {}: {}{see}", bar.text, so_far(bar))
            })
            .collect::<Vec<_>>(),
        Holds::Chart(chart) => {
            let points = chart.points.iter();
            points
                .map(|point| {
                    let value = told(point.value, chart.unit.as_ref());
                    format!("- {}: {value}", point.name)
                })
                .collect()
        }
        Holds::Column(_) | Holds::Timeline(_) => {
            let cards = section.cards().iter();
            cards
                .map(|known| format!("- {}", card(known).replace('\n', "\n  ")))
                .collect()
        }
    };
    lines.join("\n")
}

pub(super) fn board<'a>(board: &Board, answer: impl Fn(&Spot) -> Option<&'a Comment>) -> String {
    let sections = board.sections();
    let told = sections.iter().map(|known| match known.holds {
        Holds::Column(column) => format!("## {}\n\n{}", column.name, section(known, None))
            .trim_end()
            .to_owned(),
        _ => section(known, answer(&known.spot)),
    });
    [format!("# {}", board.title)]
        .into_iter()
        .chain(told)
        .collect::<Vec<_>>()
        .join("\n\n")
        + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::board::{OnBoard, Went};
    use serde_json::json;
    use std::prelude::v1::test;

    #[test]
    fn a_board_is_copied_as_text_that_reads_on_its_own() {
        let harvest = serde_json::from_value::<Board>(json!({"title": "Harvest", "parts": [
            {"text": "Two trees are left"},
            {"columns": [
                {"name": "To pick", "cards": [
                    {"text": "Plums", "state": "stuck", "note": "The ladder\nis broken"},
                ]},
                {"name": "Picked", "cards": []},
            ]},
            {"timeline": [{"when": "Monday", "text": "Sort"}]},
            {"progress": [{"text": "Baskets", "done": 3, "of": 8}]},
            {"chart": {"kind": "bars", "unit": "kg", "points": [{"name": "Oak", "value": 1200}]}},
            {"diagram": "flowchart TB\n    Pick --> Sort"},
        ]}))
        .unwrap();
        assert_eq!(
            board(&harvest, |_| None),
            "# Harvest\n\nTwo trees are left\n\n## To pick\n\n- Plums (stuck)\n  The ladder\n  is broken\n\n## Picked\n\n- Monday: Sort\n\n- Baskets: 3 of 8\n\n- Oak: 1,200 kg\n\n```mermaid\nflowchart TB\n    Pick --> Sort\n```\n"
        );
    }

    #[test]
    fn a_card_and_a_bar_are_copied_with_the_place_they_open() {
        let gate = serde_json::from_value::<Board>(json!({"title": "Gate", "parts": [
            {"timeline": [
                {"text": "Hang", "state": "waiting", "opens": {"file": "src/gate.rs", "line": 12}},
                {"text": "Oil", "opens": {"file": "src/hinge.rs", "changes": true}},
            ]},
            {"progress": [{"text": "Doors", "done": 40, "opens": {"file": "doors.md"}}]},
        ]}))
        .unwrap();
        assert_eq!(
            board(&gate, |_| None),
            "# Gate\n\n- Hang (waiting), see src/gate.rs:12\n- Oil, see changes in src/hinge.rs\n\n- Doors: 40%, see doors.md\n"
        );
    }

    #[test]
    fn a_question_is_copied_with_its_answer_and_a_picture_with_its_file() {
        let harvest = serde_json::from_value::<Board>(json!({"title": "Harvest", "parts": [
            {"question": {"text": "Which first?", "choices": [
                {"text": "Plums", "why": "They are ripe", "recommended": true},
                {"text": "Figs"},
            ]}},
            {"picture": {"file": "docs/the shed.png", "text": "The shed"}},
        ]}))
        .unwrap();
        let answer = Comment {
            at_ms: 7,
            on: OnBoard {
                title: "Harvest".to_owned(),
                spot: harvest.sections()[0].spot.clone(),
                is_gone: false,
                answer: Some("Figs".to_owned()),
                is_at_table: false,
            },
            quote: String::new(),
            words: "Figs".to_owned(),
            went: Went::Sent,
        };
        assert_eq!(
            board(&harvest, |spot| (*spot == answer.on.spot)
                .then_some(&answer)),
            "# Harvest\n\nWhich first?\n\n- [ ] Plums (recommended): They are ripe\n- [x] Figs\n\n![The shed](<docs/the shed.png>)\n"
        );
    }
}
