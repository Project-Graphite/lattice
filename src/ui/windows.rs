use super::Hub;
use super::desk::Desk;
use super::notifier::Notifier;
use super::workspace::Workspace;
use super::workspace::packing::Packed;
use super::workspace::saved::{SavedSpace, SavedWindow, Spaces};
use crate::alerts::{self, alerting};
use crate::live::{Live, LiveSession};
use crate::scopes::{Scope, Sight};
use crate::settings::{self, AlertsFrom, WindowPlace};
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

    pub fn keep_closed(&mut self, lead: SavedSpace, layouts: Vec<SavedSpace>, most: usize) {
        let (replaced, kept) = std::mem::take(&mut self.recent)
            .into_iter()
            .partition::<Vec<_>, _>(|known| {
                !known.arranged && !lead.arranged && known.folders.first() == lead.folders.first()
            });
        let left_over =
            |space: &SavedSpace| replaced.iter().any(|old| old.layouts.contains(&space.id));
        let (mut left, mut along) = (most, Vec::new());
        self.recent = std::iter::once(lead)
            .chain(layouts)
            .chain(kept.into_iter().filter(|space| !left_over(space)))
            .filter(|space| {
                if along.contains(&space.id) {
                    return true;
                }
                along.extend(&space.layouts);
                let fits = left > 0;
                left = left.saturating_sub(1);
                fits
            })
            .collect();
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
        self.keep_scopes(window, scopes, cx);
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

    pub fn keep_scopes(
        &mut self,
        window: AnyWindowHandle,
        scopes: Vec<Scope>,
        cx: &mut Context<Self>,
    ) {
        let list = &mut self.screens.list;
        if let Some(screen) = list.iter_mut().find(|screen| screen.window == window)
            && screen.scopes != scopes
        {
            screen.scopes = scopes;
            self.gather_scopes(cx);
        }
    }

    pub fn sight(&self, space: u64) -> Sight<'_> {
        Sight {
            scopes: &self.scopes,
            space,
            rules: &self.settings.workspaces,
            part: None,
        }
    }

    pub(super) fn gather_scopes(&mut self, cx: &mut Context<Self>) {
        let screens = &self.screens;
        let keeps = self.settings.workspaces.closed_keep_theirs;
        let waiting = screens.waiting.iter().flat_map(|window| &window.open);
        let closed = screens
            .recent
            .iter()
            .filter(|space| !space.arranged && !space.folders.is_empty());
        self.scopes = screens
            .list
            .iter()
            .flat_map(|screen| screen.scopes.clone())
            .chain(waiting.map(|space| space.scope(false)))
            .chain(closed.map(|space| {
                let scope = space.scope(true);
                if keeps {
                    return scope;
                }
                Scope {
                    folders: Vec::new(),
                    own: Vec::new(),
                    open: Vec::new(),
                    ..scope
                }
            }))
            .collect();
        cx.notify();
    }

    pub fn in_use(&self) -> Live {
        let list = &self.screens.list;
        let on_screen = |session: &LiveSession| {
            list.is_empty()
                || list.iter().any(|screen| {
                    let sight = self.sight(screen.saved.current);
                    sight.calls(&session.id, session.cwd.as_deref())
                })
        };
        let asks = |session: &LiveSession| {
            alerting(session).is_some_and(|(_, needs)| needs != alerts::FINISHED)
        };
        let mut live = self.live.clone();
        live.sessions
            .retain(|session| match self.settings.workspaces.alerts {
                AlertsFrom::NeedsYou => asks(session) || on_screen(session),
                AlertsFrom::OnScreen => on_screen(session),
                AlertsFrom::Everywhere => true,
            });
        live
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
