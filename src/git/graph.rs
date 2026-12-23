#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Row {
    pub column: usize,
    pub above: Vec<(usize, usize)>,
    pub below: Vec<(usize, usize)>,
}

impl Row {
    pub fn width(&self) -> usize {
        self.above
            .iter()
            .chain(&self.below)
            .flat_map(|&(from, to)| [from, to])
            .chain([self.column])
            .max()
            .unwrap_or_default()
            + 1
    }
}

fn take(lanes: &mut Vec<Option<String>>, hash: &str) -> usize {
    let at = lanes.iter().position(Option::is_none).unwrap_or_else(|| {
        lanes.push(None);
        lanes.len() - 1
    });
    lanes[at] = Some(hash.to_owned());
    at
}

pub fn rows<'a>(commits: impl Iterator<Item = (&'a str, &'a [String])>) -> Vec<Row> {
    let mut lanes: Vec<Option<String>> = Vec::new();
    commits
        .map(|(hash, parents)| {
            let waiting = |lanes: &[Option<String>], wanted: &str| {
                lanes
                    .iter()
                    .position(|lane| lane.as_deref() == Some(wanted))
            };
            let column = waiting(&lanes, hash).unwrap_or_else(|| {
                let at = take(&mut lanes, hash);
                lanes[at] = None;
                at
            });
            let mut row = Row {
                column,
                ..Row::default()
            };
            for (at, lane) in lanes.iter_mut().enumerate() {
                match lane.as_deref() {
                    Some(wanted) if wanted == hash => {
                        row.above.push((at, column));
                        *lane = None;
                    }
                    Some(_) => {
                        row.above.push((at, at));
                        row.below.push((at, at));
                    }
                    None => {}
                }
            }
            for (number, parent) in parents.iter().enumerate() {
                let known = waiting(&lanes, parent).filter(|&at| number > 0 || at < column);
                let to = known.unwrap_or_else(|| {
                    if number == 0 {
                        lanes.resize(lanes.len().max(column + 1), None);
                        lanes[column] = Some(parent.clone());
                        column
                    } else {
                        take(&mut lanes, parent)
                    }
                });
                row.below.push((column, to));
            }
            while lanes.last().is_some_and(Option::is_none) {
                lanes.pop();
            }
            row
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_merge_opens_a_lane_and_the_shared_commit_closes_it() {
        let commits = [
            ("merge", vec!["left", "right"]),
            ("right", vec!["base"]),
            ("left", vec!["base"]),
            ("base", vec![]),
        ]
        .map(|(hash, parents)| {
            let parents = parents.into_iter().map(str::to_owned).collect::<Vec<_>>();
            (hash, parents)
        });
        let rows = rows(
            commits
                .iter()
                .map(|(hash, parents)| (*hash, parents.as_slice())),
        );
        assert_eq!(
            rows.iter().map(|row| row.column).collect::<Vec<_>>(),
            [0, 1, 0, 0]
        );
        assert_eq!(rows[0].below, [(0, 0), (0, 1)]);
        assert_eq!(rows[1].above, [(0, 0), (1, 1)]);
        assert_eq!(rows[1].below, [(0, 0), (1, 1)]);
        assert_eq!(rows[2].below, [(1, 1), (0, 0)]);
        assert_eq!(rows[3].above, [(0, 0), (1, 0)]);
        assert_eq!(rows[3].width(), 2);
    }
}
