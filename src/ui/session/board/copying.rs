use crate::board::{Board, Card, Holds, Section, Standing};
use crate::ui::session::figures::{so_far, told};

fn state(state: Standing) -> &'static str {
    match state {
        Standing::Done => "done",
        Standing::Doing => "in progress",
        Standing::Waiting => "waiting",
        Standing::Stuck => "stuck",
    }
}

pub(super) fn card(card: &Card) -> String {
    let when = card.when.as_ref().map(|when| format!("{when}: "));
    let state = card.state.map(|known| format!(" ({})", state(known)));
    let line = [when, Some(card.text.clone()), state];
    let line = line.into_iter().flatten().collect::<String>();
    let note = card.note.iter().flat_map(|note| note.lines());
    [line.as_str()]
        .into_iter()
        .chain(note)
        .collect::<Vec<_>>()
        .join("\n")
}

pub(super) fn section(section: &Section) -> String {
    let lines = match section.holds {
        Holds::Text(text) => return text.trim().to_owned(),
        Holds::Diagram(source) => return format!("```mermaid\n{}\n```", source.trim()),
        Holds::Progress(bars) => bars
            .iter()
            .map(|bar| format!("- {}: {}", bar.text, so_far(bar)))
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

pub(super) fn board(board: &Board) -> String {
    let sections = board.sections();
    let told = sections.iter().map(|known| match known.holds {
        Holds::Column(column) => format!("## {}\n\n{}", column.name, section(known))
            .trim_end()
            .to_owned(),
        _ => section(known),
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
            board(&harvest),
            "# Harvest\n\nTwo trees are left\n\n## To pick\n\n- Plums (stuck)\n  The ladder\n  is broken\n\n## Picked\n\n- Monday: Sort\n\n- Baskets: 3 of 8\n\n- Oak: 1,200 kg\n\n```mermaid\nflowchart TB\n    Pick --> Sort\n```\n"
        );
    }
}
