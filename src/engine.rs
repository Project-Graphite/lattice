mod extensions;
mod tools;

pub use extensions::extend;
pub use tools::{Tools, on_inspect, on_tools_key, run, shoot};

use crate::pictures;
use std::io;
use wry::{
    MemoryUsageLevel, Theme, WebView, WebViewBuilder, WebViewBuilderExtWindows, WebViewExtWindows,
};

pub const OFFICE: &str = "http://office.localhost/";
pub const TAKES_PICTURES: bool = true;
pub const DOCKS_TOOLS: bool = true;
pub const TAKES_EXTENSIONS: bool = true;

pub fn begin() {}

pub fn extensible(builder: WebViewBuilder) -> WebViewBuilder {
    builder.with_browser_extensions_enabled(true)
}

pub fn prepared(builder: WebViewBuilder, theme: Theme) -> WebViewBuilder {
    builder
        .with_theme(theme)
        .with_browser_accelerator_keys(true)
}

pub fn rest(view: &WebView, resting: bool) -> wry::Result<()> {
    view.set_memory_usage_level(if resting {
        MemoryUsageLevel::Low
    } else {
        MemoryUsageLevel::Normal
    })
}

pub fn wake(view: &WebView, awake: bool) -> Result<(), String> {
    unsafe { view.controller().SetIsVisible(awake) }.map_err(|error| error.to_string())
}

pub fn stop(view: &WebView) -> Result<(), String> {
    unsafe { view.webview().Stop() }.map_err(|error| error.to_string())
}

pub fn open_tools(view: &WebView) -> Result<(), String> {
    unsafe { view.webview().OpenDevToolsWindow() }.map_err(|error| error.to_string())
}

pub fn picture(view: &WebView) -> io::Result<Vec<u8>> {
    pictures::window(view.hwnd().0 as isize)
}
