use crate::extensions::Kept;
use crate::mailbox::Mailbox;
use crate::menus::Listed;
use gtk::prelude::ObjectExt;
use serde_json::Value;
use std::cell::RefCell;
use std::io;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;
use wry::{Theme, WebView, WebViewBuilder, WebViewExtUnix};

pub const OFFICE: &str = "office://localhost/";
pub const TAKES_PICTURES: bool = false;
pub const DOCKS_TOOLS: bool = false;
pub const TAKES_EXTENSIONS: bool = false;
pub const TAKES_PLAYWRIGHT: bool = false;
pub const TAKES_INPUT: bool = false;

pub const FINDS_WORDS: bool = false;

pub type Tally = Option<(usize, usize)>;

pub struct Finding {
    told: Arc<dyn Fn(Tally) + Send + Sync>,
    wanted: RefCell<(String, bool)>,
}

impl Finding {
    pub fn begin(_: &WebView, told: Arc<dyn Fn(Tally) + Send + Sync>) -> Result<Self, String> {
        Ok(Self {
            told,
            wanted: RefCell::default(),
        })
    }

    pub fn look(&self, view: &WebView, text: &str, case: bool, _: bool) -> Result<(), String> {
        self.wanted.replace((text.to_owned(), case));
        view.evaluate_script("getSelection().rangeCount && getSelection().collapseToStart()")
            .map_err(|error| error.to_string())?;
        self.step(view, false)
    }

    pub fn step(&self, view: &WebView, back: bool) -> Result<(), String> {
        let (text, case) = &*self.wanted.borrow();
        if text.is_empty() {
            return Ok(());
        }
        let told = self.told.clone();
        view.evaluate_script_with_callback(
            &format!(
                "window.find({}, {case}, {back}, true)",
                Value::from(text.as_str())
            ),
            move |found| told((found != "true").then_some((0, 0))),
        )
        .map_err(|error| error.to_string())
    }
}

pub fn cut(_: &WebView, _: Option<[i32; 4]>, _: Option<([i32; 4], i32)>) -> Result<(), String> {
    Ok(())
}

pub struct Tools;

impl Tools {
    pub fn link(
        _: &WebView,
        _: &WebView,
        _: impl Fn() + 'static,
        _: impl Fn() + 'static,
    ) -> Result<Self, String> {
        Err(io::ErrorKind::Unsupported.to_string())
    }

    pub fn inspect(&self, _: (i32, i32)) {}
}

pub fn on_tools_key(_: &WebView, _: &'static str, _: impl Fn() + 'static) -> Result<(), String> {
    Ok(())
}

pub fn on_menu<T: Clone + 'static>(
    _: &WebView,
    _: impl Fn((i32, i32)) + 'static,
    _: Rc<RefCell<Vec<Listed<T>>>>,
    _: fn(&str) -> Option<(&'static str, String)>,
    _: impl Fn(String, T) + 'static,
) -> Result<(), String> {
    Ok(())
}

pub fn begin() {
    if !gtk::is_initialized_main_thread() {
        gtk::gdk::set_allowed_backends("x11");
        gtk::init().expect("GTK starts on the display Lattice is on");
    }
}

pub fn extensible(builder: WebViewBuilder) -> WebViewBuilder {
    builder
}

pub fn extend(
    _: &WebView,
    _: Kept,
    _: impl Fn(Result<bool, String>) + 'static,
) -> Result<(), String> {
    Err(io::ErrorKind::Unsupported.to_string())
}

pub fn prepared(builder: WebViewBuilder, _: Theme) -> WebViewBuilder {
    builder
}

pub fn driven(builder: WebViewBuilder) -> WebViewBuilder {
    builder
}

pub fn rest(_: &WebView, _: bool) -> wry::Result<()> {
    Ok(())
}

pub fn wake(_: &WebView, _: bool) -> Result<(), String> {
    Ok(())
}

pub fn stop(view: &WebView) -> Result<(), String> {
    view.evaluate_script("window.stop()")
        .map_err(|error| error.to_string())
}

pub fn on_load(view: &WebView, loads: impl Fn(bool) + 'static) -> Result<(), String> {
    view.webview()
        .connect_local("load-changed", false, move |values| {
            match values[1].transform::<i32>().ok()?.get::<i32>().ok()? {
                0 => loads(true),
                3 => loads(false),
                _ => {}
            }
            None
        });
    Ok(())
}

pub fn open_tools(view: &WebView) -> Result<(), String> {
    view.open_devtools();
    Ok(())
}

pub fn run(
    view: &WebView,
    script: &str,
    answers: Mailbox<Result<String, String>>,
) -> Result<(), String> {
    view.evaluate_script_with_callback(script, move |answer| answers.send(Ok(answer)))
        .map_err(|error| error.to_string())
}

pub struct Watch;

impl Watch {
    pub fn start(_: &WebView) -> Result<Self, String> {
        Err("Lattice cannot read the log of a page on Linux".to_owned())
    }

    pub fn go_on(&self, _: &WebView) {}

    pub fn is_busy(&self, _: Instant) -> bool {
        false
    }

    pub fn dragged(&self) -> Option<Value> {
        None
    }

    pub fn told(&self, _: bool) -> String {
        String::new()
    }
}

pub fn perform(
    _: &WebView,
    _: Vec<(&'static str, Value)>,
    _: Mailbox<Result<String, String>>,
) -> Result<(), String> {
    Err("Lattice cannot do this in a page on Linux".to_owned())
}

pub fn zoom(_: &WebView) -> f64 {
    1.
}

pub fn shoot(
    _: &WebView,
    _: Option<[f64; 4]>,
    _: Mailbox<Result<String, String>>,
) -> Result<(), String> {
    Err("Page screenshots unavailable on Linux".to_owned())
}

pub fn target(_: &WebView, _: Mailbox<Result<String, String>>) -> Result<(), String> {
    Err("Playwright cannot use Lattice pages on Linux".to_owned())
}

pub fn picture(_: &WebView) -> io::Result<Vec<u8>> {
    Err(io::ErrorKind::Unsupported.into())
}
