use super::tools::said;
use crate::pages::Heard;
use std::rc::Rc;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_KEY_EVENT_KIND, COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN,
    COREWEBVIEW2_KEY_EVENT_KIND_KEY_UP, COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN,
    ICoreWebView2_5, ICoreWebView2_10, ICoreWebView2_13, ICoreWebView2_18, ICoreWebView2Profile8,
    ICoreWebView2Settings,
};
use webview2_com::{
    AcceleratorKeyPressedEventHandler, BasicAuthenticationRequestedEventHandler,
    ClientCertificateRequestedEventHandler, FocusChangedEventHandler,
    LaunchingExternalUriSchemeEventHandler, NavigationStartingEventHandler,
    NewWindowRequestedEventHandler,
};
use windows_core::Interface;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, MAPVK_VK_TO_CHAR, MapVirtualKeyW, VK_CONTROL, VK_DOWN, VK_LEFT, VK_MENU, VK_NEXT,
    VK_PRIOR, VK_RIGHT, VK_RMENU, VK_SHIFT, VK_TAB, VK_UP,
};
use wry::{WebView, WebViewBuilder, WebViewBuilderExtWindows, WebViewExtWindows};

pub struct Seal {
    own: String,
    heard: Rc<dyn Fn(Heard) -> bool>,
}

fn key_name(key: u32) -> String {
    let named = [
        (VK_TAB, "tab"),
        (VK_PRIOR, "pageup"),
        (VK_NEXT, "pagedown"),
        (VK_LEFT, "arrowleft"),
        (VK_RIGHT, "arrowright"),
        (VK_UP, "arrowup"),
        (VK_DOWN, "arrowdown"),
    ];
    match named.iter().find(|(known, _)| u32::from(*known) == key) {
        Some((_, name)) => (*name).to_owned(),
        None => char::from_u32(unsafe { MapVirtualKeyW(key, MAPVK_VK_TO_CHAR) })
            .map(|key| key.to_lowercase().collect())
            .unwrap_or_default(),
    }
}

pub fn forget(view: &WebView) -> Result<(), String> {
    let forget = || unsafe {
        let page = view.webview().cast::<ICoreWebView2_13>()?;
        page.Profile()?.cast::<ICoreWebView2Profile8>()?.Delete()
    };
    forget().map_err(|error: windows_core::Error| error.message())
}

impl Seal {
    pub fn new(own: String, heard: impl Fn(Heard) -> bool + 'static) -> Self {
        Self {
            own,
            heard: Rc::new(heard),
        }
    }

    pub fn prepare<'a>(&self, builder: WebViewBuilder<'a>, name: String) -> WebViewBuilder<'a> {
        builder.with_profile_name(name)
    }

    pub fn shut(self, view: &WebView) -> Result<(), String> {
        self.shut_in(view).map_err(|error| error.message())
    }

    fn shut_in(self, view: &WebView) -> windows_core::Result<()> {
        let (page, controller) = (view.webview(), view.controller());
        let [links, windows, focus, keys] = std::array::from_fn(|_| self.heard.clone());
        let own = self.own;
        let moves = NavigationStartingEventHandler::create(Box::new(move |_, event| {
            let Some(event) = event else { return Ok(()) };
            let mut by_hand = Default::default();
            unsafe {
                event.SetCancel(true)?;
                let url = said(|url| event.Uri(url))?;
                event.IsUserInitiated(&mut by_hand)?;
                if url.split('#').next() == Some(&own) {
                    event.SetCancel(false)?;
                } else if by_hand.as_bool() {
                    links(Heard::Link(url));
                }
            }
            Ok(())
        }));
        let opens = NewWindowRequestedEventHandler::create(Box::new(move |_, event| {
            let Some(event) = event else { return Ok(()) };
            let mut by_hand = Default::default();
            unsafe {
                event.SetHandled(true)?;
                event.IsUserInitiated(&mut by_hand)?;
                if by_hand.as_bool() {
                    windows(Heard::Link(said(|url| event.Uri(url))?));
                }
            }
            Ok(())
        }));
        let focused = FocusChangedEventHandler::create(Box::new(move |_, _| {
            focus(Heard::Focus);
            Ok(())
        }));
        let pressed = AcceleratorKeyPressedEventHandler::create(Box::new(move |_, event| {
            let Some(event) = event else { return Ok(()) };
            let (mut kind, mut key) = (COREWEBVIEW2_KEY_EVENT_KIND::default(), 0);
            unsafe {
                event.KeyEventKind(&mut kind)?;
                event.VirtualKey(&mut key)?;
            }
            let held = |key: u16| unsafe { GetKeyState(key.into()) } < 0;
            let is_down = kind == COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
                || kind == COREWEBVIEW2_KEY_EVENT_KIND_SYSTEM_KEY_DOWN;
            if kind == COREWEBVIEW2_KEY_EVENT_KIND_KEY_UP && key == u32::from(VK_CONTROL) {
                keys(Heard::Release);
            } else if is_down
                && held(VK_CONTROL)
                && !held(VK_RMENU)
                && keys(Heard::Press {
                    key: key_name(key),
                    shift: held(VK_SHIFT),
                    alt: held(VK_MENU),
                })
            {
                unsafe { event.SetHandled(true) }?;
            }
            Ok(())
        }));
        let programs = LaunchingExternalUriSchemeEventHandler::create(Box::new(|_, event| {
            event.map_or(Ok(()), |event| unsafe { event.SetCancel(true) })
        }));
        let sign_ins = BasicAuthenticationRequestedEventHandler::create(Box::new(|_, event| {
            event.map_or(Ok(()), |event| unsafe { event.SetCancel(true) })
        }));
        let certificates = ClientCertificateRequestedEventHandler::create(Box::new(|_, event| {
            event.map_or(Ok(()), |event| unsafe { event.SetCancel(true) })
        }));
        unsafe {
            let settings: ICoreWebView2Settings = page.Settings()?;
            settings.SetIsWebMessageEnabled(false)?;
            settings.SetAreHostObjectsAllowed(false)?;
            page.add_NavigationStarting(&moves, &mut 0)?;
            page.add_NewWindowRequested(&opens, &mut 0)?;
            controller.add_GotFocus(&focused, &mut 0)?;
            controller.add_AcceleratorKeyPressed(&pressed, &mut 0)?;
            page.cast::<ICoreWebView2_18>()?
                .add_LaunchingExternalUriScheme(&programs, &mut 0)?;
            page.cast::<ICoreWebView2_10>()?
                .add_BasicAuthenticationRequested(&sign_ins, &mut 0)?;
            page.cast::<ICoreWebView2_5>()?
                .add_ClientCertificateRequested(&certificates, &mut 0)
        }
    }
}
