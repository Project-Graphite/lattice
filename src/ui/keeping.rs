use super::dialogs::{self, after_menu};
use super::parts::{plural, quiet};
use super::web::as_address;
use super::web_state::Browsing;
use crate::bookmarks::{Bookmarks, folder_name};
use crate::theme::ink;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::searchable_list::{SearchableListItem, SearchableVec};
use gpui_kit::component::select::{Select, SelectState};
use gpui_kit::component::{IndexPath, Sizable, WindowExt, h_flex, v_flex};
use gpui_kit::*;

pub const BAR: &str = "Bookmark bar";

#[derive(Clone)]
pub struct Draft {
    id: Option<u64>,
    parent: Option<u64>,
    name: String,
    url: Option<String>,
}

#[derive(Clone)]
struct Place {
    id: Option<u64>,
    path: SharedString,
}

impl SearchableListItem for Place {
    type Value = Option<u64>;

    fn title(&self) -> SharedString {
        self.path.clone()
    }

    fn value(&self) -> &Self::Value {
        &self.id
    }
}

impl Draft {
    pub fn page(name: String, url: String) -> Self {
        Self {
            id: None,
            parent: None,
            name,
            url: Some(url),
        }
    }

    pub fn of(id: u64, browsing: &Entity<Browsing>, cx: &App) -> Self {
        let entry = browsing.read(cx).marks.all.get(id);
        Self {
            id: Some(id),
            parent: entry.and_then(|entry| entry.parent),
            name: entry.map(|entry| entry.name.clone()).unwrap_or_default(),
            url: entry.and_then(|entry| entry.url.clone()),
        }
    }

    fn title(&self) -> &'static str {
        match (self.id, &self.url) {
            (Some(_), None) => "Edit folder",
            (Some(_), Some(_)) => "Edit bookmark",
            (None, _) => "Bookmark the page",
        }
    }

    fn keep(&self, all: &mut Bookmarks, name: &str, url: Option<String>, parent: Option<u64>) {
        let Some(id) = self.id else {
            all.add(parent, name, url);
            return;
        };
        all.edit(id, name, url);
        if parent != self.parent {
            all.place(id, parent, None);
        }
    }
}

fn places(all: &Bookmarks, moved: Option<u64>) -> Vec<Place> {
    let bar = Place {
        id: None,
        path: BAR.into(),
    };
    let folders = all.folders().into_iter();
    let folders = folders
        .filter(|folder| moved.is_none_or(|moved| !all.is_within(folder.id, moved)))
        .map(|folder| Place {
            id: Some(folder.id),
            path: folder.path.into(),
        });
    [bar].into_iter().chain(folders).collect()
}

fn field(label: &'static str, input: impl IntoElement, cx: &App) -> Div {
    v_flex().gap_1().child(quiet(12., label, cx)).child(input)
}

pub fn edit(browsing: &Entity<Browsing>, draft: Draft, window: &mut Window, cx: &mut App) {
    let places = places(&browsing.read(cx).marks.all, draft.id);
    let at = places.iter().position(|place| place.id == draft.parent);
    let folder = cx.new(|cx| {
        SelectState::new(
            SearchableVec::new(places),
            at.map(IndexPath::new),
            window,
            cx,
        )
        .searchable(true)
    });
    let mut typing = |text: String| cx.new(|cx| InputState::new(window, cx).default_value(text));
    let name = typing(draft.name.clone());
    let address = draft
        .id
        .and(draft.url.clone())
        .map(|url| (typing(url.clone()), url));
    let first = name.clone();
    let browsing = browsing.clone();
    window.open_dialog(cx, move |dialog, _, cx| {
        let wanted = match &address {
            Some((typed, was)) => {
                let typed = typed.read(cx).value();
                if typed == *was {
                    Some(was.clone())
                } else {
                    as_address(&typed)
                }
            }
            None => draft.url.clone(),
        };
        let is_wrong = address.is_some() && wanted.is_none();
        let done = {
            let (browsing, draft) = (browsing.clone(), draft.clone());
            let (name, folder) = (name.clone(), folder.clone());
            move |window: &mut Window, cx: &mut App| {
                if is_wrong {
                    return;
                }
                let parent = folder.read(cx).selected_value().copied().flatten();
                let name = name.read(cx).value();
                browsing.update(cx, |browsing, cx| {
                    browsing.change_marks(|all| draft.keep(all, &name, wanted.clone(), parent), cx);
                });
                window.close_dialog(cx);
            }
        };
        let (entered, removed) = (done.clone(), browsing.clone());
        dialog
            .title(draft.title())
            .on_ok(move |_, window, cx| {
                entered(window, cx);
                false
            })
            .child(
                v_flex()
                    .gap_3()
                    .text_size(px(13.))
                    .child(field("Name", Input::new(&name), cx))
                    .children(
                        address
                            .as_ref()
                            .map(|(typed, _)| field("Address", Input::new(typed), cx)),
                    )
                    .children(is_wrong.then(|| {
                        div()
                            .text_size(px(12.))
                            .text_color(ink(cx).danger)
                            .child("Enter a web address")
                    }))
                    .child(field(
                        "Folder",
                        Select::new(&folder).search_placeholder("Find a folder"),
                        cx,
                    )),
            )
            .footer(
                h_flex()
                    .w_full()
                    .gap_2()
                    .children(draft.id.map(|id| {
                        Button::new("remove").small().label("Remove").on_click(
                            move |_, window, cx| {
                                window.close_dialog(cx);
                                let browsing = removed.clone();
                                after_menu(window, cx, move |window, cx| {
                                    remove(&browsing, id, window, cx);
                                });
                            },
                        )
                    }))
                    .child(div().flex_1())
                    .child(
                        Button::new("cancel")
                            .small()
                            .label("Cancel")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("ok")
                            .primary()
                            .small()
                            .label("Save")
                            .on_click(move |_, window, cx| done(window, cx)),
                    ),
            )
    });
    first.update(cx, |first, cx| first.focus(window, cx));
}

pub fn rename(browsing: &Entity<Browsing>, id: u64, window: &mut Window, cx: &mut App) {
    let Some(entry) = browsing.read(cx).marks.all.get(id).cloned() else {
        return;
    };
    let browsing = browsing.clone();
    let title = match entry.url {
        Some(_) => "Rename bookmark",
        None => "Rename folder",
    };
    dialogs::name(
        (title, "Rename"),
        entry.name,
        move |name, _, cx| {
            browsing.update(cx, |browsing, cx| {
                browsing.change_marks(|all| all.edit(id, &name, entry.url.clone()), cx);
            });
        },
        window,
        cx,
    );
}

pub fn new_folder(
    browsing: &Entity<Browsing>,
    parent: Option<u64>,
    window: &mut Window,
    cx: &mut App,
) {
    let browsing = browsing.clone();
    dialogs::name(
        ("New folder", "Create"),
        String::new(),
        move |name, _, cx| {
            browsing.update(cx, |browsing, cx| {
                browsing.change_marks(|all| all.add(parent, &name, None), cx);
            });
        },
        window,
        cx,
    );
}

pub fn remove(browsing: &Entity<Browsing>, id: u64, window: &mut Window, cx: &mut App) {
    let all = &browsing.read(cx).marks.all;
    let Some(entry) = all.get(id) else {
        return;
    };
    let gone = browsing.clone();
    let remove = move |_: &mut Window, cx: &mut App| {
        gone.update(cx, |browsing, cx| {
            browsing.change_marks(|all| all.remove(id), cx);
        });
    };
    let held = all.children(Some(id)).count();
    if held == 0 {
        return remove(window, cx);
    }
    dialogs::confirm(
        format!("Remove {}?", folder_name(&entry.name)),
        format!("{} inside it.", plural(held, "item")),
        "Remove",
        remove,
        window,
        cx,
    );
}
