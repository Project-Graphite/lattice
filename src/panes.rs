use serde::{Deserialize, Serialize};

pub const GAP: f32 = 5.;
const EDGE: f32 = 0.28;
const ROOMY: f32 = 440.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

impl Side {
    pub fn across(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }

    pub fn turned(self) -> Self {
        match self {
            Self::Left => Self::Top,
            Self::Right => Self::Bottom,
            Self::Top => Self::Left,
            Self::Bottom => Self::Right,
        }
    }

    fn after(self) -> bool {
        matches!(self, Self::Right | Self::Bottom)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tree<L> {
    Pane(L),
    Split {
        across: bool,
        parts: Vec<(f32, Tree<L>)>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        turned: Option<bool>,
    },
}

impl<L> Tree<L> {
    pub fn leaves(&self) -> Vec<&L> {
        match self {
            Self::Pane(leaf) => vec![leaf],
            Self::Split { parts, .. } => parts.iter().flat_map(|(_, part)| part.leaves()).collect(),
        }
    }

    pub fn leaves_mut(&mut self) -> Vec<&mut L> {
        match self {
            Self::Pane(leaf) => vec![leaf],
            Self::Split { parts, .. } => parts
                .iter_mut()
                .flat_map(|(_, part)| part.leaves_mut())
                .collect(),
        }
    }

    pub fn map<M>(self, map: &mut impl FnMut(L) -> M) -> Tree<M> {
        match self {
            Self::Pane(leaf) => Tree::Pane(map(leaf)),
            Self::Split {
                across,
                parts,
                turned,
            } => Tree::Split {
                across,
                turned,
                parts: parts
                    .into_iter()
                    .map(|(share, part)| (share, part.map(map)))
                    .collect(),
            },
        }
    }

    pub fn filter_map<M>(&self, map: &mut impl FnMut(&L) -> Option<M>) -> Option<Tree<M>> {
        match self {
            Self::Pane(leaf) => map(leaf).map(Tree::Pane),
            Self::Split {
                across,
                parts,
                turned,
            } => Tree::kept(
                *across,
                *turned,
                parts
                    .iter()
                    .filter_map(|(share, part)| Some((*share, part.filter_map(map)?)))
                    .collect(),
            ),
        }
    }

    fn kept(across: bool, turned: Option<bool>, mut parts: Vec<(f32, Self)>) -> Option<Self> {
        if parts.len() < 2 {
            return parts.pop().map(|(_, part)| part);
        }
        let whole: f32 = parts.iter().map(|(share, _)| share).sum();
        for (share, _) in &mut parts {
            *share /= whole;
        }
        Some(Self::Split {
            across,
            parts,
            turned,
        })
    }

    pub fn suit(&mut self, tall: bool, width: f32) {
        self.face(tall, width, None);
    }

    fn face(&mut self, tall: bool, width: f32, around_turned: Option<bool>) {
        let Self::Split {
            across,
            parts,
            turned,
        } = self
        else {
            return;
        };
        let was = *across;
        let thinnest = parts.iter().map(|(share, _)| share * width);
        let is_roomy = thinnest.fold(f32::MAX, f32::min) >= ROOMY;
        *across = turned.unwrap_or(match (tall, was) {
            (true, true) => around_turned == Some(false) && is_roomy,
            (true, false) => around_turned == Some(true) && is_roomy,
            (false, true) => around_turned != Some(true),
            (false, false) => around_turned != Some(false),
        });
        *turned = Some(was);
        let now = *across;
        for (share, part) in parts {
            let width = if now { width * *share } else { width };
            part.face(tall, width, Some(now != was));
        }
    }

    pub fn split(&mut self, at: &impl Fn(&L) -> bool, side: Side, new: L) -> bool {
        self.insert(at, side, new).is_none()
    }

    fn insert(&mut self, at: &impl Fn(&L) -> bool, side: Side, mut new: L) -> Option<L> {
        match self {
            Self::Pane(leaf) if at(leaf) => {
                let Self::Pane(old) = std::mem::replace(
                    self,
                    Self::Split {
                        across: side.across(),
                        parts: Vec::new(),
                        turned: None,
                    },
                ) else {
                    unreachable!()
                };
                if let Self::Split { parts, .. } = self {
                    parts.extend([(0.5, Self::Pane(old)), (0.5, Self::Pane(new))]);
                    if !side.after() {
                        parts.swap(0, 1);
                    }
                }
                None
            }
            Self::Pane(_) => Some(new),
            Self::Split { across, parts, .. } => {
                if *across == side.across()
                    && let Some(found) = parts
                        .iter()
                        .position(|(_, part)| matches!(part, Self::Pane(leaf) if at(leaf)))
                {
                    let half = parts[found].0 / 2.;
                    parts[found].0 = half;
                    parts.insert(found + usize::from(side.after()), (half, Self::Pane(new)));
                    return None;
                }
                for (_, part) in parts {
                    new = part.insert(at, side, new)?;
                }
                Some(new)
            }
        }
    }

    pub fn even(&mut self, path: &[usize]) {
        if let Some(Self::Split { parts, .. }) = self.node(path) {
            let share = 1. / parts.len() as f32;
            for part in parts {
                part.0 = share;
            }
        }
    }

    pub fn resize(&mut self, path: &[usize], at: usize, position: f32, smallest: f32) {
        if let Some(Self::Split { parts, .. }) = self.node(path)
            && at + 1 < parts.len()
        {
            let before: f32 = parts[..at].iter().map(|(share, _)| share).sum();
            let pair = parts[at].0 + parts[at + 1].0;
            let smallest = smallest.min(pair / 2.);
            let first = (position - before).clamp(smallest, pair - smallest);
            parts[at].0 = first;
            parts[at + 1].0 = pair - first;
        }
    }

    fn node(&mut self, path: &[usize]) -> Option<&mut Self> {
        match path.split_first() {
            None => Some(self),
            Some((&next, rest)) => match self {
                Self::Pane(_) => None,
                Self::Split { parts, .. } => parts.get_mut(next)?.1.node(rest),
            },
        }
    }

    pub fn rects(&self, area: Rect) -> Vec<(&L, Rect)> {
        match self {
            Self::Pane(leaf) => vec![(leaf, area)],
            Self::Split { across, parts, .. } => {
                let length = if *across { area.w } else { area.h };
                let room = length - GAP * (parts.len() - 1) as f32;
                let mut from = 0.;
                parts
                    .iter()
                    .flat_map(|(share, part)| {
                        let size = room * share;
                        let at = if *across {
                            Rect {
                                x: area.x + from,
                                w: size,
                                ..area
                            }
                        } else {
                            Rect {
                                y: area.y + from,
                                h: size,
                                ..area
                            }
                        };
                        from += size + GAP;
                        part.rects(at)
                    })
                    .collect()
            }
        }
    }
}

pub fn zone(x: f32, y: f32) -> Option<Side> {
    [
        (x, Side::Left),
        (1. - x, Side::Right),
        (y, Side::Top),
        (1. - y, Side::Bottom),
    ]
    .into_iter()
    .filter(|(distance, _)| *distance < EDGE)
    .min_by(|a, b| a.0.total_cmp(&b.0))
    .map(|(_, side)| side)
}

pub fn beside(rects: &[(u64, Rect)], from: u64, side: Side) -> Option<u64> {
    let (_, here) = rects.iter().find(|(id, _)| *id == from)?;
    let span = |rect: &Rect| {
        if side.across() {
            (rect.y, rect.y + rect.h)
        } else {
            (rect.x, rect.x + rect.w)
        }
    };
    rects
        .iter()
        .filter_map(|(id, there)| {
            let distance = match side {
                Side::Left => here.x - (there.x + there.w),
                Side::Right => there.x - (here.x + here.w),
                Side::Top => here.y - (there.y + there.h),
                Side::Bottom => there.y - (here.y + here.h),
            };
            let (mine, theirs) = (span(here), span(there));
            let shared = mine.1.min(theirs.1) - mine.0.max(theirs.0);
            (distance >= -0.5 && shared > 0.).then_some((distance, shared, *id))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0).then(b.1.total_cmp(&a.1)))
        .map(|(_, _, id)| id)
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rect = Rect {
        x: 0.,
        y: 0.,
        w: 1_005.,
        h: 605.,
    };

    fn at(wanted: u32) -> impl Fn(&u32) -> bool {
        move |leaf| *leaf == wanted
    }

    fn nested() -> Tree<u32> {
        let mut tree = Tree::Pane(1);
        assert!(tree.split(&at(1), Side::Right, 2));
        assert!(tree.split(&at(2), Side::Bottom, 3));
        tree
    }

    fn placed(tree: &Tree<u32>) -> Vec<(u64, Rect)> {
        tree.rects(AREA)
            .into_iter()
            .map(|(leaf, rect)| (u64::from(*leaf), rect))
            .collect()
    }

    fn keep(tree: &Tree<u32>, wanted: impl Fn(u32) -> bool) -> Option<Tree<u32>> {
        tree.filter_map(&mut |leaf| wanted(*leaf).then_some(*leaf))
    }

    #[test]
    fn a_pane_splits_on_the_side_asked_for_and_joins_its_row() {
        let mut tree = Tree::Pane(1);
        tree.split(&at(1), Side::Left, 2);
        assert_eq!(tree.leaves(), [&2, &1]);
        tree.split(&at(1), Side::Right, 3);
        assert_eq!(tree.leaves(), [&2, &1, &3]);
        let Tree::Split { across, parts, .. } = &tree else {
            panic!("{tree:?}")
        };
        assert!(across);
        assert_eq!(
            parts.iter().map(|(share, _)| *share).collect::<Vec<_>>(),
            [0.5, 0.25, 0.25]
        );
        assert!(!tree.split(&at(9), Side::Top, 4));
        assert_eq!(nested().leaves(), [&1, &2, &3]);
    }

    #[test]
    fn panes_share_the_room_left_by_the_dividers() {
        let rects = placed(&nested());
        assert_eq!(rects[0].1, Rect { w: 500., ..AREA });
        assert_eq!(
            rects[2].1,
            Rect {
                x: 505.,
                y: 305.,
                w: 500.,
                h: 300.
            }
        );
    }

    #[test]
    fn closing_a_pane_gives_its_room_to_the_others() {
        let tree = keep(&nested(), |leaf| leaf != 3).unwrap();
        assert_eq!(
            tree,
            Tree::Split {
                across: true,
                parts: vec![(0.5, Tree::Pane(1)), (0.5, Tree::Pane(2))],
                turned: None,
            }
        );
        assert_eq!(keep(&tree, |leaf| leaf == 2), Some(Tree::Pane(2)));
        assert_eq!(keep(&tree, |_| false), None);
    }

    #[test]
    fn a_divider_drags_between_its_two_neighbours_and_evens_out() {
        let mut tree = Tree::Pane(1);
        tree.split(&at(1), Side::Right, 2);
        tree.split(&at(2), Side::Right, 3);
        let shares = |tree: &Tree<u32>| match tree {
            Tree::Split { parts, .. } => parts
                .iter()
                .map(|(share, _)| (share * 1_000.).round() / 1_000.)
                .collect(),
            Tree::Pane(_) => Vec::new(),
        };
        tree.resize(&[], 0, 0.6, 0.1);
        assert_eq!(shares(&tree), [0.6, 0.15, 0.25]);
        tree.resize(&[], 0, 0.99, 0.1);
        assert_eq!(shares(&tree), [0.65, 0.1, 0.25]);
        tree.even(&[]);
        assert_eq!(shares(&tree), [0.333; 3]);
    }

    #[test]
    fn the_edges_of_a_pane_split_it_and_the_middle_does_not() {
        assert_eq!(zone(0.05, 0.5), Some(Side::Left));
        assert_eq!(zone(0.95, 0.5), Some(Side::Right));
        assert_eq!(zone(0.5, 0.05), Some(Side::Top));
        assert_eq!(zone(0.5, 0.95), Some(Side::Bottom));
        assert_eq!(zone(0.5, 0.5), None);
        assert_eq!(zone(0.1, 0.02), Some(Side::Top));
    }

    #[test]
    fn focus_moves_to_the_pane_on_that_side() {
        let rects = placed(&nested());
        assert_eq!(beside(&rects, 1, Side::Right), Some(2));
        assert_eq!(beside(&rects, 2, Side::Bottom), Some(3));
        assert_eq!(beside(&rects, 3, Side::Top), Some(2));
        assert_eq!(beside(&rects, 3, Side::Left), Some(1));
        assert_eq!(beside(&rects, 1, Side::Left), None);
    }

    fn drawn(tree: &Tree<u32>) -> String {
        match tree {
            Tree::Pane(leaf) => leaf.to_string(),
            Tree::Split { across, parts, .. } => {
                let parts = parts.iter().map(|(_, part)| drawn(part));
                let between = if *across { "|" } else { "/" };
                format!("({})", parts.collect::<Vec<_>>().join(between))
            }
        }
    }

    fn split(across: bool, parts: Vec<Tree<u32>>) -> Tree<u32> {
        let share = 1. / parts.len() as f32;
        let parts = parts.into_iter().map(|part| (share, part)).collect();
        Tree::Split {
            across,
            parts,
            turned: None,
        }
    }

    #[test]
    fn what_was_side_by_side_is_stacked_in_a_tall_window_and_comes_back_as_it_was() {
        let pair = |across, a, b| split(across, vec![Tree::Pane(a), Tree::Pane(b)]);
        let four = || split(false, vec![pair(true, 1, 2), pair(true, 3, 4)]);
        let three = split(true, [1, 2, 3].map(Tree::Pane).to_vec());
        for (wide, width, tall) in [
            (pair(true, 1, 2), 1_036., "(1/2)"),
            (pair(false, 1, 2), 1_036., "(1/2)"),
            (three, 1_036., "(1/2/3)"),
            (nested(), 1_036., "(1/(2|3))"),
            (nested(), 716., "(1/(2/3))"),
            (four(), 1_036., "((1|2)/(3|4))"),
            (four(), 716., "((1/2)/(3/4))"),
        ] {
            let mut tree = wide.clone();
            for _ in 0..3 {
                tree.suit(true, width);
                assert_eq!(drawn(&tree), tall);
                tree.suit(false, width);
                assert_eq!(drawn(&tree), drawn(&wide));
                assert_eq!(placed(&tree), placed(&wide));
            }
        }
    }

    #[test]
    fn what_is_arranged_in_a_tall_window_stays_there_and_goes_beside_in_a_wide_one() {
        let mut tree = Tree::Pane(1);
        tree.split(&at(1), Side::Bottom, 2);
        tree.split(&at(2), Side::Right, 3);
        assert_eq!(drawn(&tree), "(1/(2|3))");
        tree.suit(false, 1_876.);
        assert_eq!(drawn(&tree), "(1|(2/3))");
        tree.split(&at(3), Side::Right, 4);
        assert_eq!(drawn(&tree), "(1|(2/(3|4)))");
        tree.suit(true, 1_036.);
        assert_eq!(drawn(&tree), "(1/(2|(3/4)))");
        tree.suit(false, 1_876.);
        assert_eq!(drawn(&tree), "(1|(2/(3|4)))");
    }

    #[test]
    fn a_saved_tree_says_how_it_is_wide_and_older_ones_still_load() {
        let mut tree = nested();
        assert!(!serde_json::to_string(&tree).unwrap().contains("turned"));
        tree.suit(true, 1_036.);
        tree.suit(false, 1_036.);
        let saved = serde_json::to_value(&tree).unwrap();
        assert_eq!(saved["split"]["across"], true);
        assert_eq!(saved["split"]["turned"], false);
        let older = r#"{"split":{"across":true,"parts":[[0.5,{"pane":1}],[0.5,{"pane":2}]]}}"#;
        assert_eq!(drawn(&serde_json::from_str(older).unwrap()), "(1|2)");
    }

    #[test]
    fn a_tree_survives_being_saved() {
        let tree = nested();
        let text = serde_json::to_string(&tree).unwrap();
        assert_eq!(serde_json::from_str::<Tree<u32>>(&text).unwrap(), tree);
    }
}
