#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod agents;
mod alerts;
mod ask;
mod assets;
mod autostart;
mod away;
mod beacon;
mod browsers;
mod council;
mod credentials;
mod custom;
mod devsuite;
mod docks;
mod features;
mod files;
mod finder;
mod frame;
mod git;
mod groups;
mod live;
mod local_history;
mod log_text;
mod lsp;
mod mailbox;
mod mods;
mod office;
mod panes;
mod pictures;
mod remote;
mod risk;
mod search;
mod settings;
mod shortcut;
mod strata;
mod terminal;
mod theme;
mod tray;
mod ui;
mod updates;
mod versions;
mod watch;
mod worktime;

use frame::Frame;
use gpui_kit::component::TitleBar;
use gpui_kit::*;
use settings::{Settings, State};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::Ordering;
use std::time::Duration;
use ui::{Hub, Paths, Workspace};
use versions::{Install, RESTART, Start};
use windows_sys::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_SHIFT};
use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, MB_ICONERROR, MB_OK, MessageBoxW};
use windows_sys::w;

const TITLE: &str = "Lattice";
const IDENTITY: &str = "ProjectGraphite.Lattice";
const PROVEN_AFTER: Duration = Duration::from_secs(3);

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
        beacon: beacon_core::home_dir().ok_or("Windows did not say where LOCALAPPDATA is")?,
        settings: data.join("settings.json"),
        state: data.join("state.json"),
        data,
    })
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn only_one(background: bool) -> Option<HANDLE> {
    let own_data = std::env::var("LATTICE_DATA").unwrap_or_default();
    let name = wide(&format!(
        "Local\\Project-Graphite.Lattice{}",
        own_data.replace('\\', "/")
    ));
    unsafe {
        let held = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        if GetLastError() != ERROR_ALREADY_EXISTS {
            return Some(held);
        }
        if !background
            && let Some(frame) = Frame::from_raw(FindWindowW(std::ptr::null(), w!("Lattice")))
        {
            frame.bring_forward();
        }
        None
    }
}

fn tell(problem: &str) {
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

fn window_options(state: &State, background: bool, cx: &App) -> WindowOptions {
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
        app_id: Some(IDENTITY.to_owned()),
        show: !background,
        focus: !background,
        ..options
    }
}

fn check_mod(folder: &Path) -> i32 {
    let found = mods::read(folder);
    match &found.manifest {
        Ok(manifest) => {
            println!("{} is a valid mod. It may run or open:", manifest.name);
            for (when, what) in mods::may_run(manifest, &found.files) {
                println!("  {when}: {what}");
            }
            0
        }
        Err(problem) => {
            println!("{problem}");
            1
        }
    }
}

fn self_check() -> Result<(), String> {
    let folder = std::env::temp_dir().join(format!("lattice-self-check-{}", std::process::id()));
    std::fs::create_dir_all(&folder).map_err(|error| error.to_string())?;
    let paths = Paths {
        home: folder.clone(),
        beacon: folder.join("beacon"),
        data: folder.clone(),
        settings: folder.join("settings.json"),
        state: folder.join("state.json"),
    };
    let mut settings = Settings::default();
    settings
        .custom
        .off
        .extend(["strata", "slate", "beacon"].map(str::to_owned));
    let opened = std::rc::Rc::new(std::cell::Cell::new(false));
    let shown = opened.clone();
    gpui_kit::application()
        .with_assets(assets::AppAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            theme::init(settings.appearance, cx);
            ui::bind_keys(cx);
            let options = WindowOptions {
                show: false,
                focus: false,
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, move |window, cx| {
                let hub =
                    cx.new(|cx| Hub::new(paths, settings, State::default(), false, false, cx));
                cx.new(|cx| Workspace::new(hub, window, cx))
            })
            .detach_and_log_err(cx);
            cx.spawn(async move |cx| {
                cx.background_executor().timer(PROVEN_AFTER).await;
                cx.update(|cx| {
                    shown.set(!cx.windows().is_empty());
                    cx.quit();
                });
            })
            .detach();
        });
    if let Err(error) = std::fs::remove_dir_all(&folder) {
        eprintln!("{} was left behind: {error}", folder.display());
    }
    opened
        .get()
        .then_some(())
        .ok_or_else(|| "The window did not open".to_owned())
}

fn main() {
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    let first = args.first().and_then(|arg| arg.to_str());
    if first == Some("--check-mod") {
        std::process::exit(match args.get(1) {
            Some(folder) => check_mod(Path::new(folder)),
            None => {
                println!("Give the mod's folder after --check-mod");
                2
            }
        });
    }
    if first == Some("--self-check") {
        std::process::exit(match self_check() {
            Ok(()) => 0,
            Err(problem) => {
                eprintln!("{problem}");
                1
            }
        });
    }
    let plain = first == Some("--plain") || unsafe { GetAsyncKeyState(i32::from(VK_SHIFT)) } < 0;
    forget_the_parent_session();
    let paths = match paths() {
        Ok(paths) => paths,
        Err(problem) => return tell(&problem),
    };
    let background = std::env::args().any(|arg| arg == beacon_core::BACKGROUND_ARG);
    let Some(held) = only_one(background) else {
        return;
    };
    let install = std::env::current_exe().map(|exe| Install { exe });
    let trying = match install.as_ref().map(Install::start) {
        Ok(Ok(Start::RolledBack)) => {
            if let Ok(install) = &install
                && let Err(error) = Command::new(&install.exe).spawn()
            {
                tell(&format!(
                    "The last version did not start and was undone: {error}"
                ));
            }
            return;
        }
        Ok(Ok(start)) => start == Start::Trying,
        Ok(Err(error)) => return tell(&format!("Lattice could not undo a version: {error}")),
        Err(_) => false,
    };
    let returned = install.as_ref().is_ok_and(Install::returned);
    let settings = match settings::open::<Settings>(&paths.settings, returned) {
        Ok(settings) => settings,
        Err(error) => return tell(&error.to_string()),
    };
    let state = match settings::open::<State>(&paths.state, returned) {
        Err(error) if !trying && error.kind() == ErrorKind::InvalidData => {
            match settings::set_aside(&paths.state) {
                Ok(aside) => tell(&format!(
                    "Lattice could not read its saved tabs and window, so it starts fresh. The old file is at {}",
                    aside.display()
                )),
                Err(error) => return tell(&error.to_string()),
            }
            State::default()
        }
        Ok(state) => state,
        Err(error) => return tell(&error.to_string()),
    };
    gpui_kit::application()
        .with_assets(assets::AppAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            theme::init(settings.appearance, cx);
            ui::bind_keys(cx);
            cx.set_app_identity(IDENTITY, TITLE);
            gpui_kit::open_window(
                window_options(&state, background, cx),
                cx,
                move |window, cx| {
                    let main = window.window_handle().window_id();
                    cx.on_window_closed(move |cx, closed| {
                        if closed == main {
                            cx.quit();
                        }
                    })
                    .detach();
                    if let Ok(install) = install
                        && trying
                    {
                        let install = std::rc::Rc::new(install);
                        let proven = move || {
                            if let Err(error) = install.confirm() {
                                eprintln!("The new version could not be confirmed: {error}");
                            }
                        };
                        let closing = proven.clone();
                        cx.on_app_quit(move |_| {
                            closing();
                            async {}
                        })
                        .detach();
                        cx.spawn(async move |cx| {
                            cx.background_executor().timer(PROVEN_AFTER).await;
                            proven();
                        })
                        .detach();
                    }
                    let hub = cx.new(|cx| Hub::new(paths, settings, state, background, plain, cx));
                    cx.new(|cx| Workspace::new(hub, window, cx))
                },
            )
            .detach_and_log_err(cx);
        });
    if RESTART.load(Ordering::Relaxed) {
        unsafe { CloseHandle(held) };
        if let Err(error) = std::env::current_exe().and_then(|exe| Command::new(exe).spawn()) {
            tell(&format!("Lattice could not start again: {error}"));
        }
    }
}
