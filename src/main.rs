#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod agents;
mod assets;
mod credentials;
mod devsuite;
mod files;
mod git;
mod live;
mod mailbox;
mod remote;
mod settings;
mod strata;
mod terminal;
mod theme;
mod ui;

use gpui_kit::component::TitleBar;
use gpui_kit::*;
use settings::{Settings, State};
use std::path::PathBuf;
use ui::{Hub, Paths, Workspace};
use windows_sys::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    FindWindowW, IsIconic, MB_ICONERROR, MB_OK, MessageBoxW, SW_RESTORE, SetForegroundWindow,
    ShowWindow,
};
use windows_sys::w;

const TITLE: &str = "Lattice";

fn paths() -> Result<Paths, String> {
    let folder = |name: &str| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .ok_or_else(|| format!("Windows did not say where {name} is"))
    };
    let data = match std::env::var_os("LATTICE_DATA") {
        Some(data) => PathBuf::from(data),
        None => folder("LOCALAPPDATA")?.join(TITLE),
    };
    std::fs::create_dir_all(&data).map_err(|error| format!("{}: {error}", data.display()))?;
    Ok(Paths {
        home: folder("USERPROFILE")?,
        settings: data.join("settings.json"),
        state: data.join("state.json"),
        data,
    })
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn is_first() -> bool {
    let own_data = std::env::var("LATTICE_DATA").unwrap_or_default();
    let name = wide(&format!(
        "Local\\Project-Graphite.Lattice{}",
        own_data.replace('\\', "/")
    ));
    unsafe {
        CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        if GetLastError() != ERROR_ALREADY_EXISTS {
            return true;
        }
        let window = FindWindowW(std::ptr::null(), w!("Lattice"));
        if !window.is_null() {
            if IsIconic(window) != 0 {
                ShowWindow(window, SW_RESTORE);
            }
            SetForegroundWindow(window);
        }
        false
    }
}

fn refuse(problem: &str) {
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            wide(problem).as_ptr(),
            w!("Lattice"),
            MB_OK | MB_ICONERROR,
        )
    };
}

fn forget_the_parent_session() {
    let inherited = std::env::vars_os()
        .filter_map(|(name, _)| name.into_string().ok())
        .filter(|name| name == "CLAUDECODE" || name.starts_with("CLAUDE_CODE_"))
        .collect::<Vec<_>>();
    for name in inherited {
        unsafe { std::env::remove_var(name) };
    }
}

fn window_options(state: &State, cx: &App) -> WindowOptions {
    let place = state.window.as_ref().map(|place| {
        (
            Bounds::new(
                point(px(place.x), px(place.y)),
                size(px(place.width), px(place.height)),
            ),
            place.maximized,
        )
    });
    let bounds = match place {
        Some((bounds, maximized))
            if cx
                .displays()
                .iter()
                .any(|display| display.bounds().intersects(&bounds)) =>
        {
            if maximized {
                WindowBounds::Maximized(bounds)
            } else {
                WindowBounds::Windowed(bounds)
            }
        }
        _ => WindowBounds::centered(None, size(px(1_360.), px(860.)), cx),
    };
    let mut options = TitleBar::window_options();
    if let Some(bar) = &mut options.titlebar {
        bar.title = Some(TITLE.into());
    }
    WindowOptions {
        window_bounds: Some(bounds),
        window_min_size: Some(size(px(760.), px(480.))),
        app_id: Some("ProjectGraphite.Lattice".to_owned()),
        ..options
    }
}

fn main() {
    forget_the_parent_session();
    let loaded = paths().and_then(|paths| {
        let settings = settings::load::<Settings>(&paths.settings).map_err(|e| e.to_string())?;
        let state = settings::load::<State>(&paths.state).map_err(|e| e.to_string())?;
        Ok((paths, settings, state))
    });
    let (paths, settings, state) = match loaded {
        Ok(loaded) => loaded,
        Err(problem) => return refuse(&problem),
    };
    if !is_first() {
        return;
    }
    gpui_kit::application()
        .with_assets(assets::AppAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            theme::init(settings.appearance, cx);
            ui::bind_keys(cx);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            gpui_kit::open_window(window_options(&state, cx), cx, move |window, cx| {
                let hub = cx.new(|cx| Hub::new(paths, settings, state, cx));
                cx.new(|cx| Workspace::new(hub, window, cx))
            })
            .detach_and_log_err(cx);
        });
}
