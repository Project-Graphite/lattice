use crate::mailbox::Mailbox;
use crate::menus::Listed;
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_COMMAND, COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SEPARATOR,
    COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SUBMENU, COREWEBVIEW2_KEY_EVENT_KIND,
    COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN, ICoreWebView2, ICoreWebView2_11,
    ICoreWebView2ContextMenuItemCollection, ICoreWebView2ContextMenuRequestedEventArgs,
    ICoreWebView2DevToolsProtocolEventReceivedEventArgs2,
    ICoreWebView2DevToolsProtocolEventReceiver, ICoreWebView2Environment9,
};
use webview2_com::{
    AcceleratorKeyPressedEventHandler, CallDevToolsProtocolMethodCompletedHandler,
    ContextMenuRequestedEventHandler, CustomItemSelectedEventHandler,
    DevToolsProtocolEventReceivedEventHandler, take_pwstr,
};
use windows_core::{HSTRING, Interface, PWSTR};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_F12, VK_SHIFT};
use wry::{WebView, WebViewExtWindows};

const PAGE: &str = "devtools://devtools/bundled/devtools_app.html?ws=lattice&panel=elements";
const SAYS: &str = "latticeSay";
const UNDONE_BY: [(&str, &str, &str); 7] = [
    (
        "Target.setAutoAttach",
        "Target.setAutoAttach",
        r#"{"autoAttach":false,"waitForDebuggerOnStart":false,"flatten":true}"#,
    ),
    (
        "Emulation.setDeviceMetricsOverride",
        "Emulation.clearDeviceMetricsOverride",
        "{}",
    ),
    (
        "Emulation.setGeolocationOverride",
        "Emulation.clearGeolocationOverride",
        "{}",
    ),
    (
        "Emulation.setIdleOverride",
        "Emulation.clearIdleOverride",
        "{}",
    ),
    (
        "Emulation.setEmulatedMedia",
        "Emulation.setEmulatedMedia",
        r#"{"media":"","features":[]}"#,
    ),
    (
        "Emulation.setCPUThrottlingRate",
        "Emulation.setCPUThrottlingRate",
        r#"{"rate":1}"#,
    ),
    (
        "Emulation.setTouchEmulationEnabled",
        "Emulation.setTouchEmulationEnabled",
        r#"{"enabled":false}"#,
    ),
];

type Answered = Result<String, String>;

struct Link {
    page: ICoreWebView2,
    tools: ICoreWebView2,
    receivers: RefCell<Vec<(ICoreWebView2DevToolsProtocolEventReceiver, i64)>>,
    called: RefCell<BTreeSet<String>>,
    has_document: Cell<bool>,
    wanted: Cell<Option<(i32, i32)>>,
    ready: Box<dyn Fn()>,
    focused: Box<dyn Fn()>,
}

pub struct Tools(Rc<Link>);

pub(super) fn said(
    read: impl FnOnce(*mut PWSTR) -> windows_core::Result<()>,
) -> windows_core::Result<String> {
    let mut text = PWSTR::null();
    read(&mut text)?;
    Ok(take_pwstr(text))
}

pub(super) fn call(
    view: &ICoreWebView2,
    session: &str,
    method: &str,
    params: &str,
    done: impl FnOnce(Answered) + 'static,
) -> windows_core::Result<()> {
    let answered = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(
        move |result: windows_core::Result<()>, answer: String| {
            done(match result {
                Ok(()) => Ok(answer),
                Err(error) if answer.is_empty() => Err(error.message()),
                Err(_) => Err(answer),
            });
            Ok(())
        },
    ));
    let (method, params) = (HSTRING::from(method), HSTRING::from(params));
    unsafe {
        if session.is_empty() {
            view.CallDevToolsProtocolMethod(&method, &params, &answered)
        } else {
            view.cast::<ICoreWebView2_11>()?
                .CallDevToolsProtocolMethodForSession(
                    &HSTRING::from(session),
                    &method,
                    &params,
                    &answered,
                )
        }
    }
}

pub(super) fn hear(
    view: &ICoreWebView2,
    event: &str,
    mut heard: impl FnMut(&str, String) + 'static,
) -> windows_core::Result<(ICoreWebView2DevToolsProtocolEventReceiver, i64)> {
    let mut token = 0;
    unsafe {
        let receiver = view.GetDevToolsProtocolEventReceiver(&HSTRING::from(event))?;
        receiver.add_DevToolsProtocolEventReceived(
            &DevToolsProtocolEventReceivedEventHandler::create(Box::new(move |_, event| {
                if let Some(event) = event {
                    let params = said(|text| event.ParameterObjectAsJson(text))?;
                    let session = match event
                        .cast::<ICoreWebView2DevToolsProtocolEventReceivedEventArgs2>()
                    {
                        Ok(event) => said(|text| event.SessionId(text))?,
                        Err(_) => String::new(),
                    };
                    heard(&session, params);
                }
                Ok(())
            })),
            &mut token,
        )?;
        Ok((receiver, token))
    }
}

fn message(session: &str, rest: &str) -> String {
    if session.is_empty() {
        format!("{{{rest}}}")
    } else {
        format!(r#"{{{rest},"sessionId":{}}}"#, json!(session))
    }
}

fn answer(id: &Value, session: &str, answered: &Answered) -> String {
    let rest = match answered {
        Ok(result) if result.is_empty() => format!(r#""id":{id},"result":{{}}"#),
        Ok(result) => format!(r#""id":{id},"result":{result}"#),
        Err(problem) => {
            let problem = serde_json::from_str::<Value>(problem)
                .ok()
                .filter(|problem| problem["message"].is_string())
                .unwrap_or_else(|| json!({"code": -32000, "message": problem}));
            format!(r#""id":{id},"error":{problem}"#)
        }
    };
    message(session, &rest)
}

fn endings(called: &BTreeSet<String>) -> Vec<(String, &'static str)> {
    let undone = UNDONE_BY
        .iter()
        .filter(|(done, ..)| called.contains(*done))
        .map(|(_, undoes, params)| ((*undoes).to_owned(), *params));
    let turned_off = called
        .iter()
        .filter_map(|method| method.strip_suffix(".enable"))
        .map(|domain| (format!("{domain}.disable"), "{}"));
    undone.chain(turned_off).collect()
}

impl Link {
    fn tell(&self, message: &str) {
        let script = HSTRING::from(format!("latticeHear({})", json!(message)));
        if let Err(error) = unsafe { self.tools.ExecuteScript(&script, None) } {
            eprintln!("Developer tools not notified: {error}");
        }
    }

    fn told(self: &Rc<Self>, asked: &str) {
        let Ok(asked) = serde_json::from_str::<Value>(asked) else {
            return;
        };
        if let Some(events) = asked["events"].as_array() {
            self.follow(events.iter().filter_map(Value::as_str));
            (self.ready)();
        } else if asked["focus"] == true {
            (self.focused)();
        } else if let Some(method) = asked["method"].as_str() {
            self.pass_on(method, &asked);
        }
    }

    fn follow<'a>(self: &Rc<Self>, events: impl Iterator<Item = &'a str>) {
        for event in events {
            let (link, name) = (Rc::downgrade(self), event.to_owned());
            let receiver = hear(&self.page, event, move |session, params| {
                if let Some(link) = link.upgrade() {
                    let rest = format!(r#""method":"{name}","params":{params}"#);
                    link.tell(&message(session, &rest));
                }
            });
            match receiver {
                Ok(receiver) => self.receivers.borrow_mut().push(receiver),
                Err(error) => eprintln!("{event} is not followed: {error}"),
            }
        }
    }

    fn pass_on(self: &Rc<Self>, method: &str, asked: &Value) {
        let session = asked["sessionId"].as_str().unwrap_or_default().to_owned();
        if session.is_empty() {
            self.called.borrow_mut().insert(method.to_owned());
        }
        let params = match &asked["params"] {
            Value::Null => "{}".to_owned(),
            params => params.to_string(),
        };
        let (link, id, of) = (Rc::downgrade(self), asked["id"].clone(), session.clone());
        let is_document = method == "DOM.getDocument" && session.is_empty();
        let called = call(&self.page, &session, method, &params, move |answered| {
            if let Some(link) = link.upgrade() {
                link.tell(&answer(&id, &of, &answered));
                if is_document {
                    link.has_document.set(true);
                    link.show_wanted();
                }
            }
        });
        if let Err(error) = called {
            self.tell(&answer(&asked["id"], &session, &Err(error.message())));
        }
    }

    fn show_wanted(self: &Rc<Self>) {
        if !self.has_document.get() {
            return;
        }
        let Some((x, y)) = self.wanted.take() else {
            return;
        };
        let found =
            format!("document.elementFromPoint({x} / devicePixelRatio, {y} / devicePixelRatio)");
        let link = Rc::downgrade(self);
        ask(
            &self.page,
            "Runtime.evaluate",
            &json!({ "expression": found }),
            move |found| {
                let Some(link) = link.upgrade() else { return };
                let shown = Rc::downgrade(&link);
                ask(
                    &link.page,
                    "DOM.describeNode",
                    &json!({ "objectId": found["result"]["objectId"] }),
                    move |found| {
                        if let Some(link) = shown.upgrade() {
                            link.tell(
                                &json!({
                                    "method": "Overlay.inspectNodeRequested",
                                    "params": { "backendNodeId": found["node"]["backendNodeId"] },
                                })
                                .to_string(),
                            );
                        }
                    },
                );
            },
        );
    }
}

fn ask(view: &ICoreWebView2, method: &str, params: &Value, done: impl FnOnce(Value) + 'static) {
    let asked = call(view, "", method, &params.to_string(), |answered| {
        if let Some(found) = answered
            .ok()
            .and_then(|found| serde_json::from_str(&found).ok())
        {
            done(found);
        }
    });
    if let Err(error) = asked {
        eprintln!("{method} was not asked: {error}");
    }
}

fn request(
    view: &WebView,
    method: &str,
    params: &Value,
    answers: Mailbox<Answered>,
    find: fn(&Value) -> Answered,
) -> Result<(), String> {
    call(
        &view.webview(),
        "",
        method,
        &params.to_string(),
        move |answered| {
            answers.send(answered.and_then(|answered| {
                let answered = serde_json::from_str::<Value>(&answered);
                find(&answered.map_err(|error| error.to_string())?)
            }));
        },
    )
    .map_err(|error| error.message())
}

pub fn run(view: &WebView, script: &str, answers: Mailbox<Answered>) -> Result<(), String> {
    let asked = json!({ "expression": script, "returnByValue": true, "userGesture": true, "awaitPromise": true });
    request(view, "Runtime.evaluate", &asked, answers, |found| {
        let problem = &found["exceptionDetails"];
        match problem["exception"]["description"].as_str() {
            Some(problem) => Err(problem.to_owned()),
            None if !problem.is_null() => Err(problem["exception"]["value"].to_string()),
            None => Ok(found["result"]["value"].to_string()),
        }
    })
}

pub fn shoot(
    view: &WebView,
    part: Option<[f64; 4]>,
    answers: Mailbox<Answered>,
) -> Result<(), String> {
    let mut asked = json!({ "format": "jpeg", "quality": 80 });
    if let Some([x, y, width, height]) = part {
        asked["captureBeyondViewport"] = true.into();
        asked["clip"] = json!({ "x": x, "y": y, "width": width, "height": height, "scale": 1 });
    }
    request(view, "Page.captureScreenshot", &asked, answers, |found| {
        Ok(found["data"].to_string())
    })
}

pub fn perform(
    view: &WebView,
    mut calls: Vec<(&'static str, Value)>,
    answers: Mailbox<Answered>,
) -> Result<(), String> {
    let last = calls.pop();
    for (method, params) in calls {
        ask(&view.webview(), method, &params, |_| ());
    }
    let (method, params) = last.ok_or("Nothing to do")?;
    request(view, method, &params, answers, |_| Ok("null".to_owned()))
}

pub fn target(view: &WebView, answers: Mailbox<Answered>) -> Result<(), String> {
    request(view, "Target.getTargetInfo", &json!({}), answers, |found| {
        Ok(found["targetInfo"]["targetId"].to_string())
    })
}

impl Tools {
    pub fn link(
        page: &WebView,
        tools: &WebView,
        ready: impl Fn() + 'static,
        focused: impl Fn() + 'static,
    ) -> Result<Self, String> {
        let link = Rc::new(Link {
            page: page.webview(),
            tools: tools.webview(),
            receivers: RefCell::default(),
            called: RefCell::default(),
            has_document: Cell::new(false),
            wanted: Cell::new(None),
            ready: Box::new(ready),
            focused: Box::new(focused),
        });
        let says = Rc::downgrade(&link);
        let start = || {
            hear(&link.tools, "Runtime.bindingCalled", move |_, called| {
                if let Some(link) = says.upgrade()
                    && let Ok(called) = serde_json::from_str::<Value>(&called)
                    && called["name"] == SAYS
                    && let Some(asked) = called["payload"].as_str()
                {
                    link.told(asked);
                }
            })?;
            let script = json!({ "source": include_str!("tools.js") }).to_string();
            let binding = json!({ "name": SAYS }).to_string();
            for (method, params) in [
                ("Runtime.enable", "{}"),
                ("Page.enable", "{}"),
                ("Runtime.addBinding", &binding),
            ] {
                call(&link.tools, "", method, params, |_| ())?;
            }
            let tools = link.tools.clone();
            let method = "Page.addScriptToEvaluateOnNewDocument";
            call(&link.tools, "", method, &script, move |_| {
                if let Err(error) = unsafe { tools.Navigate(&HSTRING::from(PAGE)) } {
                    eprintln!("The developer tools did not load: {error}");
                }
            })
        };
        start().map_err(|error: windows_core::Error| error.to_string())?;
        Ok(Self(link))
    }

    pub fn inspect(&self, at: (i32, i32)) {
        self.0.wanted.set(Some(at));
        self.0.show_wanted();
    }
}

impl Drop for Tools {
    fn drop(&mut self) {
        for (receiver, token) in self.0.receivers.take() {
            let _ = unsafe { receiver.remove_DevToolsProtocolEventReceived(token) };
        }
        for (method, params) in endings(&self.0.called.take()) {
            let _ = call(&self.0.page, "", &method, params, |_| ());
        }
    }
}

pub fn on_tools_key(
    view: &WebView,
    letters: &'static str,
    pressed: impl Fn() + 'static,
) -> Result<(), String> {
    let handler = AcceleratorKeyPressedEventHandler::create(Box::new(move |_, event| {
        let Some(event) = event else { return Ok(()) };
        let (mut kind, mut key) = (COREWEBVIEW2_KEY_EVENT_KIND::default(), 0);
        unsafe {
            event.KeyEventKind(&mut kind)?;
            event.VirtualKey(&mut key)?;
            let held = |key: u16| GetKeyState(key.into()) < 0;
            let is_letter =
                char::from_u32(key).is_some_and(|key| letters.contains(key)) && held(VK_SHIFT);
            let is_asked = key == u32::from(VK_F12) && !held(VK_CONTROL) && !held(VK_SHIFT)
                || is_letter && held(VK_CONTROL);
            if kind == COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN && is_asked {
                event.SetHandled(true)?;
                pressed();
            }
        }
        Ok(())
    }));
    unsafe {
        view.controller()
            .add_AcceleratorKeyPressed(&handler, &mut 0)
    }
    .map_err(|error| error.to_string())
}

fn opens_in_a_tab(link: &str, page: &str) -> bool {
    let link = link.to_lowercase();
    link.starts_with("http://")
        || link.starts_with("https://")
        || link.starts_with("file://") && page.starts_with("file://")
}

fn link_in(
    menu: &ICoreWebView2ContextMenuRequestedEventArgs,
) -> windows_core::Result<Option<String>> {
    unsafe {
        let target = menu.ContextMenuTarget()?;
        let mut has_link = Default::default();
        target.HasLinkUri(&mut has_link)?;
        if !has_link.as_bool() {
            return Ok(None);
        }
        let link = said(|link| target.LinkUri(link))?;
        let page = said(|page| target.PageUri(page))?;
        Ok(opens_in_a_tab(&link, &page).then_some(link))
    }
}

fn words_in(
    menu: &ICoreWebView2ContextMenuRequestedEventArgs,
) -> windows_core::Result<Option<String>> {
    unsafe {
        let target = menu.ContextMenuTarget()?;
        let mut has_words = Default::default();
        target.HasSelection(&mut has_words)?;
        match has_words.as_bool() {
            true => said(|words| target.SelectionText(words)).map(Some),
            false => Ok(None),
        }
    }
}

fn list<T: Clone + 'static>(
    environment: &ICoreWebView2Environment9,
    items: &ICoreWebView2ContextMenuItemCollection,
    from: u32,
    offers: &[Listed<T>],
    link: &str,
    picked: &Rc<impl Fn(String, T) + 'static>,
) -> windows_core::Result<()> {
    for (at, offer) in (from..).zip(offers) {
        let (label, kind) = match offer {
            Listed::Item(label, _) => (
                label.replace('&', "&&"),
                COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_COMMAND,
            ),
            Listed::Under(label, _) => (
                label.replace('&', "&&"),
                COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SUBMENU,
            ),
            Listed::Line => (String::new(), COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_SEPARATOR),
        };
        unsafe {
            let item = environment.CreateContextMenuItem(&HSTRING::from(label), None, kind)?;
            match offer {
                Listed::Item(_, does) => {
                    let (picked, link, does) = (picked.clone(), link.to_owned(), does.clone());
                    item.add_CustomItemSelected(
                        &CustomItemSelectedEventHandler::create(Box::new(move |_, _| {
                            picked(link.clone(), does.clone());
                            Ok(())
                        })),
                        &mut 0,
                    )?;
                }
                Listed::Under(_, within) => {
                    list(environment, &item.Children()?, 0, within, link, picked)?;
                }
                Listed::Line => {}
            }
            items.InsertValueAtIndex(at, &item)?;
        }
    }
    Ok(())
}

pub fn on_menu<T: Clone + 'static>(
    view: &WebView,
    asked: impl Fn((i32, i32)) + 'static,
    offers: Rc<RefCell<Vec<Listed<T>>>>,
    sought: fn(&str) -> Option<(&'static str, String)>,
    picked: impl Fn(String, T) + 'static,
) -> Result<(), String> {
    let environment = view.environment();
    let asked = Rc::new(asked);
    let picked = Rc::new(picked);
    let handler = ContextMenuRequestedEventHandler::create(Box::new(move |_, menu| {
        let Some(menu) = menu else { return Ok(()) };
        unsafe {
            let items = menu.MenuItems()?;
            let mut count = 0;
            items.Count(&mut count)?;
            let mut in_a_window = None;
            for at in 0..count {
                let item = items.GetValueAtIndex(at)?;
                let name = said(|name| item.Name(name))?;
                if name == "openLinkInNewWindow" {
                    in_a_window = Some(at);
                }
                if name != "inspectElement" {
                    continue;
                }
                let mut place = Default::default();
                menu.Location(&mut place)?;
                let ours = environment
                    .cast::<ICoreWebView2Environment9>()?
                    .CreateContextMenuItem(
                        &HSTRING::from(said(|label| item.Label(label))?),
                        None,
                        COREWEBVIEW2_CONTEXT_MENU_ITEM_KIND_COMMAND,
                    )?;
                let asked = asked.clone();
                ours.add_CustomItemSelected(
                    &CustomItemSelectedEventHandler::create(Box::new(move |_, _| {
                        asked((place.x, place.y));
                        Ok(())
                    })),
                    &mut 0,
                )?;
                items.RemoveValueAtIndex(at)?;
                items.InsertValueAtIndex(at, &ours)?;
            }
            if let Some(link) = link_in(&menu)? {
                if let Some(at) = in_a_window {
                    items.RemoveValueAtIndex(at)?;
                }
                let environment = environment.cast::<ICoreWebView2Environment9>()?;
                let from = in_a_window.unwrap_or_default();
                list(&environment, &items, from, &offers.borrow(), &link, &picked)?;
            } else if let Some((label, url)) = words_in(&menu)?.and_then(|words| sought(&words))
                && let Some(Listed::Item(_, does)) = offers.borrow().first()
            {
                let environment = environment.cast::<ICoreWebView2Environment9>()?;
                let offers = [Listed::Item(label.to_owned(), does.clone()), Listed::Line];
                list(&environment, &items, 0, &offers, &url, &picked)?;
            }
        }
        Ok(())
    }));
    unsafe {
        view.webview()
            .cast::<ICoreWebView2_11>()
            .and_then(|page| page.add_ContextMenuRequested(&handler, &mut 0))
    }
    .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn answers_go_back_to_the_session_that_asked() {
        let id = json!(7);
        assert_eq!(
            answer(&id, "", &Ok(String::new())),
            r#"{"id":7,"result":{}}"#
        );
        assert_eq!(
            answer(&id, "frame", &Ok(r#"{"root":1}"#.to_owned())),
            r#"{"id":7,"result":{"root":1},"sessionId":"frame"}"#
        );
        for (problem, code) in [
            (r#"{"code":-32601,"message":"no such method"}"#, -32601),
            ("Class not registered", -32000),
        ] {
            let told = answer(&id, "", &Err(problem.to_owned()));
            let told = serde_json::from_str::<Value>(&told).unwrap();
            assert_eq!(told["error"]["code"], code);
        }
    }

    #[test]
    fn closing_the_tools_undoes_what_they_did_to_the_page() {
        let called = [
            "CSS.enable",
            "DOM.getDocument",
            "Debugger.enable",
            "Emulation.setCPUThrottlingRate",
        ];
        let ended = endings(&called.map(str::to_owned).into());
        let ended = ended.iter().map(|(method, _)| method.as_str());
        assert_eq!(
            ended.collect::<Vec<_>>(),
            [
                "Emulation.setCPUThrottlingRate",
                "CSS.disable",
                "Debugger.disable"
            ]
        );
    }
}
