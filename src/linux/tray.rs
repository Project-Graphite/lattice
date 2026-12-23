use crate::mailbox::Mailbox;
use gtk::gdk_pixbuf::{InterpType, PixbufLoader};
use gtk::prelude::PixbufLoaderExt;
use std::collections::HashMap;
use std::future::{Future, poll_fn};
use std::pin::{Pin, pin};
use std::sync::LazyLock;
use std::task::Poll;
use std::thread;
use zbus::connection::Builder;
use zbus::export::futures_core::Stream;
use zbus::fdo::DBusProxy;
use zbus::{Connection, ObjectPath, OwnedVariant, Variant, block_on, interface};

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const ITEM: &str = "/StatusNotifierItem";
const MENU: &str = "/StatusNotifierItem/Menu";
const SIDE: i32 = 48;
const CHOICES: [(&str, Chosen); 2] = [("Open Lattice", Chosen::Open), ("Quit", Chosen::Quit)];

type Picture = (i32, i32, Vec<u8>);
type Properties = HashMap<&'static str, Variant<'static>>;
type Entry = (i32, Properties, Vec<Variant<'static>>);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Chosen {
    Open,
    Quit,
}

pub struct Tray {
    stop: Mailbox<()>,
}

impl Tray {
    pub fn show() -> Option<(Self, Mailbox<Chosen>)> {
        let (chosen, stop) = (Mailbox::new(), Mailbox::new());
        let (outbox, stopped) = (chosen.clone(), stop.clone());
        thread::Builder::new()
            .name("tray".to_owned())
            .spawn(move || {
                if let Err(error) = block_on(run(outbox, &stopped)) {
                    eprintln!("The tray icon could not be shown: {error}");
                }
            })
            .ok()?;
        Some((Self { stop }, chosen))
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.stop.send(());
    }
}

async fn run(chosen: Mailbox<Chosen>, stopped: &Mailbox<()>) -> zbus::Result<()> {
    let connection = Builder::session()
        .serve_at(ITEM, Item(chosen.clone()))
        .serve_at(MENU, Menu(chosen))
        .build()
        .await?;
    let mut hosts = DBusProxy::new(&connection)
        .await?
        .receive_name_owner_changed_with_args(&[(0, WATCHER)])
        .await?;
    let mut stopped = pin!(stopped.receive());
    loop {
        let _ = register(&connection).await;
        let host_changed = poll_fn(|cx| {
            if stopped.as_mut().poll(cx).is_ready() {
                return Poll::Ready(false);
            }
            Pin::new(&mut hosts)
                .poll_next(cx)
                .map(|change| change.is_some())
        });
        if !host_changed.await {
            return Ok(());
        }
    }
}

async fn register(connection: &Connection) -> zbus::Result<()> {
    connection
        .call_method(
            Some(WATCHER),
            "/StatusNotifierWatcher",
            Some(WATCHER),
            "RegisterStatusNotifierItem",
            &ITEM,
        )
        .await
        .map(drop)
}

fn picture() -> Option<Picture> {
    let loader = PixbufLoader::with_type("png").ok()?;
    loader
        .write(include_bytes!("../../assets/lattice.png"))
        .ok()?;
    loader.close().ok()?;
    let small = loader
        .pixbuf()?
        .scale_simple(SIDE, SIDE, InterpType::Bilinear)?;
    Some((
        SIDE,
        SIDE,
        small
            .read_pixel_bytes()
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|&[red, green, blue, alpha]| [alpha, red, green, blue])
            .collect(),
    ))
}

struct Item(Mailbox<Chosen>);

#[interface(name = "org.kde.StatusNotifierItem")]
impl Item {
    #[zbus(property)]
    fn category(&self) -> &str {
        "ApplicationStatus"
    }

    #[zbus(property)]
    fn id(&self) -> &str {
        "lattice"
    }

    #[zbus(property)]
    fn title(&self) -> &str {
        "Lattice"
    }

    #[zbus(property)]
    fn status(&self) -> &str {
        "Active"
    }

    #[zbus(property)]
    fn icon_name(&self) -> &str {
        ""
    }

    #[zbus(property)]
    fn icon_pixmap(&self) -> Vec<Picture> {
        static PICTURE: LazyLock<Option<Picture>> = LazyLock::new(picture);
        PICTURE.iter().cloned().collect()
    }

    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn menu(&self) -> ObjectPath<'_> {
        ObjectPath::from_static_str_unchecked(MENU)
    }

    fn activate(&self, _x: i32, _y: i32) {
        self.0.send(Chosen::Open);
    }

    fn secondary_activate(&self, _x: i32, _y: i32) {
        self.0.send(Chosen::Open);
    }
}

fn entry(id: i32) -> Entry {
    let mut properties = Properties::new();
    let mut children = Vec::new();
    if id == 0 {
        properties.insert("children-display", "submenu".into());
        children.extend((1..=CHOICES.len() as i32).map(|id| Variant::from(entry(id))));
    } else if let Some((label, _)) = CHOICES.get(id as usize - 1) {
        properties.insert("label", (*label).into());
    }
    (id, properties, children)
}

struct Menu(Mailbox<Chosen>);

#[interface(name = "com.canonical.dbusmenu")]
impl Menu {
    #[zbus(property)]
    fn version(&self) -> u32 {
        3
    }

    #[zbus(property)]
    fn status(&self) -> &str {
        "normal"
    }

    #[zbus(out_args("revision", "layout"))]
    fn get_layout(&self, parent: i32, _depth: i32, _names: Vec<String>) -> (u32, Entry) {
        (1, entry(parent))
    }

    fn get_group_properties(&self, ids: Vec<i32>, _names: Vec<String>) -> Vec<(i32, Properties)> {
        ids.into_iter().map(|id| (id, entry(id).1)).collect()
    }

    fn event(&self, id: i32, kind: &str, _data: OwnedVariant, _time: u32) {
        if kind == "clicked"
            && let Some((_, chosen)) = CHOICES.get((id - 1) as usize)
        {
            self.0.send(*chosen);
        }
    }

    fn event_group(&self, events: Vec<(i32, String, OwnedVariant, u32)>) -> Vec<i32> {
        for (id, kind, data, time) in events {
            self.event(id, &kind, data, time);
        }
        Vec::new()
    }

    fn about_to_show(&self, _id: i32) -> bool {
        false
    }

    #[zbus(out_args("updatesNeeded", "idErrors"))]
    fn about_to_show_group(&self, _ids: Vec<i32>) -> (Vec<i32>, Vec<i32>) {
        Default::default()
    }
}
