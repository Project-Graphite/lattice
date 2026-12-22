use super::{NotesPanel, View};
use crate::strata::{Page, Task as Todo, date_in, split_due};
use crate::theme::ink;
use crate::ui::{Open, empty, row};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::Input;
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::{Sizable, v_flex};
use gpui_kit::*;

const MOVES: [(&str, Option<u64>); 4] = [
    ("Today", Some(0)),
    ("Tomorrow", Some(1)),
    ("Next week", Some(7)),
    ("No date", None),
];

fn as_page(todo: &Todo) -> Page {
    Page {
        id: todo.id.clone(),
        slug: None,
        title: todo.title.clone(),
        kind: "task".to_owned(),
        quick: false,
        has_children: false,
        space_name: None,
    }
}

impl NotesPanel {
    fn add(&mut self, typed: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (title, due) = split_due(typed, date_in);
        let due = due.or_else(|| (self.view == View::Today).then(|| date_in(0)));
        self.ask(
            move |client| client.create_task(&title, due.as_deref()),
            |this, _, _, cx| this.refresh(cx),
            window,
            cx,
        );
    }

    pub(super) fn add_todo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.todo.read(cx).value().trim().to_owned();
        if !typed.is_empty() {
            self.todo
                .update(cx, |state, cx| state.set_value("", window, cx));
            self.add(&typed, window, cx);
        }
    }

    pub(super) fn draft_as_todo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.text.read(cx).value().to_string();
        let Some(first) = text.lines().map(str::trim).find(|line| !line.is_empty()) else {
            return;
        };
        let title = first.chars().take(200).collect::<String>();
        self.editing = None;
        self.view = View::Todos;
        self.add(&title, window, cx);
    }

    fn finish_todo(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.todos.retain(|todo| todo.id != id);
        cx.notify();
        self.ask(
            move |client| client.complete_task(&id),
            |this, (), _, cx| this.refresh(cx),
            window,
            cx,
        );
    }

    fn move_todo(
        &mut self,
        id: String,
        days: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let due = days.map(date_in);
        self.ask(
            move |client| client.set_due(&id, due.as_deref()),
            |this, (), _, cx| this.refresh(cx),
            window,
            cx,
        );
    }

    fn todo_row(&self, at: usize, todo: &Todo, cx: &mut Context<Self>) -> Stateful<Div> {
        let ink = ink(cx);
        let today = date_in(0);
        let due = todo
            .due_date
            .as_ref()
            .map(|due| due.chars().take(10).collect::<String>());
        let late = due.as_ref().is_some_and(|due| *due < today);
        let page = as_page(todo);
        let (id, address, panel) = (todo.id.clone(), page.address(), cx.entity());
        let keep = self.kept_with().map(|here| here.what);
        row(("todo", at), false, cx)
            .min_h(px(34.))
            .py_1p5()
            .text_size(px(13.))
            .child(
                div()
                    .id(("finish", at))
                    .size(px(15.))
                    .flex_shrink_0()
                    .rounded(px(4.))
                    .border_1()
                    .border_color(ink.muted)
                    .cursor_pointer()
                    .hover(|style| style.bg(ink.overlay))
                    .on_click(cx.listener({
                        let id = id.clone();
                        move |this, _, window, cx| this.finish_todo(id.clone(), window, cx)
                    })),
            )
            .child(
                div()
                    .id(("todo-title", at))
                    .flex_1()
                    .min_w_0()
                    .cursor_pointer()
                    .child(todo.title.clone())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let page = address.clone();
                        this.hub
                            .update(cx, |hub, cx| hub.open(Open::StrataPage(page), cx));
                    })),
            )
            .child(
                Button::new(("due", at))
                    .ghost()
                    .xsmall()
                    .tooltip("Move")
                    .label(match &due {
                        Some(due) if *due == today => "Today".to_owned(),
                        Some(due) => due[5..].to_owned(),
                        None => "No date".to_owned(),
                    })
                    .text_color(if late { ink.danger } else { ink.muted })
                    .dropdown_menu_with_anchor(Anchor::TopRight, move |mut menu, _, _| {
                        for (label, days) in MOVES {
                            let (panel, id) = (panel.clone(), id.clone());
                            menu = menu.item(PopupMenuItem::new(label).on_click(
                                move |_, window, cx| {
                                    panel.update(cx, |this, cx| {
                                        this.move_todo(id.clone(), days, window, cx)
                                    });
                                },
                            ));
                        }
                        if let Some(what) = keep {
                            let (panel, page) = (panel.clone(), page.clone());
                            menu = menu.separator().item(
                                PopupMenuItem::new(format!("Keep with this {what}")).on_click(
                                    move |_, _, cx| {
                                        panel.update(cx, |this, cx| this.keep_here(&page, cx));
                                    },
                                ),
                            );
                        }
                        menu
                    }),
            )
    }

    pub(super) fn todo_list(&self, cx: &mut Context<Self>) -> AnyElement {
        let rows = self
            .todos
            .iter()
            .enumerate()
            .map(|(at, todo)| self.todo_row(at, todo, cx))
            .collect::<Vec<_>>();
        v_flex()
            .flex_1()
            .min_h_0()
            .child(div().px_3().pb_2().child(Input::new(&self.todo).small()))
            .children(self.kept(cx))
            .child(
                match rows.is_empty() && self.loaded && self.view == View::Today {
                    true => empty(
                        IconName::ListChecks,
                        "Nothing due today",
                        "To-dos due today or earlier show up here.",
                        None,
                        cx,
                    )
                    .into_any_element(),
                    false => v_flex()
                        .id("todos")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .children(rows)
                        .into_any_element(),
                },
            )
            .into_any_element()
    }
}
