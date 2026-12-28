use std::cell::Cell;
use std::sync::Arc;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2_28, ICoreWebView2Environment15, ICoreWebView2Find, ICoreWebView2FindOptions,
};
use webview2_com::{
    FindActiveMatchIndexChangedEventHandler, FindMatchCountChangedEventHandler,
    FindStartCompletedHandler,
};
use windows_core::{HSTRING, Interface};
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    CombineRgn, CreateRectRgn, CreateRoundRectRgn, DeleteObject, RGN_DIFF, SetWindowRgn,
};
use windows_sys::Win32::UI::WindowsAndMessaging::GetClientRect;
use wry::{WebView, WebViewExtWindows};

pub const FINDS_WORDS: bool = true;

pub type Tally = Option<(usize, usize)>;

pub struct Finding {
    find: ICoreWebView2Find,
    options: ICoreWebView2FindOptions,
    heard: [i64; 2],
    has_begun: Cell<bool>,
}

fn tally(find: &ICoreWebView2Find) -> windows_core::Result<Tally> {
    let (mut at, mut count) = (0, 0);
    unsafe {
        find.ActiveMatchIndex(&mut at)?;
        find.MatchCount(&mut count)?;
    }
    let known = |number: i32| usize::try_from(number).unwrap_or(0);
    Ok(Some((known(at).saturating_sub(1), known(count))))
}

impl Finding {
    pub fn begin(view: &WebView, told: Arc<dyn Fn(Tally) + Send + Sync>) -> Result<Self, String> {
        let begin = || {
            let mut heard = [0; 2];
            let counted = told.clone();
            unsafe {
                let page = view.webview();
                let options = view
                    .environment()
                    .cast::<ICoreWebView2Environment15>()?
                    .CreateFindOptions()?;
                options.SetSuppressDefaultFindDialog(true)?;
                options.SetShouldHighlightAllMatches(true)?;
                let find = page.cast::<ICoreWebView2_28>()?.Find()?;
                find.add_ActiveMatchIndexChanged(
                    &FindActiveMatchIndexChangedEventHandler::create(Box::new(move |find, _| {
                        if let Some(find) = find {
                            told(tally(&find)?);
                        }
                        Ok(())
                    })),
                    &mut heard[0],
                )?;
                find.add_MatchCountChanged(
                    &FindMatchCountChangedEventHandler::create(Box::new(move |find, _| {
                        if let Some(find) = find {
                            counted(tally(&find)?);
                        }
                        Ok(())
                    })),
                    &mut heard[1],
                )?;
                Ok(Self {
                    find,
                    options,
                    heard,
                    has_begun: Cell::default(),
                })
            }
        };
        begin().map_err(|error: windows_core::Error| error.message())
    }

    pub fn look(&self, _: &WebView, text: &str, case: bool, word: bool) -> Result<(), String> {
        let look = || unsafe {
            if self.has_begun.replace(!text.is_empty()) {
                self.find.Stop()?;
            }
            if text.is_empty() {
                return Ok(());
            }
            self.options.SetFindTerm(&HSTRING::from(text))?;
            self.options.SetIsCaseSensitive(case)?;
            self.options.SetShouldMatchWord(word)?;
            self.find.Start(
                &self.options,
                &FindStartCompletedHandler::create(Box::new(|result| result)),
            )
        };
        look().map_err(|error: windows_core::Error| error.message())
    }

    pub fn step(&self, _: &WebView, back: bool) -> Result<(), String> {
        unsafe {
            if back {
                self.find.FindPrevious()
            } else {
                self.find.FindNext()
            }
        }
        .map_err(|error| error.message())
    }
}

impl Drop for Finding {
    fn drop(&mut self) {
        let [at, count] = self.heard;
        unsafe {
            let _ = self.find.remove_ActiveMatchIndexChanged(at);
            let _ = self.find.remove_MatchCountChanged(count);
            let _ = self.find.Stop();
        }
    }
}

pub fn cut(
    view: &WebView,
    shown: Option<[i32; 4]>,
    hole: Option<([i32; 4], i32)>,
) -> Result<(), String> {
    let window = view.hwnd().0 as HWND;
    unsafe {
        let mut region = std::ptr::null_mut();
        if shown.is_some() || hole.is_some() {
            let [left, top, right, bottom] = shown.unwrap_or_else(|| {
                let mut whole = RECT::default();
                GetClientRect(window, &mut whole);
                [whole.left, whole.top, whole.right, whole.bottom]
            });
            region = CreateRectRgn(left, top, right, bottom);
        }
        if let Some(([left, top, right, bottom], round)) = hole {
            let hole = CreateRoundRectRgn(left, top, right + 1, bottom + 1, round, round);
            CombineRgn(region, region, hole, RGN_DIFF);
            DeleteObject(hole);
        }
        if SetWindowRgn(window, region, 1) == 0 {
            DeleteObject(region);
            return Err("Page not cut out for the find box".to_owned());
        }
    }
    Ok(())
}
