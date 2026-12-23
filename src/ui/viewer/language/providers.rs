use super::Language;
use super::answers::{self, Spot, Stop, Texts};
use super::pool::{Document, Link, Pool, within};
use crate::lsp::client::Reply;
use crate::lsp::text;
use crate::snippets;
use crate::ui::Hub;
use crate::ui::desk::Desk;
use crate::ui::viewer::format::{self, Indent};
use gpui_kit::component::input::{
    CodeActionProvider, CompletionProvider, DefinitionProvider,
    DocumentRangeSemanticTokensProvider, EditorState, HoverProvider, InlayHintProvider, Rope,
};
use gpui_kit::*;
use lsp_types::{
    CodeAction, CompletionContext, CompletionItem, CompletionItemKind, CompletionResponse, Hover,
    HoverContents, InlayHint, InlayHintLabel, InsertTextFormat, LocationLink, MarkupContent,
    MarkupKind, Position, Range, SemanticTokens, SemanticTokensLegend, Uri,
};
use serde_json::{Value, json};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

const ANSWER: Duration = Duration::from_secs(10);
const RESOLVE: Duration = Duration::from_millis(800);
const SUGGESTED: usize = 60;
const RESOLVED: usize = 12;

pub type Actions = Rc<RefCell<Vec<(Arc<Link>, Texts, Value)>>>;

#[derive(Clone)]
pub struct Provide {
    pub document: Rc<RefCell<Document>>,
    pub pool: Entity<Pool>,
    pub view: WeakEntity<Language>,
    pub stops: Rc<RefCell<Vec<Stop>>>,
    pub actions: Actions,
    pub snippets: Snippets,
    pub ends: Rc<RefCell<HashMap<usize, usize>>>,
}

#[derive(Clone)]
pub struct Snippets {
    hub: Entity<Hub>,
    desk: Entity<Desk>,
}

impl Snippets {
    pub fn new(hub: &Entity<Hub>, desk: &Entity<Desk>) -> Self {
        Self {
            hub: hub.clone(),
            desk: desk.clone(),
        }
    }

    fn offered(
        &self,
        path: PathBuf,
        text: String,
        word: usize,
        typed: String,
        cx: &App,
    ) -> Task<Vec<CompletionItem>> {
        let paths = &self.hub.read(cx).paths;
        let (data, home) = (paths.data.clone(), paths.home.clone());
        let folders = self.desk.read(cx).here();
        cx.background_spawn(async move {
            let language = snippets::known_as(format::language(&path, &text), &path);
            let known = snippets::load(&data, &home, &folders, language);
            let wanted = typed.to_lowercase();
            let line = &text[text[..word].rfind('\n').map_or(0, |at| at + 1)..word];
            let indent = &line[..line.len() - line.trim_start().len()];
            let unit = if known.is_empty() {
                String::new()
            } else {
                Indent::detect(&text).unit()
            };
            known
                .iter()
                .flat_map(|snippet| snippet.prefixes.iter().map(move |prefix| (snippet, prefix)))
                .filter(|(_, prefix)| prefix.to_lowercase().starts_with(&wanted))
                .map(|(snippet, prefix)| CompletionItem {
                    label: prefix.clone(),
                    kind: Some(CompletionItemKind::SNIPPET),
                    detail: Some(snippet.about.clone()),
                    insert_text: Some(snippets::filled(&snippet.body, &path, indent, &unit)),
                    insert_text_format: Some(InsertTextFormat::SNIPPET),
                    ..CompletionItem::default()
                })
                .collect()
        })
    }
}

fn word_start(text: &str, offset: usize) -> usize {
    text[..offset]
        .char_indices()
        .rev()
        .take_while(|(_, letter)| letter.is_alphanumeric() || matches!(letter, '_' | '$'))
        .last()
        .map_or(offset, |(at, _)| at)
}

pub fn triggers(capabilities: &Value, provider: &str, list: &str, letter: char) -> bool {
    capabilities[provider][list]
        .as_array()
        .into_iter()
        .flatten()
        .any(|trigger| trigger.as_str() == Some(letter.encode_utf8(&mut [0; 4])))
}

impl Provide {
    pub fn ask(
        &self,
        provider: &str,
        method: &str,
        params: impl Fn(&str) -> Value,
    ) -> Vec<(Arc<Link>, Reply)> {
        let document = self.document.borrow();
        document
            .links
            .iter()
            .filter(|link| link.can(provider) && link.shows(&document))
            .map(|link| {
                let reply = link.connection.request(method, params(&document.uri));
                (link.clone(), reply)
            })
            .collect()
    }

    pub fn at(&self, provider: &str, method: &str, offset: usize) -> Vec<(Arc<Link>, Reply)> {
        let position = text::position(&self.document.borrow().text, offset);
        self.ask(
            provider,
            method,
            |uri| json!({ "textDocument": { "uri": uri }, "position": position }),
        )
    }

    fn sync(&self, rope: &Rope) -> String {
        let text = rope.to_string();
        self.document.borrow_mut().sync(&text);
        text
    }
}

impl CompletionProvider for Provide {
    fn completions(
        &self,
        rope: &Rope,
        offset: usize,
        _: CompletionContext,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<CompletionResponse>> {
        let text = self.sync(rope);
        let word = word_start(&text, offset);
        let before = text[..offset].chars().next_back();
        let position = text::position(&text, offset);
        let mut asked = Vec::new();
        for link in &self.document.borrow().links {
            let trigger = before.filter(|letter| {
                triggers(
                    &link.capabilities,
                    "completionProvider",
                    "triggerCharacters",
                    *letter,
                )
            });
            if !link.can("completionProvider") || (word == offset && trigger.is_none()) {
                continue;
            }
            let context = match trigger.filter(|_| word == offset) {
                Some(letter) => json!({ "triggerKind": 2, "triggerCharacter": letter.to_string() }),
                None => json!({ "triggerKind": 1 }),
            };
            let reply = link.connection.request(
                "textDocument/completion",
                json!({
                    "textDocument": { "uri": self.document.borrow().uri },
                    "position": position,
                    "context": context,
                }),
            );
            asked.push((link.clone(), reply));
        }
        if word == offset && asked.is_empty() {
            return Task::ready(Ok(CompletionResponse::Array(Vec::new())));
        }
        let typed = &text[word..offset];
        let own = if typed.is_empty() {
            Task::ready(Vec::new())
        } else {
            let path = self.document.borrow().path.clone();
            self.snippets
                .offered(path, text.clone(), word, typed.to_owned(), cx)
        };
        let (links, replies): (Vec<_>, Vec<_>) = asked.into_iter().unzip();
        let connections = links
            .iter()
            .map(|link| {
                let resolves = link.capabilities["completionProvider"]["resolveProvider"] == true;
                (link.connection.clone(), resolves)
            })
            .collect::<Vec<_>>();
        let executor = cx.background_executor().clone();
        let made = cx.background_spawn(async move {
            let mut items = own
                .await
                .into_iter()
                .map(|item| (usize::MAX, item))
                .collect::<Vec<_>>();
            for (at, reply) in replies.into_iter().enumerate() {
                let Ok(mut result) = within(reply.receive(), ANSWER, executor.clone()).await else {
                    continue;
                };
                let list = match result.get_mut("items") {
                    Some(list) => list.take(),
                    None => result,
                };
                if let Value::Array(list) = list {
                    items.extend(list.into_iter().filter_map(|item| {
                        Some((at, serde_json::from_value::<CompletionItem>(item).ok()?))
                    }));
                }
            }
            answers::narrow(&mut items, &text[word..offset], SUGGESTED);
            let resolving = items
                .iter()
                .take(RESOLVED)
                .enumerate()
                .filter(|(_, (at, _))| connections.get(*at).is_some_and(|(_, resolves)| *resolves))
                .map(|(index, (at, item))| {
                    let params = serde_json::to_value(item).unwrap_or_default();
                    let reply = connections[*at].0.request("completionItem/resolve", params);
                    (index, reply)
                })
                .collect::<Vec<_>>();
            for (index, reply) in resolving {
                if let Ok(result) = within(reply.receive(), RESOLVE, executor.clone()).await
                    && let Ok(resolved) = serde_json::from_value(result)
                {
                    items[index].1 = resolved;
                }
            }
            items
                .into_iter()
                .map(|(_, item)| answers::for_the_editor(item, &text, offset, word))
                .collect::<Vec<_>>()
        });
        let stops = self.stops.clone();
        cx.spawn(async move |_| {
            let (items, found): (Vec<_>, Vec<_>) = made.await.into_iter().unzip();
            *stops.borrow_mut() = found.into_iter().flatten().collect();
            Ok(CompletionResponse::Array(items))
        })
    }

    fn is_completion_trigger(&self, _: usize, _: &str, _: &mut App) -> bool {
        true
    }
}

fn marked(part: &Value) -> Option<String> {
    let value = part.as_str().or_else(|| part["value"].as_str())?;
    Some(match part["language"].as_str() {
        Some(language) => format!("```{language}\n{value}\n```"),
        None => value.to_owned(),
    })
}

impl HoverProvider for Provide {
    fn hover(
        &self,
        rope: &Rope,
        offset: usize,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<Option<Hover>>> {
        let text = self.sync(rope);
        let asked = self.at("hoverProvider", "textDocument/hover", offset);
        let value = self
            .snippets
            .hub
            .read(cx)
            .debugger
            .as_ref()
            .and_then(|debugger| {
                debugger
                    .read(cx)
                    .explain(&self.document.borrow().path, &text, offset)
            });
        let executor = cx.background_executor().clone();
        cx.background_spawn(async move {
            let mut said = Vec::new();
            if let Some((expression, value)) = value
                && let Ok(value) = value.await
                && let Some(value) = value["result"].as_str()
            {
                said.push(format!("```\n{expression} = {value}\n```"));
            }
            for (_, reply) in asked {
                let Ok(result) = within(reply.receive(), ANSWER, executor.clone()).await else {
                    continue;
                };
                match &result["contents"] {
                    Value::Array(parts) => said.extend(parts.iter().filter_map(marked)),
                    part => said.extend(marked(part)),
                }
            }
            said.retain(|part| !part.trim().is_empty());
            Ok((!said.is_empty()).then(|| Hover {
                contents: HoverContents::Markup(MarkupContent {
                    kind: MarkupKind::Markdown,
                    value: said.join("\n\n---\n\n"),
                }),
                range: None,
            }))
        })
    }
}

impl DefinitionProvider for Provide {
    fn definitions(
        &self,
        rope: &Rope,
        offset: usize,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<Vec<LocationLink>>> {
        let text = self.sync(rope);
        let asked = self.at("definitionProvider", "textDocument/definition", offset);
        let path = self.document.borrow().path.clone();
        let executor = cx.background_executor().clone();
        let found = cx.background_spawn(async move {
            let mut texts = Texts::with(&path, &text);
            for (_, reply) in asked {
                if let Ok(result) = within(reply.receive(), ANSWER, executor.clone()).await {
                    let places = answers::places(&result, &mut texts);
                    if !places.is_empty() {
                        return places;
                    }
                }
            }
            Vec::new()
        });
        cx.spawn(async move |_| {
            Ok(found
                .await
                .into_iter()
                .filter_map(|place| {
                    let Spot { path, line, column } = place.spot;
                    let range = Range::new(Position::new(line - 1, column - 1), place.end);
                    Some(LocationLink {
                        origin_selection_range: None,
                        target_uri: Uri::from_str(&text::uri(&path)).ok()?,
                        target_range: range,
                        target_selection_range: range,
                    })
                })
                .collect())
        })
    }
}

impl CodeActionProvider for Provide {
    fn id(&self) -> SharedString {
        "language".into()
    }

    fn code_actions(
        &self,
        state: Entity<EditorState>,
        selected: std::ops::Range<usize>,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<Vec<CodeAction>>> {
        let text = self.sync(state.read(cx).text());
        let range = lsp_types::Range::new(
            text::position(&text, selected.start),
            text::position(&text, selected.end),
        );
        let path = self.document.borrow().path.clone();
        let diagnostics = self
            .pool
            .read(cx)
            .problems(&path)
            .filter(|problem| {
                let found = problem.range();
                found.start <= range.end && range.start <= found.end
            })
            .map(|problem| problem.raw.clone())
            .collect::<Vec<_>>();
        let asked = self
            .ask("codeActionProvider", "textDocument/codeAction", |uri| {
                json!({
                    "textDocument": { "uri": uri },
                    "range": range,
                    "context": { "diagnostics": diagnostics },
                })
            })
            .into_iter()
            .map(|(link, reply)| (link.texts(), link, reply))
            .collect::<Vec<_>>();
        let executor = cx.background_executor().clone();
        let actions = self.actions.clone();
        cx.spawn(async move |_| {
            let mut kept = Vec::new();
            let mut listed = Vec::new();
            for (texts, link, reply) in asked {
                let result = within(reply.receive(), ANSWER, executor.clone()).await;
                let Ok(Value::Array(found)) = result else {
                    continue;
                };
                for action in found {
                    listed.push(CodeAction {
                        title: action["title"].as_str().unwrap_or_default().to_owned(),
                        data: Some(json!(kept.len())),
                        ..Default::default()
                    });
                    kept.push((link.clone(), texts.clone(), action));
                }
            }
            *actions.borrow_mut() = kept;
            Ok(listed)
        })
    }

    fn perform_code_action(
        &self,
        _: Entity<EditorState>,
        action: CodeAction,
        _: bool,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<()>> {
        let chosen = action
            .data
            .and_then(|at| at.as_u64())
            .and_then(|at| self.actions.borrow().get(at as usize).cloned());
        if let Some((link, texts, action)) = chosen {
            self.view
                .update(cx, |view, cx| view.perform(link, texts, action, cx))
                .ok();
        }
        Task::ready(Ok(()))
    }
}

impl DocumentRangeSemanticTokensProvider for Provide {
    fn legend(&self) -> SemanticTokensLegend {
        let token_types = self
            .document
            .borrow()
            .links
            .iter()
            .find(|link| link.can("semanticTokensProvider"))
            .map(|link| answers::legend(&link.capabilities))
            .unwrap_or_default()
            .into_iter()
            .map(Into::into)
            .collect();
        SemanticTokensLegend {
            token_types,
            token_modifiers: Vec::new(),
        }
    }

    fn semantic_tokens(
        &self,
        _: &Rope,
        _: std::ops::Range<usize>,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<SemanticTokens>> {
        let text = self.document.borrow().text.clone();
        let asked = self
            .ask(
                "semanticTokensProvider",
                "textDocument/semanticTokens/full",
                |uri| json!({ "textDocument": { "uri": uri } }),
            )
            .into_iter()
            .next();
        let executor = cx.background_executor().clone();
        cx.background_spawn(async move {
            let data = match asked {
                Some((_, reply)) => within(reply.receive(), ANSWER, executor)
                    .await
                    .map(|result| answers::tokens(&result, &text))
                    .unwrap_or_default(),
                None => Vec::new(),
            };
            Ok(SemanticTokens {
                result_id: None,
                data,
            })
        })
    }
}

fn length(hint: &InlayHint) -> usize {
    let label = match &hint.label {
        InlayHintLabel::String(label) => label.chars().count(),
        InlayHintLabel::LabelParts(parts) => {
            parts.iter().map(|part| part.value.chars().count()).sum()
        }
    };
    label
        + usize::from(hint.padding_left == Some(true))
        + usize::from(hint.padding_right == Some(true))
}

impl InlayHintProvider for Provide {
    fn inlay_hints(
        &self,
        _: &Rope,
        _: std::ops::Range<usize>,
        _: &mut Window,
        cx: &mut App,
    ) -> Task<Result<Vec<InlayHint>>> {
        let text = self.document.borrow().text.clone();
        if !self.document.borrow().inlay_hints {
            self.ends.borrow_mut().clear();
            return Task::ready(Ok(Vec::new()));
        }
        let range = lsp_types::Range::new(Position::new(0, 0), text::position(&text, text.len()));
        let asked = self.ask(
            "inlayHintProvider",
            "textDocument/inlayHint",
            |uri| json!({ "textDocument": { "uri": uri }, "range": range }),
        );
        let executor = cx.background_executor().clone();
        let ends = self.ends.clone();
        let made = cx.background_spawn(async move {
            let mut hints = Vec::new();
            let mut ends = HashMap::new();
            for (_, reply) in asked {
                let result = within(reply.receive(), ANSWER, executor.clone()).await;
                let Ok(Value::Array(found)) = result else {
                    continue;
                };
                hints.extend(found.into_iter().filter_map(|hint| {
                    let mut hint = serde_json::from_value::<InlayHint>(hint).ok()?;
                    let offset = text::offset(&text, hint.position);
                    hint.position = text::chars_position(&text, offset);
                    if text[offset..]
                        .chars()
                        .next()
                        .is_none_or(|next| next == '\n')
                    {
                        *ends.entry(hint.position.line as usize).or_default() += length(&hint);
                    }
                    Some(hint)
                }));
            }
            (hints, ends)
        });
        cx.spawn(async move |_| {
            let (hints, found) = made.await;
            *ends.borrow_mut() = found;
            Ok(hints)
        })
    }
}
