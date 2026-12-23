use std::io;
use wry::{Theme, WebView, WebViewBuilder};

pub const OFFICE: &str = "office://localhost/";
pub const TAKES_PICTURES: bool = false;

pub fn begin() {
    if !gtk::is_initialized_main_thread() {
        gtk::gdk::set_allowed_backends("x11");
        gtk::init().expect("GTK starts on the display Lattice is on");
    }
}

pub fn prepared(builder: WebViewBuilder, _: Theme) -> WebViewBuilder {
    builder
}

pub fn rest(_: &WebView, _: bool) -> wry::Result<()> {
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

pub fn picture(_: &WebView) -> io::Result<Vec<u8>> {
    Err(io::ErrorKind::Unsupported.into())
}
