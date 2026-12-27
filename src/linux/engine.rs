use crate::extensions::Kept;
use crate::mailbox::Mailbox;
use std::io;
use wry::{Theme, WebView, WebViewBuilder};

pub const OFFICE: &str = "office://localhost/";
pub const TAKES_PICTURES: bool = false;
pub const DOCKS_TOOLS: bool = false;
pub const TAKES_EXTENSIONS: bool = false;
pub const TAKES_PLAYWRIGHT: bool = false;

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

pub fn on_inspect(_: &WebView, _: impl Fn((i32, i32)) + 'static) -> Result<(), String> {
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

pub fn shoot(_: &WebView, _: Mailbox<Result<String, String>>) -> Result<(), String> {
    Err("Lattice cannot take pictures of a page on Linux".to_owned())
}

pub fn target(_: &WebView, _: Mailbox<Result<String, String>>) -> Result<(), String> {
    Err("Playwright cannot use the pages of Lattice on Linux".to_owned())
}

pub fn picture(_: &WebView) -> io::Result<Vec<u8>> {
    Err(io::ErrorKind::Unsupported.into())
}
