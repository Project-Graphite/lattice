#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod agents;
mod alerts;
mod ask;
mod assets;
mod autostart;
mod away;
mod base64;
mod beacon;
mod board;
mod bookmarks;
mod browsers;
mod build_output;
mod cards;
mod connecting;
mod councils;
#[cfg_attr(target_os = "linux", path = "linux/credentials.rs")]
mod credentials;
mod custom;
mod diagrams;
mod direct;
mod discord;
mod docks;
#[cfg_attr(target_os = "linux", path = "linux/engine.rs")]
mod engine;
#[cfg(windows)]
mod explorer_menu;
mod extensions;
mod features;
mod files;
mod finder;
#[cfg_attr(target_os = "linux", path = "linux/frame.rs")]
mod frame;
mod gh;
mod git;
mod groups;
mod handed;
#[cfg(target_os = "linux")]
#[path = "linux/inotify.rs"]
mod inotify;
mod installing;
#[cfg_attr(target_os = "linux", path = "linux/keeper.rs")]
mod keeper;
mod live;
mod local_history;
mod log_text;
mod lsp;
mod mailbox;
mod menus;
#[cfg(windows)]
mod mixer;
mod mods;
mod office;
mod pages;
mod panes;
#[cfg_attr(target_os = "linux", path = "linux/pictures.rs")]
mod pictures;
#[cfg_attr(target_os = "linux", path = "linux/pipe.rs")]
mod pipe;
mod playwright;
mod remote;
mod risk;
mod scopes;
#[cfg(windows)]
mod screen;
mod scripts;
mod search;
mod seats;
mod settings;
mod setup;
mod shades;
mod shared_mods;
#[cfg_attr(target_os = "linux", path = "linux/shortcut.rs")]
mod shortcut;
mod snippets;
#[cfg_attr(target_os = "linux", path = "linux/socket.rs")]
mod socket;
mod standing;
mod status_line;
mod strata;
#[cfg_attr(target_os = "linux", path = "linux/system.rs")]
mod system;
mod tall;
mod terminal;
mod theme;
mod tools;
#[cfg_attr(target_os = "linux", path = "linux/tray.rs")]
mod tray;
mod tray_menu;
mod trusting;
mod ui;
mod unfinished;
mod updates;
mod versions;
mod vscode_groups;
#[cfg_attr(target_os = "linux", path = "linux/watch.rs")]
mod watch;
mod worktime;
mod wsl;

use gpui_kit::*;
use settings::{Settings, State};
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::Ordering;
use std::time::Duration;
use ui::{Hub, Paths, Workspace};
use versions::{Install, RESTART, Start};

pub const TITLE: &str = "Lattice";
pub const IDENTITY: &str = "ProjectGraphite.Lattice";
const PROVEN_AFTER: Duration = Duration::from_secs(3);

fn keep_named_folders_in_place() {
    for name in ["LATTICE_DATA", "BEACON_HOME", "GRAPHITE_MODS"] {
        let named = std::env::var_os(name).and_then(|named| std::path::absolute(named).ok());
        if let Some(folder) = named {
            unsafe { std::env::set_var(name, folder) };
        }
    }
}

fn paths() -> Result<Paths, String> {
    let missing = || format!("{} did not say where your user folder is", system::NAME);
    let data = std::env::var_os("LATTICE_DATA")
        .map(PathBuf::from)
        .or_else(|| system::data(TITLE))
        .ok_or_else(missing)?;
    std::fs::create_dir_all(&data).map_err(|error| format!("{}: {error}", data.display()))?;
    #[cfg(unix)]
    std::fs::set_permissions(&data, std::os::unix::fs::PermissionsExt::from_mode(0o700)).ok();
    Ok(Paths {
        home: system::home().ok_or_else(missing)?,
        beacon: beacon_core::home_dir().ok_or_else(missing)?,
        settings: data.join("settings.json"),
        state: data.join("state.json"),
        data,
    })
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

fn let_terminals_find_lattice() {
    let Some(folder) = std::env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.parent()?.to_owned()))
    else {
        return;
    };
    let known = std::env::var_os("PATH").unwrap_or_default();
    let mut folders = std::env::split_paths(&known).collect::<Vec<_>>();
    if !folders.contains(&folder) {
        folders.push(folder);
        if let Ok(path) = std::env::join_paths(folders) {
            unsafe { std::env::set_var("PATH", path) };
        }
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
    settings.custom.switch("beacon", false);
    let opened = std::rc::Rc::new(std::cell::Cell::new(false));
    let shown = opened.clone();
    frame::application()
        .with_assets(assets::AppAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            theme::init((settings.theme, settings.appearance), cx);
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
    #[cfg(windows)]
    if let Err(error) = system::load_only_known_libraries() {
        return system::tell(&format!("Couldn't start safely: {error}"));
    }
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    let first = args.first().and_then(|arg| arg.to_str());
    if first == Some("--check-mod") {
        std::process::exit(match args.get(1) {
            Some(folder) => check_mod(Path::new(folder)),
            None => {
                println!("Specify the mod folder after --check-mod");
                2
            }
        });
    }
    if first == Some(status_line::ARG) {
        let mut told = String::new();
        if std::io::stdin().read_to_string(&mut told).is_ok()
            && let Some(line) = status_line::line(&told)
        {
            println!("{line}");
        }
        return;
    }
    if first == Some(agents::terminal_state::ARG) {
        let mut told = String::new();
        if std::io::stdin().read_to_string(&mut told).is_ok() {
            agents::terminal_state::keep(&told);
        }
        return;
    }
    if first == Some(direct::claude::FORM) {
        let mut told = String::new();
        if std::io::stdin().read_to_string(&mut told).is_ok()
            && let Ok(address) = std::env::var("LATTICE_BRIDGE")
            && let Some(answer) = direct::claude::form_answer(&told, &address)
        {
            println!("{answer}");
        }
        return;
    }
    if first == Some(direct::bridge::ARG) {
        let address = args.get(1).map(|arg| arg.to_string_lossy());
        let is_once = args.get(2).is_some();
        std::process::exit(
            match direct::bridge::help(&address.unwrap_or_default(), is_once) {
                Ok(()) => 0,
                Err(problem) => {
                    eprintln!("{problem}");
                    1
                }
            },
        );
    }
    if first == Some(tools::serve::ARG) {
        let address = args.get(1).map(|arg| arg.to_string_lossy());
        std::process::exit(match tools::serve::serve(&address.unwrap_or_default()) {
            Ok(()) => 0,
            Err(problem) => {
                eprintln!("{problem}");
                1
            }
        });
    }
    #[cfg(windows)]
    if [keeper::HELPER, keeper::KEEPER].map(Some).contains(&first) {
        forget_the_parent_session();
        std::process::exit(match keeper::run(&args) {
            Ok(()) => 0,
            Err(problem) => {
                eprintln!("{problem}");
                1
            }
        });
    }
    #[cfg(windows)]
    if [keeper::COUNT, keeper::STOP].map(Some).contains(&first) {
        std::process::exit(match keeper::look(first == Some(keeper::STOP)) {
            Ok(count) => count,
            Err(problem) => {
                eprintln!("{problem}");
                -1
            }
        });
    }
    if first == Some("--disconnect-agents") {
        let left = beacon_core::home_dir()
            .ok_or_else(|| format!("{} did not say where your user folder is", system::NAME))
            .and_then(|home| beacon::leave(&home));
        std::process::exit(match left.and(shared_mods::leave()) {
            Ok(()) => 0,
            Err(problem) => {
                eprintln!("{problem}");
                1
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
    let plain = first == Some("--plain") || system::shift_is_held();
    forget_the_parent_session();
    let_terminals_find_lattice();
    keep_named_folders_in_place();
    let paths = match paths() {
        Ok(paths) => paths,
        Err(problem) => return system::tell(&problem),
    };
    let background = std::env::args().any(|arg| arg == beacon_core::BACKGROUND_ARG);
    let handed = std::env::current_dir().map(|folder| handed::named(&args, &folder));
    if let Err(error) = handed.and_then(|handed| match handed[..] {
        [] => Ok(()),
        _ => handed::leave(&handed, &paths.data),
    }) {
        system::tell(&format!("Couldn't open requested item: {error}"));
    }
    if let Err(error) = std::env::set_current_dir(&paths.home) {
        return system::tell(&format!("Couldn't use your folder: {error}"));
    }
    let Some(held) = frame::only_one(&paths.data, background) else {
        return;
    };
    let install = versions::program().map(|exe| Install { exe });
    let trying = match install.as_ref().map(Install::start) {
        Ok(Ok(Start::RolledBack)) => {
            if let Ok(install) = &install
                && let Err(error) = Command::new(&install.exe).spawn()
            {
                system::tell(&format!(
                    "The update failed to start. Lattice restored the previous version but couldn't restart it: {error}"
                ));
            }
            return;
        }
        Ok(Ok(start)) => start == Start::Trying,
        Ok(Err(error)) => {
            return system::tell(&format!("Couldn't restore previous version: {error}"));
        }
        Err(_) => false,
    };
    let returned = install.as_ref().is_ok_and(Install::returned);
    let settings = match settings::begin(&paths.settings, &paths.state, returned) {
        Err(mistake) if !trying && mistake.kind() == ErrorKind::InvalidData => {
            match settings::begin_without(&paths.settings, &paths.state) {
                Ok((settings, with)) => {
                    system::tell(&format!(
                        "Invalid settings in {mistake}\n\nLattice will use {with}. The original file is now at {}",
                        paths.settings.with_extension(settings::BAD).display()
                    ));
                    settings
                }
                Err(error) => return system::tell(&error.to_string()),
            }
        }
        Ok(settings) => settings,
        Err(error) => return system::tell(&error.to_string()),
    };
    let state = match settings::open::<State>(&paths.state, returned) {
        Err(error) if !trying && error.kind() == ErrorKind::InvalidData => {
            match settings::set_aside(&paths.state) {
                Ok(aside) => system::tell(&format!(
                    "Couldn't restore tabs and window. Starting fresh. Previous file: {}",
                    aside.display()
                )),
                Err(error) => return system::tell(&error.to_string()),
            }
            State::default()
        }
        Ok(state) => state,
        Err(error) => return system::tell(&error.to_string()),
    };
    frame::prepare(settings.zoom);
    let keeper = keeper::Keeper::here(&paths.data);
    let known = keeper.clone();
    let behind = known.clone().map(terminal::look_behind);
    frame::application()
        .with_assets(assets::AppAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            theme::init((settings.theme, settings.appearance), cx);
            ui::bind_keys(cx);
            cx.set_app_identity(IDENTITY, TITLE);
            cards::start(cx);
            #[cfg(windows)]
            mixer::begin(settings.pages_in_sonar);
            let options = ui::window_options(state.window.as_ref(), !background, cx);
            let hub = cx.new(|cx| Hub::new(paths, settings, state, background, plain, cx));
            hub.update(cx, |hub, cx| {
                hub.keeper = known;
                hub.know_behind(behind);
                hub.follow_shared_mods(cx);
            });
            let open = hub.downgrade();
            cx.on_window_closed(move |cx, _| {
                if open
                    .read_with(cx, |hub, _| hub.screens.is_empty())
                    .unwrap_or(true)
                {
                    cx.quit();
                }
            })
            .detach();
            gpui_kit::open_window(options, cx, move |window, cx| {
                if let Ok(install) = install
                    && trying
                {
                    let install = std::rc::Rc::new(install);
                    let proven = move || {
                        if let Err(error) = install.confirm() {
                            eprintln!("New version not confirmed: {error}");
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
                cx.new(|cx| {
                    let mut workspace = Workspace::new(hub, window, cx);
                    workspace.greet(window, cx);
                    workspace
                })
            })
            .detach_and_log_err(cx);
        });
    let restarts = RESTART.load(Ordering::Relaxed);
    if let Some(keeper) = keeper {
        keeper.goodbye(!restarts);
    }
    if restarts {
        let started = frame::give_up(held)
            .and_then(|()| versions::program())
            .and_then(|program| Command::new(program).spawn());
        if let Err(error) = started {
            system::tell(&format!("Couldn't restart Lattice: {error}"));
        }
    }
}
