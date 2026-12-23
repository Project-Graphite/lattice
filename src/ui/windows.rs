use super::Hub;
use super::desk::Desk;
use super::notifier::Notifier;
use super::workspace::Workspace;
use super::workspace::packing::Packed;
use super::workspace::saved::{SavedSpace, SavedWindow, Spaces};
use crate::scopes::Scope;
use crate::settings::{self, WindowPlace};
use crate::{IDENTITY, TITLE};
use gpui_kit::component::TitleBar;
use gpui_kit::*;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

const BESIDE: f32 = 48.;

#[derive(Default)]
pub struct Screens {
    list: Vec<Screen>,
    front: Option<WindowId>,
    pub recent: Vec<SavedSpace>,
    pub waiting: Vec<SavedWindow>,
    pub leaving: bool,
    pub reopened: bool,
    written: Spaces,
    last_space: u64,
}

#[derive(Clone)]
pub struct Screen {
    pub window: AnyWindowHandle,
    pub workspace: WeakEntity<Workspace>,
    pub desk: WeakEntity<Desk>,
    pub saved: SavedWindow,
    scopes: Vec<Scope>,
}

impl Screen {
    pub fn update(
        &self,
        cx: &mut App,
        change: impl FnOnce(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static,
    ) {
        let (window, workspace) = (self.window, self.workspace.clone());
        cx.defer(move |cx| {
            window
                .update(cx, |_, window, cx| {
                    workspace
                        .update(cx, |workspace, cx| change(workspace, window, cx))
                        .ok();
                })
                .ok();
        });
    }
}

impl Screens {
    pub fn all(&self) -> &[Screen] {
        &self.list
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    pub fn front(&self) -> Option<&Screen> {
        self.list
            .iter()
            .find(|screen| Some(screen.window.window_id()) == self.front)
            .or_else(|| self.list.first())
    }

    pub fn is_front(&self, window: AnyWindowHandle) -> bool {
        self.front().is_none_or(|screen| screen.window == window)
    }

    pub fn is_first(&self, window: AnyWindowHandle) -> bool {
        self.list
            .first()
            .is_none_or(|screen| screen.window == window)
    }

    pub fn beside(&self, window: AnyWindowHandle) -> impl Iterator<Item = &Screen> {
        self.list
            .iter()
            .filter(move |screen| screen.window != window)
    }

    pub fn next_space(&mut self) -> u64 {
        let known = self
            .list
            .iter()
            .flat_map(|screen| &screen.saved.open)
            .chain(self.waiting.iter().flat_map(|window| &window.open))
            .chain(&self.recent)
            .map(|space| space.id)
            .max()
            .unwrap_or_default();
        self.last_space = self.last_space.max(known) + 1;
        self.last_space
    }

    pub fn start(&mut self, file: &Spaces) {
        self.written = file.clone();
        self.recent = file.recent.clone();
        self.waiting = file.beside.clone();
        self.last_space = file.last;
    }

    fn file(&self) -> Spaces {
        let mut windows = self.list.iter().map(|screen| screen.saved.clone());
        let first = windows.next().unwrap_or_default();
        Spaces {
            current: first.current,
            open: first.open,
            recent: self.recent.clone(),
            beside: windows.chain(self.waiting.iter().cloned()).collect(),
            last: self.last_space,
        }
    }
}

impl Hub {
    pub fn spaces_file(&self) -> PathBuf {
        self.paths.state.with_file_name("workspaces.json")
    }

    pub fn folder(&self, cx: &App) -> Option<PathBuf> {
        let desk = self.screens.front()?.desk.upgrade()?;
        desk.read(cx).folder.clone()
    }

    pub fn show_screen(
        &mut self,
        window: AnyWindowHandle,
        workspace: WeakEntity<Workspace>,
        desk: WeakEntity<Desk>,
    ) {
        self.screens.list.push(Screen {
            window,
            workspace,
            desk,
            saved: SavedWindow::default(),
            scopes: Vec::new(),
        });
    }

    pub fn keep_screen(
        &mut self,
        window: AnyWindowHandle,
        current: u64,
        open: Vec<SavedSpace>,
        scopes: Vec<Scope>,
        cx: &mut Context<Self>,
    ) {
        let Some(screen) = self
            .screens
            .list
            .iter_mut()
            .find(|screen| screen.window == window)
        else {
            return;
        };
        self.screens.waiting.retain(|waiting| {
            !waiting
                .open
                .iter()
                .any(|space| open.iter().any(|known| known.id == space.id))
        });
        screen.saved.current = current;
        screen.saved.open = open;
        if screen.scopes != scopes {
            screen.scopes = scopes;
            self.gather_scopes(cx);
        }
        self.write_screens(cx);
    }

    pub fn keep_window_place(&mut self, window: AnyWindowHandle, place: WindowPlace) {
        if let Some(screen) = self
            .screens
            .list
            .iter_mut()
            .find(|screen| screen.window == window)
        {
            screen.saved.place = Some(place);
        }
    }

    fn gather_scopes(&mut self, cx: &mut Context<Self>) {
        self.scopes = self
            .screens
            .list
            .iter()
            .flat_map(|screen| screen.scopes.clone())
            .collect();
        cx.notify();
    }

    pub fn write_screens(&mut self, cx: &mut Context<Self>) {
        let file = self.screens.file();
        if file != self.screens.written {
            if let Err(error) = settings::save(&self.spaces_file(), &file) {
                self.fail(format!("Could not save the workspaces: {error}"), cx);
            }
            self.screens.written = file;
        }
    }

    pub fn came_forward(&mut self, window: AnyWindowHandle) {
        self.screens.front = Some(window.window_id());
    }

    pub fn window_closed(&mut self, closed: WindowId, cx: &mut Context<Self>) {
        let screens = &mut self.screens;
        let Some(at) = screens
            .list
            .iter()
            .position(|screen| screen.window.window_id() == closed)
        else {
            return;
        };
        screens.list.remove(at);
        if screens.leaving {
            return;
        }
        let Some(first) = screens.list.first().cloned() else {
            return;
        };
        self.gather_scopes(cx);
        self.write_screens(cx);
        if at == 0 {
            self.state.window = first.saved.place.clone();
            first.update(cx, |workspace, _, cx| workspace.remember(cx));
        }
    }
}

pub fn follow_closing(cx: &mut Context<Hub>) -> Subscription {
    let hub = cx.weak_entity();
    cx.on_window_closed(move |cx, closed| {
        hub.update(cx, |hub, cx| hub.window_closed(closed, cx)).ok();
    })
}

pub fn options(place: Option<&WindowPlace>, shown: bool, cx: &App) -> WindowOptions {
    let place = place.map(|place| {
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
        show: shown,
        focus: shown,
        ..options
    }
}

pub fn next_to(place: &WindowPlace) -> WindowPlace {
    WindowPlace {
        x: place.x + BESIDE,
        y: place.y + BESIDE,
        maximized: false,
        ..place.clone()
    }
}

pub struct Contents {
    pub place: Option<WindowPlace>,
    pub spaces: Vec<Packed>,
    pub current: u64,
}

impl From<SavedWindow> for Contents {
    fn from(saved: SavedWindow) -> Self {
        Self {
            place: saved.place,
            current: saved.current,
            spaces: saved.open.into_iter().map(Packed::from).collect(),
        }
    }
}

pub fn open(
    hub: Entity<Hub>,
    notifier: Entity<Notifier>,
    contents: Contents,
    focused: bool,
    cx: &mut App,
) {
    let options = WindowOptions {
        focus: focused,
        ..options(contents.place.as_ref(), true, cx)
    };
    let kept = Rc::new(RefCell::new(Some(contents)));
    let opening = open_window(options, cx, {
        let (hub, kept) = (hub.clone(), kept.clone());
        move |window, cx| {
            let contents = kept.borrow_mut().take().expect("a window is built once");
            cx.new(|cx| Workspace::beside(hub, notifier, contents, window, cx))
        }
    });
    cx.spawn(async move |cx| {
        let opened = opening.await;
        cx.update(|cx| {
            let Err(problem) = opened else {
                return;
            };
            let screen = hub.update(cx, |hub, cx| {
                hub.fail(format!("The window could not open: {problem}"), cx);
                hub.screens.front().cloned()
            });
            if let Some((screen, contents)) = screen.zip(kept.borrow_mut().take()) {
                screen.update(cx, move |workspace, window, cx| {
                    workspace.take_in(contents.spaces, contents.current, window, cx);
                });
            }
        });
    })
    .detach();
}
