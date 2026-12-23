use crate::inotify::{Stop, Tree};
use crate::mailbox::Mailbox;
use std::path::{Path, PathBuf};
use std::thread;

const SKIPPED: [&str; 3] = [".git", "node_modules", "target"];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum What {
    Created,
    Changed,
    Deleted,
}

pub struct Watch {
    pub changes: Mailbox<(PathBuf, What)>,
    _stop: Stop,
}

fn skipped(path: &Path) -> bool {
    SKIPPED.iter().any(|name| path.ends_with(name))
}

pub fn folder(root: &Path) -> std::io::Result<Watch> {
    let (mut tree, stop) = Tree::new(root, skipped)?;
    let changes = Mailbox::new();
    let outbox = changes.clone();
    thread::Builder::new()
        .name("language-watch".to_owned())
        .spawn(move || {
            while tree.wait(-1).is_some() {
                for (path, mask) in tree.read() {
                    if skipped(&path) {
                        continue;
                    }
                    let what = if mask & (libc::IN_CREATE | libc::IN_MOVED_TO) != 0 {
                        What::Created
                    } else if mask & (libc::IN_DELETE | libc::IN_MOVED_FROM) != 0 {
                        What::Deleted
                    } else {
                        What::Changed
                    };
                    outbox.send((path, what));
                }
            }
        })?;
    Ok(Watch {
        changes,
        _stop: stop,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::pin::pin;
    use std::task::{Context, Poll, Waker};
    use std::time::{Duration, Instant};

    #[test]
    fn files_are_named_also_in_folders_made_or_moved_later() {
        let root = std::env::temp_dir().join(format!("lattice-watched-{}", std::process::id()));
        fs::create_dir_all(root.join("target")).unwrap();
        let watch = folder(&root).unwrap();
        fs::write(root.join("target/skipped"), "a").unwrap();
        fs::write(root.join("made.rs"), "a").unwrap();
        fs::create_dir_all(root.join("new/deep")).unwrap();
        fs::write(root.join("new/deep/late.rs"), "a").unwrap();
        fs::rename(root.join("new"), root.join("old")).unwrap();
        thread::sleep(Duration::from_millis(100));
        fs::write(root.join("old/deep/later.rs"), "a").unwrap();
        let mut seen = Vec::new();
        let started = Instant::now();
        while !seen.contains(&(root.join("old/deep/later.rs"), What::Created)) {
            assert!(started.elapsed() < Duration::from_secs(10), "{seen:?}");
            if let Poll::Ready(more) =
                pin!(watch.changes.receive()).poll(&mut Context::from_waker(Waker::noop()))
            {
                seen.extend(more);
            }
            thread::sleep(Duration::from_millis(5));
        }
        assert!(seen.contains(&(root.join("made.rs"), What::Created)));
        assert!(seen.contains(&(root.join("new"), What::Deleted)));
        assert!(!seen.iter().any(|(path, _)| path.ends_with("skipped")));
        drop(watch);
        fs::remove_dir_all(root).unwrap();
    }
}
