use crate::mailbox::{Mailbox, locked};
use crate::tray_menu::{Choice, Chosen, Told};
use gtk::gdk_pixbuf::{InterpType, PixbufLoader};
use gtk::prelude::PixbufLoaderExt;
use std::collections::HashMap;
use std::future::{Future, poll_fn};
use std::pin::{Pin, pin};
use std::sync::{Arc, LazyLock, Mutex};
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

type Picture = (i32, i32, Vec<u8>);
type Properties = HashMap<&'static str, Variant<'static>>;
type Entry = (i32, Properties, Vec<Variant<'static>>);

type Known = Arc<Mutex<(u32, Told)>>;

pub struct Tray {
    stop: Mailbox<()>,
    told: Known,
    pub is_shown: bool,
}

impl Tray {
    pub fn show() -> Option<(Self, Mailbox<Chosen>)> {
        let (chosen, stop) = (Mailbox::new(), Mailbox::new());
        let told = Known::default();
        let (outbox, stopped, shown) = (chosen.clone(), stop.clone(), told.clone());
        thread::Builder::new()
            .name("tray".to_owned())
            .spawn(move || {
                if let Err(error) = block_on(run(outbox, shown, &stopped)) {
                    eprintln!("Tray icon not shown: {error}");
                }
            })
            .ok()?;
        let tray = Self {
            stop,
            told,
            is_shown: false,
        };
        Some((tray, chosen))
    }

    #[cfg(test)]
    pub fn made_up() -> Option<(Self, Mailbox<Chosen>)> {
        let tray = Self {
            stop: Mailbox::new(),
            told: Known::default(),
            is_shown: true,
        };
        Some((tray, Mailbox::new()))
    }

    pub fn tell(&self, told: Told) {
        let mut known = locked(&self.told);
        if known.1 != told {
            *known = (known.0 + 1, told);
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.stop.send(());
    }
}

async fn run(chosen: Mailbox<Chosen>, told: Known, stopped: &Mailbox<()>) -> zbus::Result<()> {
    let connection = Builder::session()
        .serve_at(ITEM, Item(chosen.clone()))
        .serve_at(MENU, Menu(chosen, told))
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

fn listed(told: &Told) -> Vec<Option<Choice>> {
    let mut listed = Vec::new();
    for group in told.choices() {
        if !listed.is_empty() {
            listed.push(None);
        }
        listed.extend(group.into_iter().map(Some));
    }
    listed
}

fn entry(id: i32, listed: &[Option<Choice>]) -> Entry {
    let mut properties = Properties::new();
    let mut children = Vec::new();
    if id == 0 {
        properties.insert("children-display", "submenu".into());
        children.extend((1..=listed.len() as i32).map(|id| Variant::from(entry(id, listed))));
    } else {
        match listed.get(id as usize - 1) {
            Some(Some(choice)) => {
                properties.insert("label", choice.label.clone().into());
                if let Some(is_on) = choice.is_on {
                    properties.insert("toggle-type", "checkmark".into());
                    properties.insert("toggle-state", i32::from(is_on).into());
                }
            }
            Some(None) => {
                properties.insert("type", "separator".into());
            }
            None => {}
        }
    }
    (id, properties, children)
}

struct Menu(Mailbox<Chosen>, Known);

impl Menu {
    fn listed(&self) -> Vec<Option<Choice>> {
        listed(&locked(&self.1).1)
    }
}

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
        let known = locked(&self.1);
        (known.0 + 1, entry(parent, &listed(&known.1)))
    }

    fn get_group_properties(&self, ids: Vec<i32>, _names: Vec<String>) -> Vec<(i32, Properties)> {
        let listed = self.listed();
        ids.into_iter()
            .map(|id| (id, entry(id, &listed).1))
            .collect()
    }

    fn event(&self, id: i32, kind: &str, _data: OwnedVariant, _time: u32) {
        if kind == "clicked"
            && let Some(Some(choice)) = self.listed().get((id - 1) as usize)
        {
            self.0.send(choice.chosen);
        }
    }

    fn event_group(&self, events: Vec<(i32, String, OwnedVariant, u32)>) -> Vec<i32> {
        for (id, kind, data, time) in events {
            self.event(id, &kind, data, time);
        }
        Vec::new()
    }

    fn about_to_show(&self, _id: i32) -> bool {
        true
    }

    #[zbus(out_args("updatesNeeded", "idErrors"))]
    fn about_to_show_group(&self, _ids: Vec<i32>) -> (Vec<i32>, Vec<i32>) {
        Default::default()
    }
}
