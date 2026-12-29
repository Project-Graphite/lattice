use super::{LINES_READ, Terminal, TerminalEvent, tail};
use crate::board::Standing;
use crate::theme::ink;
use crate::ui::asker::{About, LINES_SENT};
use crate::ui::floating::DropdownMenu;
use crate::ui::list::counted_problems;
use crate::ui::{icon, lasted};
use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

impl Terminal {
    fn how_it_ended(&self, number: u32) -> Option<(bool, String)> {
        let ended = self.tags.ended(number)?;
        let passed = ended.code == 0;
        let how = if passed {
            "Finished".to_owned()
        } else {
            format!("Failed with code {}", ended.code)
        };
        let took = match ended.took.filter(|took| took.as_millis() >= 50) {
            Some(took) if passed => format!(" in {}", lasted(took)),
            Some(took) => format!(" after {}", lasted(took)),
            None => String::new(),
        };
        Some((passed, how + &took))
    }

    pub fn what_ran(&self, most: usize, lines: usize) -> Option<String> {
        let term = self.term.lock();
        let running = self.tags.latest(&term);
        let running = running.filter(|&number| self.tags.ended(number).is_none());
        let known = self.tags.recent(most).into_iter().chain(running);
        let told = known.map(|number| {
            let command = self.tags.command(&term, number).unwrap_or_default();
            let how = self.how_it_ended(number);
            let how = how.map_or_else(|| "Still running".to_owned(), |(_, how)| how);
            let output = self.tags.output_end(&term, number, LINES_READ);
            let output = output.unwrap_or_default();
            format!("$ {command}\n{how}\n{}", tail(&output, lines))
        });
        let told = told.collect::<Vec<_>>();
        (!told.is_empty()).then(|| told.join("\n\n"))
    }

    pub(super) fn copy_output(&mut self, number: u32, cx: &mut Context<Self>) {
        let output = self.tags.output(&self.term.lock(), number);
        if let Some(output) = output.filter(|output| !output.is_empty()) {
            cx.write_to_clipboard(ClipboardItem::new_string(output));
        }
    }

    pub fn last_ended(&self) -> Option<u32> {
        self.tags.last()
    }

    pub fn stands(&self) -> Option<Standing> {
        let latest = self.tags.latest(&self.term.lock())?;
        Some(match self.tags.ended(latest) {
            Some(ended) if ended.code == 0 => Standing::Done,
            Some(_) => Standing::Stuck,
            None if self.exit_code.is_some() => Standing::Stuck,
            None => Standing::Doing,
        })
    }

    pub fn can_run(&self) -> bool {
        self.exit_code.is_none()
            && !self.in_full_screen()
            && self.tags.is_waiting(&self.term.lock())
    }

    pub(super) fn run_again(&mut self, number: u32, cx: &mut Context<Self>) {
        let command = self.tags.command(&self.term.lock(), number);
        if let Some(command) = command.filter(|_| self.can_run()) {
            self.paste_text(&command, cx);
            self.type_text(b"\r".as_slice(), cx);
        }
    }

    fn ask_why(&mut self, number: u32, cx: &mut Context<Self>) {
        let term = self.term.lock();
        let (command, output) = (
            self.tags.command(&term, number),
            self.tags.output(&term, number),
        );
        drop(term);
        if let (Some(ended), Some(command)) = (self.tags.ended(number), command) {
            cx.emit(TerminalEvent::Asked(About::failure(
                command.lines().next().unwrap_or_default(),
                &command,
                ended.code,
                &tail(&output.unwrap_or_default(), LINES_SENT),
                self.folder().or_else(|| self.launch.cwd.clone()),
            )));
        }
    }

    pub(super) fn command_marks(&self, cx: &mut Context<Self>) -> Option<Div> {
        let shown = self.tags.shown(&self.term.lock());
        if shown.is_empty() {
            return None;
        }
        let ink = ink(cx);
        let marks = shown.into_iter().filter_map(|(row, number)| {
            let (passed, how) = self.how_it_ended(number)?;
            let this = cx.entity();
            let said = how.clone();
            let mark = Button::new(("command", number))
                .ghost()
                .xsmall()
                .w_3()
                .h(self.size.cell.height)
                .p_0()
                .tooltip(how.clone())
                .accessibility_label(how)
                .map(|mark| {
                    if passed {
                        mark.child(div().size(px(5.)).rounded_full().bg(ink.positive))
                    } else {
                        mark.child(icon(IconName::Close, 9.).text_color(ink.danger))
                    }
                })
                .dropdown_menu(move |menu, _, cx| {
                    let item =
                        |label: &'static str,
                         glyph: IconName,
                         run: fn(&mut Self, u32, &mut Context<Self>)| {
                            let this = this.clone();
                            PopupMenuItem::new(label).icon(icon(glyph, 14.)).on_click(
                                move |_, _, cx| this.update(cx, |this, cx| run(this, number, cx)),
                            )
                        };
                    let terminal = this.read(cx);
                    let problems = terminal.problem_count(Some(number));
                    let shows = this.clone();
                    menu.action_context(terminal.focus.clone())
                        .label(said.clone())
                        .item(item("Copy output", IconName::Copy, Self::copy_output))
                        .item(
                            item("Run again", IconName::Play, Self::run_again)
                                .disabled(!terminal.can_run()),
                        )
                        .when(problems > 0, |menu| {
                            menu.item(
                                PopupMenuItem::new(format!("Show {}", counted_problems(problems)))
                                    .icon(icon(IconName::TriangleAlert, 14.))
                                    .on_click(move |_, window, cx| {
                                        shows.update(cx, |this, cx| {
                                            this.show_problems(Some(number), window, cx);
                                        });
                                    }),
                            )
                        })
                        .when(!passed, |menu| {
                            menu.item(item(
                                "Ask an agent why",
                                IconName::BotMessageSquare,
                                Self::ask_why,
                            ))
                        })
                });
            Some(
                div()
                    .absolute()
                    .left_0()
                    .top(self.size.cell.height * row as f32)
                    .child(mark),
            )
        });
        Some(div().absolute().top_2().left_0().children(marks))
    }
}
