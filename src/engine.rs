mod extensions;
mod finding;
mod sealed;
mod tools;
mod watch;

pub use extensions::extend;
pub use finding::{FINDS_WORDS, Finding, Tally, cut};
pub use sealed::{Seal, forget};
pub use tools::{Tools, on_menu, on_tools_key, perform, run, shoot, target};
pub use watch::Watch;

use crate::{mixer, pictures};
use std::cell::Cell;
use std::io;
use std::rc::Rc;
use webview2_com::{NavigationCompletedEventHandler, NavigationStartingEventHandler};
use wry::{
    MemoryUsageLevel, Theme, WebView, WebViewBuilder, WebViewBuilderExtWindows, WebViewExtWindows,
};

pub const OFFICE: &str = "http://office.localhost/";
pub const PAGES: &str = "http://lattice-page.localhost/";
pub const TAKES_PICTURES: bool = true;
pub const DOCKS_TOOLS: bool = true;
pub const TAKES_EXTENSIONS: bool = true;
pub const TAKES_PLAYWRIGHT: bool = true;
pub const TAKES_INPUT: bool = true;
const DRIVEN: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --autoplay-policy=no-user-gesture-required --remote-debugging-port=0";

pub fn begin() {
    mixer::name_pages();
}

pub fn extensible(builder: WebViewBuilder) -> WebViewBuilder {
    builder.with_browser_extensions_enabled(true)
}

pub fn prepared(builder: WebViewBuilder, theme: Theme) -> WebViewBuilder {
    builder
        .with_theme(theme)
        .with_browser_accelerator_keys(true)
}

pub fn driven(builder: WebViewBuilder) -> WebViewBuilder {
    builder.with_additional_browser_args(DRIVEN)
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

pub fn zoom(view: &WebView) -> f64 {
    let mut zoom = 1.;
    match unsafe { view.controller().ZoomFactor(&mut zoom) } {
        Ok(()) => zoom,
        Err(_) => 1.,
    }
}

pub fn stop(view: &WebView) -> Result<(), String> {
    unsafe { view.webview().Stop() }.map_err(|error| error.to_string())
}

pub fn on_load(view: &WebView, loads: impl Fn(bool) + 'static) -> Result<(), String> {
    let (latest, loads) = (Rc::new(Cell::new(None)), Rc::new(loads));
    let (known, ends) = (latest.clone(), loads.clone());
    let started = NavigationStartingEventHandler::create(Box::new(move |_, event| {
        let Some(event) = event else { return Ok(()) };
        let mut id = 0;
        unsafe { event.NavigationId(&mut id) }?;
        latest.set(Some(id));
        loads(true);
        Ok(())
    }));
    let completed = NavigationCompletedEventHandler::create(Box::new(move |_, event| {
        let Some(event) = event else { return Ok(()) };
        let mut id = 0;
        unsafe { event.NavigationId(&mut id) }?;
        if known.get().is_none_or(|known| known == id) {
            ends(false);
        }
        Ok(())
    }));
    let page = view.webview();
    unsafe {
        page.add_NavigationStarting(&started, &mut 0)
            .and_then(|()| page.add_NavigationCompleted(&completed, &mut 0))
    }
    .map_err(|error| error.to_string())
}

pub fn open_tools(view: &WebView) -> Result<(), String> {
    unsafe { view.webview().OpenDevToolsWindow() }.map_err(|error| error.to_string())
}

pub fn picture(view: &WebView) -> io::Result<Vec<u8>> {
    pictures::window(view.hwnd().0 as isize)
}
