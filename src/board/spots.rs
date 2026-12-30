use super::{Bar, Board, Card, Chart, Column, Kept, Opens, Picture, Question};
use crate::files;
use crate::live::first_line;
use serde::{Deserialize, Serialize};
use serde_json::json;

const LONG: usize = 90;
const LABEL: usize = 40;
const COMPARED: &str = "Before and after";

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Text,
    Diagram,
    Progress,
    Chart,
    Column,
    Timeline,
    Question,
    Picture,
}

#[derive(Clone, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
pub struct Named {
    pub text: String,
    pub nth: usize,
}

#[derive(Clone, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
pub struct Spot {
    pub kind: Kind,
    pub name: String,
    pub nth: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card: Option<Named>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Fold {
    pub spot: Spot,
    pub seen: Vec<u64>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct OnBoard {
    pub title: String,
    pub spot: Spot,
    pub is_gone: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_at_table: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Went {
    Unsent,
    Sent,
    Answered,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct Comment {
    pub at_ms: u64,
    pub on: OnBoard,
    pub quote: String,
    pub words: String,
    pub went: Went,
}

#[derive(Clone, Copy)]
pub enum Holds<'a> {
    Text(&'a str),
    Diagram(&'a str),
    Progress(&'a [Bar]),
    Chart(&'a Chart),
    Column(&'a Column),
    Timeline(&'a [Card]),
    Question(&'a Question),
    Picture(&'a Picture),
}

pub struct Section<'a> {
    pub part: usize,
    pub spot: Spot,
    pub holds: Holds<'a>,
}

pub fn mark(of: &impl Serialize) -> u64 {
    files::hashed(json!(of).to_string())
}

pub(super) fn short(text: &str, most: usize) -> String {
    let line = first_line(text).unwrap_or_default();
    if line.chars().count() <= most {
        return line;
    }
    line.chars().take(most - 1).chain(['…']).collect()
}

impl Kind {
    fn title(self) -> &'static str {
        match self {
            Self::Text => "Text",
            Self::Diagram => "Diagram",
            Self::Progress => "Progress",
            Self::Chart => "Chart",
            Self::Column => "Column",
            Self::Timeline => "Timeline",
            Self::Question => "Question",
            Self::Picture => "Picture",
        }
    }
}

impl Spot {
    pub fn section(&self) -> Self {
        Self {
            card: None,
            ..self.clone()
        }
    }

    pub fn takes_comments(&self) -> Self {
        match self.kind {
            Kind::Question | Kind::Progress | Kind::Picture => self.section(),
            _ => self.clone(),
        }
    }

    pub fn title(&self) -> String {
        match self.name.as_str() {
            file if self.kind == Kind::Picture => {
                file.rsplit(['/', '\\']).next().unwrap_or(file).to_owned()
            }
            "" => self.kind.title().to_owned(),
            name => name.to_owned(),
        }
    }

    pub fn label(&self) -> String {
        match &self.card {
            Some(card) => short(&card.text, LABEL),
            None => short(&self.title(), LABEL),
        }
    }

    pub fn name_in_a_tag(&self) -> String {
        self.label().replace(['"', '<', '>'], "'")
    }

    fn told(&self) -> String {
        let name = &self.name;
        let which = match self.nth {
            0 => String::new(),
            nth => format!(" (number {})", nth + 1),
        };
        let section = match self.kind {
            Kind::Text => format!("the text \"{name}\""),
            Kind::Diagram => "the diagram".to_owned(),
            Kind::Progress => "the progress bars".to_owned(),
            Kind::Chart => "the chart".to_owned(),
            Kind::Column => format!("the column \"{name}\""),
            Kind::Timeline => "the timeline".to_owned(),
            Kind::Question => format!("the question \"{name}\""),
            Kind::Picture => format!("the picture \"{name}\""),
        } + &which;
        match &self.card {
            Some(card) => {
                let text = card.text.split_whitespace().collect::<Vec<_>>().join(" ");
                format!("the card \"{text}\" in {section}")
            }
            None => section,
        }
    }
}

impl OnBoard {
    pub fn told(&self) -> String {
        if self.is_at_table {
            let card = self.spot.card.as_ref().map(|card| card.text.as_str());
            let words = card.unwrap_or_default().split_whitespace();
            let gone = if self.is_gone {
                ", which is no longer"
            } else {
                ""
            };
            return format!(
                "On your work \"{}\"{gone} on the round table's board:",
                words.collect::<Vec<_>>().join(" ")
            );
        }
        let gone = if self.is_gone {
            ", which is no longer on"
        } else {
            " of"
        };
        let what = match self.answer {
            Some(_) => "The answer to",
            None => "On",
        };
        format!(
            "{what} {}{gone} your board \"{}\":",
            self.spot.told(),
            self.title
        )
    }

    pub fn needs_quote(&self) -> bool {
        self.is_gone || self.spot.kind == Kind::Text
    }

    pub fn follow(&mut self, moves: Option<&Moves>, board: Option<&Board>) {
        let to = match moves.filter(|_| !self.is_gone) {
            Some(moves) => moves.moved(&self.spot),
            None => board
                .filter(|board| board.has(&self.spot))
                .map(|_| self.spot.clone()),
        };
        self.is_gone = to.is_none();
        if let (Some(spot), Some(board)) = (to, board) {
            self.spot = spot;
            self.title.clone_from(&board.title);
            self.is_gone = !board.offers(&self.spot, self.answer.as_ref());
        }
    }
}

impl Comment {
    pub fn helps(&self) -> bool {
        self.went == Went::Unsent || !self.on.is_gone
    }
}

impl<'a> Section<'a> {
    pub fn cards(&self) -> &'a [Card] {
        match self.holds {
            Holds::Column(column) => &column.cards,
            Holds::Timeline(cards) => cards,
            _ => &[],
        }
    }

    pub fn spots(&self) -> Vec<Spot> {
        let names = self.names();
        let spot = |(at, name): (usize, &&str)| Spot {
            card: Some(Named {
                text: (*name).to_owned(),
                nth: names[..at].iter().filter(|before| *before == name).count(),
            }),
            ..self.spot.clone()
        };
        names.iter().enumerate().map(spot).collect()
    }

    pub fn choices(&self) -> Vec<Spot> {
        match self.holds {
            Holds::Question(_) => self.spots(),
            _ => Vec::new(),
        }
    }

    pub fn stops(&self) -> Vec<Spot> {
        let mut spots = self.spots();
        if let Holds::Progress(bars) = self.holds {
            let mut bars = bars.iter();
            spots.retain(|_| bars.next().is_some_and(|bar| bar.opens.is_some()));
        }
        spots
    }

    fn names(&self) -> Vec<&'a str> {
        match self.holds {
            Holds::Question(question) => {
                let choices = question.choices.iter();
                choices.map(|choice| choice.text.as_str()).collect()
            }
            Holds::Progress(_) | Holds::Column(_) | Holds::Timeline(_) => self.lines(),
            Holds::Picture(picture) => picture.before.iter().map(|_| COMPARED).collect(),
            _ => Vec::new(),
        }
    }

    pub fn marks(&self) -> Vec<u64> {
        match self.holds {
            Holds::Question(question) => vec![mark(question)],
            Holds::Picture(picture) => vec![mark(picture)],
            Holds::Text(text) | Holds::Diagram(text) => vec![mark(&text)],
            Holds::Progress(bars) => bars.iter().map(mark).collect(),
            Holds::Chart(chart) => vec![mark(chart)],
            Holds::Column(_) | Holds::Timeline(_) => self.cards().iter().map(mark).collect(),
        }
    }

    pub fn count(&self) -> Option<usize> {
        match self.holds {
            Holds::Progress(bars) => Some(bars.len()),
            Holds::Column(_) | Holds::Timeline(_) => Some(self.cards().len()),
            _ => None,
        }
    }

    pub fn can_fold(&self) -> bool {
        match self.holds {
            Holds::Text(text) => {
                text.trim().lines().nth(1).is_some() || text.chars().count() > LONG
            }
            Holds::Column(column) => !column.cards.is_empty(),
            Holds::Question(_) => false,
            _ => true,
        }
    }

    pub(super) fn lines(&self) -> Vec<&'a str> {
        let trimmed = |text: &'a str| {
            let lines = text.lines().map(str::trim);
            lines.filter(|line| !line.is_empty()).collect()
        };
        match self.holds {
            Holds::Question(question) => vec![question.text.as_str()],
            Holds::Picture(picture) => vec![picture.file.as_str()],
            Holds::Text(text) | Holds::Diagram(text) => trimmed(text),
            Holds::Progress(bars) => bars.iter().map(|bar| bar.text.as_str()).collect(),
            Holds::Chart(chart) => {
                let points = chart.points.iter();
                points.map(|point| point.name.as_str()).collect()
            }
            Holds::Column(_) | Holds::Timeline(_) => {
                let cards = self.cards().iter();
                cards.map(|card| card.text.as_str()).collect()
            }
        }
    }

    fn is_mostly(&self, other: &Self) -> bool {
        let (own, others) = (self.lines(), other.lines());
        let shared = own.iter().filter(|line| others.contains(line)).count();
        shared > 0 && shared * 2 >= own.len().max(others.len())
    }

    fn row(&self, card: &Named) -> Option<usize> {
        let names = self.names().into_iter().enumerate();
        let mut rows = names.filter(|(_, known)| *known == card.text);
        rows.nth(card.nth).map(|(row, _)| row)
    }
}

impl Board {
    pub fn sections(&self) -> Vec<Section<'_>> {
        let mut found = Vec::<Section>::new();
        for (part, holds) in self.parts.iter().enumerate().flat_map(|(at, part)| {
            let text = part.text.as_deref().map(Holds::Text);
            let diagram = part.diagram.as_deref().map(Holds::Diagram);
            let bars = Some(part.progress.as_slice()).filter(|bars| !bars.is_empty());
            let cards = Some(part.timeline.as_slice()).filter(|cards| !cards.is_empty());
            [
                part.question.as_ref().map(Holds::Question),
                text,
                diagram,
                bars.map(Holds::Progress),
                part.chart.as_ref().map(Holds::Chart),
                part.picture.as_ref().map(Holds::Picture),
            ]
            .into_iter()
            .flatten()
            .chain(part.columns.iter().map(Holds::Column))
            .chain(cards.map(Holds::Timeline))
            .map(move |holds| (at, holds))
        }) {
            let (kind, name) = match holds {
                Holds::Text(text) => (Kind::Text, first_line(text).unwrap_or_default()),
                Holds::Diagram(_) => (Kind::Diagram, String::new()),
                Holds::Progress(_) => (Kind::Progress, String::new()),
                Holds::Chart(_) => (Kind::Chart, String::new()),
                Holds::Column(column) => (Kind::Column, column.name.clone()),
                Holds::Timeline(_) => (Kind::Timeline, String::new()),
                Holds::Question(question) => (Kind::Question, question.text.clone()),
                Holds::Picture(picture) => (Kind::Picture, picture.file.clone()),
            };
            let same = |known: &&Section| known.spot.kind == kind && known.spot.name == name;
            let spot = Spot {
                nth: found.iter().filter(same).count(),
                kind,
                name,
                card: None,
            };
            found.push(Section { part, spot, holds });
        }
        found
    }

    pub fn has(&self, spot: &Spot) -> bool {
        let sections = self.sections();
        let own = sections
            .iter()
            .find(|section| section.spot == spot.section());
        own.is_some_and(|section| {
            let card = spot.card.as_ref();
            card.is_none_or(|card| section.row(card).is_some())
        })
    }

    fn offers(&self, spot: &Spot, answer: Option<&String>) -> bool {
        answer.is_none_or(|answer| {
            let mut asked = self.questions().filter(|asked| asked.text == spot.name);
            asked.any(|asked| asked.choices.iter().any(|choice| choice.text == *answer))
        })
    }

    pub fn card(&self, spot: &Spot) -> Option<&Card> {
        let sections = self.sections();
        let own = sections
            .iter()
            .find(|section| section.spot == spot.section())?;
        own.cards().get(own.row(spot.card.as_ref()?)?)
    }

    pub fn opens(&self, spot: &Spot) -> Option<&Opens> {
        let sections = self.sections();
        let own = sections
            .iter()
            .find(|section| section.spot == spot.section())?;
        let row = own.row(spot.card.as_ref()?)?;
        match own.holds {
            Holds::Progress(bars) => bars[row].opens.as_ref(),
            _ => own.cards().get(row)?.opens.as_ref(),
        }
    }
}

pub struct Moves<'a> {
    old: Vec<Section<'a>>,
    new: Vec<Section<'a>>,
    to: Vec<Option<usize>>,
}

impl<'a> Moves<'a> {
    pub fn between(old: &'a Board, new: &'a Board) -> Self {
        let (old, new) = (old.sections(), new.sections());
        let mut moves = Self {
            to: vec![None; old.len()],
            old,
            new,
        };
        moves.pair(|old, new| old.spot.name == new.spot.name && old.marks() == new.marks());
        moves.pair(|old, new| !old.spot.name.is_empty() && old.spot.name == new.spot.name);
        moves.pair(Section::is_mostly);
        moves.pair_in_order();
        moves
    }

    fn is_free(&self, new: usize) -> bool {
        !self.to.contains(&Some(new))
    }

    fn pair(&mut self, is_same: impl Fn(&Section<'a>, &Section<'a>) -> bool) {
        for at in 0..self.old.len() {
            if self.to[at].is_none() {
                let old = &self.old[at];
                self.to[at] = (0..self.new.len()).find(|&to| {
                    let new = &self.new[to];
                    self.is_free(to) && old.spot.kind == new.spot.kind && is_same(old, new)
                });
            }
        }
    }

    fn pair_in_order(&mut self) {
        for kind in [
            Kind::Text,
            Kind::Diagram,
            Kind::Progress,
            Kind::Chart,
            Kind::Timeline,
        ] {
            let left = (0..self.old.len())
                .filter(|&at| self.old[at].spot.kind == kind && self.to[at].is_none())
                .collect::<Vec<_>>();
            let free = (0..self.new.len())
                .filter(|&at| self.new[at].spot.kind == kind && self.is_free(at))
                .collect::<Vec<_>>();
            if left.len() == free.len() {
                for (at, to) in left.into_iter().zip(free) {
                    self.to[at] = Some(to);
                }
            }
        }
    }

    pub fn moved(&self, spot: &Spot) -> Option<Spot> {
        let section = spot.section();
        let from = self.old.iter().position(|old| old.spot == section)?;
        let Some(card) = &spot.card else {
            return Some(self.new[self.to[from]?].spot.clone());
        };
        let within = |at: usize| {
            let row = self.new[at].row(card)?;
            self.new[at].spots().into_iter().nth(row)
        };
        let came_in = |at: usize| {
            let before = self.to.iter().position(|to| *to == Some(at));
            before.is_none_or(|before| self.old[before].row(card).is_none())
        };
        let stayed = self.to[from].and_then(within);
        let went = || {
            (0..self.new.len())
                .filter(|&at| {
                    !self.old[from].cards().is_empty() && !self.new[at].cards().is_empty()
                })
                .filter(|&at| came_in(at))
                .find_map(within)
        };
        stayed.or_else(went).or_else(|| self.renamed(from, card))
    }

    fn renamed(&self, from: usize, card: &Named) -> Option<Spot> {
        let (old, new) = (&self.old[from], &self.new[self.to[from]?]);
        let (before, now) = (old.lines(), new.lines());
        let mut changed =
            (0..before.len()).filter(|&row| before[row] != *now.get(row).unwrap_or(&""));
        let row = changed.next().filter(|row| old.row(card) == Some(*row))?;
        let is_only = before.len() == now.len() && changed.next().is_none();
        let is_new = !before.contains(&now.get(row)?);
        new.spots()
            .into_iter()
            .nth(row)
            .filter(|_| is_only && is_new)
    }
}

impl Kept {
    pub fn fold_of(&self, spot: &Spot) -> Option<&Fold> {
        self.folds.iter().find(|fold| fold.spot == *spot)
    }

    pub fn turn(&mut self, spot: &Spot) -> Option<Fold> {
        if let Some(at) = self.folds.iter().position(|fold| fold.spot == *spot) {
            return Some(self.folds.remove(at));
        }
        let sections = self.board.sections();
        let section = sections.iter().find(|section| section.spot == *spot);
        let seen = section.filter(|section| section.can_fold())?.marks();
        let spot = spot.clone();
        self.folds.push(Fold { spot, seen });
        None
    }

    pub fn is_folded(&self) -> bool {
        let sections = self.board.sections();
        let mut sections = sections.iter().filter(|section| section.can_fold());
        !self.folds.is_empty() && sections.all(|section| self.fold_of(&section.spot).is_some())
    }

    pub fn fold_all(&mut self) {
        let sections = self.board.sections();
        let left = sections
            .iter()
            .filter(|section| section.can_fold() && self.fold_of(&section.spot).is_none())
            .map(|section| Fold {
                spot: section.spot.clone(),
                seen: section.marks(),
            })
            .collect::<Vec<_>>();
        self.folds.extend(left);
        self.opened.clear();
    }

    pub fn unfold_all(&mut self) -> Vec<Fold> {
        self.opened = self
            .board
            .sections()
            .iter()
            .flat_map(|section| section.spots().into_iter().zip(section.cards()))
            .filter(|(_, card)| card.note.is_some())
            .map(|(spot, _)| spot)
            .collect();
        std::mem::take(&mut self.folds)
    }

    pub fn carried(&self, board: &Board) -> (Vec<Fold>, Vec<Spot>, Vec<Comment>) {
        let moves = Moves::between(&self.board, board);
        let folds = self.folds.iter().filter_map(|fold| {
            Some(Fold {
                spot: moves.moved(&fold.spot)?,
                seen: fold.seen.clone(),
            })
        });
        let opened = self.opened.iter().filter_map(|spot| moves.moved(spot));
        let mut comments = self.comments.clone();
        for comment in &mut comments {
            comment.on.follow(Some(&moves), Some(board));
        }
        comments.retain(Comment::helps);
        (folds.collect(), opened.collect(), comments)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn board(parts: Value) -> Board {
        Board::of(&json!({"title": "Harvest", "parts": parts})).unwrap()
    }

    fn kept(parts: Value) -> Kept {
        Kept {
            board: board(parts),
            changed_ms: 7,
            is_closed: false,
            has_news: false,
            folds: Vec::new(),
            opened: Vec::new(),
            comments: Vec::new(),
            drawn_again: Default::default(),
        }
    }

    fn cards(texts: &[&str]) -> Vec<Value> {
        texts.iter().map(|text| json!({"text": text})).collect()
    }

    fn column(name: &str, texts: &[&str]) -> Value {
        json!({"name": name, "cards": cards(texts)})
    }

    fn spot(kind: Kind, name: &str, card: Option<&str>) -> Spot {
        Spot {
            kind,
            name: name.to_owned(),
            nth: 0,
            card: card.map(|text| Named {
                text: text.to_owned(),
                nth: 0,
            }),
        }
    }

    fn folded_after(before: Value, spot: &Spot, after: Value) -> Vec<Spot> {
        let mut kept = kept(before);
        kept.turn(spot);
        assert_eq!(kept.folds.len(), 1);
        let (folds, ..) = kept.carried(&board(after));
        folds.into_iter().map(|fold| fold.spot).collect()
    }

    #[test]
    fn a_folded_column_is_known_by_its_name_and_a_renamed_one_by_its_cards() {
        let before = json!([{"columns": [
            column("To pick", &["Plums", "Figs"]),
            column("Picked", &["Pears"]),
        ]}]);
        let to_pick = spot(Kind::Column, "To pick", None);
        let after = |columns: [Value; 2]| {
            let after = json!([{"text": "Nearly there"}, {"columns": columns}]);
            folded_after(before.clone(), &to_pick, after)
        };
        let moved = [
            column("Picked", &["Plums", "Figs", "Pears"]),
            column("To pick", &[]),
        ];
        assert_eq!(after(moved), std::slice::from_ref(&to_pick));
        let renamed = [
            column("Waiting", &["Figs", "Plums"]),
            column("Picked", &["Pears"]),
        ];
        assert_eq!(after(renamed), [spot(Kind::Column, "Waiting", None)]);
        let another = [
            column("Eaten", &["Nuts", "Grapes"]),
            column("Picked", &["Pears"]),
        ];
        assert_eq!(after(another), []);
    }

    #[test]
    fn a_part_without_a_name_is_known_by_what_it_holds() {
        let line = |texts: &[&str]| json!({"timeline": cards(texts)});
        let nth = |nth| Spot {
            nth,
            ..spot(Kind::Timeline, "", None)
        };
        let before = json!([line(&["Pick", "Sort"])]);
        let first = nth(0);
        let after = json!([line(&["Plough", "Sow"]), line(&["Pick", "Sort", "Sell"])]);
        assert_eq!(folded_after(before.clone(), &first, after), [nth(1)]);
        let replaced = json!([line(&["Rest"])]);
        assert_eq!(folded_after(before.clone(), &first, replaced), [nth(0)]);
        let unknown = json!([line(&["Rest"]), line(&["Plough"])]);
        assert_eq!(folded_after(before, &first, unknown), []);
        let text = |text: &str| json!([{ "text": text }]);
        let left = spot(Kind::Text, "Two trees are left", None);
        let told = folded_after(
            text("Two trees are left\n\nThe plums"),
            &left,
            text("One tree is left\n\nA pear"),
        );
        assert_eq!(told, [spot(Kind::Text, "One tree is left", None)]);
    }

    #[test]
    fn a_folded_part_has_news_until_it_stands_as_it_was_folded() {
        let parts = |state: &str| {
            let plums = json!({"text": "Plums", "state": state});
            json!([{"columns": [{"name": "To pick", "cards": [plums]}]}])
        };
        let to_pick = spot(Kind::Column, "To pick", None);
        let mut kept = kept(parts("waiting"));
        assert_eq!(kept.turn(&to_pick), None);
        let has_news = |kept: &Kept| {
            let fold = kept.fold_of(&to_pick).unwrap();
            fold.seen != kept.board.sections()[0].marks()
        };
        assert!(!has_news(&kept) && kept.is_folded());
        kept.board = board(parts("done"));
        assert!(has_news(&kept));
        kept.board = board(parts("waiting"));
        assert!(!has_news(&kept));
        assert!(kept.turn(&to_pick).is_some() && !kept.is_folded());
    }

    #[test]
    fn a_card_is_found_after_it_moved_or_got_other_words_and_not_mistaken() {
        let before = board(json!([
            {"columns": [
                column("Oak", &["Price", "Weight"]),
                column("Pine", &["Price", "Colour"]),
            ]},
            {"timeline": cards(&["Saw", "Plane"])},
        ]));
        let after = |oak: &[&str], pine: &[&str]| {
            board(json!([{"columns": [column("Oak", oak), column("Pine", pine)]}]))
        };
        let on = |name: &str, card: &str| spot(Kind::Column, name, Some(card));
        let moved = |new: &Board, name: &str, card: &str| {
            Moves::between(&before, new).moved(&on(name, card))
        };
        let new = after(&["Price"], &["Price", "Colour", "Weight"]);
        assert_eq!(moved(&new, "Oak", "Weight"), Some(on("Pine", "Weight")));
        let new = after(&["Weight"], &["Price", "Colour"]);
        assert_eq!(moved(&new, "Oak", "Price"), None);
        let new = after(&["Price per metre", "Weight"], &["Price", "Colour"]);
        let named = Some(on("Oak", "Price per metre"));
        assert_eq!(moved(&new, "Oak", "Price"), named);
        assert_eq!(moved(&new, "Oak", "Weight"), Some(on("Oak", "Weight")));
        let new = after(&["Knots", "Smell"], &["Price", "Colour"]);
        assert_eq!(moved(&new, "Oak", "Weight"), None);
        let saw = spot(Kind::Timeline, "", Some("Saw"));
        assert_eq!(Moves::between(&before, &new).moved(&saw), None);
    }

    #[test]
    fn a_note_tells_the_agent_which_card_is_meant_and_that_it_has_gone() {
        let old = board(json!([{"columns": [column("To pick", &["Plums"])]}]));
        let new = board(json!([{"columns": [column("To pick", &["Figs", "Nuts"])]}]));
        let mut on = OnBoard {
            title: old.title.clone(),
            spot: spot(Kind::Column, "To pick", Some("Plums")),
            is_gone: false,
            answer: None,
            is_at_table: false,
        };
        assert_eq!(
            on.told(),
            "On the card \"Plums\" in the column \"To pick\" of your board \"Harvest\":"
        );
        on.follow(Some(&Moves::between(&old, &new)), Some(&new));
        assert!(on.is_gone && on.needs_quote());
        assert_eq!(
            on.told(),
            "On the card \"Plums\" in the column \"To pick\", which is no longer on your board \"Harvest\":"
        );
        on.follow(Some(&Moves::between(&new, &old)), Some(&old));
        assert!(!on.is_gone);
        on.follow(None, None);
        assert!(on.is_gone);
    }

    #[test]
    fn an_answer_and_a_note_on_a_question_are_told_apart() {
        let asked = json!([{"question": {"text": "Which first?", "choices": [
            {"text": "Plums"}, {"text": "Figs"},
        ]}}]);
        let mut kept = kept(asked);
        let question = kept.board.sections()[0].spot.clone();
        let mut on = OnBoard {
            title: "Harvest".to_owned(),
            spot: question.clone(),
            is_gone: false,
            answer: None,
            is_at_table: false,
        };
        let told = "the question \"Which first?\" of your board \"Harvest\":";
        assert_eq!(on.told(), format!("On {told}"));
        on.answer = Some("Plums".to_owned());
        assert_eq!(on.told(), format!("The answer to {told}"));
        kept.fold_all();
        assert!(kept.folds.is_empty());
        let choices = kept.board.sections()[0].choices();
        assert_eq!(choices.len(), 2);
        assert!(choices.iter().all(|one| one.takes_comments() == question));
    }

    #[test]
    fn folding_everything_leaves_what_has_nothing_to_hide() {
        let mut kept = kept(json!([
            {"text": "Two trees are left"},
            {"columns": [
                {"name": "To pick", "cards": [{"text": "Plums", "note": "In the shed"}]},
                column("Picked", &[]),
            ]},
            {"diagram": "flowchart TB\n    Pick --> Sort"},
        ]));
        kept.fold_all();
        let folded = kept.folds.iter().map(|fold| fold.spot.title());
        assert_eq!(folded.collect::<Vec<_>>(), ["To pick", "Diagram"]);
        assert!(kept.is_folded());
        assert_eq!(kept.unfold_all().len(), 2);
        assert_eq!(kept.opened, [spot(Kind::Column, "To pick", Some("Plums"))]);
        assert!(!kept.is_folded());
    }

    #[test]
    fn a_choice_and_a_bar_are_found_again_and_no_card_is_mistaken_for_one() {
        let bars = |done: u64| json!([{"text": "Doors", "done": done, "opens": {"file": "a"}}, {"text": "Plums", "done": 1}]);
        let asked =
            json!({"text": "Which first?", "choices": [{"text": "Plums"}, {"text": "Figs"}]});
        let old = kept(json!([
            {"question": asked}, {"progress": bars(1)}, {"columns": [column("To pick", &["Plums", "Pears"])]},
        ]))
        .board;
        let new = kept(json!([
            {"columns": [column("To pick", &["Pears"])]}, {"progress": bars(2)}, {"question": asked},
        ]))
        .board;
        let moves = Moves::between(&old, &new);
        let figs = spot(Kind::Question, "Which first?", Some("Figs"));
        let doors = spot(Kind::Progress, "", Some("Doors"));
        for same in [figs, doors] {
            assert_eq!(moves.moved(&same).as_ref(), Some(&same));
        }
        let plums = spot(Kind::Column, "To pick", Some("Plums"));
        assert_eq!(moves.moved(&plums), None);
        let sections = new.sections();
        let stops = sections.iter().map(|section| section.stops().len());
        assert_eq!(stops.collect::<Vec<_>>(), [1, 1, 2]);
    }
}
