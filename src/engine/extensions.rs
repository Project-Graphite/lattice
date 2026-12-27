use super::tools::said;
use crate::extensions::Kept;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2_13, ICoreWebView2BrowserExtension, ICoreWebView2Profile7,
};
use webview2_com::{
    BrowserExtensionEnableCompletedHandler, ProfileAddBrowserExtensionCompletedHandler,
    ProfileGetBrowserExtensionsCompletedHandler,
};
use windows_core::{BOOL, HSTRING, Interface};
use wry::{WebView, WebViewExtWindows};

struct Waiting {
    left: Cell<usize>,
    has_added: Cell<bool>,
    problem: RefCell<Option<String>>,
    done: Box<dyn Fn(Result<bool, String>)>,
}

impl Waiting {
    fn finish(&self, problem: Option<String>) {
        if problem.is_some() {
            self.problem.replace(problem);
        }
        self.left.set(self.left.get() - 1);
        if self.left.get() == 0 {
            (self.done)(match self.problem.take() {
                Some(problem) => Err(problem),
                None => Ok(self.has_added.get()),
            });
        }
    }
}

fn enable(extension: &ICoreWebView2BrowserExtension, on: bool, waiting: &Rc<Waiting>) {
    waiting.left.set(waiting.left.get() + 1);
    let enabled = waiting.clone();
    let handler = BrowserExtensionEnableCompletedHandler::create(Box::new(move |result| {
        enabled.has_added.set(enabled.has_added.get() || on);
        enabled.finish(result.err().map(|error| error.message()));
        Ok(())
    }));
    if let Err(error) = unsafe { extension.Enable(on, &handler) } {
        waiting.finish(Some(error.message()));
    }
}

fn change(
    profile: &ICoreWebView2Profile7,
    there: &BTreeMap<String, ICoreWebView2BrowserExtension>,
    kept: &Kept,
    waiting: &Rc<Waiting>,
) -> windows_core::Result<()> {
    for extension in kept.off.iter().filter_map(|id| there.get(id)) {
        enable(extension, false, waiting);
    }
    for extension in &kept.on {
        if let Some(known) = there.get(&extension.id)
            && !kept.fresh.contains(&extension.id)
        {
            let mut is_on = BOOL::default();
            unsafe { known.IsEnabled(&mut is_on)? };
            if !is_on.as_bool() {
                enable(known, true, waiting);
            }
            continue;
        }
        waiting.left.set(waiting.left.get() + 1);
        let (added, name) = (waiting.clone(), extension.name.clone());
        let handler = ProfileAddBrowserExtensionCompletedHandler::create(Box::new(
            move |result, extension| {
                added.has_added.set(true);
                if let Some(extension) = extension {
                    enable(&extension, true, &added);
                }
                added.finish(
                    result
                        .err()
                        .map(|error| format!("{name}: {}", error.message())),
                );
                Ok(())
            },
        ));
        let folder = HSTRING::from(extension.folder.as_path());
        if let Err(error) = unsafe { profile.AddBrowserExtension(&folder, &handler) } {
            waiting.finish(Some(error.message()));
        }
    }
    Ok(())
}

pub fn extend(
    view: &WebView,
    kept: Kept,
    done: impl Fn(Result<bool, String>) + 'static,
) -> Result<(), String> {
    let start = || {
        let profile = unsafe { view.webview().cast::<ICoreWebView2_13>()?.Profile()? }
            .cast::<ICoreWebView2Profile7>()?;
        let changed = profile.clone();
        let waiting = Rc::new(Waiting {
            left: Cell::new(1),
            has_added: Cell::new(false),
            problem: RefCell::default(),
            done: Box::new(done),
        });
        let handler = ProfileGetBrowserExtensionsCompletedHandler::create(Box::new(
            move |result: windows_core::Result<()>, list| {
                let mut there = BTreeMap::new();
                if let Some(list) = list {
                    let mut count = 0;
                    unsafe {
                        list.Count(&mut count)?;
                        for at in 0..count {
                            let extension = list.GetValueAtIndex(at)?;
                            there.insert(said(|id| extension.Id(id))?, extension);
                        }
                    }
                }
                let result = result.and_then(|()| change(&changed, &there, &kept, &waiting));
                waiting.finish(result.err().map(|error| error.message()));
                Ok(())
            },
        ));
        unsafe { profile.GetBrowserExtensions(&handler) }
    };
    start().map_err(|error: windows_core::Error| error.message())
}
