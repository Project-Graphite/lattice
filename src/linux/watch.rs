use super::inotify::{Stop, Tree};
use crate::mailbox::Mailbox;
use std::path::Path;
use std::thread;
use std::time::Duration;

const SETTLE: Duration = Duration::from_millis(300);

pub struct Watch {
    pub changes: Mailbox<()>,
    stop: Option<Stop>,
}

impl Watch {
    pub fn has_changed(&self) -> bool {
        !self.changes.empty().is_empty() || self.stop.is_none()
    }
}

fn skipped(path: &Path) -> bool {
    path.ends_with("node_modules") || path.ends_with("target") || path.ends_with(".git/objects")
}

pub fn folder(folder: &Path) -> Watch {
    let changes = Mailbox::new();
    let outbox = changes.clone();
    let folder = folder.to_owned();
    let watching = Tree::new(&folder, skipped).and_then(|(mut tree, stop)| {
        thread::Builder::new()
            .name("watch".to_owned())
            .spawn(move || {
                while tree.wait(-1).is_some() {
                    thread::sleep(SETTLE);
                    tree.read();
                    outbox.replace(());
                }
            })
            .map(|_| stop)
    });
    Watch {
        changes,
        stop: watching
            .map_err(|error| eprintln!("A folder is not watched: {error}"))
            .ok(),
    }
}
