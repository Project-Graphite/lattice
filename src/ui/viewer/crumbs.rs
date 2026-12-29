use super::FileTab;
use crate::snippets;
use crate::theme::ink;
use crate::ui::floating::DropdownMenu;
use crate::ui::kinds::{file_icon, folder_icon};
use crate::ui::parts::{HubExt, grows};
use crate::ui::{Open, icon};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{Sizable, h_flex};
use gpui_kit::*;
use std::fs;
use std::path::{MAIN_SEPARATOR, Path, PathBuf};

const LISTED: usize = 200;

fn beside(folder: &Path) -> Vec<(String, PathBuf, bool)> {
    let mut found = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_name() != ".git")
        .take(LISTED)
        .map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
            (name, entry.path(), is_folder)
        })
        .collect::<Vec<_>>();
    found.sort_by_key(|(name, _, is_folder)| (!is_folder, name.to_lowercase()));
    found
}

impl FileTab {
    pub(super) fn crumbs(&self, cx: &mut Context<Self>) -> Div {
        let ink = ink(cx);
        let short = self.hub.read(cx).short(&self.path);
        let names = short
            .split(MAIN_SEPARATOR)
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let last = names.len().saturating_sub(1);
        let mut places = self
            .path
            .ancestors()
            .take(names.len())
            .map(Path::to_owned)
            .collect::<Vec<_>>();
        places.reverse();
        let chain = self
            .code()
            .and_then(|code| code.help.update(cx, |help, cx| help.chain(cx)));
        let mark = || icon(IconName::ChevronRight, 11.).text_color(ink.muted);
        let path =
            h_flex()
                .flex_shrink_0()
                .children(names.into_iter().zip(places).enumerate().flat_map(
                    |(at, (name, place))| {
                        let listed = if at == last {
                            place.parent().map(Path::to_owned).unwrap_or(place)
                        } else {
                            place
                        };
                        let hub = self.hub.clone();
                        let here = self.path.clone();
                        let part = Button::new(("crumb", at))
                            .xsmall()
                            .ghost()
                            .label(name)
                            .dropdown_menu(move |menu, window, _| {
                                let mut menu = grows(menu, window);
                                for (name, path, is_folder) in beside(&listed) {
                                    let hub = hub.clone();
                                    let icon = if is_folder {
                                        folder_icon(&path, false)
                                    } else {
                                        file_icon(&path)
                                    };
                                    let item = icon.menu_item(name).checked(path == here).on_click(
                                        move |_, _, cx| {
                                            let open = if is_folder {
                                                Open::Place(path.clone())
                                            } else {
                                                Open::File(path.clone())
                                            };
                                            hub.open(open, cx);
                                        },
                                    );
                                    menu = menu.item(item);
                                }
                                menu
                            })
                            .into_any_element();
                        let picture = file_icon(&self.path)
                            .only_coloured(13.)
                            .filter(|_| at == last)
                            .map(|mark| div().ml_1().child(mark).into_any_element());
                        let mark = (at < last).then(|| mark().into_any_element());
                        picture.into_iter().chain([part]).chain(mark)
                    },
                ))
                .children(chain.map(|chain| h_flex().flex_shrink_0().child(mark()).child(chain)));
        h_flex()
            .flex_row_reverse()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .text_color(ink.muted)
            .child(div().flex_1())
            .child(path)
    }

    pub(super) fn edit_snippets(&mut self, cx: &mut Context<Self>) {
        let Some(code) = self.code() else {
            return;
        };
        let language = snippets::known_as(code.language, &self.path);
        let file = snippets::own_file(&self.hub.read(cx).paths.data, language);
        let made = if file.is_file() {
            Ok(())
        } else {
            file.parent()
                .map_or(Ok(()), fs::create_dir_all)
                .and_then(|()| fs::write(&file, snippets::example()))
        };
        self.hub.update(cx, |hub, cx| match made {
            Ok(()) => hub.open(Open::Kept(Box::new(Open::File(file))), cx),
            Err(error) => hub.fail(format!("Couldn't open snippets: {error}"), cx),
        });
    }
}
