use super::composer::{keep, kept_in};
use super::parts::{after, entry};
use super::session::image_of;
use super::{Hub, Open, now_ms};
use crate::agents::back::{Copied, Cut, Point};
use crate::agents::{Agent, Origin, SessionRecord, launch};
use crate::board;
use crate::direct::{aside, copy};
use crate::wsl;
use gpui_kit::assets::IconName;
use gpui_kit::component::menu::PopupMenuItem;
use gpui_kit::{Context, Entity, Task};
use std::path::PathBuf;
use std::time::{Duration, Instant};

const COPY_OF: &str = "Copy of ";
const LOOKS_AGAIN: Duration = Duration::from_millis(50);
const LISTED_WITHIN: Duration = Duration::from_secs(20);

fn name_of(title: &str, is_taken: impl Fn(&str) -> bool) -> String {
    let own = title.strip_prefix(COPY_OF).map(|own| {
        let (start, number) = own.rsplit_once(" (").unwrap_or((own, ""));
        let is_number = number
            .strip_suffix(')')
            .is_some_and(|number| number.parse::<usize>().is_ok());
        if is_number { start } else { own }
    });
    let name = format!("{COPY_OF}{}", own.unwrap_or(title));
    let mut numbered = (2..).map(|number| format!("{name} ({number})"));
    if is_taken(&name) {
        numbered.find(|name| !is_taken(name)).unwrap_or(name)
    } else {
        name
    }
}

pub fn copy_item(hub: &Entity<Hub>, id: String) -> PopupMenuItem {
    entry(hub, "Copy session", IconName::GitFork, move |hub, _, cx| {
        hub.copy_session(&id, cx);
    })
}

impl Hub {
    pub fn can_copy(&self, id: &str) -> bool {
        self.session(id).is_some_and(|session| {
            let inside_wsl = session.cwd.as_deref().and_then(wsl::split).is_some();
            launch::can_resume(session)
                && self.on(session.agent.key())
                && (inside_wsl || self.is_installed(session.agent))
        })
    }

    pub fn can_ask_aside(&self, id: &str) -> bool {
        self.can_copy(id)
            && self
                .session(id)
                .is_some_and(|session| aside::is_possible(session.agent))
    }

    pub fn copy(
        &self,
        id: &str,
        cut: Option<Cut>,
        until_ms: u64,
        cx: &Context<Self>,
    ) -> Task<Result<String, String>> {
        let Some(session) = self.session(id).cloned() else {
            return Task::ready(Err("Session history not read yet".to_owned()));
        };
        let title = name_of(&session.title, |name| {
            let mut sessions = self.index.sessions.iter();
            sessions.any(|session| session.title == name)
        });
        let begun = copy::begin(
            &session,
            cut,
            title.clone(),
            &self.settings,
            &self.paths.home,
        );
        let is_inside_wsl = session.cwd.as_deref().and_then(wsl::split).is_some();
        let copied = Copied {
            title,
            from: session.id,
            until_ms,
        };
        cx.spawn(async move |this, cx| {
            let gone = |_| "Lattice is closing".to_owned();
            let id = copy::made(begun?).await?;
            this.update(cx, |this, cx| {
                this.claimed.insert(id.clone());
                let board = board::copy(&this.paths.data, &copied.from, &id, copied.until_ms);
                if let Err(problem) = board {
                    this.fail(format!("Couldn't copy board: {problem}"), cx);
                }
                this.know_copy(id.clone(), copied);
                this.save_state(cx);
                if is_inside_wsl {
                    wsl::expect_a_session();
                }
                this.indexer.refresh();
            })
            .map_err(gone)?;
            let since = Instant::now();
            while since.elapsed() < LISTED_WITHIN {
                let is_listed = this.read_with(cx, |this, _| this.session(&id).is_some());
                if is_listed.map_err(gone)? {
                    return Ok(id);
                }
                cx.background_executor().timer(LOOKS_AGAIN).await;
            }
            Err("Session copied. Check the session list in a moment".to_owned())
        })
    }

    pub fn copy_session(&mut self, id: &str, cx: &mut Context<Self>) {
        let copying = self.copy(id, None, now_ms(), cx);
        self.open_copy(copying, None, cx);
    }

    pub fn copy_until(&mut self, id: &str, point: Point, cx: &mut Context<Self>) {
        let copying = self.copy(id, Some(point.cut.clone()), point.at_ms, cx);
        self.open_copy(copying, Some(point), cx);
    }

    fn open_copy(
        &mut self,
        copying: Task<Result<String, String>>,
        waits: Option<Point>,
        cx: &mut Context<Self>,
    ) {
        after(copying, cx, move |this, copied, cx| match copied {
            Ok(id) => {
                if let Some(point) = waits {
                    let pictures = this.pictures_of(&point).into_iter();
                    let pictures = pictures.map(|path| path.display().to_string());
                    let draft = std::iter::once(point.text).chain(pictures);
                    this.keep_draft(&id, draft.collect::<Vec<_>>().join("\n\n"), cx);
                }
                this.open(Open::Session(id), cx);
            }
            Err(problem) => this.fail(problem, cx),
        })
        .detach();
    }

    pub fn pictures_of(&self, point: &Point) -> Vec<PathBuf> {
        let folder = kept_in(&self.paths.data);
        let pictures = point.pictures.iter();
        pictures
            .filter_map(|picture| keep(&folder, &image_of(picture)).ok())
            .collect()
    }

    pub(super) fn know_copy(&mut self, id: String, copied: Copied) {
        let kept = self.state.kept.get(&copied.from).cloned();
        self.state.kept.extend(kept.map(|kept| (id.clone(), kept)));
        self.carry_begun(&copied.from, &id);
        self.state.copies.insert(id, copied);
    }

    pub(super) fn know_copies(&mut self) {
        for session in &mut self.index.sessions {
            if let Some(copy) = self.state.copies.get(&session.id) {
                session.origin = Origin::Terminal;
                if session.agent == Agent::Antigravity {
                    session.title.clone_from(&copy.title);
                }
            }
        }
    }

    pub fn copied_from(&self, id: &str) -> Vec<(PathBuf, u64)> {
        let mut copy = self.state.copies.get(id);
        let mut until = u64::MAX;
        let mut found = Vec::new();
        while let Some(copied) = copy {
            until = until.min(copied.until_ms);
            let from = self.session(&copied.from);
            found.extend(from.map(|from: &SessionRecord| (from.transcript.clone(), until)));
            copy = self.state.copies.get(&copied.from);
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_says_where_it_came_from_and_is_told_apart_from_the_others() {
        let name = |title: &str, taken: &[&str]| name_of(title, |name| taken.contains(&name));
        assert_eq!(name("Mend the gate", &[]), "Copy of Mend the gate");
        let first = "Copy of Mend the gate";
        assert_eq!(name("Mend the gate", &[first]), "Copy of Mend the gate (2)");
        assert_eq!(name(first, &[first]), "Copy of Mend the gate (2)");
        let second = "Copy of Mend the gate (2)";
        assert_eq!(name(second, &[first, second]), "Copy of Mend the gate (3)");
        assert_eq!(name("Mend (the) gate", &[]), "Copy of Mend (the) gate");
    }
}
