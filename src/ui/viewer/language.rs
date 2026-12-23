mod answers;
mod lenses;
mod list;
mod peek;
mod places;
pub mod pool;
mod providers;

use crate::files;
use crate::lsp::client::Reply;
use crate::lsp::servers;
use crate::lsp::text;
use crate::theme::ink;
use crate::ui::asker::About;
use crate::ui::desk::{Desk, DeskEvent};
use crate::ui::viewer::format::Indent;
use crate::ui::viewer::text::replace_text;
use crate::ui::{Hub, HubEvent, Open, icon};
use answers::{Spot, Stop, Texts};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::highlighter::{Diagnostic, DiagnosticSeverity, SyntaxHighlighter};
use gpui_kit::component::input::{
    self, CodeActionProvider, EditorState, GoToDefinition, Input, InputEvent, InputState,
    OverviewRulerDecoration, OverviewRulerDecorationCollection, RangeDecorationCollection, Rope,
    RopeExt, ShowCompletions, ShowHover, ToggleCodeActions,
};
use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Sizable, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use lenses::Lens;
use list::{Kind, List, Picked, Row};
use lsp_types::TextEdit;
use peek::Peek;
use pool::{Document, Key, Link, Pool, PoolEvent, Status, same, within};
use providers::{Provide, Snippets, triggers};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::ops::Range;
use std::path::{MAIN_SEPARATOR, Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

const ANSWER: Duration = Duration::from_secs(10);
const LONG_ANSWER: Duration = Duration::from_secs(30);
const OUTLINE_AFTER: Duration = Duration::from_millis(600);
const PLACES_KEPT: usize = 50;
const ASKED_ABOUT: usize = 40;

actions!(
    lattice,
    [
        Definition,
        PeekDefinition,
        TypeDefinition,
        Implementation,
        References,
        PeekReferences,
        Rename,
        QuickFix,
        Suggest,
        ExplainHere,
        NextProblem,
        PreviousProblem,
        Problems,
        FileSymbols,
        ProjectSymbols,
        GoBack,
        GoForward,
        OrganiseImports,
        ToggleOrganiseOnSave,
        ToggleFormatOnSave,
        ToggleInlayHints,
        ToggleCodeLens,
    ]
);

pub fn commands() -> Vec<(IconName, &'static str, Box<dyn Action>)> {
    vec![
        (
            IconName::ArrowRight,
            "Go to definition",
            Box::new(Definition),
        ),
        (IconName::Eye, "Peek definition", Box::new(PeekDefinition)),
        (
            IconName::ArrowRight,
            "Go to type definition",
            Box::new(TypeDefinition),
        ),
        (
            IconName::ArrowRight,
            "Go to implementation",
            Box::new(Implementation),
        ),
        (IconName::Search, "Find references", Box::new(References)),
        (IconName::Eye, "Peek references", Box::new(PeekReferences)),
        (IconName::SquarePen, "Rename symbol", Box::new(Rename)),
        (IconName::Zap, "Quick fix", Box::new(QuickFix)),
        (IconName::ListPlus, "Suggest here", Box::new(Suggest)),
        (IconName::Eye, "Explain what is here", Box::new(ExplainHere)),
        (IconName::ArrowDown, "Next problem", Box::new(NextProblem)),
        (
            IconName::ArrowUp,
            "Previous problem",
            Box::new(PreviousProblem),
        ),
        (IconName::TriangleAlert, "Show problems", Box::new(Problems)),
        (
            IconName::Layers,
            "Go to symbol in file",
            Box::new(FileSymbols),
        ),
        (
            IconName::Boxes,
            "Go to symbol in project",
            Box::new(ProjectSymbols),
        ),
        (IconName::ArrowLeft, "Go back", Box::new(GoBack)),
        (IconName::ArrowRight, "Go forward", Box::new(GoForward)),
        (
            IconName::ListPlus,
            "Organise imports",
            Box::new(OrganiseImports),
        ),
        (
            IconName::ListPlus,
            "Turn organise imports on save on or off",
            Box::new(ToggleOrganiseOnSave),
        ),
        (
            IconName::Code,
            "Turn format on save on or off",
            Box::new(ToggleFormatOnSave),
        ),
        (
            IconName::Eye,
            "Turn inlay hints on or off",
            Box::new(ToggleInlayHints),
        ),
        (
            IconName::Eye,
            "Turn code lens on or off",
            Box::new(ToggleCodeLens),
        ),
    ]
}

#[derive(Clone, Copy, PartialEq)]
enum Trust {
    Unasked,
    Yes,
    No,
    Outside,
}

pub struct Language {
    hub: Entity<Hub>,
    desk: Entity<Desk>,
    pool: Entity<Pool>,
    editor: Entity<EditorState>,
    window: AnyWindowHandle,
    provide: Provide,
    folder: Option<PathBuf>,
    trust: Trust,
    absent: Vec<(String, &'static str)>,
    keys: Vec<Key>,
    symbols: Vec<answers::Symbol>,
    marks: OverviewRulerDecorationCollection,
    same: RangeDecorationCollection,
    cursor: usize,
    signature: Option<(u32, String)>,
    renaming: Option<(Entity<InputState>, Subscription)>,
    list: Option<(Entity<List>, Subscription)>,
    peek: Option<(Entity<Peek>, Subscription)>,
    lenses: Vec<Lens>,
    looked_at: Range<usize>,
    renamed: (Vec<(PathBuf, Vec<TextEdit>)>, Texts),
    _connecting: Option<Task<()>>,
    _outline: Option<Task<()>>,
    _asking: Option<Task<()>>,
    _signing: Option<Task<()>>,
    _marking: Option<Task<()>>,
    _lenses: Option<Task<()>>,
    _resolving: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

pub fn attach(
    editor: &Entity<EditorState>,
    path: &Path,
    desk: &Entity<Desk>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<Language> {
    let (editor, path, desk) = (editor.clone(), path.to_owned(), desk.clone());
    cx.new(|cx| Language::new(editor, path, desk, window, cx))
}

pub fn bind(language: &Entity<Language>, element: Div) -> Div {
    macro_rules! on {
        ($element:expr, $action:ty, $method:ident) => {{
            let language = language.clone();
            $element.on_action(move |_: &$action, window, cx| {
                language.update(cx, |language, cx| language.$method(window, cx));
            })
        }};
    }
    let element = on!(element, Definition, definition);
    let element = on!(element, PeekDefinition, peek_definition);
    let element = on!(element, TypeDefinition, type_definition);
    let element = on!(element, Implementation, implementation);
    let element = on!(element, References, references);
    let element = on!(element, PeekReferences, peek_references);
    let element = on!(element, Rename, rename);
    let element = on!(element, QuickFix, quick_fix);
    let element = on!(element, Suggest, suggest);
    let element = on!(element, ExplainHere, explain);
    let element = on!(element, NextProblem, next_problem);
    let element = on!(element, PreviousProblem, previous_problem);
    let element = on!(element, Problems, show_problems);
    let element = on!(element, FileSymbols, file_symbols);
    let element = on!(element, ProjectSymbols, project_symbols);
    let element = on!(element, GoBack, back);
    let element = on!(element, GoForward, forward);
    let element = on!(element, OrganiseImports, organise_imports);
    let element = on!(element, ToggleOrganiseOnSave, toggle_organise_on_save);
    let element = on!(element, ToggleFormatOnSave, toggle_format_on_save);
    let element = on!(element, ToggleInlayHints, toggle_inlay_hints);
    on!(element, ToggleCodeLens, toggle_code_lens)
}

pub fn around(language: &Entity<Language>, editor: impl IntoElement) -> Div {
    let escaping = language.clone();
    v_flex()
        .size_full()
        .capture_action(move |_: &input::Escape, window, cx| {
            escaping.update(cx, |language, cx| {
                let peeked = language.peek.take().is_some();
                if peeked {
                    language
                        .editor
                        .update(cx, |editor, cx| editor.focus(window, cx));
                }
                if language.signature.take().is_some() | language.renaming.take().is_some() | peeked
                {
                    cx.stop_propagation();
                    cx.notify();
                }
            });
        })
        .child(language.clone())
        .child(div().flex_1().min_h_0().child(editor))
}

#[derive(Clone, Copy, Default)]
pub struct Offered {
    pub definition: bool,
    pub type_definition: bool,
    pub implementation: bool,
    pub references: bool,
    pub rename: bool,
    pub quick_fix: bool,
    pub format: bool,
}

impl Offered {
    pub fn add(self, mut menu: NativeMenu) -> NativeMenu {
        let entries: [(bool, &str, Box<dyn Action>); 8] = [
            (self.definition, "Go to definition", Box::new(Definition)),
            (self.definition, "Peek definition", Box::new(PeekDefinition)),
            (
                self.type_definition,
                "Go to type definition",
                Box::new(TypeDefinition),
            ),
            (
                self.implementation,
                "Go to implementation",
                Box::new(Implementation),
            ),
            (self.references, "Find references", Box::new(References)),
            (self.references, "Peek references", Box::new(PeekReferences)),
            (self.rename, "Rename symbol", Box::new(Rename)),
            (self.quick_fix, "Quick fix", Box::new(QuickFix)),
        ];
        let any = entries.iter().any(|(offered, ..)| *offered);
        for (_, label, action) in entries.into_iter().filter(|(offered, ..)| *offered) {
            menu = menu.menu(label, action);
        }
        if any { menu.separator() } else { menu }
    }
}

fn folder_of(desk: &Desk, path: &Path, cx: &App) -> Option<PathBuf> {
    let hub = desk.hub.read(cx);
    let deepest = |folders: &mut dyn Iterator<Item = &PathBuf>| {
        folders
            .filter(|folder| path.starts_with(folder))
            .max_by_key(|folder| folder.components().count())
            .cloned()
    };
    deepest(&mut desk.roots(cx).iter()).or_else(|| {
        deepest(
            &mut desk
                .folder
                .iter()
                .chain(&hub.state.folders_used)
                .chain(&hub.settings.folders),
        )
    })
}

fn inside_any(path: &Path, folders: &[PathBuf]) -> String {
    let Some(folder) = folders.iter().find(|folder| path.starts_with(folder)) else {
        return path.display().to_string();
    };
    match folders.len() {
        1 => inside(path, folder),
        _ => format!(
            "{}{MAIN_SEPARATOR}{}",
            files::name(folder),
            inside(path, folder)
        ),
    }
}

fn outline_from_syntax(language: &str, text: &str, path: &Path) -> Vec<answers::Symbol> {
    let mut highlighter = SyntaxHighlighter::new(language);
    highlighter.update(None, &Rope::from(text), None);
    let Some(tree) = highlighter.tree() else {
        return Vec::new();
    };
    let mut found = Vec::new();
    let mut left = vec![(tree.root_node(), 0)];
    while let Some((node, depth)) = left.pop() {
        let named = matches!(
            node.kind(),
            "function_item"
                | "struct_item"
                | "enum_item"
                | "trait_item"
                | "impl_item"
                | "mod_item"
                | "const_item"
                | "static_item"
                | "type_item"
                | "macro_definition"
                | "function_declaration"
                | "generator_function_declaration"
                | "class_declaration"
                | "method_definition"
                | "interface_declaration"
                | "type_alias_declaration"
                | "enum_declaration"
                | "function_definition"
                | "class_definition"
                | "method_declaration"
                | "struct_declaration"
                | "namespace_declaration"
                | "atx_heading"
        );
        let name = named
            .then(|| {
                ["name", "heading_content", "type"]
                    .into_iter()
                    .find_map(|field| node.child_by_field_name(field))
            })
            .flatten();
        let mut inside = depth;
        if let Some(name) = name {
            let before = &text[..name.start_byte()];
            let line = before.matches('\n').count() as u32 + 1;
            let column = before
                .rsplit('\n')
                .next()
                .unwrap_or_default()
                .chars()
                .count() as u32
                + 1;
            found.push(answers::Symbol {
                name: text[name.start_byte()..name.end_byte()].trim().to_owned(),
                depth,
                lines: (
                    node.start_position().row as u32 + 1,
                    node.end_position().row as u32 + 1,
                ),
                spot: Spot {
                    path: path.to_owned(),
                    line,
                    column,
                },
            });
            inside += 1;
        }
        for at in (0..node.child_count()).rev() {
            if let Some(child) = node.child(at) {
                left.push((child, inside));
            }
        }
    }
    found
}

fn inside(path: &Path, folder: &Path) -> String {
    path.strip_prefix(folder)
        .unwrap_or(path)
        .display()
        .to_string()
}

impl Language {
    fn new(
        editor: Entity<EditorState>,
        path: PathBuf,
        desk: Entity<Desk>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let hub = desk.read(cx).hub.clone();
        let pool = Pool::of(&hub, cx);
        let config = &hub.read(cx).settings.language;
        let text = editor.read(cx).value().to_string();
        let provide = Provide {
            document: Rc::new(RefCell::new(Document::new(path, text, config.inlay_hints))),
            snippets: Snippets::new(&hub, &desk),
            pool: pool.clone(),
            view: cx.weak_entity(),
            stops: Rc::default(),
            actions: Rc::default(),
            ends: Rc::default(),
        };
        let shared = Rc::new(provide.clone());
        let view = cx.weak_entity();
        let handle = window.window_handle();
        editor.update(cx, |editor, _| {
            let lsp = editor.lsp_mut();
            lsp.completion_provider = Some(shared.clone());
            lsp.set_completion_highlighter(Rc::new(input::highlight_characters));
            lsp.hover_provider = Some(shared.clone());
            lsp.definition_provider = Some(shared.clone());
            lsp.code_action_providers = vec![shared.clone() as Rc<dyn CodeActionProvider>];
            lsp.semantic_tokens_provider = Some(shared.clone());
            lsp.inlay_hint_provider = Some(shared);
            lsp.show_document = Some(Rc::new(move |params, window, cx| {
                let Some(path) = text::path(params.uri.as_str()) else {
                    return false;
                };
                let start = params.selection.unwrap_or_default().start;
                let spot = Spot {
                    path,
                    line: start.line + 1,
                    column: start.character + 1,
                };
                let view = view.clone();
                window.defer(cx, move |_, cx| {
                    view.update(cx, |view, cx| view.go(spot, cx)).ok();
                });
                true
            }));
        });
        let (marks, same) = editor.update(cx, |editor, cx| {
            (
                editor.create_overview_ruler_decorations_collection(Vec::new(), cx),
                editor.create_range_decorations_collection(Vec::new(), cx),
            )
        });
        let mut subscriptions = vec![
            cx.subscribe_in(&editor, window, |this, _, event, _, cx| match event {
                InputEvent::Change => this.changed(cx),
                InputEvent::Focus if this.tell_servers(cx) => this.refresh(cx),
                _ => {}
            }),
            cx.observe(&editor, |this, editor, cx| {
                this.resolve_lenses(cx);
                let cursor = editor.read(cx).cursor();
                if this.cursor != cursor {
                    this.cursor = cursor;
                    this.mark_same(cx);
                    cx.notify();
                }
            }),
            cx.subscribe(&pool, |this, _, event, cx| match event {
                PoolEvent::Status => cx.notify(),
                PoolEvent::Problems => this.mark(cx),
                PoolEvent::Refresh => this.refresh(cx),
            }),
            cx.subscribe(&hub, |this, _, event, cx| {
                if matches!(event, HubEvent::SettingsChanged) {
                    this.consider(cx);
                }
            }),
            cx.subscribe(&desk, |this, _, event, cx| {
                if matches!(event, DeskEvent::FolderChanged) {
                    this.consider(cx);
                }
            }),
        ];
        subscriptions.push(cx.on_release(|this, cx| {
            let id = this.provide.view.entity_id();
            this.pool.update(cx, |pool, cx| pool.leave(id, cx));
        }));
        let mut this = Self {
            hub,
            desk,
            pool,
            editor,
            window: handle,
            provide,
            folder: None,
            trust: Trust::Outside,
            absent: Vec::new(),
            keys: Vec::new(),
            symbols: Vec::new(),
            marks,
            same,
            cursor: 0,
            signature: None,
            renaming: None,
            list: None,
            peek: None,
            lenses: Vec::new(),
            looked_at: 0..0,
            renamed: Default::default(),
            _connecting: None,
            _outline: None,
            _asking: None,
            _signing: None,
            _marking: None,
            _lenses: None,
            _resolving: None,
            _subscriptions: subscriptions,
        };
        this.consider(cx);
        this.outline(cx);
        this
    }

    fn path(&self) -> PathBuf {
        self.provide.document.borrow().path.clone()
    }

    fn folders(&self, cx: &App) -> Vec<PathBuf> {
        let Some(folder) = &self.folder else {
            return Vec::new();
        };
        let roots = self.desk.read(cx).roots(cx);
        if roots.contains(folder) {
            roots
        } else {
            vec![folder.clone()]
        }
    }

    pub fn moved(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let id = self.provide.view.entity_id();
        self.pool.update(cx, |pool, cx| pool.leave(id, cx));
        let document = Document::new(
            path,
            self.editor.read(cx).value().to_string(),
            self.hub.read(cx).settings.language.inlay_hints,
        );
        *self.provide.document.borrow_mut() = document;
        self.keys.clear();
        self.symbols.clear();
        self.lenses.clear();
        self.mark(cx);
        self.consider(cx);
        self.outline(cx);
    }

    pub fn offered(&self) -> Offered {
        let document = self.provide.document.borrow();
        let can = |provider| document.links.iter().any(|link| link.can(provider));
        Offered {
            definition: can("definitionProvider"),
            type_definition: can("typeDefinitionProvider"),
            implementation: can("implementationProvider"),
            references: can("referencesProvider"),
            rename: can("renameProvider"),
            quick_fix: can("codeActionProvider"),
            format: can("documentFormattingProvider"),
        }
    }

    fn say(&self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.hub.update(cx, |hub, cx| hub.say(text, cx));
    }

    fn fail(&self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.hub.update(cx, |hub, cx| hub.fail(text, cx));
    }

    fn consider(&mut self, cx: &mut Context<Self>) {
        let path = self.path();
        let hub = self.hub.read(cx);
        let config = hub.settings.language.clone();
        let folder = folder_of(self.desk.read(cx), &path, cx);
        let inlay_hints = config.inlay_hints;
        if self.provide.document.borrow().inlay_hints != inlay_hints {
            self.provide.document.borrow_mut().inlay_hints = inlay_hints;
            self.refresh(cx);
        }
        self.look_for_lenses(cx);
        self.folder = folder.clone();
        let reached = self.pool.read(cx).reached.get(&path).cloned();
        let (folder, only) = match (folder, reached) {
            (Some(folder), _) => (folder, None),
            (None, Some(key)) => {
                let Some(folder) = self.desk.read(cx).folder.clone() else {
                    return;
                };
                (folder, Some(key))
            }
            (None, None) => {
                self.trust = Trust::Outside;
                return;
            }
        };
        let finding = cx.background_spawn({
            let (folder, config) = (folder.clone(), config.clone());
            let places = self.pool.read(cx).places.clone();
            async move {
                let wanted = match only {
                    Some(key) => servers::wanted(&path, &key.root, &config)
                        .into_iter()
                        .filter(|wanted| wanted.id == key.id)
                        .map(|wanted| servers::Wanted {
                            root: key.root.clone(),
                            ..wanted
                        })
                        .collect(),
                    None => servers::wanted(&path, &folder, &config),
                };
                let found = wanted
                    .iter()
                    .any(|wanted| servers::command(wanted, &folder, &places, &config).is_some());
                (wanted, found)
            }
        });
        self._connecting = Some(cx.spawn(async move |this, cx| {
            let (wanted, found) = finding.await;
            this.update(cx, |this, cx| this.connect(folder, wanted, found, cx))
                .ok();
        }));
    }

    fn connect(
        &mut self,
        folder: PathBuf,
        wanted: Vec<servers::Wanted>,
        found: bool,
        cx: &mut Context<Self>,
    ) {
        if wanted.is_empty() {
            return;
        }
        let trusted = &self.hub.read(cx).settings.language.trusted;
        self.trust = match folder.ancestors().find_map(|at| trusted.get(at)) {
            Some(true) => Trust::Yes,
            Some(false) => Trust::No,
            None if found => Trust::Unasked,
            None => Trust::Outside,
        };
        self.absent = if self.trust == Trust::Outside {
            wanted
                .iter()
                .filter(|wanted| !wanted.extra)
                .filter_map(|wanted| Some((wanted.id.clone(), servers::install(&wanted.id)?)))
                .collect()
        } else {
            Vec::new()
        };
        let view = cx.entity();
        let document = self.provide.document.clone();
        if self.trust == Trust::Yes {
            self.keys = wanted
                .iter()
                .map(|wanted| Key {
                    id: wanted.id.clone(),
                    root: wanted.root.clone(),
                })
                .collect();
            self.pool.update(cx, |pool, cx| {
                for wanted in wanted {
                    pool.use_server(wanted, folder.clone(), &view, document.clone(), cx);
                }
            });
            self.refresh(cx);
            self.mark(cx);
        } else if !self.keys.is_empty() {
            self.keys.clear();
            self.pool
                .update(cx, |pool, cx| pool.leave(view.entity_id(), cx));
            document.borrow_mut().links.clear();
            self.mark(cx);
        }
        cx.notify();
    }

    fn answer_trust(&mut self, trusted: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        self.hub.update(cx, |hub, cx| {
            hub.change_settings(
                |settings| {
                    settings.language.trusted.insert(folder, trusted);
                },
                cx,
            );
        });
        self.editor
            .update(cx, |editor, cx| editor.focus(window, cx));
    }

    fn ask_trust_again(&mut self, cx: &mut Context<Self>) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        self.hub.update(cx, |hub, cx| {
            hub.change_settings(
                |settings| {
                    settings
                        .language
                        .trusted
                        .retain(|known, _| !folder.starts_with(known));
                },
                cx,
            );
        });
    }

    fn tell_servers(&self, cx: &App) -> bool {
        self.provide
            .document
            .borrow_mut()
            .sync(&self.editor.read(cx).value())
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        let editor = self.editor.read(cx);
        let (text, cursor) = (editor.value().to_string(), editor.cursor());
        let grown = text.len() as isize - self.provide.document.borrow().text.len() as isize;
        self.shift_lenses(&text);
        self.provide.document.borrow_mut().sync(&text);
        let stop = self
            .provide
            .stops
            .borrow()
            .iter()
            .find(|stop| {
                grown.unsigned_abs() > 1
                    && text
                        .get(..cursor)
                        .is_some_and(|before| before.ends_with(&stop.inserted))
            })
            .map(|Stop { inserted, select }| {
                let start = cursor - inserted.len();
                start + select.start..start + select.end
            });
        if let Some(select) = stop {
            self.provide.stops.borrow_mut().clear();
            self.editor
                .update(cx, |editor, cx| editor.set_selected_range(select, cx));
        }
        self.sign(&text, cursor, cx);
        self.same.clear(cx);
        self.mark_same(cx);
        self.outline(cx);
    }

    fn sign(&mut self, text: &str, cursor: usize, cx: &mut Context<Self>) {
        let typed = text
            .get(..cursor)
            .and_then(|before| before.chars().next_back());
        let Some(typed) = typed else {
            return;
        };
        if typed == ')' {
            self.signature = None;
            cx.notify();
            return;
        }
        let open = self.signature.is_some();
        let wanted = self.provide.document.borrow().links.iter().any(|link| {
            triggers(
                &link.capabilities,
                "signatureHelpProvider",
                "triggerCharacters",
                typed,
            ) || open
                && triggers(
                    &link.capabilities,
                    "signatureHelpProvider",
                    "retriggerCharacters",
                    typed,
                )
        });
        if !wanted {
            return;
        }
        let asked = self
            .provide
            .at(
                "signatureHelpProvider",
                "textDocument/signatureHelp",
                cursor,
            )
            .into_iter()
            .next();
        let line = text::position(text, cursor).line;
        let executor = cx.background_executor().clone();
        self._signing = Some(cx.spawn(async move |this, cx| {
            let Some((_, reply)) = asked else {
                return;
            };
            let result = within(reply.receive(), ANSWER, executor)
                .await
                .unwrap_or_default();
            let active = result["activeSignature"].as_u64().unwrap_or(0) as usize;
            let said = result["signatures"][active]["label"]
                .as_str()
                .map(|label| (line, label.to_owned()));
            this.update(cx, |this, cx| {
                this.signature = said;
                cx.notify();
            })
            .ok();
        }));
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.editor.update(cx, |editor, cx| editor.refresh(cx));
        self.outline(cx);
    }

    fn outline(&mut self, cx: &mut Context<Self>) {
        self.look_for_lenses(cx);
        let executor = cx.background_executor().clone();
        self._outline = Some(cx.spawn(async move |this, cx| {
            executor.timer(OUTLINE_AFTER).await;
            let Ok((asked, path, text)) = this.update(cx, |this, _| {
                let asked = this
                    .provide
                    .ask(
                        "documentSymbolProvider",
                        "textDocument/documentSymbol",
                        |uri| json!({ "textDocument": { "uri": uri } }),
                    )
                    .into_iter()
                    .next();
                let document = this.provide.document.borrow();
                (asked, document.path.clone(), document.text.clone())
            }) else {
                return;
            };
            let answering = executor.clone();
            let symbols = executor
                .spawn(async move {
                    if let Some((_, reply)) = asked
                        && let Ok(result) = within(reply.receive(), ANSWER, answering).await
                    {
                        let mut texts = Texts::with(&path, &text);
                        return answers::symbols(&result, &path, &mut texts);
                    }
                    let language = path
                        .extension()
                        .map(|end| end.to_string_lossy().to_lowercase())
                        .unwrap_or_default();
                    outline_from_syntax(&language, &text, &path)
                })
                .await;
            this.update(cx, |this, cx| {
                this.symbols = symbols;
                if let Some((list, _)) = &this.list
                    && list.read(cx).kind == Kind::Outline
                {
                    let rows = this.outline_rows();
                    list.clone().update(cx, |list, cx| list.fill(rows, cx));
                }
                cx.notify();
            })
            .ok();
        }));
    }

    fn outline_rows(&self) -> Vec<Row> {
        self.symbols
            .iter()
            .map(|symbol| Row {
                label: symbol.name.clone(),
                detail: format!("line {}", symbol.spot.line),
                depth: symbol.depth,
                spot: Some(symbol.spot.clone()),
            })
            .collect()
    }

    fn mark(&mut self, cx: &mut Context<Self>) {
        let ink = ink(cx);
        let path = self.path();
        let text = self.editor.read(cx).text().clone();
        let mut found = self
            .pool
            .read(cx)
            .problems
            .iter()
            .filter(|problem| same(&problem.path, &path))
            .map(|problem| {
                let range = problem.range();
                let start = text::offset_in(&text, range.start);
                let end = text::offset_in(&text, range.end).max(start);
                let severity = match problem.severity() {
                    1 => DiagnosticSeverity::Error,
                    2 => DiagnosticSeverity::Warning,
                    3 => DiagnosticSeverity::Info,
                    _ => DiagnosticSeverity::Hint,
                };
                let mut diagnostic = Diagnostic::new(
                    text.offset_to_position(start)..text.offset_to_position(end),
                    problem.message().to_owned(),
                )
                .with_severity(severity);
                if let Some(source) = problem.raw["source"].as_str() {
                    diagnostic = diagnostic.with_source(source.to_owned());
                }
                let mark = (problem.severity() < 3).then(|| {
                    OverviewRulerDecoration::new(start..end).with_color(
                        if problem.severity() == 1 {
                            ink.danger
                        } else {
                            ink.warning
                        },
                    )
                });
                (diagnostic, mark)
            })
            .collect::<Vec<_>>();
        found.sort_by_key(|(diagnostic, _)| (diagnostic.range.start, diagnostic.range.end));
        let (diagnostics, marks): (Vec<_>, Vec<_>) = found.into_iter().unzip();
        self.editor.update(cx, |editor, cx| {
            if let Some(set) = editor.diagnostics_mut() {
                set.reset(&text);
                set.extend(diagnostics);
                cx.notify();
            }
        });
        self.marks.set(marks.into_iter().flatten().collect(), cx);
        cx.notify();
    }

    fn here(&self, cx: &App) -> Spot {
        let at = self.editor.read(cx).cursor_position();
        Spot {
            path: self.path(),
            line: at.line + 1,
            column: at.character + 1,
        }
    }

    fn open(&self, spot: Spot, cx: &mut Context<Self>) {
        let open = Open::FileAt {
            path: spot.path,
            line: spot.line,
            column: spot.column,
        };
        self.hub.update(cx, |hub, cx| hub.open(open, cx));
    }

    fn go(&mut self, spot: Spot, cx: &mut Context<Self>) {
        let here = self.here(cx);
        let outside = self
            .folder
            .as_ref()
            .is_some_and(|folder| !spot.path.starts_with(folder));
        let key = self.keys.first().cloned().filter(|_| outside);
        self.pool.update(cx, |pool, _| {
            if let Some(key) = key {
                pool.reached.insert(spot.path.clone(), key);
            }
            pool.back.push(here);
            if pool.back.len() > PLACES_KEPT {
                pool.back.remove(0);
            }
            pool.forward.clear();
        });
        self.open(spot, cx);
    }

    fn back(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let here = self.here(cx);
        let spot = self.pool.update(cx, |pool, _| {
            let spot = pool.back.pop()?;
            pool.forward.push(here);
            Some(spot)
        });
        if let Some(spot) = spot {
            self.open(spot, cx);
        }
    }

    fn forward(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let here = self.here(cx);
        let spot = self.pool.update(cx, |pool, _| {
            let spot = pool.forward.pop()?;
            pool.back.push(here);
            Some(spot)
        });
        if let Some(spot) = spot {
            self.open(spot, cx);
        }
    }

    fn in_editor(&self, action: Box<dyn Action>, window: &mut Window, cx: &mut Context<Self>) {
        self.editor
            .update(cx, |editor, cx| editor.focus(window, cx));
        window.dispatch_action(action, cx);
    }

    fn definition(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.in_editor(Box::new(GoToDefinition), window, cx);
    }

    fn quick_fix(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.in_editor(Box::new(ToggleCodeActions), window, cx);
    }

    fn suggest(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.in_editor(Box::new(ShowCompletions), window, cx);
    }

    fn explain(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.in_editor(Box::new(ShowHover), window, cx);
    }

    fn show(&mut self, kind: Kind, rows: Vec<Row>, window: &mut Window, cx: &mut Context<Self>) {
        self.renaming = None;
        self.peek = None;
        let list = cx.new(|cx| List::new(kind, rows, window, cx));
        let subscription = cx.subscribe_in(&list, window, |this, _, picked, window, cx| {
            match picked {
                Picked::Typed(typed) => return this.search_symbols(typed.clone(), cx),
                Picked::Row(spot) => this.go(spot.clone(), cx),
                Picked::Apply => this.apply_rename(cx),
                Picked::Ask(items) => this.ask_about_problems(items.clone(), cx),
                Picked::Closed => {}
            }
            this.list = None;
            this.editor
                .update(cx, |editor, cx| editor.focus(window, cx));
            cx.notify();
        });
        self.list = Some((list, subscription));
        cx.notify();
    }

    fn file_symbols(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show(Kind::Outline, self.outline_rows(), window, cx);
    }

    fn project_symbols(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show(Kind::Symbols, Vec::new(), window, cx);
        self.search_symbols(String::new(), cx);
    }

    fn search_symbols(&mut self, typed: String, cx: &mut Context<Self>) {
        let folders = self.folders(cx);
        let asked = folders
            .iter()
            .flat_map(|folder| self.pool.read(cx).links_in(folder))
            .filter(|(_, link)| link.can("workspaceSymbolProvider"))
            .map(|(_, link)| {
                link.connection
                    .request("workspace/symbol", json!({ "query": typed }))
            })
            .collect::<Vec<_>>();
        let executor = cx.background_executor().clone();
        let found = cx.background_spawn(async move {
            let mut texts = Texts::default();
            let mut rows = Vec::new();
            for reply in asked {
                if let Ok(result) = within(reply.receive(), LONG_ANSWER, executor.clone()).await {
                    rows.extend(
                        answers::symbols(&result, Path::new(""), &mut texts)
                            .into_iter()
                            .map(|symbol| Row {
                                detail: format!(
                                    "{}:{}",
                                    inside_any(&symbol.spot.path, &folders),
                                    symbol.spot.line
                                ),
                                label: symbol.name,
                                depth: 0,
                                spot: Some(symbol.spot),
                            }),
                    );
                }
            }
            rows
        });
        self._asking = Some(cx.spawn(async move |this, cx| {
            let rows = found.await;
            this.update(cx, |this, cx| {
                if let Some((list, _)) = &this.list {
                    list.clone().update(cx, |list, cx| list.fill(rows, cx));
                }
            })
            .ok();
        }));
    }

    fn show_problems(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let folders = self.folders(cx);
        let mut found = self
            .pool
            .read(cx)
            .problems
            .iter()
            .filter(|problem| {
                problem.severity() < 4
                    && folders
                        .iter()
                        .any(|folder| problem.path.starts_with(folder))
            })
            .map(|problem| {
                (
                    problem.severity(),
                    problem.path.clone(),
                    problem.range(),
                    problem.message().replace('\n', " "),
                )
            })
            .collect::<Vec<_>>();
        found.sort_by(|a, b| (a.0, &a.1, a.2.start).cmp(&(b.0, &b.1, b.2.start)));
        let open = Texts::with(&self.path(), &self.provide.document.borrow().text);
        let reading = cx.background_spawn(async move {
            let mut texts = open;
            found
                .into_iter()
                .map(|(severity, path, range, message)| {
                    let place = texts.place(path, range);
                    Row {
                        detail: format!(
                            "{}:{}",
                            inside_any(&place.spot.path, &folders),
                            place.spot.line
                        ),
                        label: if severity == 1 {
                            format!("Error: {message}")
                        } else {
                            message
                        },
                        depth: 0,
                        spot: Some(place.spot),
                    }
                })
                .collect::<Vec<_>>()
        });
        self._asking = Some(cx.spawn_in(window, async move |this, cx| {
            let rows = reading.await;
            this.update_in(cx, |this, window, cx| {
                this.show(Kind::Problems, rows, window, cx);
            })
            .ok();
        }));
    }

    fn ask_about_problems(&mut self, items: Vec<(Spot, String)>, cx: &mut Context<Self>) {
        let count = items.len().min(ASKED_ABOUT);
        let label = match count {
            1 => "1 problem".to_owned(),
            _ => format!("{count} problems"),
        };
        let mut about = About::list(
            label,
            "These problems were found:",
            items
                .into_iter()
                .take(ASKED_ABOUT)
                .map(|(spot, message)| format!("{}:{}: {message}", spot.path.display(), spot.line)),
        );
        about.folder = self.folder.clone();
        self.hub
            .update(cx, |hub, cx| hub.open(Open::About(about), cx));
    }

    fn step_problem(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let path = self.path();
        let text = self.provide.document.borrow().text.clone();
        let mut found = self
            .pool
            .read(cx)
            .problems
            .iter()
            .filter(|problem| same(&problem.path, &path) && problem.severity() < 4)
            .map(|problem| text::offset(&text, problem.range().start))
            .collect::<Vec<_>>();
        found.sort_unstable();
        let cursor = self.editor.read(cx).cursor();
        let next = if forward {
            found
                .iter()
                .find(|at| **at > cursor)
                .or_else(|| found.first())
        } else {
            found
                .iter()
                .rev()
                .find(|at| **at < cursor)
                .or_else(|| found.last())
        };
        if let Some(&at) = next {
            let position = text::chars_position(&text, at);
            self.editor.update(cx, |editor, cx| {
                editor.set_cursor_position(position, window, cx);
            });
        }
    }

    fn next_problem(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.step_problem(true, window, cx);
    }

    fn previous_problem(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.step_problem(false, window, cx);
    }

    fn rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self
            .provide
            .document
            .borrow()
            .links
            .iter()
            .any(|link| link.can("renameProvider"))
        {
            return;
        }
        let editor = self.editor.read(cx);
        let (text, cursor) = (editor.value(), editor.cursor());
        let word = |letter: char| letter.is_alphanumeric() || letter == '_';
        let start = text[..cursor]
            .rfind(|letter| !word(letter))
            .map_or(0, |at| {
                at + text[at..].chars().next().map_or(1, char::len_utf8)
            });
        let end = text[cursor..]
            .find(|letter| !word(letter))
            .map_or(text.len(), |at| cursor + at);
        let name = text[start..end].to_owned();
        if name.is_empty() {
            return;
        }
        let input = cx.new(|cx| InputState::new(window, cx).default_value(name));
        input.update(cx, |input, cx| input.focus(window, cx));
        window.dispatch_action(Box::new(input::SelectAll), cx);
        let subscription = cx.subscribe_in(&input, window, |this, input, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                let name = input.read(cx).value().to_string();
                this.renaming = None;
                this.editor
                    .update(cx, |editor, cx| editor.focus(window, cx));
                this.preview_rename(name, window, cx);
                cx.notify();
            }
        });
        self.renaming = Some((input, subscription));
        cx.notify();
    }

    fn preview_rename(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        self.tell_servers(cx);
        let position = text::position(
            &self.provide.document.borrow().text,
            self.editor.read(cx).cursor(),
        );
        let asked = self
            .provide
            .ask("renameProvider", "textDocument/rename", |uri| {
                json!({
                    "textDocument": { "uri": uri },
                    "position": position,
                    "newName": name,
                })
            })
            .into_iter()
            .next();
        let Some((link, reply)) = asked else {
            return;
        };
        let mut texts = link.texts();
        let folder = self.folder.clone().unwrap_or_default();
        let executor = cx.background_executor().clone();
        let found = cx.background_spawn(async move {
            let files =
                text::workspace_edit(&within(reply.receive(), LONG_ANSWER, executor).await?)?;
            let rows = files
                .iter()
                .flat_map(|(path, edits)| edits.iter().map(move |edit| (path, edit)))
                .map(|(path, edit)| {
                    let place = texts.place(path.clone(), edit.range);
                    Row {
                        label: format!("{}:{}", inside(path, &folder), place.spot.line),
                        detail: place.preview,
                        depth: 0,
                        spot: None,
                    }
                })
                .collect::<Vec<_>>();
            Ok::<_, String>(((files, texts), rows))
        });
        self._asking = Some(cx.spawn_in(window, async move |this, cx| {
            let found = found.await;
            this.update_in(cx, |this, window, cx| match found {
                Ok((renamed, rows)) => {
                    this.renamed = renamed;
                    this.show(Kind::Rename, rows, window, cx);
                }
                Err(problem) => this.fail(problem, cx),
            })
            .ok();
        }));
    }

    fn apply_rename(&mut self, cx: &mut Context<Self>) {
        let (files, texts) = std::mem::take(&mut self.renamed);
        let count = files.len();
        let applying = self
            .pool
            .update(cx, |pool, cx| pool.apply(files, texts, cx));
        cx.spawn(async move |this, cx| {
            let applied = applying.await;
            this.update(cx, |this, cx| match applied {
                Ok(()) if count == 1 => this.say("Renamed in 1 file", cx),
                Ok(()) => this.say(format!("Renamed in {count} files"), cx),
                Err(problem) => this.fail(format!("The rename stopped: {problem}"), cx),
            })
            .ok();
        })
        .detach();
    }

    pub fn edit(&mut self, edits: Vec<TextEdit>, cx: &mut Context<Self>) {
        let editor = self.editor.clone();
        self.window
            .update(cx, |_, window, cx| {
                let made = text::apply(&editor.read(cx).value(), &edits);
                replace_text(&editor, &made, window, cx);
            })
            .ok();
    }

    pub fn perform(
        &mut self,
        link: Arc<Link>,
        texts: Texts,
        action: Value,
        cx: &mut Context<Self>,
    ) {
        let performing = self.performing(link, texts, action, cx);
        self._asking = Some(cx.spawn(async move |this, cx| {
            if let Err(problem) = performing.await {
                this.update(cx, |this, cx| this.fail(problem, cx)).ok();
            }
        }));
    }

    fn performing(
        &self,
        link: Arc<Link>,
        texts: Texts,
        action: Value,
        cx: &mut Context<Self>,
    ) -> Task<Result<(), String>> {
        let resolve = (action["edit"].is_null()
            && !action["command"].is_string()
            && link.capabilities["codeActionProvider"]["resolveProvider"] == true)
            .then(|| {
                link.connection
                    .request("codeAction/resolve", action.clone())
            });
        let executor = cx.background_executor().clone();
        let pool = self.pool.clone();
        cx.spawn(async move |_, cx| {
            let action = match resolve {
                Some(reply) => within(reply.receive(), ANSWER, executor.clone()).await?,
                None => action,
            };
            if !action["edit"].is_null() {
                let files = text::workspace_edit(&action["edit"])?;
                pool.update(cx, |pool, cx| pool.apply(files, texts, cx))
                    .await?;
            }
            let command = if action["command"].is_string() {
                &action
            } else {
                &action["command"]
            };
            if command["command"].is_string() {
                let reply = link.connection.request(
                    "workspace/executeCommand",
                    json!({
                        "command": command["command"],
                        "arguments": command["arguments"],
                    }),
                );
                within(reply.receive(), LONG_ANSWER, executor).await?;
            }
            Ok(())
        })
    }

    fn format(&mut self, indent: Indent, cx: &mut Context<Self>) -> Option<Task<()>> {
        self.tell_servers(cx);
        let text = self.provide.document.borrow().text.clone();
        let options = json!({
            "tabSize": indent.width,
            "insertSpaces": !indent.tabs,
            "trimTrailingWhitespace": true,
            "insertFinalNewline": true,
        });
        let (_, reply): (_, Reply) = self
            .provide
            .ask(
                "documentFormattingProvider",
                "textDocument/formatting",
                |uri| json!({ "textDocument": { "uri": uri }, "options": options }),
            )
            .into_iter()
            .next()?;
        let executor = cx.background_executor().clone();
        Some(cx.spawn(async move |this, cx| {
            let result = within(reply.receive(), ANSWER, executor).await;
            this.update(cx, |this, cx| {
                match result.and_then(|edits| {
                    serde_json::from_value::<Option<Vec<TextEdit>>>(edits)
                        .map_err(|error| error.to_string())
                }) {
                    Ok(edits) => {
                        if *this.editor.read(cx).value() == *text {
                            this.edit(edits.unwrap_or_default(), cx);
                        }
                    }
                    Err(problem) => this.fail(format!("Not formatted: {problem}"), cx),
                }
            })
            .ok();
        }))
    }

    pub fn format_now(&mut self, indent: Indent, cx: &mut Context<Self>) {
        if let Some(formatting) = self.format(indent, cx) {
            formatting.detach();
        }
    }

    pub fn saved(&mut self) {
        self.provide.document.borrow().saved();
    }

    fn toggle_format_on_save(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.hub.update(cx, |hub, cx| {
            hub.change_settings(|settings| settings.language.format_on_save ^= true, cx);
            let on = hub.settings.language.format_on_save;
            hub.say(
                format!("Format on save is {}", if on { "on" } else { "off" }),
                cx,
            );
        });
    }

    fn toggle_inlay_hints(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.hub.update(cx, |hub, cx| {
            hub.change_settings(|settings| settings.language.inlay_hints ^= true, cx);
        });
    }

    fn crumbs(&self, cx: &App) -> Vec<String> {
        let mut crumbs = Vec::new();
        let text = self.editor.read(cx).text();
        let line = text.offset_to_point(self.cursor.min(text.len())).row as u32 + 1;
        let mut deeper = 0;
        for symbol in &self.symbols {
            if symbol.depth >= deeper && (symbol.lines.0..=symbol.lines.1).contains(&line) {
                crumbs.push(symbol.name.clone());
                deeper = symbol.depth + 1;
            }
        }
        crumbs
    }

    pub fn chain(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let ink = ink(cx);
        let crumbs = self.crumbs(cx);
        let last = crumbs.len().checked_sub(1)?;
        Some(
            h_flex()
                .id("symbol-chain")
                .flex_shrink_0()
                .px_1()
                .gap_1()
                .rounded(px(4.))
                .cursor_pointer()
                .hover(|style| style.bg(ink.soft))
                .children(crumbs.into_iter().enumerate().flat_map(|(at, crumb)| {
                    let text = div()
                        .when(at == last, |this| this.text_color(ink.text))
                        .child(crumb)
                        .into_any_element();
                    let mark =
                        (at < last).then(|| icon(IconName::ChevronRight, 11.).into_any_element());
                    std::iter::once(text).chain(mark)
                }))
                .tooltip(|window, cx| Tooltip::new("Everything in this file").build(window, cx))
                .on_click(cx.listener(|this, _, window, cx| this.file_symbols(window, cx))),
        )
    }

    pub fn status(&mut self, cx: &mut Context<Self>) -> (Div, Vec<AnyElement>) {
        let place = div()
            .flex_1()
            .min_w_0()
            .truncate()
            .children(self.here_problem(cx));
        (place, self.note(cx))
    }

    fn note(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let ink = ink(cx);
        let pool = self.pool.read(cx);
        let mut notes = Vec::new();
        let button = |id: ElementId, text: String| Button::new(id).xsmall().ghost().label(text);
        if self.trust == Trust::No {
            notes.push(
                button(
                    "trust-again".into(),
                    "Code help is off for this folder".to_owned(),
                )
                .tooltip("Ask again")
                .on_click(cx.listener(|this, _, _, cx| this.ask_trust_again(cx)))
                .into_any_element(),
            );
        }
        let absent = |id: ElementId, name: &str, install: &'static str| {
            button(id, format!("Add {name} code help"))
                .tooltip(format!("Copy: {install}"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(install.to_owned()));
                    this.say(format!("Copied: {install}"), cx);
                }))
                .into_any_element()
        };
        for (at, (name, install)) in self.absent.iter().enumerate() {
            notes.push(absent(("absent", at).into(), name, install));
        }
        for (at, (key, status, progress)) in pool.status(&self.keys).into_iter().enumerate() {
            let id = ElementId::from(("server", at));
            let element = match status {
                Status::Starting => div()
                    .child(format!("Starting {}", key.id))
                    .into_any_element(),
                Status::Ready => div()
                    .max_w(px(320.))
                    .truncate()
                    .child(match progress {
                        Some(progress) => format!("{}: {progress}", key.id),
                        None => key.id.clone(),
                    })
                    .into_any_element(),
                Status::Missing => {
                    let Some(install) = servers::install(&key.id) else {
                        continue;
                    };
                    absent(id, &key.id, install)
                }
                Status::Off(problem) => button(id, problem)
                    .tooltip("Try again")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.pool.update(cx, |pool, cx| pool.retry(&key, cx));
                    }))
                    .into_any_element(),
            };
            notes.push(element);
        }
        let folders = self.folders(cx);
        let count = |severity: u64| {
            pool.problems
                .iter()
                .filter(|problem| {
                    problem.severity() == severity
                        && folders
                            .iter()
                            .any(|folder| problem.path.starts_with(folder))
                })
                .count()
        };
        let (errors, warnings) = (count(1), count(2));
        if errors + warnings > 0 {
            notes.push(
                Button::new("problem-count")
                    .xsmall()
                    .ghost()
                    .tooltip("Show problems")
                    .child(
                        h_flex()
                            .gap_1()
                            .text_size(px(11.5))
                            .child(icon(IconName::CircleX, 12.).text_color(ink.danger))
                            .child(errors.to_string())
                            .child(icon(IconName::TriangleAlert, 12.).text_color(ink.warning))
                            .child(warnings.to_string()),
                    )
                    .on_click(cx.listener(|this, _, window, cx| this.show_problems(window, cx)))
                    .into_any_element(),
            );
        }
        notes
    }

    fn here_problem(&self, cx: &App) -> Option<String> {
        let path = self.path();
        let cursor = text::position_in(self.editor.read(cx).text(), self.cursor);
        self.pool
            .read(cx)
            .problems
            .iter()
            .filter(|problem| same(&problem.path, &path))
            .find(|problem| {
                let range = problem.range();
                (range.start..=range.end).contains(&cursor)
            })
            .map(|problem| problem.message().replace('\n', " "))
    }

    fn popup(&self, content: Div, above: bool, cx: &App) -> Option<AnyElement> {
        let bounds = self
            .editor
            .read(cx)
            .range_to_bounds(&(self.cursor..self.cursor))?;
        let (corner, at) = if above {
            (Anchor::BottomLeft, bounds.origin)
        } else {
            (Anchor::TopLeft, bounds.bottom_left())
        };
        let ink = ink(cx);
        Some(
            deferred(
                anchored()
                    .anchor(corner)
                    .position(at)
                    .snap_to_window()
                    .child(
                        content
                            .px_2()
                            .py_1()
                            .rounded(px(8.))
                            .border_1()
                            .border_color(ink.outline_strong)
                            .bg(ink.surface)
                            .shadow_md()
                            .text_size(px(12.)),
                    ),
            )
            .into_any_element(),
        )
    }
}

impl Render for Language {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ink = ink(cx);
        let signature = self
            .signature
            .clone()
            .filter(|(line, _)| {
                let text = self.editor.read(cx).text();
                text.offset_to_point(self.cursor).row == *line as usize
            })
            .and_then(|(_, label)| {
                self.popup(
                    div().font_family(crate::theme::MONO_FONT).child(label),
                    true,
                    cx,
                )
            });
        let renaming = self.renaming.as_ref().and_then(|(input, _)| {
            self.popup(
                div().w(px(260.)).child(Input::new(input).small()),
                false,
                cx,
            )
        });
        v_flex()
            .relative()
            .flex_shrink_0()
            .when(self.trust == Trust::Unasked, |this| {
                this.child(
                    h_flex()
                        .px_4()
                        .py_2()
                        .gap_2()
                        .bg(ink.raised)
                        .text_size(px(12.5))
                        .child(icon(IconName::TriangleAlert, 13.).text_color(ink.warning))
                        .child(div().flex_1().child(
                            "Code help runs programs that can run code from this folder. Do you trust it?",
                        ))
                        .child(
                            Button::new("trust-folder")
                                .xsmall()
                                .primary()
                                .label("Trust this folder")
                                .on_click(cx.listener(|this, _, window, cx| this.answer_trust(true, window, cx))),
                        )
                        .child(
                            Button::new("distrust-folder")
                                .xsmall()
                                .label("Not now")
                                .on_click(cx.listener(|this, _, window, cx| this.answer_trust(false, window, cx))),
                        ),
                )
            })
            .children(self.list.as_ref().map(|(list, _)| {
                deferred(
                    div()
                        .absolute()
                        .top_full()
                        .left_0()
                        .right_0()
                        .flex()
                        .justify_center()
                        .px_4()
                        .child(list.clone()),
                )
            }))
            .children(signature)
            .children(renaming)
            .children(self.peeked(cx))
    }
}

#[cfg(test)]
mod tests;
