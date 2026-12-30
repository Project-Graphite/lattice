use crate::mailbox::Mailbox;
use gpui_kit::{
    App, Application, Bounds, CursorStyle, Pixels, PlatformDisplay, Point, Window, WindowingModes,
    platform, point, px, size,
};
use std::fs::File;
use std::io;
use std::path::Path;
use std::rc::Rc;
use std::sync::OnceLock;
use wry::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use x11rb::connection::Connection;
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::xproto::{
    AtomEnum, ClientMessageEvent, ConfigureWindowAux, ConnectionExt, EventMask, PropMode,
    UNMAP_NOTIFY_EVENT, UnmapNotifyEvent,
};
use x11rb::resource_manager::new_from_default;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

pub const ZOOMS_LIVE: bool = false;
pub const GRAB: CursorStyle = CursorStyle::OpenHand;
pub const GRABBING: CursorStyle = CursorStyle::ClosedHand;
const MARK: &str = "_LATTICE_WINDOW";
const SCALE: &str = "GPUI_X11_SCALE_FACTOR";

struct Screen {
    connection: RustConnection,
    root: u32,
}

fn screen() -> Option<&'static Screen> {
    static SCREEN: OnceLock<Option<Screen>> = OnceLock::new();
    SCREEN
        .get_or_init(|| {
            let (connection, number) = x11rb::connect(None).ok()?;
            let root = connection.setup().roots.get(number)?.root;
            Some(Screen { connection, root })
        })
        .as_ref()
}

impl Screen {
    fn atom(&self, name: &str) -> Option<u32> {
        let asked = self.connection.intern_atom(false, name.as_bytes()).ok()?;
        Some(asked.reply().ok()?.atom)
    }

    fn property(&self, window: u32, name: &str, kind: AtomEnum) -> Option<Vec<u8>> {
        self.connection
            .get_property(false, window, self.atom(name)?, kind, 0, 1024)
            .ok()?
            .reply()
            .ok()
            .map(|found| found.value)
    }

    fn has_state(&self, window: u32, state: &str) -> bool {
        let states = self
            .property(window, "_NET_WM_STATE", AtomEnum::ATOM)
            .unwrap_or_default();
        self.atom(state).is_some_and(|state| {
            states
                .as_chunks::<4>()
                .0
                .iter()
                .any(|&known| u32::from_ne_bytes(known) == state)
        })
    }

    fn marked(&self, within: u32, mark: &[u8], depth: u32) -> Option<u32> {
        let children = self.connection.query_tree(within).ok()?.reply().ok()?;
        children.children.into_iter().find_map(|window| {
            if self.property(window, MARK, AtomEnum::STRING).as_deref() == Some(mark) {
                Some(window)
            } else if depth > 0 {
                self.marked(window, mark, depth - 1)
            } else {
                None
            }
        })
    }

    fn child_at(&self, within: u32, spot: Point<f32>) -> Option<u32> {
        let found = self
            .connection
            .translate_coordinates(self.root, within, spot.x as i16, spot.y as i16)
            .ok()?
            .reply()
            .ok()?;
        Some(found.child).filter(|&child| child != 0)
    }

    fn lengths(&self, window: u32, name: &str) -> Option<[f32; 4]> {
        let known = self.property(window, name, AtomEnum::CARDINAL)?;
        let lengths = known.as_chunks::<4>().0.first_chunk::<4>()?;
        Some(lengths.map(|length| u32::from_ne_bytes(length) as f32))
    }

    fn work_area(&self) -> Option<Bounds<f32>> {
        let [x, y, width, height] = self.lengths(self.root, "_NET_WORKAREA")?;
        Some(Bounds::new(point(x, y), size(width, height)))
    }

    fn monitor_at(&self, spot: Point<f32>) -> Option<Bounds<f32>> {
        let known = self.connection.randr_get_monitors(self.root, true).ok()?;
        let monitors = known.reply().ok()?.monitors;
        let mut areas = monitors.iter().map(|monitor| {
            Bounds::new(
                point(monitor.x.into(), monitor.y.into()),
                size(monitor.width.into(), monitor.height.into()),
            )
        });
        areas.find(|area: &Bounds<f32>| area.contains(&spot))
    }

    fn flush(&self) {
        let _ = self.connection.flush();
    }
}

pub fn application() -> Application {
    platform::linux(WindowingModes::X11)
}

fn own_scale() -> f32 {
    screen()
        .and_then(|screen| new_from_default(&screen.connection).ok())
        .and_then(|settings| settings.get_value::<f32>("Xft.dpi", "Xft.dpi").ok()?)
        .map(|dpi| dpi / 96.)
        .or_else(|| std::env::var("GDK_SCALE").ok()?.trim().parse().ok())
        .filter(|scale| scale.is_normal() && *scale > 0.)
        .unwrap_or(1.)
}

pub fn prepare(percent: u32) {
    if percent != 100 && std::env::var_os(SCALE).is_none() {
        let scale = own_scale() * percent as f32 / 100.;
        unsafe { std::env::set_var(SCALE, scale.to_string()) };
    }
}

fn mark() -> String {
    format!(
        "Project-Graphite.Lattice{}",
        std::env::var("LATTICE_DATA").unwrap_or_default()
    )
}

pub fn only_one(data: &Path, background: bool) -> Option<File> {
    let lock = File::create(data.join("running")).ok()?;
    match lock.try_lock() {
        Ok(()) => Some(lock),
        Err(_) => {
            if !background && let Some(frame) = Frame::marked() {
                frame.bring_forward();
            }
            None
        }
    }
}

pub fn give_up(held: File) -> io::Result<()> {
    held.unlock()
}

#[derive(Clone, Copy)]
pub struct Frame(u32);

impl Frame {
    pub fn of(window: &Window) -> Option<Self> {
        match HasWindowHandle::window_handle(window).ok()?.as_raw() {
            RawWindowHandle::Xcb(handle) => Some(Self(handle.window.get())),
            _ => None,
        }
    }

    pub fn zoom_of(_: &Window) -> f32 {
        1.
    }

    pub fn corner_of(window: &Window) -> Point<f32> {
        let scale = window.scale_factor();
        Self::of(window)
            .and_then(Self::corner)
            .unwrap_or_else(|| window.bounds().origin.map(|at| f32::from(at) * scale))
    }

    fn corner(self) -> Option<Point<f32>> {
        let screen = screen()?;
        let asked = screen
            .connection
            .translate_coordinates(self.0, screen.root, 0, 0)
            .ok()?;
        let corner = asked.reply().ok()?;
        Some(point(corner.dst_x.into(), corner.dst_y.into()))
    }

    pub fn is_on_top_at(self, spot: Point<f32>) -> bool {
        screen().is_some_and(|screen| {
            std::iter::successors(Some(screen.root), |&within| screen.child_at(within, spot))
                .any(|window| window == self.0)
        })
    }

    pub fn is_zoomed(self, _: &Window, _: u32) -> bool {
        true
    }

    pub fn zoom(self, _: u32) {}

    pub fn mark(self) {
        if let Some(screen) = screen()
            && let Some(name) = screen.atom(MARK)
        {
            let _ = screen.connection.change_property8(
                PropMode::REPLACE,
                self.0,
                name,
                AtomEnum::STRING,
                mark().as_bytes(),
            );
            screen.flush();
        }
    }

    fn marked() -> Option<Self> {
        let screen = screen()?;
        screen.marked(screen.root, mark().as_bytes(), 2).map(Self)
    }

    pub fn bring_forward(self) {
        let Some(screen) = screen() else {
            return;
        };
        let _ = screen.connection.map_window(self.0);
        if let Some(activate) = screen.atom("_NET_ACTIVE_WINDOW") {
            let _ = screen.connection.send_event(
                false,
                screen.root,
                EventMask::SUBSTRUCTURE_NOTIFY | EventMask::SUBSTRUCTURE_REDIRECT,
                ClientMessageEvent::new(32, self.0, activate, [2, 0, 0, 0, 0]),
            );
        }
        screen.flush();
    }

    pub fn hide(self) {
        let Some(screen) = screen() else {
            return;
        };
        let _ = screen.connection.unmap_window(self.0);
        let _ = screen.connection.send_event(
            false,
            screen.root,
            EventMask::SUBSTRUCTURE_NOTIFY | EventMask::SUBSTRUCTURE_REDIRECT,
            UnmapNotifyEvent {
                response_type: UNMAP_NOTIFY_EVENT,
                sequence: 0,
                event: screen.root,
                window: self.0,
                from_configure: false,
            },
        );
        screen.flush();
    }

    pub fn strip_title(self) {}

    pub fn place(self, bounds: Bounds<Pixels>, scale: f32) {
        let at = |length: Pixels| (f32::from(length) * scale).round() as i32;
        if let Some(screen) = screen() {
            let _ = screen.connection.configure_window(
                self.0,
                &ConfigureWindowAux::new()
                    .x(at(bounds.origin.x))
                    .y(at(bounds.origin.y))
                    .width(at(bounds.size.width).max(1) as u32)
                    .height(at(bounds.size.height).max(1) as u32),
            );
            screen.flush();
        }
    }
}

fn room_on(
    monitor: Bounds<f32>,
    work: Option<Bounds<f32>>,
    [left, right, top, bottom]: [f32; 4],
) -> Bounds<f32> {
    let mut room = work
        .map(|work| work.intersect(&monitor))
        .filter(|room| {
            room.size.width * 2. > monitor.size.width && room.size.height * 2. > monitor.size.height
        })
        .unwrap_or(monitor);
    room.size.width -= left + right;
    room.size.height -= top + bottom;
    room
}

pub fn monitor_at(
    spot: Point<f32>,
    window: &Window,
    cx: &App,
) -> Option<(Rc<dyn PlatformDisplay>, Bounds<Pixels>, f32)> {
    let screen = screen()?;
    let scale = window.scale_factor();
    let extents = Frame::of(window).and_then(|frame| screen.lengths(frame.0, "_NET_FRAME_EXTENTS"));
    let room = room_on(
        screen.monitor_at(spot)?,
        screen.work_area(),
        extents.unwrap_or_default(),
    );
    Some((
        window.display(cx)?,
        room.map(|length| px(length / scale)),
        scale,
    ))
}

pub fn screen_is_taken() -> bool {
    screen().is_some_and(|screen| {
        screen
            .property(screen.root, "_NET_ACTIVE_WINDOW", AtomEnum::WINDOW)
            .and_then(|window| Some(u32::from_ne_bytes(*window.first_chunk()?)))
            .is_some_and(|window| {
                window != 0 && screen.has_state(window, "_NET_WM_STATE_FULLSCREEN")
            })
    })
}

pub fn follow_front() -> Mailbox<()> {
    Mailbox::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    fn area(x: f32, y: f32, width: f32, height: f32) -> Bounds<f32> {
        Bounds::new(point(x, y), size(width, height))
    }

    #[test]
    fn a_work_area_that_misses_a_monitor_leaves_all_of_it() {
        let monitor = area(1_920., 0., 1_280., 1_024.);
        let whole = area(1_920., 0., 1_276., 1_000.);
        for (work, expected) in [
            (Some(area(0., 0., 1_920., 1_040.)), whole),
            (Some(area(0., 0., 1_950., 1_040.)), whole),
            (Some(area(0., 1_010., 3_200., 70.)), whole),
            (None, whole),
            (
                Some(area(0., 24., 3_200., 1_016.)),
                area(1_920., 24., 1_276., 976.),
            ),
        ] {
            assert_eq!(room_on(monitor, work, [2., 2., 20., 4.]), expected);
        }
    }
}
