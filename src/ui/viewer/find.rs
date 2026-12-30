use super::edit;
use super::{Body, FileTab, Shown};
use crate::search;
use crate::theme::ink;
use crate::ui::find_box::{CLEAR, FindBox, Placed, TOP, does, tally};
use crate::ui::web::finding::Finder as PageFinder;
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{
    EditorState, InputEvent, InputState, OverviewRulerDecoration,
    OverviewRulerDecorationCollection, OverviewRulerLane, RangeDecoration, RangeDecorationStyle,
    RopeExt,
};
use gpui_kit::*;
use regex::{Regex, RegexBuilder};
use std::ops::Range;

const MOST: usize = 20_000;

#[derive(Clone, Copy, Default)]
struct Options {
    case: bool,
    word: bool,
    regex: bool,
}

pub struct Finder {
    query: Entity<InputState>,
    replacement: Entity<InputState>,
    replacing: bool,
    options: Options,
    within: Option<Range<usize>>,
    matches: Vec<Range<usize>>,
    at: usize,
    problem: bool,
    placed: Placed,
    is_unseen: bool,
    room: Pixels,
    ruler: OverviewRulerDecorationCollection,
    _changes: Subscription,
}

pub enum Bar {
    Find(Box<Finder>),
    GoTo {
        place: Entity<InputState>,
        _changes: Subscription,
    },
}

fn pattern(query: &str, options: Options) -> Option<Regex> {
    let source = if options.regex {
        query.to_owned()
    } else {
        regex::escape(query)
    };
    RegexBuilder::new(&source)
        .case_insensitive(!options.case)
        .multi_line(true)
        .build()
        .ok()
}

fn every<'a>(
    pattern: &'a Regex,
    text: &'a str,
    word: bool,
    within: Option<&'a Range<usize>>,
) -> impl Iterator<Item = Range<usize>> + 'a {
    pattern
        .find_iter(text)
        .map(|found| found.range())
        .filter(|range| !range.is_empty())
        .filter(move |range| {
            within.is_none_or(|part| range.start >= part.start && range.end <= part.end)
        })
        .filter(move |range| !word || edit::whole(text, range))
}

fn matches(
    pattern: &Regex,
    text: &str,
    word: bool,
    within: Option<&Range<usize>>,
) -> Vec<Range<usize>> {
    every(pattern, text, word, within).take(MOST).collect()
}

fn replaced(
    pattern: &Regex,
    text: &str,
    ranges: &[Range<usize>],
    replacement: &str,
    expand: bool,
) -> String {
    let replacement = &if expand {
        search::template(replacement, pattern.captures_len())
    } else {
        replacement.to_owned()
    };
    let mut result = String::new();
    let mut copied = 0;
    for range in ranges {
        result.push_str(&text[copied..range.start]);
        match pattern.captures_at(text, range.start).filter(|_| expand) {
            Some(found) => found.expand(replacement, &mut result),
            None => result.push_str(replacement),
        }
        copied = range.end;
    }
    result.push_str(&text[copied..]);
    result
}

fn shown_at(editor: &EditorState, range: &Range<usize>) -> Option<Bounds<Pixels>> {
    let [first, last] = [range.start, range.end].map(|at| editor.range_to_bounds(&(at..at)));
    let (first, last) = (first?, last?);
    let is_one_row = first.top() == last.top();
    let row = editor.input_bounds();
    let left = if is_one_row { first.left() } else { row.left() };
    let right = if is_one_row { last.left() } else { row.right() };
    Some(Bounds::from_corners(
        point(left, first.top()),
        point(right, last.bottom()),
    ))
}

fn place(written: &str) -> Option<(u32, u32)> {
    let mut parts = written.trim().split([':', ',']);
    let line = parts.next()?.trim().parse().ok()?;
    let column = parts
        .next()
        .and_then(|column| column.trim().parse().ok())
        .unwrap_or(1);
    Some((line, column))
}

impl FileTab {
    pub(super) fn finding(&self) -> bool {
        matches!(self.bar, Some(Bar::Find(_)))
    }

    pub(super) fn open_find(
        &mut self,
        replacing: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.editor() else {
            return;
        };
        if let Some(page) = self.only_html() {
            if !replacing {
                return page.update(cx, |page, cx| page.find(PageFinder::open, window, cx));
            }
            self.show_as(Shown::Source, window, cx);
        }
        let selected = editor.read(cx).selected_text().to_string();
        let seed = (!selected.is_empty() && !selected.contains('\n')).then_some(selected);
        if !self.finding() {
            let query = cx.new(|cx| InputState::new(window, cx).placeholder("Find"));
            let replacement = cx.new(|cx| InputState::new(window, cx).placeholder("Replace with"));
            let changes = cx.subscribe_in(&query, window, |this, _, event, _, cx| match event {
                InputEvent::Change => {
                    this.find_again(cx);
                    this.step_from_cursor(cx);
                }
                InputEvent::PressEnter { shift, .. } => this.step(!shift, cx),
                _ => {}
            });
            let ruler = editor.update(cx, |editor, cx| {
                editor.create_overview_ruler_decorations_collection(Vec::new(), cx)
            });
            self.bar = Some(Bar::Find(Box::new(Finder {
                query,
                replacement,
                replacing,
                options: Options::default(),
                within: None,
                matches: Vec::new(),
                at: 0,
                problem: false,
                placed: Placed::default(),
                is_unseen: false,
                room: px(0.),
                ruler,
                _changes: changes,
            })));
        }
        if let Some(Bar::Find(finder)) = &mut self.bar {
            finder.replacing |= replacing;
            let query = finder.query.clone();
            query.update(cx, |query, cx| {
                if let Some(seed) = seed {
                    query.set_value(seed, window, cx);
                }
                query.focus(window, cx);
            });
            window.dispatch_action(Box::new(gpui_kit::component::input::SelectAll), cx);
        }
        self.find_again(cx);
        let selected = editor.read(cx).selected_range();
        if let Some(Bar::Find(finder)) = &mut self.bar
            && let Some(at) = finder.matches.iter().position(|range| *range == selected)
        {
            finder.at = at;
            finder.is_unseen = true;
            self.mark_matches(cx);
        }
        cx.notify();
    }

    pub(super) fn close_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Bar::Find(finder)) = self.bar.take() {
            finder.ruler.set(Vec::new(), cx);
            if let Some(code) = self.code() {
                code.finds.set(Vec::new(), cx);
            }
        }
        self.focus(window, cx);
        cx.notify();
    }

    pub(super) fn find_again(&mut self, cx: &mut Context<Self>) {
        let ink = ink(cx);
        let Body::Text(code) = &self.body else {
            return;
        };
        let Some(Bar::Find(finder)) = &mut self.bar else {
            return;
        };
        let query = finder.query.read(cx).value();
        let found = pattern(&query, finder.options).filter(|_| !query.is_empty());
        finder.problem = !query.is_empty() && found.is_none();
        let text = code.editor.read(cx).value();
        finder.within = finder
            .within
            .take()
            .filter(|part| part.end <= text.len())
            .filter(|part| text.is_char_boundary(part.start) && text.is_char_boundary(part.end));
        finder.matches = found.map_or_else(Vec::new, |found| {
            matches(&found, &text, finder.options.word, finder.within.as_ref())
        });
        finder.at = finder.at.min(finder.matches.len().saturating_sub(1));
        finder.ruler.set(
            finder
                .matches
                .iter()
                .map(|range| {
                    OverviewRulerDecoration::new(range.clone())
                        .with_lane(OverviewRulerLane::Center)
                        .with_color(ink.muted)
                })
                .collect(),
            cx,
        );
        self.mark_matches(cx);
        cx.notify();
    }

    fn mark_matches(&self, cx: &mut Context<Self>) {
        let (Body::Text(code), Some(Bar::Find(finder))) = (&self.body, &self.bar) else {
            return;
        };
        let ink = ink(cx);
        let marks = finder
            .matches
            .iter()
            .enumerate()
            .map(|(at, range)| {
                RangeDecoration::new(range.clone())
                    .with_style(RangeDecorationStyle::Fill)
                    .with_color(if at == finder.at {
                        ink.found
                    } else {
                        ink.selection
                    })
            })
            .chain(finder.within.iter().map(|part| {
                RangeDecoration::new(part.clone())
                    .with_style(RangeDecorationStyle::Frame)
                    .with_color(ink.outline_strong)
            }))
            .collect();
        code.finds.set(marks, cx);
    }

    fn go_to_match(&mut self, at: usize, cx: &mut Context<Self>) {
        let Some(editor) = self.editor() else {
            return;
        };
        let Some(Bar::Find(finder)) = &mut self.bar else {
            return;
        };
        let Some(range) = finder.matches.get(at).cloned() else {
            return;
        };
        finder.at = at;
        finder.is_unseen = true;
        editor.update(cx, |editor, cx| {
            let position = editor.text().offset_to_position(range.start);
            editor.unfold_at(position, cx);
            editor.set_selected_range(range, cx);
            super::text::reveal(editor, position.line as usize, cx);
        });
        self.mark_matches(cx);
        cx.notify();
    }

    fn come_clear(&mut self, cx: &mut Context<Self>) {
        let (Some(editor), Some(Bar::Find(finder))) = (self.editor(), &mut self.bar) else {
            return;
        };
        finder.is_unseen = false;
        let over = finder.placed.get();
        let editor = editor.read(cx);
        let hidden = finder
            .matches
            .get(finder.at)
            .and_then(|range| shown_at(editor, range))
            .filter(|found| found.intersects(&over));
        if let Some(found) = hidden {
            let top = finder.room + editor.scroll_offset().y;
            self.put_text_at(top + over.bottom() + CLEAR - found.top(), cx);
        }
    }

    pub(super) fn room(&self) -> Pixels {
        match &self.bar {
            Some(Bar::Find(finder)) => finder.room,
            _ => px(0.),
        }
    }

    pub(super) fn scroll_room(&mut self, up: Pixels, cx: &mut Context<Self>) -> bool {
        let (Some(editor), room) = (self.editor(), self.room()) else {
            return false;
        };
        let top = room + editor.read(cx).scroll_offset().y + up;
        (room > px(0.) || top > px(0.)) && self.put_text_at(top, cx)
    }

    fn put_text_at(&mut self, top: Pixels, cx: &mut Context<Self>) -> bool {
        let (Some(editor), Some(Bar::Find(finder))) = (self.editor(), &mut self.bar) else {
            return false;
        };
        let most = TOP + finder.placed.get().size.height + CLEAR;
        let room = top.clamp(px(0.), most);
        let mut scroll = editor.read(cx).scroll_offset();
        if (room, top.min(px(0.))) == (finder.room, scroll.y) {
            return false;
        }
        finder.room = room;
        scroll.y = top.min(px(0.));
        editor.update(cx, |editor, cx| editor.set_scroll_offset(scroll, cx));
        cx.notify();
        true
    }

    fn step_from_cursor(&mut self, cx: &mut Context<Self>) {
        let (Some(editor), Some(Bar::Find(finder))) = (self.editor(), &self.bar) else {
            return;
        };
        let from = editor.read(cx).selected_range().start;
        let at = finder
            .matches
            .iter()
            .position(|range| range.start >= from)
            .unwrap_or(0);
        self.go_to_match(at, cx);
    }

    pub(super) fn step(&mut self, forward: bool, cx: &mut Context<Self>) {
        let (Some(editor), Some(Bar::Find(finder))) = (self.editor(), &self.bar) else {
            return;
        };
        if finder.matches.is_empty() {
            return;
        }
        let selected = editor.read(cx).selected_range();
        let count = finder.matches.len();
        let at = if forward {
            finder
                .matches
                .iter()
                .position(|range| range.start >= selected.end && *range != selected)
                .unwrap_or(0)
        } else {
            finder
                .matches
                .iter()
                .rposition(|range| range.start < selected.start)
                .unwrap_or(count - 1)
        };
        self.go_to_match(at, cx);
    }

    fn replace_found(&mut self, all: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Bar::Find(finder)) = &self.bar else {
            return;
        };
        let query = finder.query.read(cx).value();
        let Some(found) = pattern(&query, finder.options) else {
            return;
        };
        let Some(editor) = self.editor() else {
            return;
        };
        let ranges = if all {
            let text = editor.read(cx).value();
            every(&found, &text, finder.options.word, finder.within.as_ref()).collect()
        } else {
            let selected = editor.read(cx).selected_range();
            if !finder.matches.contains(&selected) {
                return self.step(true, cx);
            }
            vec![selected]
        };
        let replacement = finder.replacement.read(cx).value();
        let expand = finder.options.regex;
        let growth = finder.within.clone();
        let mut grown = 0;
        self.change_text(
            |text, _| {
                let next = replaced(&found, text, &ranges, &replacement, expand);
                grown = next.len() as isize - text.len() as isize;
                let at = ranges.first().map_or(0, |range| range.start)
                    + if all {
                        0
                    } else {
                        (ranges[0].len() as isize + grown) as usize
                    };
                edit::difference(text, &next, vec![(at..at, false)])
            },
            window,
            cx,
        );
        if let (Some(Bar::Find(finder)), Some(part)) = (&mut self.bar, growth) {
            finder.within = Some(part.start..part.end.saturating_add_signed(grown));
        }
        self.find_again(cx);
        if !all {
            self.step_from_cursor(cx);
        }
    }

    fn switch(&mut self, flag: fn(&mut Options) -> &mut bool, cx: &mut Context<Self>) {
        if let Some(Bar::Find(finder)) = &mut self.bar {
            let flag = flag(&mut finder.options);
            *flag = !*flag;
            self.find_again(cx);
        }
    }

    fn within_selection(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.editor() else {
            return;
        };
        let selected = editor.read(cx).selected_range();
        if let Some(Bar::Find(finder)) = &mut self.bar {
            finder.within = match finder.within {
                Some(_) => None,
                None => Some(selected).filter(|range| !range.is_empty()),
            };
            self.find_again(cx);
        }
    }

    pub(super) fn open_go_to(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.code().is_none() && !matches!(self.body, Body::Paged(_)) {
            return;
        }
        if self.only_html().is_some() {
            self.show_as(Shown::Source, window, cx);
        }
        self.close_bar(window, cx);
        let place_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Line, or line:column"));
        let changes = cx.subscribe_in(&place_input, window, |this, input, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. })
                && let Some((line, column)) = place(&input.read(cx).value())
            {
                this.close_bar(window, cx);
                this.go_to(line, column, window, cx);
            }
        });
        place_input.update(cx, |input, cx| input.focus(window, cx));
        self.bar = Some(Bar::GoTo {
            place: place_input,
            _changes: changes,
        });
        cx.notify();
    }

    pub(super) fn bar_view(&self, beside: Pixels, cx: &mut Context<Self>) -> Option<FindBox> {
        let close = does(cx, Self::close_bar);
        let finder = match self.bar.as_ref()? {
            Bar::GoTo { place, .. } => {
                let lines = self
                    .editor()
                    .map(|editor| editor.read(cx).text().lines_len());
                let shown = FindBox::new(place, close).beside(beside);
                return Some(match lines {
                    Some(lines) => shown.told(format!("1 to {lines}"), false),
                    None => shown,
                });
            }
            Bar::Find(finder) => finder,
        };
        let options = finder.options;
        let told = if finder.problem {
            "Invalid pattern".to_owned()
        } else if finder.query.read(cx).value().is_empty() {
            String::new()
        } else {
            tally(finder.at, finder.matches.len(), MOST)
        };
        let switch = |flag: fn(&mut Options) -> &mut bool| {
            does(cx, move |this, _, cx| this.switch(flag, cx))
        };
        let (this, placed, is_unseen) = (cx.weak_entity(), finder.placed.clone(), finder.is_unseen);
        Some(
            FindBox::new(&finder.query, close)
                .beside(beside)
                .switch(
                    IconName::CaseSensitive,
                    "Match case",
                    options.case,
                    switch(|options| &mut options.case),
                )
                .switch(
                    IconName::WholeWord,
                    "Whole word",
                    options.word,
                    switch(|options| &mut options.word),
                )
                .switch(
                    IconName::Regex,
                    "Regular expression",
                    options.regex,
                    switch(|options| &mut options.regex),
                )
                .told(told, finder.problem)
                .steps(
                    ["Previous match. Shift+Enter", "Next match. Enter"],
                    !finder.matches.is_empty(),
                    does(cx, |this, _, cx| this.step(false, cx)),
                    does(cx, |this, _, cx| this.step(true, cx)),
                )
                .within(
                    IconName::SquareDashedText,
                    "Find in selection",
                    finder.within.is_some(),
                    does(cx, |this, _, cx| this.within_selection(cx)),
                )
                .replacing(
                    finder.replacing.then_some(&finder.replacement),
                    does(cx, Self::fold_replace),
                    does(cx, |this, window, cx| this.replace_found(false, window, cx)),
                    does(cx, |this, window, cx| this.replace_found(true, window, cx)),
                )
                .placed(move |bounds, cx| {
                    let has_moved = placed.replace(bounds) != bounds;
                    if is_unseen || has_moved {
                        let this = this.clone();
                        cx.defer(move |cx| {
                            this.update(cx, Self::come_clear).ok();
                        });
                    }
                }),
        )
    }

    fn fold_replace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Bar::Find(finder)) = &mut self.bar {
            finder.replacing = !finder.replacing;
            let input = if finder.replacing {
                &finder.replacement
            } else {
                &finder.query
            };
            input.update(cx, |input, cx| input.focus(window, cx));
            cx.notify();
        }
    }
}

#[cfg(test)]
impl FileTab {
    pub(super) fn find_box_bounds(&self) -> Bounds<Pixels> {
        match &self.bar {
            Some(Bar::Find(finder)) => finder.placed.get(),
            _ => Bounds::default(),
        }
    }

    pub(super) fn replace_every(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(Bar::Find(finder)) = &self.bar {
            finder.replacement.update(cx, |input, cx| {
                input.set_value(text.to_owned(), window, cx);
            });
            self.replace_found(true, window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{MOST, Options, every, matches, pattern, place, replaced};
    use std::ops::Range;

    fn found(query: &str, text: &str, options: Options) -> Vec<Range<usize>> {
        matches(&pattern(query, options).unwrap(), text, options.word, None)
    }

    #[test]
    fn case_words_and_patterns_narrow_what_is_found() {
        let plain = Options::default();
        assert_eq!(found("ab", "ab AB cab", plain).len(), 3);
        let case = Options {
            case: true,
            ..plain
        };
        assert_eq!(found("ab", "ab AB cab", case), [0..2, 7..9]);
        let word = Options {
            word: true,
            ..plain
        };
        assert_eq!(found("ab", "ab AB cab", word), [0..2, 3..5]);
        assert_eq!(found("a.", "a. ax", plain), std::slice::from_ref(&(0..2)));
        let regex = Options {
            regex: true,
            ..plain
        };
        assert_eq!(found("^a.$", "ax\nbab\nay", regex), [0..2, 7..9]);
        assert!(pattern("(", regex).is_none());
    }

    #[test]
    fn replacing_expands_groups_only_for_patterns() {
        let regex = pattern(
            r"(\w)=(\w)",
            Options {
                regex: true,
                ..Options::default()
            },
        )
        .unwrap();
        let text = "a=1 b=2";
        assert_eq!(
            replaced(&regex, text, &[0..3, 4..7], "$2=$1", true),
            "1=a 2=b"
        );
        assert_eq!(
            replaced(&regex, text, std::slice::from_ref(&(4..7)), "$2", false),
            "a=1 $2"
        );
        assert_eq!(
            replaced(
                &regex,
                text,
                std::slice::from_ref(&(0..3)),
                "$1st\\n${2}",
                true
            ),
            "ast\n${2} b=2"
        );
    }

    #[test]
    fn replacing_everything_goes_past_what_is_marked() {
        let text = "a ".repeat(MOST + 5);
        let plain = pattern("a", Options::default()).unwrap();
        assert_eq!(matches(&plain, &text, false, None).len(), MOST);
        assert_eq!(every(&plain, &text, false, None).count(), MOST + 5);
    }

    #[test]
    fn a_place_is_a_line_and_maybe_a_column() {
        assert_eq!(place(" 12 "), Some((12, 1)));
        assert_eq!(place("12:4"), Some((12, 4)));
        assert_eq!(place("12,4"), Some((12, 4)));
        assert_eq!(place("x"), None);
    }
}
