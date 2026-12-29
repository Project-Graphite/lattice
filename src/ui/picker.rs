use super::kinds::{file_icon, folder_icon};
use super::palette::Glyph;
use super::parts::{Pressed, spawn_then, tinted};
use crate::agents::Agent;
use crate::agents::options::{self, Choice, What};
use crate::direct::Model;
use crate::files;
use crate::finder;
use crate::setup::{self, Place};
use crate::theme::{corner, ink};
use crate::ui::scroll::{Scrolled, Scrolls};
use crate::wsl;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use std::collections::HashMap;
use std::ops::Range;
use std::path::{MAIN_SEPARATOR_STR, Path, PathBuf};
use std::sync::Arc;

pub const ROW: f32 = 32.;
pub const MOST_ROWS: usize = 7;
pub const NO_FILE: &str = "File or folder not found";
const LISTED: usize = 50;

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub glyph: Glyph,
    pub text: String,
    pub detail: String,
    pub unchecked: bool,
    pub value: String,
}

pub struct List<K> {
    pub of: K,
    pub items: Vec<Item>,
    pub at: usize,
    pub note: String,
    scroll: ScrollHandle,
    pub finding: Option<Task<()>>,
}

impl<K> List<K> {
    pub fn new(of: K, note: String) -> Self {
        Self {
            of,
            items: Vec::new(),
            at: 0,
            note,
            scroll: ScrollHandle::new(),
            finding: None,
        }
    }

    pub fn fill(&mut self, items: Vec<Item>, note: &str, at: usize) {
        self.items = items;
        self.note = note.to_owned();
        self.at = at;
        self.scroll.scroll_to_item(at);
    }

    pub fn step(&mut self, by: isize) -> bool {
        if self.items.is_empty() {
            return false;
        }
        self.at = (self.at as isize + by).rem_euclid(self.items.len() as isize) as usize;
        self.scroll.scroll_to_item(self.at);
        true
    }

    pub fn show(
        &self,
        choose: impl Fn(usize, &mut Window, &mut App) + Clone + 'static,
        window: &Window,
        cx: &App,
    ) -> Scrolled<Stateful<Div>> {
        let ink = ink(cx);
        let tallest = (window.viewport_size().height * 0.4).max(px(ROW * MOST_ROWS as f32));
        v_flex()
            .id("list")
            .max_h(tallest)
            .scrolls_by(&self.scroll)
            .when(self.items.is_empty(), |this| {
                this.child(
                    h_flex()
                        .h(px(ROW))
                        .px_3()
                        .text_size(px(12.5))
                        .text_color(ink.muted)
                        .child(self.note.clone()),
                )
            })
            .children(self.items.iter().enumerate().map(|(at, item)| {
                let picked = at == self.at;
                let colour = match (item.unchecked, picked) {
                    (true, _) => ink.danger,
                    (false, true) => ink.text,
                    (false, false) => ink.muted,
                };
                let choose = choose.clone();
                h_flex()
                    .id(("item", at))
                    .named(item.text.clone())
                    .h(px(ROW))
                    .flex_shrink_0()
                    .px_3()
                    .gap_2p5()
                    .rounded(corner(7.))
                    .cursor_pointer()
                    .text_size(px(13.))
                    .text_color(colour)
                    .when(picked, |this| this.bg(ink.overlay))
                    .hover(|style| style.bg(ink.raised))
                    .child(item.glyph.mark(14., None))
                    .child(div().flex_shrink_0().child(item.text.clone()))
                    .child(
                        tinted(12., ink.faint, item.detail.clone())
                            .flex_1()
                            .min_w_0()
                            .truncate(),
                    )
                    .on_click(move |_, window, cx| choose(at, window, cx))
            }))
    }
}

struct Tree {
    root: PathBuf,
    files: Vec<String>,
    folders: Vec<String>,
}

impl Tree {
    fn read(root: PathBuf) -> Self {
        let files = finder::files(&root);
        Self {
            folders: finder::folders(&files),
            files,
            root,
        }
    }
}

#[derive(Default)]
pub struct Files {
    trees: Option<Arc<Vec<Tree>>>,
    query: String,
    reading: Option<Task<()>>,
    finding: Option<Task<()>>,
}

pub struct Found(pub Vec<Item>);

impl EventEmitter<Found> for Files {}

impl Files {
    pub fn find(
        &mut self,
        query: String,
        roots: impl FnOnce() -> Vec<PathBuf>,
        recent: Vec<PathBuf>,
        cx: &mut Context<Self>,
    ) {
        self.query = query;
        if let Some(trees) = self.trees.clone() {
            let query = self.query.clone();
            let finding = async move { found(&trees, &query, &recent) };
            self.finding = Some(spawn_then(cx, finding, |_, items, cx| {
                cx.emit(Found(items));
            }));
        } else if self.reading.is_none() {
            let roots = roots();
            let reading = async move { roots.into_iter().map(Tree::read).collect::<Vec<_>>() };
            self.reading = Some(spawn_then(cx, reading, |this, trees, cx| {
                this.trees = Some(Arc::new(trees));
                this.find(this.query.clone(), Vec::new, recent, cx);
            }));
        }
    }
}

pub fn mention(text: &str, cursor: usize) -> Option<Range<usize>> {
    let start = text[..cursor]
        .rfind(char::is_whitespace)
        .map_or(0, |at| text.ceil_char_boundary(at + 1));
    text[start..cursor]
        .starts_with('@')
        .then_some(start..cursor)
}

pub fn named(path: &str) -> String {
    if path.contains(char::is_whitespace) {
        format!("@\"{path}\" ")
    } else {
        format!("@{path} ")
    }
}

fn found(trees: &[Tree], query: &str, recent: &[PathBuf]) -> Vec<Item> {
    let lists = trees
        .iter()
        .flat_map(|tree| [tree.files.as_slice(), tree.folders.as_slice()])
        .collect::<Vec<_>>();
    let recent = recent
        .iter()
        .filter_map(|path| {
            trees
                .iter()
                .enumerate()
                .find_map(|(at, tree)| Some((at * 2, finder::relative(&tree.root, path)?)))
        })
        .collect::<Vec<_>>();
    finder::rank(&lists, query, &recent, LISTED)
        .into_iter()
        .map(|found| {
            let (tree, folder) = (&trees[found.root / 2], found.root % 2 == 1);
            let (above, name) = found.path.rsplit_once('/').unwrap_or(("", found.path));
            let here = found.root < 2;
            let path = if here {
                found.path.to_owned()
            } else {
                wsl::shown(&tree.root.join(found.path.replace('/', MAIN_SEPARATOR_STR)))
            };
            let end = if folder { "/" } else { "" };
            Item {
                glyph: Glyph::File(if folder {
                    folder_icon(Path::new(found.path), false)
                } else {
                    file_icon(Path::new(found.path))
                }),
                text: name.to_owned(),
                detail: if here {
                    above.to_owned()
                } else {
                    format!("{}  {above}", files::name(&tree.root))
                },
                unchecked: false,
                value: named(&format!("{path}{end}")),
            }
        })
        .collect()
}

#[derive(Default)]
struct Models(HashMap<(Agent, Option<PathBuf>, Option<String>), Vec<Model>>);

impl Global for Models {}

pub fn models(place: Place, cx: &mut App) -> Result<Vec<Model>, Task<Result<Vec<Model>, String>>> {
    let distro = wsl::split(&place.folder).map(|(distro, _)| distro);
    let key = (place.agent, place.account.clone(), distro);
    if let Some(known) = cx.default_global::<Models>().0.get(&key) {
        return Ok(known.clone());
    }
    let asking = cx.background_spawn(async move { setup::models(&place) });
    Err(cx.spawn(async move |cx| {
        let models = asking.await?;
        cx.update(|cx| {
            let known = &mut cx.default_global::<Models>().0;
            known.insert(key, models.clone());
        });
        Ok(models)
    }))
}

#[derive(Default)]
pub struct Offered(pub HashMap<(Agent, What, Option<String>), Vec<Choice>>);

impl Global for Offered {}

pub fn offered(
    agent: Agent,
    what: What,
    folder: PathBuf,
    home: PathBuf,
    cx: &mut App,
) -> Result<Vec<Choice>, Task<Result<Vec<Choice>, String>>> {
    let key = (agent, what, wsl::split(&folder).map(|(distro, _)| distro));
    if let Some(known) = cx.default_global::<Offered>().0.get(&key) {
        return Ok(known.clone());
    }
    let asking = cx.background_spawn(async move { options::offered(agent, what, &folder, &home) });
    Err(cx.spawn(async move |cx| {
        let offered = asking.await?;
        cx.update(|cx| {
            let known = &mut cx.default_global::<Offered>().0;
            known.insert(key, offered.clone());
        });
        Ok(offered)
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::prelude::v1::test;

    #[test]
    fn only_a_word_that_starts_with_an_at_sign_names_a_file() {
        let at = |text: &str| mention(text, text.len()).map(|range| text[range].to_owned());
        assert_eq!(at("Read @src/ma").as_deref(), Some("@src/ma"));
        assert_eq!(at("Read\n@").as_deref(), Some("@"));
        assert_eq!(at("é\u{a0}@é").as_deref(), Some("@é"));
        for other in ["", "Read ", "mail me@home", "@src/main.rs "] {
            assert_eq!(at(other), None, "{other}");
        }
        assert_eq!(mention("@src then", 2), Some(0..2));
    }

    #[test]
    fn a_file_outside_the_folder_is_named_in_full() {
        let tree = |root: &str, files: &[&str]| {
            let files = files.iter().map(|&file| file.to_owned());
            let files = files.collect::<Vec<_>>();
            Tree {
                root: PathBuf::from(root),
                folders: finder::folders(&files),
                files,
            }
        };
        let trees = [
            tree("orchard", &["src/my notes.md", "src/main.rs"]),
            tree("tidepool", &["chart/main.ts"]),
        ];
        let values = |query: &str| {
            let found = found(&trees, query, &[]);
            found.into_iter().map(|item| item.value).collect::<Vec<_>>()
        };
        let outside = Path::new("tidepool").join("chart").join("main.ts");
        assert_eq!(
            values("main"),
            [
                "@src/main.rs ".to_owned(),
                format!("@{} ", outside.display())
            ]
        );
        assert_eq!(values("notes"), ["@\"src/my notes.md\" "]);
        assert_eq!(values("sr")[0], "@src/ ");
    }
}
