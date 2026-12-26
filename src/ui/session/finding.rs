use super::SessionTab;
use super::entries::Row;
use crate::agents::said;
use crate::agents::transcript::{self, Entry};
use crate::terminal::Find;
use crate::theme::ink;
use crate::ui::parts::after;
use crate::ui::{icon, tool};
use gpui_kit::assets::IconName;
use gpui_kit::component::input::{Escape, Input, InputEvent, InputState, SelectAll};
use gpui_kit::component::{Disableable, Sizable, h_flex};
use gpui_kit::*;

pub struct Search {
    query: Entity<InputState>,
    pub places: Vec<u64>,
    at: usize,
    is_landed: bool,
    _typed: Subscription,
    _finding: Option<Task<()>>,
}

impl Search {
    pub fn place(&self) -> Option<u64> {
        self.places.get(self.at).copied()
    }
}

impl SessionTab {
    fn search(
        &mut self,
        query: String,
        places: Vec<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let query = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Find in this conversation")
                .default_value(query)
        });
        let typed = cx.subscribe_in(&query, window, |this, _, event, _, cx| match event {
            InputEvent::Change => this.find_again(None, cx),
            InputEvent::PressEnter { shift, .. } => this.step(if *shift { 1 } else { -1 }, cx),
            _ => {}
        });
        self.search = Some(Search {
            query,
            places,
            at: 0,
            is_landed: false,
            _typed: typed,
            _finding: None,
        });
    }

    pub fn look_for(
        &mut self,
        query: String,
        place: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.search(query, vec![place], window, cx);
        self.find_again(Some(place), cx);
        self.reading = true;
        self.land(cx);
        self.follow(window, cx);
    }

    fn is_yours(&self, row: Row) -> bool {
        let Row::Entry(index) = row else {
            return false;
        };
        matches!(self.said().entries.get(index), Some(Entry::User(_)))
    }

    pub(super) fn go_up(&mut self, cx: &mut Context<Self>) {
        let top = self.list.logical_scroll_top();
        let until = top.item_ix + usize::from(top.offset_in_item > px(0.));
        let mut above = (0..until.min(self.rows.len())).rev();
        if let Some(item_ix) = above.find(|&at| self.is_yours(self.rows[at])) {
            self.scroll_to_row(item_ix);
            cx.notify();
        }
    }

    pub(super) fn go_down(&mut self, cx: &mut Context<Self>) {
        let top = self.list.logical_scroll_top().item_ix;
        let below = (top + 1..self.rows.len()).find(|&at| self.is_yours(self.rows[at]));
        match below {
            Some(item_ix) => self.scroll_to_row(item_ix),
            None => self.list.set_follow_mode(FollowMode::Tail),
        }
        cx.notify();
    }

    fn scroll_to_row(&self, item_ix: usize) {
        self.list.scroll_to(ListOffset {
            item_ix,
            offset_in_item: px(0.),
        });
    }

    pub(super) fn open_find(&mut self, _: &Find, window: &mut Window, cx: &mut Context<Self>) {
        if self.search.is_none() {
            self.search(String::new(), Vec::new(), window, cx);
        }
        if let Some(search) = &self.search {
            search.query.update(cx, |query, cx| query.focus(window, cx));
            window.dispatch_action(Box::new(SelectAll), cx);
        }
        cx.notify();
    }

    fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search = None;
        self.focus(window, cx);
        cx.notify();
    }

    fn holding(&self, query: &str) -> Vec<u64> {
        let query = query.to_lowercase();
        let entries = self.said().entries.iter().enumerate();
        entries
            .filter(|(_, entry)| match entry {
                Entry::User(text) | Entry::Reply(text) => text.to_lowercase().contains(&query),
                _ => false,
            })
            .filter_map(|(at, _)| self.said().place(at))
            .collect()
    }

    fn find_again(&mut self, kept: Option<u64>, cx: &mut Context<Self>) {
        let Some(search) = &self.search else {
            return;
        };
        let query = search.query.read(cx).value().trim().to_owned();
        let known = if query.is_empty() {
            Vec::new()
        } else {
            self.holding(&query)
        };
        let path = self.transcript(cx).map(|(_, path, _)| path);
        let database = self.hub.read(cx).paths.index();
        let finding = cx.background_spawn(async move {
            let saved = path.and_then(|path| said::places(&database, &query, &path).ok());
            let mut places = saved.unwrap_or_default();
            places.extend(known);
            places.sort_unstable();
            places.dedup();
            places
        });
        if let Some(search) = &mut self.search {
            search._finding = Some(after(finding, cx, move |this, places, cx| {
                this.found(places, kept, cx);
            }));
        }
    }

    fn found(&mut self, places: Vec<u64>, kept: Option<u64>, cx: &mut Context<Self>) {
        let Some(search) = &mut self.search else {
            return;
        };
        match kept.map(|kept| places.binary_search(&kept)) {
            Some(Ok(at)) => (search.places, search.at) = (places, at),
            Some(Err(_)) => {}
            None => {
                search.at = places.len().saturating_sub(1);
                search.places = places;
                search.is_landed = false;
                self.land(cx);
            }
        }
        cx.notify();
    }

    pub(super) fn land(&mut self, cx: &mut Context<Self>) {
        if self.read_to.is_none() {
            return;
        }
        let Some(search) = self.search.as_mut().filter(|search| !search.is_landed) else {
            return;
        };
        search.is_landed = true;
        let Some(place) = search.place() else {
            return;
        };
        if self.reveal(place) {
            return cx.notify();
        }
        let Some((agent, path, _)) = self.transcript(cx) else {
            return;
        };
        let reading =
            cx.background_spawn(async move { (transcript::around(agent, &path, place), path) });
        self._reading = Some(after(reading, cx, move |this, (read, path), cx| {
            this._reading = None;
            this.take_part(read, path);
            this.reveal(place);
            cx.notify();
        }));
    }

    fn reveal(&mut self, place: u64) -> bool {
        let Some(index) = (0..self.said().entries.len()).find(|&index| self.is_at(index, place))
        else {
            return false;
        };
        let folded = self.rows.iter().find_map(|row| match *row {
            Row::Steps(from, to) => (from..to).contains(&index).then_some(from),
            Row::Entry(_) => None,
        });
        if let Some(from) = folded {
            self.opened.insert(from);
            self.arrange();
        }
        if let Some(item_ix) = self.rows.iter().position(|&row| row == Row::Entry(index)) {
            self.scroll_to_row(item_ix);
        }
        true
    }

    pub(super) fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        if let Some(search) = self
            .search
            .as_mut()
            .filter(|search| !search.places.is_empty())
        {
            search.at = (search.at as isize + by).rem_euclid(search.places.len() as isize) as usize;
            search.is_landed = false;
        }
        self.land(cx);
        cx.notify();
    }

    pub(super) fn search_bar(&self, cx: &mut Context<Self>) -> Option<Div> {
        let ink = ink(cx);
        let search = self.search.as_ref()?;
        let count = search.places.len();
        let is_blank = search.query.read(cx).value().trim().is_empty();
        let step = |id, glyph, tip, by| {
            tool(id, glyph, tip)
                .small()
                .disabled(count < 2)
                .on_click(cx.listener(move |this, _, _, cx| this.step(by, cx)))
        };
        Some(
            h_flex()
                .flex_shrink_0()
                .px_3()
                .py_1()
                .gap_2()
                .border_b_1()
                .border_color(ink.outline)
                .bg(ink.surface)
                .text_size(px(13.))
                .on_action(cx.listener(|this, _: &Escape, window, cx| this.close_find(window, cx)))
                .child(icon(IconName::Search, 14.).text_color(ink.muted))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(Input::new(&search.query).appearance(false).small()),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_color(ink.muted)
                        .child(match count {
                            _ if is_blank => String::new(),
                            0 => "No messages".to_owned(),
                            _ => format!("{} of {count}", search.at + 1),
                        }),
                )
                .child(step(
                    "earlier",
                    IconName::ArrowUp,
                    "Earlier message. Enter",
                    -1,
                ))
                .child(step(
                    "later",
                    IconName::ArrowDown,
                    "Later message. Shift+Enter",
                    1,
                ))
                .child(
                    tool("end-search", IconName::Close, "Stop looking. Esc")
                        .small()
                        .on_click(cx.listener(|this, _, window, cx| this.close_find(window, cx))),
                ),
        )
    }
}
